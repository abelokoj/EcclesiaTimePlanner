//! Ecclesia Time Planner v3 application shell.
//!
//! Renders the collapsible 240px left sidebar rail, borderless inline top-right
//! status cluster, main content router, immersive Focus Studio fullscreen mode,
//! centered modal dialog host, and bottom undo snackbar toast.

use std::time::Duration;

use ecclesia_audio::{NoiseKind, SoundscapePreset};
use nsh_base::{button, dialog};
use nsh_core::element::desktop::{current_window, on_app_quit};
use nsh_core::geometry::percentage;
use nsh_core::keymap::When;
use nsh_core::platform::Appearance;
use nsh_core::prelude::*;
use nsh_ui::{
    MenuItemVariant, context_menu, dropdown_menu, dropdown_menu_item, dropdown_menu_label,
    dropdown_menu_separator, dropdown_menu_sub, dropdown_menu_sub_trigger,
};

use crate::audio_playback::AmbientAudioHandle;
use crate::features;
use crate::persistence::is_ephemeral_test_process;
use crate::state::{
    AppStore, DayVesselPreference, DialogKind, FocusSound, NavSection, ProjectFolder,
    ProjectFolderStyle, ProjectItem, format_clock_ms, format_live_clock, reminder_is_done,
};
use crate::ui::controls::icon_button;
use crate::ui::icons::{IconKind, IconPackContext, icon, icon_with_tick, project_icon};
use crate::ui::theme::{radius, rgb_alpha};

/// Minimum right-side title-bar padding reserved on Windows for native caption controls (`-`, `□`, `×`).
const WINDOWS_CAPTION_MIN_RIGHT_PX: f32 = 142.0;

/// Root v3 application shell mounted inside the main window.
#[component]
pub(crate) fn Shell() -> impl IntoElement {
    let store = AppStore::create();
    let ambient_audio = AmbientAudioHandle::new();

    // Bridge all 10 Ecclesia themes into `nsh-ui` design tokens & appearance polarity,
    // and provide reactive icon-pack context so Kubai / Classic icons switch live everywhere.
    let _ui_theme = nsh_ui::provide_theme_scope_with(
        move || store.theme.get().nsh_ui_scope_tokens(),
        move || Some(store.theme.get().nsh_ui_appearance()),
    );
    provide_context(IconPackContext(store.icon_pack_style));

    // Sync native OS window title bar appearance (light/dark) with active v3 theme.
    effect(move || {
        let dark = store.theme.get().is_dark();
        set_color_scheme(if dark {
            Appearance::Dark
        } else {
            Appearance::Light
        });
    });

    // Drive native procedural Brown / Pink / White noise + binaural brainwave focus playback.
    effect(move || {
        let (sound, brainwave, noise_level, binaural_level) = store
            .focus
            .with(|f| (f.sound, f.brainwave, f.noise_level, f.binaural_level));
        match sound {
            FocusSound::Off => ambient_audio.stop(),
            FocusSound::BrownNoise => {
                ambient_audio.start(
                    SoundscapePreset::deep_focus(),
                    NoiseKind::Brown,
                    brainwave.to_audio_band(),
                    noise_level,
                    binaural_level,
                );
            }
            FocusSound::PinkNoise => {
                ambient_audio.start(
                    SoundscapePreset::deep_focus(),
                    NoiseKind::Pink,
                    brainwave.to_audio_band(),
                    noise_level,
                    binaural_level,
                );
            }
            FocusSound::WhiteNoise => {
                ambient_audio.start(
                    SoundscapePreset::deep_focus(),
                    NoiseKind::White,
                    brainwave.to_audio_band(),
                    noise_level,
                    binaural_level,
                );
            }
        }
    });

    let _ambient_loop = set_interval(AmbientAudioHandle::loop_interval(), move || {
        ambient_audio.tick_loop();
    });

    // Live clock & timer/reminder engine tick (obeys Clock::manual() in tests).
    let _ticker = set_interval(Duration::from_millis(250), move || {
        store.tick();
    });

    // Fast high-precision tick (~30 FPS) when Focus, Countdown Timers, or Stopwatch are active,
    // or when the Sweep Second Hand / Hour & Minute hands are visible on Focus Studio.
    let _precision_ticker = set_interval(Duration::from_millis(33), move || {
        if is_ephemeral_test_process() {
            return;
        }
        let needs_fast_tick = store.stopwatch.with_untracked(|sw| sw.is_running())
            || store.focus.with_untracked(|f| f.is_running())
            || store
                .timers
                .with_untracked(|list| list.iter().any(|t| t.is_running()))
            || (store.nav.get_untracked() == NavSection::Focus
                && store.settings.with_untracked(|s| {
                    s.dial_variant == crate::state::FocusDialVariant::SweepHand || s.show_dial_hands
                }))
            || (store.nav.get_untracked() == NavSection::Today
                && store.settings.with_untracked(|s| {
                    s.day_vessel_animated && s.day_vessel_pref != DayVesselPreference::ClassicCards
                }));
        if needs_fast_tick {
            store.now_ms.set(crate::state::now_ms());
            store.now_us.set(crate::state::now_us());
        }
    });

    // Restore saved OS app icon after initial window creation (stamping live local month/day).
    let _icon_restore = set_timeout(Duration::from_millis(150), move || {
        if is_ephemeral_test_process() {
            return;
        }
        let (saved, date_style) = store
            .settings
            .with_untracked(|s| (s.app_icon, s.world_clock_date_style));
        if saved.is_dynamic_date_icon() || !saved.is_default() {
            let (month, day) = crate::state::month_day_from_iso(&store.today.get_untracked());
            let _ = ecclesia_time_platform::apply_app_icon_for_date(saved, month, day, date_style);
        }
    });

    // Flush encrypted local vault atomically on graceful app quit.
    on_app_quit(move || {
        store.save_workspace();
        async {}
    });

    // Global keyboard shortcuts matching v3 Settings reference table.
    let always = KeyOptions {
        when: When::Always,
        scope: KeyScope::App,
        ..KeyOptions::default()
    };
    let not_editing = KeyOptions {
        when: When::NotEditing,
        scope: KeyScope::App,
        ..KeyOptions::default()
    };

    on_key_with("mod+k", always, move |_| {
        let is_search = matches!(
            store.dialog.get_untracked(),
            Some(DialogKind::SearchPalette)
        );
        if is_search {
            store.close_dialog();
        } else {
            store.open_dialog(DialogKind::SearchPalette);
        }
    });

    on_key_with("mod+b", always, move |_| {
        store.sidebar_collapsed.update(|c| *c = !*c);
    });

    on_key_with("escape", always, move |_| {
        if store.dialog.with_untracked(Option::is_some) {
            store.close_dialog();
        } else if store.focus.with_untracked(|f| f.full_focus) {
            store.focus.update(|f| f.full_focus = false);
        }
    });

    on_key_with("n", not_editing, move |_| {
        if store.dialog.with_untracked(Option::is_none) {
            store.open_dialog(DialogKind::Task {
                task_id: None,
                day: store.selected_day.get_untracked(),
                start_min: None,
                len_min: 30,
                schedule_mode: false,
            });
        }
    });

    on_key_with("t", not_editing, move |_| {
        if store.dialog.with_untracked(Option::is_none) {
            store.go(NavSection::Today);
        }
    });

    on_key_with("f", not_editing, move |_| {
        if store.dialog.with_untracked(Option::is_none) {
            store.go(NavSection::Focus);
        }
    });

    view()
        .relative()
        .flex_1()
        .flex_row()
        .overflow_hidden()
        .bg(move || store.theme.get().palette().base)
        .text_color(move || store.theme.get().palette().ink)
        .child(when(
            move || !store.sidebar_collapsed.get() && !store.focus.with(|f| f.full_focus),
            move || sidebar_rail(store),
        ))
        .child(main_pane(store))
        .child(when(
            move || store.dialog.with(Option::is_some),
            move || modal_host(store),
        ))
        .child(when(
            move || store.toast.with(Option::is_some),
            move || snackbar_toast(store),
        ))
}

