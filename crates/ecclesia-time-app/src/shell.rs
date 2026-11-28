//! Adaptive Pure Rust NSH v0.7.2 application shell unifying all 8 workspaces,
//! live focus ticker, `Ctrl/Cmd+K` Command Palette, and Zero-Knowledge Vault Lock curtain.

use std::time::Duration;

use nsh_base::button;
use nsh_core::prelude::*;

use crate::features::{
    analytics::analytics_view, clocks::clocks_view, command_palette::command_palette_overlay,
    focus::focus_view, habits::habits_view, tasks::tasks_view, timers::timers_view,
    today::today_view, vault_sync::vault_sync_view,
};
use crate::state::{AppStore, NavSection, now_instant};
use crate::ui::{
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_card},
    icons::{IconKind, icon},
    theme::radius,
};

fn section_icon(section: NavSection) -> IconKind {
    match section {
        NavSection::Today => IconKind::Clock,
        NavSection::Tasks => IconKind::CheckSquare,
        NavSection::Focus => IconKind::Target,
        NavSection::Timers => IconKind::Timer,
        NavSection::Clocks => IconKind::Clock,
        NavSection::Habits => IconKind::Flame,
        NavSection::Analytics => IconKind::BarChart,
        NavSection::VaultSync => IconKind::Shield,
    }
}

/// Top-level adaptive application shell mounted inside the main window.
#[component]
pub(crate) fn Shell() -> impl IntoElement {
    let store = AppStore::create();

    // Re-apply any saved non-default app icon shortly after window creation so live
    // OS window/dock icons and shortcuts stay consistent across launches & self-updates.
    let _icon_restore = set_timeout(Duration::from_millis(150), move || {
        let saved = store.app_icon.get_untracked();
        if !saved.is_default() {
            let _ = ecclesia_time_platform::apply_app_icon(saved);
        }
    });

    // Global `Ctrl/Cmd+K` shortcut toggles Command Palette & Time Math.
    on_key("mod+k", move |_| {
        store.command_open.update(|open| *open = !*open);
    });

    // Adaptive 4 Hz clock ticker only updates `clock_now` when a live clock or timer is active,
    // keeping idle CPU near 0% while remaining deterministic under `Clock::manual()`.
    let _ticker = set_interval(Duration::from_millis(250), move || {
        let needs_tick = store.focus_timer.with_untracked(|t| t.is_running())
            || store
                .multi_timers
                .with_untracked(|b| b.timers().iter().any(|t| t.is_running()))
            || store
                .routine_runner
                .with_untracked(|r| r.status() == ecclesia_clocks::routine::RoutineStatus::Running)
            || store.stopwatch.with_untracked(|s| s.is_running())
            || store.section.get_untracked() == NavSection::Clocks;
        if needs_tick {
            store.clock_now.set(now_instant());
        }
    });

    view()
        .flex_1()
        .relative()
        .bg(move || store.theme.get().palette().paper)
        .text_color(move || store.theme.get().palette().ink)
        .child(
            view()
                .flex_1()
                .flex_row()
                .child(sidebar_rail(store))
                .child(
                    scroll()
                        .flex_1()
                        .child(view().p(px(28.0)).gap(px(20.0)).child(dynamic(move || {
                            match store.section.get() {
                                NavSection::Today => today_view(store).into_element(),
                                NavSection::Tasks => tasks_view(store).into_element(),
                                NavSection::Focus => focus_view(store).into_element(),
                                NavSection::Timers => timers_view(store).into_element(),
                                NavSection::Clocks => clocks_view(store).into_element(),
                                NavSection::Habits => habits_view(store).into_element(),
                                NavSection::Analytics => analytics_view(store).into_element(),
                                NavSection::VaultSync => vault_sync_view(store).into_element(),
                            }
                        }))),
                ),
        )
        .child(command_palette_overlay(store))
        .child(vault_lock_curtain(store))
}

