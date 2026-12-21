//! Settings workspace with 10-theme dual-tone palette switcher, 6-style live
//! Tickmark picker, grouped 21-icon App Icon picker, workspace preferences,
//! local encrypted backup actions, and keyboard shortcuts reference.

use std::f32::consts::{FRAC_PI_4, PI, TAU};

use ecclesia_time_platform::{AppIconGroup, AppIconId};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::data::world_cities::{ExtendedAtlasStatus, PART0_PLACE_COUNT, format_place_count};
use crate::data::{
    FocusSceneId, SCENE_LOOP_INTERVALS, SceneCategory, SceneLoopScope, format_loop_interval,
};
use crate::state::{AppStore, ConfirmAction, DialogKind};
use crate::ui::{
    controls::{page_header, panel_card, primary_button, segmented_control, subtle_button},
    icons::{IconKind, TickmarkStyle, icon, tickmark_glyph},
    theme::{ThemeId, radius},
};

/// Draws the circular dual-tone theme swatch (`20x20`, background half + accent half).
fn dual_tone_swatch(theme_id: ThemeId) -> CanvasView {
    let (a, b) = theme_id.swatch();
    canvas(move || {
        let cx = 10.0_f32;
        let cy = 10.0_f32;
        let r = 9.0_f32;
        let split = FRAC_PI_4;
        Painter::new()
            .fill_color(a)
            .begin_path()
            .arc(cx, cy, r, 0.0, TAU)
            .fill()
            .fill_color(b)
            .begin_path()
            .move_to(cx, cy)
            .arc(cx, cy, r, split, split + PI)
            .close_path()
            .fill()
            .stroke_color(black().opacity(0.22))
            .line_width(1.0)
            .begin_path()
            .arc(cx, cy, r, 0.0, TAU)
            .stroke()
    })
    .w(px(20.0))
    .h(px(20.0))
    .flex_shrink(0.0)
}