fn active_app_icon(store: AppStore, size_px: f32, radius_px: f32) -> impl IntoElement {
    view()
        .test_id("shell-brand-app-icon")
        .label(move || {
            let icon_id = store.settings.with(|s| s.app_icon);
            SharedString::from(format!("Active app icon {}", icon_id.label()))
        })
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .rounded(px(radius_px))
        .overflow_hidden()
        .child(dynamic(move || {
            let (icon_id, date_style) = store
                .settings
                .with(|s| (s.app_icon, s.world_clock_date_style));
            let (month, day) = store.today_month_day();
            image(
                icon_id
                    .tile_data_uri_for_date(month, day, date_style)
                    .into_owned(),
            )
            .w(px(size_px))
            .h(px(size_px))
            .rounded(px(radius_px))
            .object_fit(ResizeMode::Contain)
            .accessibility_elements_hidden(true)
        }))
}

fn sidebar_rail(store: AppStore) -> impl IntoElement {
    let win = current_window();
    view()
        .w(px(240.0))
        .h_full()
        .flex_shrink(0.0)
        .bg(move || store.theme.get().palette().rail)
        .border_r_1()
        .border_color(move || store.theme.get().palette().line)
        .px(px(15.0))
        .child(
            // Raised top-left brand header integrated into the window title-bar area.
            view()
                .test_id("sidebar-brand-header")
                .h(px(62.0))
                .pt(px(6.0))
                .pb(px(4.0))
                .pl(move || win.title_bar().left + px(4.0))
                .pr(px(4.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .flex_shrink(0.0)
                .window_drag(true)
                .child(active_app_icon(store, 36.0, 9.0))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            text("Ecclesia")
                                .text_size(px(17.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            text("Time Planner")
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || store.theme.get().palette().muted),
                        ),
                )
                .child(
                    view()
                        .window_drag(false)
                        .flex_shrink(0.0)
                        .child(icon_button(
                            store.theme,
                            IconKind::PanelLeft,
                            25.0,
                            "Toggle sidebar",
                            false,
                            move || store.sidebar_collapsed.set(true),
                        )),
                ),
        )
        .child(
            // Search Ctrl K button
            button()
                .accessibility_label("Search tasks and commands")
                .cursor(Cursor::Pointer)
                .on_press(move || store.open_dialog(DialogKind::SearchPalette))
                .mx(px(3.0))
                .mb(px(16.0))
                .h(px(40.0))
                .px(px(10.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .rounded(px(radius::NAV))
                .bg(move || store.theme.get().palette().panel)
                .border_1()
                .border_color(move || store.theme.get().palette().line)
                .transition_colors()
                .hover(move |s| s.border_color(move || store.theme.get().palette().muted))
                .child(icon(IconKind::Search, 25.0, move || {
                    store.theme.get().palette().muted
                }))
                .child(
                    text("Search")
                        .flex_1()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || store.theme.get().palette().muted),
                )
                .child(
                    view()
                        .px(px(5.0))
                        .py(px(1.5))
                        .rounded(px(5.0))
                        .bg(move || store.theme.get().palette().base)
                        .border_1()
                        .border_color(move || store.theme.get().palette().line)
                        .child(
                            text("Ctrl K")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || store.theme.get().palette().muted),
                        ),
                ),
        )
        .child(
            // Scrollable navigation body
            scroll().flex_1().scrollbar(false).child(
                view()
                    .pb(px(12.0))
                    .gap(px(2.0))
                    .children(
                        NavSection::planner_items()
                            .into_iter()
                            .map(|sec| nav_item_row(store, sec)),
                    )
                    .child(
                        view().mt(px(18.0)).mb(px(6.0)).px(px(12.0)).child(
                            text("TIME TOOLS")
                                .text_size(px(10.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().muted),
                        ),
                    )
                    .children(
                        NavSection::time_tool_items()
                            .into_iter()
                            .map(|sec| nav_item_row(store, sec)),
                    )
                    .child(
                        view()
                            .mt(px(18.0))
                            .mb(px(8.0))
                            .pl(px(12.0))
                            .pr(px(4.0))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text("PROJECTS")
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || store.theme.get().palette().muted),
                            )
                            .child(
                                dropdown_menu()
                                    .content_class("w-48")
                                    .trigger(
                                        button()
                                            .accessibility_label("New project or folder")
                                            .cursor(Cursor::Pointer)
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(radius::CHIP))
                                            .hover(move |s| {
                                                s.bg(move || store.theme.get().palette().soft)
                                            })
                                            .child(icon(IconKind::Plus, 15.0, move || {
                                                store.theme.get().palette().muted
                                            })),
                                    )
                                    .child(
                                        dropdown_menu_item()
                                            .on_select(move || {
                                                store.open_dialog(DialogKind::Project {
                                                    project_id: None,
                                                    default_folder_id: None,
                                                });
                                            })
                                            .child(icon(IconKind::Plus, 14.0, move || {
                                                store.theme.get().palette().accent
                                            }))
                                            .child("New project"),
                                    )
                                    .child(
                                        dropdown_menu_item()
                                            .on_select(move || {
                                                store.open_dialog(DialogKind::ProjectFolder {
                                                    folder_id: None,
                                                });
                                            })
                                            .child(icon(IconKind::Folder, 14.0, move || {
                                                store.theme.get().palette().muted
                                            }))
                                            .child("New folder"),
                                    ),
                            ),
                    )
                    .child(sidebar_projects_tree(store)),
            ),
        )
        .child(
            // Sidebar bottom footer: Settings + About + Local workspace badge + light/dark toggle
            view()
                .flex_shrink(0.0)
                .pt(px(9.0))
                .pb(px(14.0))
                .border_t_1()
                .border_color(move || store.theme.get().palette().line)
                .gap(px(4.0))
                .child(nav_item_row(store, NavSection::Settings))
                .child(nav_item_row(store, NavSection::About))
                .child(
                    view()
                        .pl(px(8.0))
                        .pr(px(4.0))
                        .pt(px(4.0))
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            view()
                                .w(px(32.0))
                                .h(px(32.0))
                                .flex_shrink(0.0)
                                .rounded(px(radius::PILL))
                                .bg(move || store.theme.get().palette().soft)
                                .border_1()
                                .border_color(move || store.theme.get().palette().line)
                                .items_center()
                                .justify_center()
                                .child(
                                    text("ET")
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || store.theme.get().palette().text),
                                ),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(
                                    text("Ecclesia")
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || store.theme.get().palette().ink),
                                )
                                .child(
                                    text("Local workspace")
                                        .text_size(px(11.5))
                                        .text_color(move || store.theme.get().palette().muted),
                                ),
                        )
                        .child(appearance_toggle_button(store)),
                ),
        )
}

