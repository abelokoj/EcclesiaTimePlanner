//! Command Palette & Offline Time-Math Overlay (`Ctrl/Cmd+K`).
//!
//! Evaluates inline clock arithmetic, timezone conversions, business-day spans,
//! and Unix timestamps via `ecclesia_temporal::math::evaluate_time_math`, and
//! provides instant navigation, theme switching, focus starts, and vault locking.

use ecclesia_clocks::FocusPreset;
use ecclesia_temporal::{
    math::{TimeMathKind, evaluate_time_math_with_clock},
    system_timezone_id,
};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{AppStore, NavSection, now_instant};
use crate::ui::{
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_input, ec_theme_chip},
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

/// Returns the matching geometric icon for each top-level [`NavSection`].
const fn nav_icon(section: NavSection) -> IconKind {
    match section {
        NavSection::Overview => IconKind::LayoutGrid,
        NavSection::Today => IconKind::Clock,
        NavSection::Tasks => IconKind::CheckSquare,
        NavSection::WorkTime => IconKind::Briefcase,
        NavSection::Focus => IconKind::Target,
        NavSection::Timers => IconKind::Timer,
        NavSection::Alarms => IconKind::Bell,
        NavSection::Reminders => IconKind::Calendar,
        NavSection::Stopwatch => IconKind::Stopwatch,
        NavSection::WorldClock => IconKind::Globe,
        NavSection::Habits => IconKind::Flame,
        NavSection::Analytics => IconKind::BarChart,
        NavSection::VaultSync => IconKind::Shield,
    }
}

/// Human-readable classification badge for an evaluated [`TimeMathKind`].
const fn math_kind_label(kind: TimeMathKind) -> &'static str {
    match kind {
        TimeMathKind::TimeArithmetic => "Time Arithmetic",
        TimeMathKind::TimeDifference => "Duration",
        TimeMathKind::TimezoneConversion => "Timezone",
        TimeMathKind::WorkdayCount => "Workdays",
        TimeMathKind::CalendarDayCount => "Day Span",
        TimeMathKind::UnixTimestamp => "Unix Timestamp",
    }
}

/// Executes a quick keyboard submit inside the Command Palette when the query
/// matches a view, theme, or quick action.
fn execute_query_submit(store: AppStore, raw: &str) {
    let query = raw.trim().to_ascii_lowercase();
    if query.is_empty() {
        return;
    }

    // Keep the overlay open when the user submits a valid time-math expression.
    let local_tz = system_timezone_id();
    if evaluate_time_math_with_clock(
        &query,
        store.clock_now.get(),
        &local_tz,
        store.use_24h_clock.get_untracked(),
    )
    .is_some()
    {
        return;
    }

    for section in NavSection::all() {
        if section.label().to_ascii_lowercase().contains(&query) {
            store.section.set(section);
            store.command_query.set(String::new());
            store.command_open.set(false);
            return;
        }
    }

    for theme_id in ThemeId::all() {
        if theme_id.label().to_ascii_lowercase() == query {
            store.theme.set(theme_id);
            store.persist_settings();
            store.command_query.set(String::new());
            store.command_open.set(false);
            return;
        }
    }

    for icon_id in ecclesia_time_platform::AppIconId::all() {
        if icon_id.label().to_ascii_lowercase().contains(&query) || icon_id.slug() == query {
            store.app_icon.set(icon_id);
            let _ = ecclesia_time_platform::apply_app_icon(icon_id);
            store.persist_settings();
            store.command_query.set(String::new());
            store.command_open.set(false);
            return;
        }
    }

    if query.contains("setting") || query.contains("scale") || query.contains("font") {
        store.command_query.set(String::new());
        store.command_open.set(false);
        store.open_settings();
        return;
    }

    if query.contains("pomodoro") || query.contains("25m") {
        start_pomodoro_and_close(store);
    } else if query.contains("punch") || query.contains("shift") || query.contains("timesheet") {
        store.section.set(NavSection::WorkTime);
        store.command_query.set(String::new());
        store.command_open.set(false);
    } else if query.contains("lock") {
        if store.vault_lock_enabled.get_untracked() {
            store.vault_locked.set(true);
        }
        store.command_query.set(String::new());
        store.command_open.set(false);
    }
}

fn start_pomodoro_and_close(store: AppStore) {
    let now = now_instant();
    store.clock_now.set(now);
    store.focus_timer.update(|timer| {
        timer.select_preset(FocusPreset::Pomodoro);
        timer.start(now);
    });
    store.section.set(NavSection::Focus);
    store.command_query.set(String::new());
    store.command_open.set(false);
}

/// Modal Command Palette & Live Time-Math overlay rendered when `store.command_open` is `true`.
pub(crate) fn command_palette_overlay(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    when(store.command_open, move || {
        view()
            .absolute()
            .inset_0()
            .z_index(100)
            .bg(black().opacity(0.45))
            .items_center()
            .justify_start()
            .pt(px(64.0))
            .px(px(20.0))
            .child(
                view()
                    .w_full()
                    .max_w(px(660.0))
                    .p(px(20.0))
                    .gap(px(16.0))
                    .rounded(px(radius::CARD))
                    .bg(move || theme.get().palette().card)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .child(search_header_row(store))
                    .child(time_math_banner(store))
                    .child(quick_actions_row(store))
                    .child(navigation_grid(store))
                    .child(theme_strip(store)),
            )
    })
}