fn pref_row(
    theme: Signal<ThemeId>,
    label: &'static str,
    last: bool,
    control: impl IntoElement,
) -> impl IntoElement {
    let mut row = view()
        .w_full()
        .min_h(px(56.0))
        .py(px(8.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(14.0));
    if !last {
        row = row
            .border_b_1()
            .border_color(move || theme.get().palette().line);
    }
    row.child(
        text(label)
            .text_size(px(14.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(move || theme.get().palette().ink),
    )
    .child(control)
}

/// Renders the Settings workspace.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let subtitle = text("Preferences for this workspace")
        .text_size(px(14.0))
        .text_color(move || theme.get().palette().muted)
        .into_element();

    // 1. 10-Theme Grid (2 rows of 5)
    let themes = ThemeId::all();
    let mut theme_grid = view().w_full().gap(px(8.0));
    for chunk in themes.chunks(5) {
        let mut row = view().w_full().flex_row().gap(px(8.0));
        for &candidate in chunk {
            let is_active = move || store.theme.get() == candidate;
            row = row.child(
                button()
                    .accessibility_label(format!("Theme {}", candidate.label()))
                    .selected(is_active)
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.set_theme(candidate))
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(42.0))
                    .px(px(10.0))
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(radius::CONTROL))
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_active() { p.tint } else { p.panel }
                    })
                    .border_1()
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_active() { p.accent } else { p.line }
                    })
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .focus_visible(move |s| {
                        s.outline(px(2.0))
                            .outline_color(move || theme.get().palette().accent)
                    })
                    .child(dual_tone_swatch(candidate))
                    .child(
                        text(candidate.label())
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(when(is_active, move || {
                        icon(IconKind::Check, 15.0, move || theme.get().palette().accent)
                    })),
            );
        }
        theme_grid = theme_grid.child(row);
    }

    // 2. 6-Style Tickmark Picker
    let mut tick_row = view().w_full().flex_row().gap(px(9.0));
    for style in TickmarkStyle::all() {
        let is_selected = move || store.tickmark_style.get() == style;
        tick_row = tick_row.child(
            button()
                .accessibility_label(format!("Tickmark style {}", style.label()))
                .selected(is_selected)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_tickmark_style(style))
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(102.0))
                .relative()
                .px(px(8.0))
                .py(px(14.0))
                .items_center()
                .justify_center()
                .gap(px(9.0))
                .rounded(px(13.0))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.tint } else { p.panel }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.accent } else { p.line }
                })
                .hover(move |s| s.bg(move || theme.get().palette().base))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                // Top-right radio dot
                .child(
                    view()
                        .absolute()
                        .top(px(8.0))
                        .right(px(8.0))
                        .w(px(14.0))
                        .h(px(14.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(7.0))
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_selected() {
                                p.accent
                            } else {
                                p.muted.opacity(0.6)
                            }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_selected() { p.accent } else { p.panel }
                        })
                        .child(when(is_selected, move || {
                            view()
                                .w(px(6.0))
                                .h(px(6.0))
                                .rounded(px(3.0))
                                .bg(move || theme.get().palette().panel)
                        })),
                )
                // Green circular tickmark preview badge
                .child(
                    view()
                        .w(px(38.0))
                        .h(px(38.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(19.0))
                        .bg(move || theme.get().palette().green)
                        .child(tickmark_glyph(move || style, 22.0, white)),
                )
                .child(
                    text(style.label())
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_selected() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let tickmark_section = view()
        .w_full()
        .pt(px(16.0))
        .pb(px(20.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(12.0))
        .child(
            text("Tickmark style")
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(tick_row);

    // 3. App Icon Picker (all 21 icons grouped cleanly, Ecclesia Editions first)
    let icon_groups = [
        AppIconGroup::EcclesiaEditions,
        AppIconGroup::BackgroundEditions,
        AppIconGroup::Chronometer,
        AppIconGroup::Hourglass,
        AppIconGroup::ClassicGloss,
    ];
    let mut icon_picker_col = view()
        .w_full()
        .pt(px(16.0))
        .pb(px(20.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("App icon")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || store.settings.with(|s| s.app_icon.label()))
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );

    let all_icons = AppIconId::all();
    for group in icon_groups {
        let group_icons: Vec<AppIconId> = all_icons
            .iter()
            .copied()
            .filter(|id| id.group() == group)
            .collect();
        if group_icons.is_empty() {
            continue;
        }

        let mut group_grid = view().w_full().gap(px(8.0));
        for chunk in group_icons.chunks(3) {
            let mut row = view().w_full().flex_row().gap(px(8.0));
            for &icon_id in chunk {
                let is_sel = move || store.settings.with(|s| s.app_icon == icon_id);
                let is_def = icon_id.is_default();
                row = row.child(
                    button()
                        .accessibility_label(format!("App icon {}", icon_id.label()))
                        .selected(is_sel)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.set_app_icon(icon_id))
                        .flex_1()
                        .min_w(px(0.0))
                        .p(px(10.0))
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .rounded(px(radius::BLOCK))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.tint } else { p.panel }
                        })
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.line }
                        })
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            image(icon_id.tile_data_uri())
                                .w(px(40.0))
                                .h(px(40.0))
                                .flex_shrink(0.0)
                                .rounded(px(9.0))
                                .object_fit(ResizeMode::Contain),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(2.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            text(icon_id.label())
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(when(
                                            move || is_def,
                                            move || {
                                                view()
                                                    .px(px(6.0))
                                                    .py(px(1.5))
                                                    .rounded(px(6.0))
                                                    .bg(move || theme.get().palette().well)
                                                    .child(
                                                        text("Default")
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(move || {
                                                                theme.get().palette().accent
                                                            }),
                                                    )
                                            },
                                        )),
                                )
                                .child(
                                    text(icon_id.subtitle())
                                        .text_size(px(11.0))
                                        .truncate()
                                        .text_color(move || theme.get().palette().muted),
                                ),
                        )
                        .child(when(is_sel, move || {
                            icon(IconKind::Check, 15.0, move || theme.get().palette().accent)
                        })),
                );
            }
            for _ in chunk.len()..3 {
                row = row.child(view().flex_1());
            }
            group_grid = group_grid.child(row);
        }

        icon_picker_col = icon_picker_col.child(
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    text(group.label())
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().muted),
                )
                .child(group_grid),
        );
    }

    icon_picker_col = icon_picker_col.child(dynamic(move || {
        let Some(status) = store.app_icon_status.get() else {
            return view().into_element();
        };
        view()
            .w_full()
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(radius::CONTROL))
            .bg(move || theme.get().palette().well)
            .child(
                text(status)
                    .text_size(px(12.5))
                    .text_color(move || theme.get().palette().text),
            )
            .into_element()
    }));

    // Categorized Focus & Home scenes gallery + automatic slideshow loop settings
    let scene_tab = signal(store.active_scene.get_untracked().category());

    let mut loop_interval_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for &secs in SCENE_LOOP_INTERVALS {
        let is_sel = move || store.settings.with(|s| s.scene_loop_secs == secs);
        let chip_label = format_loop_interval(secs);
        loop_interval_row = loop_interval_row.child(
            button()
                .accessibility_label(format!("Scene loop interval {chip_label}"))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_scene_loop_secs(secs))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(chip_label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let mut loop_scope_row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
    for scope in SceneLoopScope::all() {
        let is_sel = move || store.settings.with(|s| s.scene_loop_scope == scope);
        loop_scope_row = loop_scope_row.child(
            button()
                .accessibility_label(format!("Scene loop category {}", scope.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || store.set_scene_loop_scope(scope))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(scope.label())
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let mut category_tabs = view().flex_row().flex_wrap().items_center().gap(px(8.0));
    for cat in SceneCategory::all() {
        let is_sel = move || scene_tab.get() == cat;
        let count = FocusSceneId::for_category(cat).len();
        category_tabs = category_tabs.child(
            button()
                .accessibility_label(format!("Scene category {}", cat.label()))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || scene_tab.set(cat))
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(
                    text(format!("{} ({count})", cat.label()))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.text }
                        }),
                ),
        );
    }

    let scenes_gallery = dynamic(move || {
        let cat = scene_tab.get();
        let list = FocusSceneId::for_category(cat);
        let mut grid = view().w_full().gap(px(10.0)).child(
            text(cat.subtitle())
                .text_size(px(12.0))
                .text_color(move || theme.get().palette().muted),
        );
        for chunk in list.chunks(3) {
            let mut row = view().w_full().flex_row().gap(px(10.0));
            for &scene_id in chunk {
                let is_sel = move || store.active_scene.get() == scene_id;
                let is_def = scene_id == FocusSceneId::MountainValley;
                let credit = scene_id.credit();
                row = row.child(
                    button()
                        .accessibility_label(format!("Focus scene {}", scene_id.label()))
                        .selected(is_sel)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.set_focus_scene(scene_id))
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_hidden()
                        .rounded(px(radius::BLOCK))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.tint } else { p.panel }
                        })
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.line }
                        })
                        .hover(move |s| s.border_color(move || theme.get().palette().muted))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            view()
                                .w_full()
                                .h(px(96.0))
                                .relative()
                                .overflow_hidden()
                                .child(
                                    image(scene_id.data_uri())
                                        .w_full()
                                        .h_full()
                                        .object_fit(ResizeMode::Cover),
                                )
                                .child(when(is_sel, move || {
                                    view()
                                        .absolute()
                                        .top(px(6.0))
                                        .right(px(6.0))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(radius::PILL))
                                        .bg(move || theme.get().palette().accent)
                                        .child(icon(IconKind::Check, 13.0, move || {
                                            theme.get().palette().on
                                        }))
                                })),
                        )
                        .child(
                            view()
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .gap(px(2.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            text(scene_id.label())
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(px(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(when(
                                            move || is_def,
                                            move || {
                                                view()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(5.0))
                                                    .bg(move || theme.get().palette().well)
                                                    .child(
                                                        text("Default")
                                                            .text_size(px(10.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(move || {
                                                                theme.get().palette().accent
                                                            }),
                                                    )
                                            },
                                        )),
                                )
                                .child(if let Some(cr) = credit {
                                    text(cr)
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(move || theme.get().palette().muted)
                                        .into_element()
                                } else {
                                    text("Original illustration")
                                        .truncate()
                                        .text_size(px(10.5))
                                        .text_color(move || theme.get().palette().muted)
                                        .into_element()
                                }),
                        ),
                );
            }
            for _ in chunk.len()..3 {
                row = row.child(view().flex_1());
            }
            grid = grid.child(row);
        }
        grid
    });

    let scenes_section = view()
        .w_full()
        .pt(px(20.0))
        .pb(px(16.0))
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(12.0))
        .child(
            view()
                .gap(px(3.0))
                .child(
                    text("Home & focus scenes")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Choose from 23 illustrated and photography scenes across categories, or loop them automatically on Today.")
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        )
        .child(
            view()
                .w_full()
                .p(px(12.0))
                .rounded(px(radius::BLOCK))
                .bg(move || theme.get().palette().well)
                .gap(px(10.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("Auto-swap loop on Today")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(loop_interval_row),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("Loop category")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(loop_scope_row),
                ),
        )
        .child(category_tabs)
        .child(scenes_gallery);

    // 4. Preference rows
    let prefs_section = view()
        .w_full()
        .child(pref_row(
            theme,
            "Clock format",
            false,
            segmented_control(
                theme,
                vec![(false, "12 hour"), (true, "24 hour")],
                move || store.settings.with(|s| s.h24),
                move |h24| store.set_h24(h24),
            ),
        ))
        .child(pref_row(
            theme,
            "Alert sound",
            false,
            subtle_button(
                theme,
                None,
                move || {
                    if store.settings.with(|s| s.sound_enabled) {
                        "On"
                    } else {
                        "Off"
                    }
                },
                true,
                move || store.toggle_sound(),
            ),
        ))
        .child(pref_row(
            theme,
            "Default focus duration",
            false,
            subtle_button(
                theme,
                None,
                move || format!("{} minutes", store.settings.with(|s| s.focus_minutes)),
                true,
                move || store.open_dialog(DialogKind::DefaultFocusMinutes),
            ),
        ))
        .child(pref_row(
            theme,
            "Weekly time goal",
            true,
            subtle_button(
                theme,
                None,
                move || format!("{} hours", store.settings.with(|s| s.weekly_goal_hours)),
                true,
                move || store.open_dialog(DialogKind::WeeklyGoal),
            ),
        ));

    // 5. Local workspace section
    let workspace_section = view()
        .w_full()
        .pt(px(20.0))
        .gap(px(14.0))
        .child(
            text("Local workspace")
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            text("Changes are encrypted and stored locally on this device. Save a passphrase-protected copy anytime, or open a saved file to restore your workspace.")
                .text_size(px(13.0))
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(primary_button(
                    theme,
                    Some(IconKind::LockKeyhole),
                    "Save encrypted copy",
                    move || store.open_dialog(DialogKind::ExportEncrypted),
                ))
                .child(subtle_button(
                    theme,
                    Some(IconKind::FolderOpen),
                    "Open copy",
                    false,
                    move || store.open_dialog(DialogKind::ImportEncrypted),
                ))
                .child(subtle_button(
                    theme,
                    None,
                    "Clear sample data",
                    false,
                    move || {
                        store.open_dialog(DialogKind::Confirm {
                            title: "Replace this workspace?".to_owned(),
                            message: "All preinstalled and current tasks, reminders, habits, timers, and logs will be cleared."
                                .to_owned(),
                            ok_label: "Continue".to_owned(),
                            action: ConfirmAction::ClearSampleData,
                        });
                    },
                ))
                .child(subtle_button(
                    theme,
                    None,
                    "Restore demo",
                    false,
                    move || {
                        store.open_dialog(DialogKind::Confirm {
                            title: "Replace this workspace?".to_owned(),
                            message: "Current tasks, timers, and logs will be replaced with demo data."
                                .to_owned(),
                            ok_label: "Continue".to_owned(),
                            action: ConfirmAction::RestoreDemoData,
                        });
                    },
                )),
        )
        .child(
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    text("Clear individual sections")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().muted),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear tasks",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all tasks?".to_owned(),
                                    message: "All tasks will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear tasks".to_owned(),
                                    action: ConfirmAction::ClearTasks,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear reminders",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all reminders?".to_owned(),
                                    message: "All reminders will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear reminders".to_owned(),
                                    action: ConfirmAction::ClearReminders,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear habits",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all habits?".to_owned(),
                                    message: "All habits and streaks will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear habits".to_owned(),
                                    action: ConfirmAction::ClearHabits,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear time logs",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all time logs?".to_owned(),
                                    message: "All logged time entries and running counters will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear time logs".to_owned(),
                                    action: ConfirmAction::ClearLogs,
                                });
                            },
                        ))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::Trash2),
                            "Clear timers",
                            true,
                            move || {
                                store.open_dialog(DialogKind::Confirm {
                                    title: "Clear all timers?".to_owned(),
                                    message: "All countdown timers will be removed. You can undo right after."
                                        .to_owned(),
                                    ok_label: "Clear timers".to_owned(),
                                    action: ConfirmAction::ClearTimers,
                                });
                            },
                        )),
                ),
        )
        .child(
            text("No cloud sync or telemetry runs automatically. Keep the planner open for in-app reminder alerts. Time log exports are plain CSV files.")
                .text_size(px(12.5))
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            view()
                .w_full()
                .pt(px(14.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(8.0))
                .child(
                    text("Extended world cities atlas")
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(dynamic(move || match store.extended_atlas.get() {
                    ExtendedAtlasStatus::NotInstalled => view()
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            text(format!(
                                "{} cities and towns are built in offline. Download the optional extended pack (82.7 MB, SHA-256 verified) to search 5,091,658 additional towns, villages, and neighborhoods.",
                                format_place_count(PART0_PLACE_COUNT)
                            ))
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().muted),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Download extended atlas (82.7 MB)",
                                    true,
                                    move || store.start_download_part1_atlas(),
                                ))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::FolderOpen),
                                    "Load local .ecatlas file",
                                    true,
                                    move || store.import_part1_atlas_from_dialog(),
                                )),
                        )
                        .into_element(),
                    ExtendedAtlasStatus::Downloading { percent, detail } => view()
                        .w_full()
                        .gap(px(6.0))
                        .child(
                            text(format!("{detail} ({percent}%)"))
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().accent),
                        )
                        .into_element(),
                    ExtendedAtlasStatus::Installed { path, places } => view()
                        .w_full()
                        .gap(px(8.0))
                        .child(
                            text(format!(
                                "Installed: {places} places searchable offline ({})",
                                path.display()
                            ))
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().green),
                        )
                        .child(
                            view().flex_row().child(subtle_button(
                                theme,
                                Some(IconKind::Trash2),
                                "Remove extended atlas",
                                true,
                                move || store.remove_extended_atlas(),
                            )),
                        )
                        .into_element(),
                    ExtendedAtlasStatus::Error(msg) => view()
                        .w_full()
                        .gap(px(8.0))
                        .child(
                            text(msg)
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().danger),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::Download),
                                    "Retry download",
                                    true,
                                    move || store.start_download_part1_atlas(),
                                ))
                                .child(subtle_button(
                                    theme,
                                    Some(IconKind::FolderOpen),
                                    "Load local .ecatlas file",
                                    true,
                                    move || store.import_part1_atlas_from_dialog(),
                                )),
                        )
                        .into_element(),
                })),
        );

    // 6. Keyboard shortcuts table
    let shortcuts = [
        ("Ctrl + K", "Search tasks and commands"),
        ("N", "New task"),
        ("T", "Today"),
        ("F", "Focus"),
        ("Ctrl + B", "Toggle sidebar"),
        ("Esc", "Close dialog or leave immersive view"),
    ];
    let mut keyboard_section = view().w_full().pt(px(24.0)).gap(px(4.0)).child(
        text("Keyboard")
            .mb(px(8.0))
            .text_size(px(18.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme.get().palette().ink),
    );
    for (idx, (key_label, desc)) in shortcuts.iter().enumerate() {
        let last = idx + 1 == shortcuts.len();
        keyboard_section = keyboard_section.child(pref_row(
            theme,
            desc,
            last,
            view()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .child(
                    text(*key_label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().text),
                ),
        ));
    }

    let settings_card = panel_card(theme)
        .w_full()
        .max_w(px(920.0))
        .p(px(25.0))
        .gap(px(10.0))
        .child(
            text("Appearance")
                .mb(px(8.0))
                .text_size(px(18.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(theme_grid)
        .child(tickmark_section)
        .child(icon_picker_col)
        .child(scenes_section)
        .child(prefs_section)
        .child(workspace_section)
        .child(keyboard_section);

    view()
        .w_full()
        .child(page_header(theme, "Settings", Some(subtitle), view()))
        .child(settings_card)
}