fn nav_item_row(store: AppStore, section: NavSection) -> impl IntoElement {
    let is_selected =
        move || store.nav.get() == section && store.project_filter.with(Option::is_none);
    button()
        .accessibility_label(section.label())
        .selected(is_selected)
        .on_press(move || store.go(section))
        .w_full()
        .min_h(px(38.0))
        .px(px(10.0))
        .flex_row()
        .items_center()
        .gap(px(11.0))
        .rounded(px(radius::NAV))
        .border_curve(BorderCurve::Continuous)
        .bg(move || {
            let p = store.theme.get().palette();
            if is_selected() {
                p.tint
            } else {
                p.rail.opacity(0.0)
            }
        })
        .transition_colors()
        .hover(move |s| {
            s.bg(move || {
                let p = store.theme.get().palette();
                if is_selected() { p.tint } else { p.soft }
            })
        })
        .active(|s| s.opacity(0.9))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || store.theme.get().palette().accent)
        })
        .child(icon_with_tick(
            section.icon(),
            25.0,
            move || {
                let p = store.theme.get().palette();
                if is_selected() { p.accent } else { p.muted }
            },
            move || store.tickmark_style.get(),
        ))
        .child(
            text(section.label())
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let p = store.theme.get().palette();
                    if is_selected() { p.accent } else { p.text }
                }),
        )
        .child(when(
            move || section == NavSection::Tasks,
            move || {
                text(move || SharedString::from(store.open_today_count().to_string()))
                    .text_size(px(12.0))
                    .tabular_nums()
                    .text_color(move || {
                        let p = store.theme.get().palette();
                        if is_selected() { p.accent } else { p.muted }
                    })
            },
        ))
        .child(when(
            move || section == NavSection::TimeLog && store.running.with(|r| !r.is_empty()),
            move || {
                view()
                    .w(px(7.0))
                    .h(px(7.0))
                    .rounded(px(radius::PILL))
                    .bg(move || store.theme.get().palette().green)
            },
        ))
        .child(when(
            move || {
                matches!(section, NavSection::Settings | NavSection::About)
                    && matches!(
                        store.update_status.get(),
                        crate::updater::AppUpdateStatus::Available(_)
                            | crate::updater::AppUpdateStatus::ReadyToInstall { .. }
                    )
            },
            move || {
                view()
                    .w(px(7.0))
                    .h(px(7.0))
                    .rounded(px(radius::PILL))
                    .bg(move || store.theme.get().palette().accent)
            },
        ))
}