fn search_header_row(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(icon(IconKind::Search, 18.0, move || {
            theme.get().palette().accent
        }))
        .child(view().flex_1().child(ec_input(
            theme,
            "Jump to view, switch theme, or compute time math (e.g. 09:15 + 3h 45m)...",
            store.command_query,
            move |submitted| execute_query_submit(store, submitted),
        )))
        .child(ec_button(
            theme,
            ButtonTone::Secondary,
            "Close",
            move || {
                store.command_query.set(String::new());
                store.command_open.set(false);
            },
        ))
}

fn time_math_banner(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    dynamic(move || {
        let query = store.command_query.get();
        let now = store.clock_now.get();
        let use_24h = store.use_24h_clock.get();
        let local_tz = system_timezone_id();
        let result = evaluate_time_math_with_clock(&query, now, &local_tz, use_24h)?;

        Some(
            view()
                .p(px(14.0))
                .gap(px(6.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().accent_soft)
                .border_1()
                .border_color(move || theme.get().palette().accent)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(IconKind::Clock, 16.0, move || {
                                    theme.get().palette().accent
                                }))
                                .child(
                                    text("Time Math Result")
                                        .text_size(crate::ui::fpx(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().accent),
                                ),
                        )
                        .child(ec_badge(
                            theme,
                            BadgeTone::Accent,
                            math_kind_label(result.kind),
                        )),
                )
                .child(
                    text(result.display)
                        .text_size(crate::ui::fpx(24.0))
                        .font_weight(FontWeight::BOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(result.detail)
                        .text_size(crate::ui::fpx(12.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_70),
                ),
        )
    })
}

fn quick_actions_row(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .gap(px(8.0))
        .child(
            text("Quick Actions")
                .text_size(crate::ui::fpx(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Start 25m Pomodoro",
                    move || start_pomodoro_and_close(store),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Open Work Time",
                    move || {
                        store.section.set(NavSection::WorkTime);
                        store.command_query.set(String::new());
                        store.command_open.set(false);
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Open Settings",
                    move || {
                        store.command_query.set(String::new());
                        store.command_open.set(false);
                        store.open_settings();
                    },
                ))
                .child(when(store.vault_lock_enabled, move || {
                    ec_button(theme, ButtonTone::Danger, "Lock Vault", move || {
                        store.vault_locked.set(true);
                        store.command_query.set(String::new());
                        store.command_open.set(false);
                    })
                })),
        )
}

fn navigation_grid(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .gap(px(8.0))
        .child(
            text("Jump to Workspace")
                .text_size(crate::ui::fpx(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(dynamic(move || {
            let query = store.command_query.get().trim().to_ascii_lowercase();
            let local_tz = system_timezone_id();
            let is_math = !query.is_empty()
                && evaluate_time_math_with_clock(
                    &query,
                    store.clock_now.get(),
                    &local_tz,
                    store.use_24h_clock.get_untracked(),
                )
                .is_some();

            let mut sections: Vec<NavSection> = NavSection::all().into_iter().collect();
            if !query.is_empty() && !is_math {
                let filtered: Vec<NavSection> = sections
                    .iter()
                    .copied()
                    .filter(|sec| sec.label().to_ascii_lowercase().contains(&query))
                    .collect();
                if !filtered.is_empty() {
                    sections = filtered;
                }
            }

            view()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .children(sections.into_iter().map(move |section| {
                    let is_active = move || store.section.get() == section;
                    button()
                        .accessibility_label(format!("Jump to {}", section.label()))
                        .selected(is_active)
                        .on_press(move || {
                            store.section.set(section);
                            store.command_query.set(String::new());
                            store.command_open.set(false);
                        })
                        .min_h(px(38.0))
                        .py(px(6.0))
                        .px(px(12.0))
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(radius::CONTROL))
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_active() { p.accent } else { p.line }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_active() { p.accent_soft } else { p.well }
                        })
                        .hover(move |s| {
                            s.bg(move || {
                                let p = theme.get().palette();
                                if is_active() { p.accent_soft } else { p.paper }
                            })
                        })
                        .active(|s| s.opacity(0.82))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(icon(nav_icon(section), 15.0, move || {
                            let p = theme.get().palette();
                            if is_active() { p.accent } else { p.ink_55 }
                        }))
                        .child(
                            text(section.label())
                                .text_size(crate::ui::fpx(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_active() { p.accent } else { p.ink }
                                }),
                        )
                }))
        }))
}

fn theme_strip(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .gap(px(8.0))
        .child(
            text("Switch Theme")
                .text_size(crate::ui::fpx(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(
                    ThemeId::all()
                        .into_iter()
                        .map(move |candidate| ec_theme_chip(theme, candidate)),
                ),
        )
}