fn sidebar_rail(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w(px(214.0))
        .p(px(16.0))
        .gap(px(6.0))
        .bg(move || theme.get().palette().card)
        .border_r_1()
        .border_color(move || theme.get().palette().line)
        .child(
            view()
                .px(px(10.0))
                .pt(px(6.0))
                .pb(px(10.0))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            image(move || store.app_icon.get().tile_data_uri())
                                .size(px(22.0))
                                .rounded(px(5.0)),
                        )
                        .child(
                            text("Ecclesia")
                                .text_size(px(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    theme.get().label().to_owned()
                })),
        )
        .child(
            button()
                .accessibility_label("Open Command Palette")
                .on_press(move || store.command_open.set(true))
                .h(px(34.0))
                .px(px(10.0))
                .mb(px(8.0))
                .flex_row()
                .items_center()
                .justify_between()
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .active(|s| s.opacity(0.82))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .child(icon(IconKind::Search, 14.0, move || {
                            theme.get().palette().ink_55
                        }))
                        .child(
                            text("Command & Math")
                                .text_size(px(12.0))
                                .text_color(move || theme.get().palette().ink_70),
                        ),
                )
                .child(
                    text("Ctrl+K")
                        .text_size(px(10.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .children(NavSection::all().into_iter().map(move |sec| {
            button()
                .accessibility_label(sec.label())
                .selected(move || store.section.get() == sec)
                .on_press(move || store.section.set(sec))
                .h(px(36.0))
                .px(px(11.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .rounded(px(radius::CONTROL))
                .bg(move || {
                    let p = theme.get().palette();
                    if store.section.get() == sec {
                        p.accent_soft
                    } else {
                        p.card.opacity(0.0)
                    }
                })
                .hover(move |s| {
                    s.bg(move || {
                        let p = theme.get().palette();
                        if store.section.get() == sec {
                            p.accent_soft
                        } else {
                            p.well
                        }
                    })
                })
                .active(|s| s.opacity(0.8))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(icon(section_icon(sec), 16.0, move || {
                    let p = theme.get().palette();
                    if store.section.get() == sec {
                        p.accent
                    } else {
                        p.ink_55
                    }
                }))
                .child(
                    text(sec.label())
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if store.section.get() == sec {
                                p.accent
                            } else {
                                p.ink
                            }
                        }),
                )
        }))
        .child(view().flex_1())
        .child(
            // Mini Focus Status HUD pill in sidebar
            button()
                .accessibility_label("Jump to Active Focus Timer")
                .on_press(move || store.section.set(NavSection::Focus))
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .justify_between()
                .active(|s| s.opacity(0.82))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .child(icon(IconKind::Target, 14.0, move || {
                            let p = theme.get().palette();
                            if store.focus_timer.get().is_running() {
                                p.accent
                            } else {
                                p.ink_55
                            }
                        }))
                        .child(
                            text(move || {
                                if store.focus_timer.get().is_running() {
                                    "Focusing"
                                } else {
                                    "Focus"
                                }
                            })
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink_70),
                        ),
                )
                .child(
                    text(move || {
                        store
                            .focus_timer
                            .get()
                            .format_readout(store.clock_now.get())
                    })
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                ),
        )
        .child(
            button()
                .accessibility_label("Lock Vault")
                .on_press(move || store.vault_locked.set(true))
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .flex_row()
                .items_center()
                .justify_between()
                .active(|s| s.opacity(0.82))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(IconKind::Shield, 15.0, move || {
                            theme.get().palette().success
                        }))
                        .child(
                            text("Local-First Vault")
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_70),
                        ),
                )
                .child(icon(IconKind::Lock, 13.0, move || {
                    theme.get().palette().ink_55
                })),
        )
}

fn vault_lock_curtain(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    when(store.vault_locked, move || {
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .bg(move || theme.get().palette().paper)
            .child(
                ec_card(theme)
                    .w(px(380.0))
                    .items_center()
                    .gap(px(16.0))
                    .child(icon(IconKind::Lock, 32.0, move || {
                        theme.get().palette().accent
                    }))
                    .child(
                        text("Ecclesia Vault Locked")
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(
                        text("Zero plaintext in active view. Sensitive notifications redacted.")
                            .text_size(px(13.0))
                            .text_color(move || theme.get().palette().ink_55),
                    )
                    .child(ec_badge(theme, BadgeTone::Neutral, move || {
                        format!("Vault ID: {}", store.vault_id_short.get())
                    }))
                    .child(ec_button(
                        theme,
                        ButtonTone::Primary,
                        "Unlock Vault",
                        move || store.vault_locked.set(false),
                    )),
            )
    })
}