fn appearance_toggle_button(store: AppStore) -> impl IntoElement {
    button()
        .accessibility_label("Switch appearance")
        .on_press(move || store.toggle_light_dark())
        .w(px(36.0))
        .h(px(36.0))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::CHIP))
        .transition_colors()
        .hover(move |s| s.bg(move || store.theme.get().palette().well))
        .active(|s| s.scale(0.95))
        .child(dynamic(move || {
            let dark = store.theme.get().is_dark();
            icon(
                if dark { IconKind::Sun } else { IconKind::Moon },
                25.0,
                move || store.theme.get().palette().muted,
            )
        }))
}

fn main_pane(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .relative()
        .child(dynamic(move || {
            let immersive = store.focus.with(|f| f.full_focus);
            if immersive {
                view()
                    .flex_1()
                    .h_full()
                    .child(features::focus::render(store))
                    .into_element()
            } else {
                view()
                    .flex_1()
                    .h_full()
                    .child(inline_status_strip(store))
                    .child(
                        scroll().flex_1().h_full().scrollbar(true).child(
                            view().w_full().items_center().child(
                                view()
                                    .w_full()
                                    .max_w(px(1550.0))
                                    .px(px(34.0))
                                    .pt(px(8.0))
                                    .pb(px(44.0))
                                    .child(active_view_router(store)),
                            ),
                        ),
                    )
                    .into_element()
            }
        }))
}

fn inline_status_strip(store: AppStore) -> impl IntoElement {
    let win = current_window();
    let left_win = win.clone();
    view()
        .test_id("window-title-bar")
        .w_full()
        .h(px(46.0))
        .flex_shrink(0.0)
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .window_drag(true)
        .pl(move || {
            if store.sidebar_collapsed.get() {
                left_win.title_bar().left + px(14.0)
            } else {
                px(20.0)
            }
        })
        .pr(move || {
            let min_right = if cfg!(target_os = "windows") {
                WINDOWS_CAPTION_MIN_RIGHT_PX
            } else {
                0.0
            };
            px(win.title_bar().right.0.max(min_right) + 12.0)
        })
        .child(when(
            move || store.sidebar_collapsed.get(),
            move || {
                view()
                    .window_drag(false)
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_shrink(0.0)
                    .child(active_app_icon(store, 24.0, 6.0))
                    .child(icon_button(
                        store.theme,
                        IconKind::PanelLeft,
                        25.0,
                        "Toggle sidebar",
                        true,
                        move || store.sidebar_collapsed.set(false),
                    ))
            },
        ))
        .child(view().flex_1().h_full())
        .child(
            // Subtle clickable update pill when a newer release is found
            view()
                .window_drag(false)
                .flex_shrink(0.0)
                .child(dynamic(move || match store.update_status.get() {
                    crate::updater::AppUpdateStatus::Available(info)
                    | crate::updater::AppUpdateStatus::ReadyToInstall { info } => {
                        let dismissed = store.settings.with(|s| {
                            s.dismissed_update_version.as_deref() == Some(info.version.as_str())
                        });
                        if dismissed {
                            return view().into_element();
                        }
                        let label = format!("Update v{}", info.version);
                        button()
                            .accessibility_label("Review available software update")
                            .on_press(move || store.open_dialog(DialogKind::UpdateRelease))
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(radius::PILL))
                            .bg(move || store.theme.get().palette().tint)
                            .border_1()
                            .border_color(move || store.theme.get().palette().accent.opacity(0.45))
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .transition_colors()
                            .hover(move |s| s.bg(move || store.theme.get().palette().well))
                            .active(|s| s.scale(0.97))
                            .child(icon(IconKind::Download, 13.0, move || {
                                store.theme.get().palette().accent
                            }))
                            .child(
                                text(label)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || store.theme.get().palette().accent),
                            )
                            .into_element()
                    }
                    _ => view().into_element(),
                })),
        )
        .child(
            // Active running tracker chip or focus timer chip
            view()
                .window_drag(false)
                .flex_shrink(0.0)
                .child(dynamic(move || {
                    let running = store.running.get();
                    if let Some(first) = running.first() {
                        let extra = running.len().saturating_sub(1);
                        let title = first.title.clone();
                        let first_id = first.task_id.clone();
                        button()
                            .accessibility_label("Open Time log")
                            .cursor(Cursor::Pointer)
                            .on_press(move || store.go(NavSection::TimeLog))
                            .px(px(10.0))
                            .py(px(6.0))
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .rounded(px(radius::NAV))
                            .bg(move || store.theme.get().palette().well)
                            .child(
                                view()
                                    .w(px(7.0))
                                    .h(px(7.0))
                                    .rounded(px(radius::PILL))
                                    .bg(move || store.theme.get().palette().green),
                            )
                            .child(
                                text(title)
                                    .max_w(px(120.0))
                                    .truncate()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || store.theme.get().palette().green),
                            )
                            .child(
                                text(move || {
                                    let now = store.now_ms.get();
                                    let elapsed = store.running.with(|list| {
                                        list.iter()
                                            .find(|r| r.task_id == first_id)
                                            .map_or(0, |r| r.elapsed_ms(now))
                                    });
                                    let base = format_clock_ms(elapsed, true);
                                    if extra > 0 {
                                        SharedString::from(format!("{base} +{extra}"))
                                    } else {
                                        SharedString::from(base)
                                    }
                                })
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || store.theme.get().palette().green),
                            )
                            .into_element()
                    } else {
                        let show_focus_chip = store.focus.with(|f| f.is_running())
                            && store.nav.get() != NavSection::Focus;
                        if show_focus_chip {
                            button()
                                .accessibility_label("Open Focus timer")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.go(NavSection::Focus))
                                .px(px(10.0))
                                .py(px(6.0))
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .rounded(px(radius::NAV))
                                .bg(move || store.theme.get().palette().well)
                                .child(icon(IconKind::Scan, 15.0, move || {
                                    store.theme.get().palette().green
                                }))
                                .child(
                                    text(move || {
                                        let now = store.now_ms.get();
                                        let rem = store.focus.with(|f| f.remaining_ms(now));
                                        let ceil_ms = ((rem + 999) / 1_000) * 1_000;
                                        SharedString::from(format_clock_ms(ceil_ms, false))
                                    })
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .tabular_nums()
                                    .text_color(move || store.theme.get().palette().green),
                                )
                                .into_element()
                        } else {
                            view().into_element()
                        }
                    }
                })),
        )
        .child(
            // Live local clock
            view()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(icon(IconKind::Clock3, 25.0, move || {
                    store.theme.get().palette().muted
                }))
                .child(
                    text(move || {
                        let now = store.now_ms.get();
                        let h24 = store.settings.with(|s| s.h24);
                        SharedString::from(format_live_clock(now, h24))
                    })
                    .min_w(px(84.0))
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || store.theme.get().palette().text),
                ),
        )
        .child(
            // Reminder bell with unread active badge dot
            view().window_drag(false).flex_shrink(0.0).child(
                button()
                    .accessibility_label("Open Reminders")
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.go(NavSection::Reminders))
                    .relative()
                    .w(px(36.0))
                    .h(px(36.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::CHIP))
                    .hover(move |s| s.bg(move || store.theme.get().palette().well))
                    .child(icon(IconKind::Bell, 25.0, move || {
                        store.theme.get().palette().muted
                    }))
                    .child(when(
                        move || {
                            let tasks = store.tasks.get();
                            store
                                .reminders
                                .with(|list| list.iter().any(|r| !reminder_is_done(r, &tasks)))
                        },
                        move || {
                            view()
                                .absolute()
                                .top(px(4.0))
                                .right(px(5.0))
                                .w(px(7.0))
                                .h(px(7.0))
                                .rounded(px(radius::PILL))
                                .bg(move || store.theme.get().palette().accent)
                                .border_1()
                                .border_color(move || store.theme.get().palette().base)
                        },
                    )),
            ),
        )
        .child(
            view()
                .window_drag(false)
                .flex_shrink(0.0)
                .child(appearance_toggle_button(store)),
        )
}

fn active_view_router(store: AppStore) -> impl IntoElement {
    dynamic(move || match store.nav.get() {
        NavSection::Today => features::today::render(store).into_element(),
        NavSection::Tasks => features::tasks::render(store).into_element(),
        NavSection::Calendar => features::calendar::render(store).into_element(),
        NavSection::Habits => features::habits::render(store).into_element(),
        NavSection::Focus => features::focus::render(store).into_element(),
        NavSection::TimeLog => features::time_log::render(store).into_element(),
        NavSection::Timers => features::timers::render(store).into_element(),
        NavSection::WorldClock => features::world_clock::render(store).into_element(),
        NavSection::Reminders => features::reminders::render(store).into_element(),
        NavSection::Reports => features::reports::render(store).into_element(),
        NavSection::Settings => features::settings::render(store).into_element(),
        NavSection::About => features::about::render(store).into_element(),
    })
}

fn modal_host(store: AppStore) -> impl IntoElement {
    let is_alert = move || {
        matches!(
            store.dialog.get(),
            Some(DialogKind::Confirm { .. } | DialogKind::RingingAlert { .. })
        )
    };
    let auto_focus = move || !is_alert();
    let card_width = move || {
        let wide = matches!(store.dialog.get(), Some(DialogKind::Reminder { .. }));
        px(if wide { 586.0 } else { 460.0 })
    };

    dialog()
        .role(move || {
            if is_alert() {
                AccessibilityRole::AlertDialog
            } else {
                AccessibilityRole::Dialog
            }
        })
        .animation(ModalAnimation::Fade)
        .close_on_escape(true)
        .auto_focus(auto_focus)
        .on_cancel(move || store.close_dialog())
        .child(
            view()
                .flex_1()
                .w_full()
                .h_full()
                .relative()
                .items_center()
                .justify_center()
                .p(px(20.0))
                .child(
                    // Clickable dim backdrop behind the modal surface (excluded from Tab/autoFocus)
                    view()
                        .focusable(false)
                        .label("Close dialog backdrop")
                        .on_press(move || store.close_dialog())
                        .absolute()
                        .inset_0()
                        .bg(rgb_alpha(0x101812, 0.38).to_hsla()),
                )
                .child(
                    // Centered modal dialog card (586px for Reminder editor, 460px standard)
                    view()
                        .w(card_width)
                        .max_w(percentage(0.94))
                        .max_h(percentage(0.88))
                        .rounded(px(radius::DIALOG))
                        .bg(move || store.theme.get().palette().panel)
                        .border_1()
                        .border_color(move || store.theme.get().palette().line)
                        .shadow_xl()
                        .overflow_hidden()
                        .child(scroll().max_h(px(680.0)).scrollbar(true).child(dynamic(
                            move || features::dialogs::render_dialog(store).into_element(),
                        ))),
                ),
        )
}

fn sidebar_projects_tree(store: AppStore) -> impl IntoElement {
    dynamic(move || {
        let folders = store.project_folders.get();
        let projects = store.projects.get();
        let style = store.settings.with(|s| s.project_folder_style);
        // Subscribe to task updates so open-task count badges stay live.
        store.tasks.with(|_| {});

        let mut col = view()
            .w_full()
            .gap(px(if style == ProjectFolderStyle::FolderCards {
                8.0
            } else {
                6.0
            }));

        for folder in &folders {
            let children: Vec<ProjectItem> = projects
                .iter()
                .filter(|p| p.folder_id.as_deref() == Some(folder.id.as_str()))
                .cloned()
                .collect();
            let folder_open: usize = children
                .iter()
                .map(|p| store.open_tasks_count_for_project(&p.id))
                .sum();
            match style {
                ProjectFolderStyle::SculptedRail => {
                    col = col.child(render_folder_sculpted_rail(
                        store,
                        folder.clone(),
                        children,
                        folder_open,
                        folders.clone(),
                    ));
                }
                ProjectFolderStyle::FolderCards => {
                    col = col.child(render_folder_card(
                        store,
                        folder.clone(),
                        children,
                        folder_open,
                        folders.clone(),
                    ));
                }
            }
        }

        // Projects not attached to any existing folder appear cleanly below.
        let ungrouped: Vec<ProjectItem> = projects
            .iter()
            .filter(|p| {
                p.folder_id
                    .as_deref()
                    .is_none_or(|fid| !folders.iter().any(|f| f.id == fid))
            })
            .cloned()
            .collect();
        if !ungrouped.is_empty() {
            let mut loose = view().w_full().gap(px(2.0)).pt(px(2.0));
            for proj in ungrouped {
                loose = loose.child(sidebar_project_row(
                    store,
                    proj,
                    folders.clone(),
                    false,
                    false,
                ));
            }
            col = col.child(loose);
        }

        col.into_element()
    })
}

fn wrap_folder_context_menu(
    store: AppStore,
    folder: ProjectFolder,
    trigger_el: impl IntoElement,
) -> impl IntoElement {
    let fid_add = folder.id.clone();
    let fid_edit = folder.id.clone();
    let fid_toggle = folder.id.clone();
    let fid_del = folder.id.clone();
    let expanded = folder.expanded;

    context_menu()
        .trigger(trigger_el)
        .content_class("w-52")
        .child(dropdown_menu_label().child(folder.title))
        .child(
            dropdown_menu_item()
                .on_select(move || {
                    store.open_dialog(DialogKind::Project {
                        project_id: None,
                        default_folder_id: Some(fid_add.clone()),
                    });
                })
                .child(icon(IconKind::Plus, 14.0, move || {
                    store.theme.get().palette().accent
                }))
                .child("Add project here"),
        )
        .child(
            dropdown_menu_item()
                .on_select(move || store.toggle_project_folder(&fid_toggle))
                .child(icon(
                    if expanded {
                        IconKind::ChevronRight
                    } else {
                        IconKind::ChevronDown
                    },
                    14.0,
                    move || store.theme.get().palette().muted,
                ))
                .child(if expanded {
                    "Collapse folder"
                } else {
                    "Expand folder"
                }),
        )
        .child(
            dropdown_menu_item()
                .on_select(move || {
                    store.open_dialog(DialogKind::ProjectFolder {
                        folder_id: Some(fid_edit.clone()),
                    });
                })
                .child(icon(IconKind::Pencil, 14.0, move || {
                    store.theme.get().palette().muted
                }))
                .child("Edit folder"),
        )
        .child(dropdown_menu_separator())
        .child(
            dropdown_menu_item()
                .variant(MenuItemVariant::Destructive)
                .on_select(move || store.delete_project_folder(&fid_del))
                .child(icon(IconKind::Trash2, 14.0, move || {
                    store.theme.get().palette().danger
                }))
                .child("Delete folder"),
        )
}

/// Option 3 (Refined, Default): 30px rounded-square tinted icon medallion, hairline header
/// divider, count pill, and connected tonal vertical branch rail.
fn render_folder_sculpted_rail(
    store: AppStore,
    folder: ProjectFolder,
    children: Vec<ProjectItem>,
    open_count: usize,
    all_folders: Vec<ProjectFolder>,
) -> impl IntoElement {
    let fid = folder.id.clone();
    let tone = folder.tone;
    let expanded = folder.expanded;
    let title = folder.title.clone();
    let icon_name = folder.icon.clone();

    let header_btn = button()
        .accessibility_label(format!(
            "{} folder, {}",
            title,
            if expanded { "expanded" } else { "collapsed" }
        ))
        .selected(expanded)
        .cursor(Cursor::Pointer)
        .on_press(move || store.toggle_project_folder(&fid))
        .w_full()
        .px(px(4.0))
        .py(px(4.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(px(radius::CONTROL))
        .hover(move |s| s.bg(move || store.theme.get().palette().soft))
        .child(
            view()
                .w(px(36.0))
                .h(px(36.0))
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .rounded(px(10.0))
                .bg(move || tone.habit_soft(&store.theme.get().palette()))
                .border(px(1.5))
                .border_color(move || tone.habit_soft_border(&store.theme.get().palette()))
                .child(project_icon(&icon_name, tone, 25.0)),
        )
        .child(
            text(title)
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .text_color(move || store.theme.get().palette().ink),
        )
        .child(
            view()
                .flex_1()
                .min_w(px(6.0))
                .h(px(1.0))
                .bg(move || store.theme.get().palette().line),
        )
        .child((open_count > 0).then(|| {
            view()
                .flex_shrink(0.0)
                .px(px(6.0))
                .py(px(1.5))
                .rounded(px(6.0))
                .bg(move || tone.habit_soft(&store.theme.get().palette()))
                .child(
                    text(open_count.to_string())
                        .text_size(px(11.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || tone.deep_for(&store.theme.get().palette())),
                )
        }))
        .child(icon(
            if expanded {
                IconKind::ChevronDown
            } else {
                IconKind::ChevronRight
            },
            14.0,
            move || store.theme.get().palette().muted,
        ));

    let mut group = view()
        .w_full()
        .gap(px(4.0))
        .child(wrap_folder_context_menu(store, folder, header_btn));

    if expanded && !children.is_empty() {
        let mut branch_col = view()
            .ml(px(21.0))
            .pl(px(11.0))
            .gap(px(3.0))
            .border_l(px(2.0))
            .border_color(move || tone.habit_soft_border(&store.theme.get().palette()));

        for proj in children {
            let row = sidebar_project_row(store, proj, all_folders.clone(), true, false);
            branch_col = branch_col.child(
                view()
                    .w_full()
                    .relative()
                    .child(
                        view()
                            .absolute()
                            .left(px(-11.0))
                            .top(px(19.0))
                            .w(px(8.0))
                            .h(px(1.5))
                            .rounded(px(radius::PILL))
                            .bg(move || tone.habit_soft_border(&store.theme.get().palette())),
                    )
                    .child(row),
            );
        }
        group = group.child(branch_col);
    }

    group
}

/// Option 1 (Refined, Optional in Settings): elevated rounded card per folder with
/// tinted header wash, 28px jewel icon badge, collapsed summary, and active accent bar.
fn render_folder_card(
    store: AppStore,
    folder: ProjectFolder,
    children: Vec<ProjectItem>,
    open_count: usize,
    all_folders: Vec<ProjectFolder>,
) -> impl IntoElement {
    let fid = folder.id.clone();
    let tone = folder.tone;
    let expanded = folder.expanded;
    let title = folder.title.clone();
    let icon_name = folder.icon.clone();
    let child_count = children.len();

    let header_btn = button()
        .accessibility_label(format!(
            "{} folder, {}",
            title,
            if expanded { "expanded" } else { "collapsed" }
        ))
        .selected(expanded)
        .cursor(Cursor::Pointer)
        .on_press(move || store.toggle_project_folder(&fid))
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .bg(move || tone.wash_for(&store.theme.get().palette()))
        .hover(move |s| s.opacity(0.95))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    view()
                        .w(px(36.0))
                        .h(px(36.0))
                        .flex_shrink(0.0)
                        .items_center()
                        .justify_center()
                        .rounded(px(10.0))
                        .bg(move || tone.habit_soft(&store.theme.get().palette()))
                        .border_1()
                        .border_color(move || tone.habit_soft_border(&store.theme.get().palette()))
                        .child(project_icon(&icon_name, tone, 25.0)),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            text(title)
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child((!expanded).then(|| {
                            let noun = if child_count == 1 {
                                "project"
                            } else {
                                "projects"
                            };
                            text(format!("{child_count} {noun}"))
                                .text_size(px(11.0))
                                .text_color(move || store.theme.get().palette().muted)
                        })),
                ),
        )
        .child(
            view()
                .flex_shrink(0.0)
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child((open_count > 0).then(|| {
                    view()
                        .px(px(6.5))
                        .py(px(1.5))
                        .rounded(px(radius::PILL))
                        .bg(move || tone.habit_soft(&store.theme.get().palette()))
                        .child(
                            text(open_count.to_string())
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || tone.deep_for(&store.theme.get().palette())),
                        )
                }))
                .child(icon(
                    if expanded {
                        IconKind::ChevronDown
                    } else {
                        IconKind::ChevronRight
                    },
                    14.0,
                    move || store.theme.get().palette().muted,
                )),
        );

    let mut card = view()
        .w_full()
        .rounded(px(14.0))
        .border_1()
        .border_color(move || store.theme.get().palette().line)
        .bg(move || store.theme.get().palette().panel)
        .overflow_hidden()
        .child(wrap_folder_context_menu(store, folder, header_btn));

    if expanded && !children.is_empty() {
        let mut body = view()
            .w_full()
            .p(px(5.0))
            .gap(px(2.0))
            .border_t_1()
            .border_color(move || store.theme.get().palette().line);
        for proj in children {
            body = body.child(sidebar_project_row(
                store,
                proj,
                all_folders.clone(),
                false,
                true,
            ));
        }
        card = card.child(body);
    }

    card
}

fn sidebar_project_row(
    store: AppStore,
    proj: ProjectItem,
    all_folders: Vec<ProjectFolder>,
    rail_elevated_active: bool,
    card_accent_bar: bool,
) -> impl IntoElement {
    let pid_click = proj.id.clone();
    let pid_sel = proj.id.clone();
    let pid_edit = proj.id.clone();
    let pid_move_root = proj.id.clone();
    let title = proj.title.clone();
    let icon_name = proj.icon.clone();
    let tone = proj.tone;
    let open_count = store.open_tasks_count_for_project(&proj.id);

    let is_selected = computed(move || {
        store
            .project_filter
            .with(|f| f.as_deref() == Some(pid_sel.as_str()))
    });

    let row_btn = button()
        .accessibility_label(title.clone())
        .selected(move || is_selected.get())
        .cursor(Cursor::Pointer)
        .on_press(move || store.filter_project(Some(pid_click.clone())))
        .relative()
        .w_full()
        .min_h(px(38.0))
        .px(px(6.0))
        .py(px(3.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || {
            let pal = store.theme.get().palette();
            if is_selected.get() && rail_elevated_active {
                pal.accent.opacity(0.42)
            } else {
                pal.rail.opacity(0.0)
            }
        })
        .bg(move || {
            let pal = store.theme.get().palette();
            if is_selected.get() {
                if rail_elevated_active {
                    pal.panel
                } else {
                    pal.tint
                }
            } else {
                pal.rail.opacity(0.0)
            }
        })
        .hover(move |s| {
            s.bg(move || {
                let pal = store.theme.get().palette();
                if is_selected.get() {
                    if rail_elevated_active {
                        pal.panel
                    } else {
                        pal.tint
                    }
                } else {
                    pal.soft
                }
            })
        })
        .child(when(
            move || card_accent_bar && is_selected.get(),
            move || {
                view()
                    .absolute()
                    .left(px(0.0))
                    .top(px(7.0))
                    .bottom(px(7.0))
                    .w(px(3.0))
                    .rounded(px(radius::PILL))
                    .bg(move || store.theme.get().palette().accent)
            },
        ))
        .child(
            view()
                .w(px(32.0))
                .h(px(32.0))
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .rounded(px(8.0))
                .bg(move || tone.habit_soft(&store.theme.get().palette()))
                .child(project_icon(&icon_name, tone, 25.0)),
        )
        .child(
            text(title.clone())
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let pal = store.theme.get().palette();
                    if is_selected.get() { pal.ink } else { pal.text }
                }),
        )
        .child((open_count > 0).then(|| {
            text(open_count.to_string())
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(move || {
                    let pal = store.theme.get().palette();
                    if is_selected.get() {
                        pal.accent
                    } else {
                        pal.muted
                    }
                })
        }));

    let mut move_sub = dropdown_menu_sub()
        .trigger(dropdown_menu_sub_trigger().child("Move to folder"))
        .child(
            dropdown_menu_item()
                .on_select(move || store.move_project_to_folder(&pid_move_root, None))
                .child("No folder (Top-level)"),
        );

    for f in all_folders {
        let pid_m = proj.id.clone();
        let fid_m = f.id.clone();
        move_sub = move_sub.child(
            dropdown_menu_item()
                .on_select(move || store.move_project_to_folder(&pid_m, Some(fid_m.clone())))
                .child(project_icon(&f.icon, f.tone, 14.0))
                .child(f.title),
        );
    }

    context_menu()
        .trigger(row_btn)
        .content_class("w-52")
        .child(dropdown_menu_label().child(title))
        .child(
            dropdown_menu_item()
                .on_select(move || {
                    store.open_dialog(DialogKind::Project {
                        project_id: Some(pid_edit.clone()),
                        default_folder_id: None,
                    });
                })
                .child(icon(IconKind::Pencil, 14.0, move || {
                    store.theme.get().palette().muted
                }))
                .child("Edit project"),
        )
        .child(move_sub)
}

fn snackbar_toast(store: AppStore) -> impl IntoElement {
    view()
        .absolute()
        .bottom(px(24.0))
        .left_0()
        .right_0()
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(
            view()
                .pointer_events(PointerEvents::Auto)
                .px(px(18.0))
                .py(px(12.0))
                .flex_row()
                .items_center()
                .gap(px(16.0))
                .rounded(px(radius::BLOCK))
                .bg(move || store.theme.get().palette().ink)
                .shadow_lg()
                .child(
                    text(move || {
                        SharedString::from(
                            store.toast.with(|t| {
                                t.as_ref().map_or_else(String::new, |s| s.message.clone())
                            }),
                        )
                    })
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || store.theme.get().palette().base),
                )
                .child(when(
                    move || store.toast.with(|t| t.as_ref().is_some_and(|s| s.can_undo)),
                    move || {
                        button()
                            .accessibility_label("Undo")
                            .cursor(Cursor::Pointer)
                            .on_press(move || store.undo())
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(6.0))
                            .hover(|s| s.opacity(0.8))
                            .child(
                                text("Undo")
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || store.theme.get().palette().base),
                            )
                    },
                )),
        )
}
