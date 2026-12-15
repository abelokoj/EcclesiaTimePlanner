//! Streakpaper-inspired Habits & Fixed-Period Challenges workspace (`DESIGN.md`).
//!
//! Displays active habit summary metrics, Loop Habit Tracker exponential strength,
//! fixed-period challenge countdowns, tactile daily logging & grace-day controls,
//! and a crisp monthly heatmap grid rendered from `HabitTracker::month_heatmap`.

use ecclesia_time_core::{
    Habit, HabitEntryKind, HabitKind, HabitSchedule, HabitTracker, HeatmapCell, HeatmapCellState,
    NaiveDay, WEEKDAY_FRI, WEEKDAY_MON, WEEKDAY_SAT, WEEKDAY_SUN, WEEKDAY_THU, WEEKDAY_TUE,
    WEEKDAY_WED, WEEKDAY_WEEKENDS, WEEKDAY_WORKDAYS,
};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::AppStore;
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab, ec_progress_bar,
    },
    current_tickmark_shape,
    icons::{IconKind, icon, tickmark_indicator},
    theme::{ThemeId, radius},
};

/// Weekday column headers in ISO Monday-first order.
const WEEKDAY_HEADERS_MON: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
/// Weekday column headers in Sunday-first order.
const WEEKDAY_HEADERS_SUN: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];

/// Renders the Streakpaper-inspired Habits & Challenges workspace driven live
/// from `store.habits` and `store.today`.
pub(crate) fn habits_view(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let habit_ids = computed(move || {
        store
            .habits
            .with(|tracker| tracker.habits().map(|h| h.id).collect::<Vec<u64>>())
    });

    view()
        .w_full()
        .gap(px(24.0))
        .child(habits_header(store))
        .child(summary_strip(store))
        .child(add_habit_card(store))
        .child(
            view()
                .w_full()
                .gap(px(14.0))
                .child(
                    text("Daily Rhythms & Challenges")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(dynamic(move || {
                    let ids = habit_ids.get();
                    if ids.is_empty() {
                        return ec_card(theme)
                            .w_full()
                            .items_center()
                            .py(px(32.0))
                            .child(
                                text("No active habits configured yet.")
                                    .text_size(crate::ui::fpx(14.0))
                                    .text_color(move || theme.get().palette().ink_55),
                            )
                            .into_element();
                    }
                    view()
                        .w_full()
                        .gap(px(16.0))
                        .children(
                            ids.into_iter()
                                .map(move |habit_id| habit_card(store, habit_id)),
                        )
                        .into_element()
                })),
        )
}

fn habits_header(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Habits")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Consistent daily rhythms, fixed-period challenges, and exponential habit strength")
                        .text_size(crate::ui::fpx(13.5))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_badge(theme, BadgeTone::Neutral, move || {
            format!("{}", store.today.get())
        }))
}

fn summary_strip(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let completed_ratio = move || -> f32 {
        let today = store.today.get();
        store.habits.with(|tracker| {
            let (done, total) = today_completion_counts(tracker, today);
            if total == 0 {
                0.0
            } else {
                (done as f32 / total as f32).clamp(0.0, 1.0)
            }
        })
    };

    let avg_strength_fraction = move || -> f32 {
        let today = store.today.get();
        store
            .habits
            .with(|tracker| average_strength(tracker, today) as f32)
    };

    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(16.0))
        .child(
            ec_card(theme)
                .flex_1()
                .min_w(px(210.0))
                .gap(px(8.0))
                .child(
                    text("Active Habits")
                        .text_size(crate::ui::fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .child(
                    text(move || {
                        let count = store.habits.with(|t| t.habits().count());
                        format!("{count}")
                    })
                    .text_size(crate::ui::fpx(28.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        let challenges = store
                            .habits
                            .with(|t| t.habits().filter(|h| h.is_fixed_challenge()).count());
                        if challenges == 1 {
                            "1 fixed-period challenge".to_owned()
                        } else {
                            format!("{challenges} fixed-period challenges")
                        }
                    })
                    .text_size(crate::ui::fpx(12.0))
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            ec_card(theme)
                .flex_1()
                .min_w(px(210.0))
                .gap(px(8.0))
                .child(
                    text("Completed Today")
                        .text_size(crate::ui::fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .child(
                    text(move || {
                        let today = store.today.get();
                        store.habits.with(|tracker| {
                            let (done, total) = today_completion_counts(tracker, today);
                            format!("{done} / {total}")
                        })
                    })
                    .text_size(crate::ui::fpx(28.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(ec_progress_bar(theme, completed_ratio, BadgeTone::Success)),
        )
        .child(
            ec_card(theme)
                .flex_1()
                .min_w(px(210.0))
                .gap(px(8.0))
                .child(
                    text("Average Habit Strength")
                        .text_size(crate::ui::fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .child(
                    text(move || {
                        let pct = avg_strength_fraction() * 100.0;
                        format!("{pct:.0}%")
                    })
                    .text_size(crate::ui::fpx(28.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(ec_progress_bar(
                    theme,
                    avg_strength_fraction,
                    BadgeTone::Accent,
                )),
        )
}

fn add_habit_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let title_draft = signal(String::new());
    let mode = signal(0_u8); // 0 = Check, 1 = Count (8x), 2 = Timed (30m)

    let submit = move || {
        let raw = title_draft.get_untracked();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let id = store.alloc_id();
        let today = store.today.get_untracked();
        let kind = match mode.get_untracked() {
            1 => HabitKind::Count {
                target: 8,
                unit: "reps".to_owned(),
            },
            2 => HabitKind::Timed { target_minutes: 30 },
            _ => HabitKind::Check,
        };
        let habit = Habit {
            id,
            title: trimmed.to_owned(),
            kind,
            schedule: HabitSchedule::Daily,
            start_date: today,
            end_date: None,
            grace_days_per_week: 1,
            color_hex: "#0F7A5A".to_owned(),
            linked_routine_id: None,
        };
        store.habits.update(|tracker| {
            let _ = tracker.add_habit(habit);
        });
        title_draft.set(String::new());
    };

    ec_card(theme).w_full().gap(px(10.0)).child(
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(view().flex_1().min_w(px(200.0)).child(ec_input(
                theme,
                "New daily habit (e.g. Morning Prayer, 30m Walk, Drink Water)...",
                title_draft,
                move |_| submit(),
            )))
            .child(ec_pill_tab(
                theme,
                "Check",
                move || mode.get() == 0,
                move || mode.set(0),
            ))
            .child(ec_pill_tab(
                theme,
                "Count (8×)",
                move || mode.get() == 1,
                move || mode.set(1),
            ))
            .child(ec_pill_tab(
                theme,
                "Timed (30m)",
                move || mode.get() == 2,
                move || mode.set(2),
            ))
            .child(ec_button(theme, ButtonTone::Primary, "Add Habit", submit)),
    )
}

fn habit_card(store: AppStore, habit_id: u64) -> impl IntoElement {
    let theme = store.theme;
    let initial = store
        .habits
        .with_untracked(|tracker| tracker.habit(habit_id).cloned());
    let kind = initial
        .as_ref()
        .map(|h| h.kind.clone())
        .unwrap_or(HabitKind::Check);
    let has_end_date = initial.as_ref().is_some_and(Habit::is_fixed_challenge);

    let is_completed_today = move || {
        let today = store.today.get();
        store.habits.with(|tracker| {
            tracker
                .habit(habit_id)
                .is_some_and(|h| habit_is_done_on(tracker, h, today))
        })
    };

    let is_grace_today = move || {
        let today = store.today.get();
        store.habits.with(|tracker| {
            matches!(
                tracker.entry(habit_id, today).map(|e| e.kind),
                Some(HabitEntryKind::GraceDay)
            )
        })
    };

    let strength_fraction = move || -> f32 {
        let today = store.today.get();
        store.habits.with(|tracker| {
            tracker
                .habit_strength(habit_id, today)
                .unwrap_or(0.0)
                .clamp(0.0, 1.0) as f32
        })
    };

    let challenge_fraction = move || -> f32 {
        let today = store.today.get();
        store.habits.with(|tracker| {
            tracker
                .challenge_progress(habit_id, today)
                .ok()
                .flatten()
                .map_or(0.0, |cp| cp.completion_ratio.clamp(0.0, 1.0) as f32)
        })
    };

    ec_card(theme)
        .w_full()
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_start()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(240.0))
                        .gap(px(4.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    button()
                                        .accessibility_label(format!(
                                            "Toggle habit completion {habit_id}"
                                        ))
                                        .on_press(move || toggle_habit_done(store, habit_id))
                                        .cursor(Cursor::Pointer)
                                        .active(|s| s.opacity(0.8))
                                        .focus_visible(move |s| {
                                            s.outline(px(2.0))
                                                .outline_color(move || theme.get().palette().accent)
                                        })
                                        .child(tickmark_indicator(
                                            26.0,
                                            current_tickmark_shape,
                                            is_completed_today,
                                            move || {
                                                let p = theme.get().palette();
                                                if is_completed_today() {
                                                    p.success
                                                } else if is_grace_today() {
                                                    p.accent
                                                } else {
                                                    p.ink_40
                                                }
                                            },
                                            move || {
                                                let p = theme.get().palette();
                                                if is_completed_today() {
                                                    p.success
                                                } else {
                                                    p.card.opacity(0.0)
                                                }
                                            },
                                            move || theme.get().palette().on_accent,
                                        )),
                                )
                                .child(icon(IconKind::Flame, 18.0, move || {
                                    let p = theme.get().palette();
                                    if is_completed_today() {
                                        p.success
                                    } else if is_grace_today() {
                                        p.accent
                                    } else {
                                        p.ink_55
                                    }
                                }))
                                .child(
                                    text(move || {
                                        store.habits.with(|tracker| {
                                            tracker
                                                .habit(habit_id)
                                                .map(|h| h.title.clone())
                                                .unwrap_or_default()
                                        })
                                    })
                                    .text_size(crate::ui::fpx(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink),
                                ),
                        )
                        .child(
                            text(move || {
                                let today = store.today.get();
                                store.habits.with(|tracker| {
                                    tracker
                                        .habit(habit_id)
                                        .map(|h| format_habit_subtitle(tracker, h, today))
                                        .unwrap_or_default()
                                })
                            })
                            .text_size(crate::ui::fpx(12.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(has_end_date.then(|| {
                            ec_badge(theme, BadgeTone::Accent, move || {
                                let today = store.today.get();
                                store.habits.with(|tracker| {
                                    let rem = tracker
                                        .habit(habit_id)
                                        .and_then(|h| h.remaining_challenge_days(today))
                                        .unwrap_or(0);
                                    match rem {
                                        0 => "Challenge finished".to_owned(),
                                        1 => "1 day left".to_owned(),
                                        n => format!("{n} days left"),
                                    }
                                })
                            })
                        }))
                        .child(reactive_badge(
                            theme,
                            move || {
                                if is_completed_today() {
                                    BadgeTone::Success
                                } else if is_grace_today() {
                                    BadgeTone::Accent
                                } else {
                                    BadgeTone::Neutral
                                }
                            },
                            move || {
                                if is_completed_today() {
                                    "Completed".into()
                                } else if is_grace_today() {
                                    "Grace Day".into()
                                } else {
                                    "In Progress".into()
                                }
                            },
                        )),
                ),
        )
        .child(habit_metrics_strip(
            store,
            habit_id,
            strength_fraction,
            has_end_date,
            challenge_fraction,
        ))
        .child(habit_action_row(store, habit_id, kind))
        .child(habit_month_heatmap(store, habit_id))
}

fn habit_metrics_strip(
    store: AppStore,
    habit_id: u64,
    strength_fraction: impl Fn() -> f32 + Copy + 'static,
    has_end_date: bool,
    challenge_fraction: impl Fn() -> f32 + Copy + 'static,
) -> impl IntoElement {
    let theme = store.theme;

    view()
        .w_full()
        .gap(px(10.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .child(metric_well(theme, "Current Streak", move || {
                    let today = store.today.get();
                    store.habits.with(|tracker| {
                        let days = tracker
                            .streak_stats(habit_id, today)
                            .map_or(0, |s| s.current_streak);
                        format!("{days}d").into()
                    })
                }))
                .child(metric_well(theme, "Longest Streak", move || {
                    let today = store.today.get();
                    store.habits.with(|tracker| {
                        let days = tracker
                            .streak_stats(habit_id, today)
                            .map_or(0, |s| s.longest_streak);
                        format!("{days}d").into()
                    })
                }))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(160.0))
                        .p(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text("Habit Strength")
                                        .text_size(crate::ui::fpx(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                                .child(
                                    text(move || format!("{:.0}%", strength_fraction() * 100.0))
                                        .text_size(crate::ui::fpx(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink),
                                ),
                        )
                        .child(ec_progress_bar(theme, strength_fraction, BadgeTone::Accent)),
                ),
        )
        .child(has_end_date.then(|| {
            view()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .gap(px(6.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("Fixed-Period Challenge Progress")
                                .text_size(crate::ui::fpx(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(
                            text(move || {
                                let today = store.today.get();
                                store.habits.with(|tracker| {
                                    tracker
                                        .challenge_progress(habit_id, today)
                                        .ok()
                                        .flatten()
                                        .map(|cp| {
                                            format!(
                                                "{} / {} days completed",
                                                cp.completed_days, cp.total_days
                                            )
                                        })
                                        .unwrap_or_default()
                                })
                            })
                            .text_size(crate::ui::fpx(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_70),
                        ),
                )
                .child(ec_progress_bar(
                    theme,
                    challenge_fraction,
                    BadgeTone::Success,
                ))
        }))
}

fn metric_well(
    theme: Signal<ThemeId>,
    label: &'static str,
    value: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(128.0))
        .p(px(12.0))
        .rounded(px(radius::WELL))
        .bg(move || theme.get().palette().well)
        .gap(px(4.0))
        .child(
            text(label)
                .text_size(crate::ui::fpx(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink_55),
        )
        .child(
            text(value)
                .text_size(crate::ui::fpx(20.0))
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().ink),
        )
}

fn habit_action_row(store: AppStore, habit_id: u64, kind: HabitKind) -> impl IntoElement {
    let theme = store.theme;

    let done_label = move || -> SharedString {
        let today = store.today.get();
        let completed = store.habits.with(|tracker| {
            tracker
                .habit(habit_id)
                .is_some_and(|h| habit_is_done_on(tracker, h, today))
        });
        if completed {
            "Done | Undo".into()
        } else {
            "Done".into()
        }
    };

    match kind {
        HabitKind::Check => view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(ec_button(
                theme,
                ButtonTone::Primary,
                done_label,
                move || {
                    toggle_habit_done(store, habit_id);
                },
            ))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "Grace Day",
                move || {
                    mark_grace_day(store, habit_id);
                },
            ))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "Delete",
                move || {
                    store.habits.update(|t| {
                        t.remove_habit(habit_id);
                    });
                },
            ))
            .into_element(),
        HabitKind::Count { .. } => view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(ec_button(theme, ButtonTone::Primary, "+1", move || {
                adjust_habit_value(store, habit_id, 1);
            }))
            .child(ec_button(theme, ButtonTone::Secondary, "-1", move || {
                adjust_habit_value(store, habit_id, -1);
            }))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                done_label,
                move || {
                    toggle_habit_done(store, habit_id);
                },
            ))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "Grace Day",
                move || {
                    mark_grace_day(store, habit_id);
                },
            ))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "Delete",
                move || {
                    store.habits.update(|t| {
                        t.remove_habit(habit_id);
                    });
                },
            ))
            .into_element(),
        HabitKind::Timed { .. } => view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(ec_button(
                theme,
                ButtonTone::Primary,
                done_label,
                move || {
                    toggle_habit_done(store, habit_id);
                },
            ))
            .child(ec_button(theme, ButtonTone::Secondary, "+10m", move || {
                adjust_habit_value(store, habit_id, 10);
            }))
            .child(ec_button(theme, ButtonTone::Secondary, "-10m", move || {
                adjust_habit_value(store, habit_id, -10);
            }))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "Grace Day",
                move || {
                    mark_grace_day(store, habit_id);
                },
            ))
            .child(ec_button(
                theme,
                ButtonTone::Secondary,
                "Delete",
                move || {
                    store.habits.update(|t| {
                        t.remove_habit(habit_id);
                    });
                },
            ))
            .into_element(),
    }
}

fn habit_month_heatmap(store: AppStore, habit_id: u64) -> impl IntoElement {
    let theme = store.theme;

    view()
        .w_full()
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
                    text(move || {
                        let today = store.today.get();
                        format!("{} {:04}", month_name(today.month), today.year)
                    })
                    .text_size(crate::ui::fpx(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_70),
                )
                .child(heatmap_legend(theme)),
        )
        .child(dynamic(move || {
            let today = store.today.get();
            let (title, cells) = store.habits.with(|tracker| {
                let name = tracker
                    .habit(habit_id)
                    .map(|h| h.title.clone())
                    .unwrap_or_else(|| "Habit".to_owned());
                let grid = tracker
                    .month_heatmap(habit_id, today.year, today.month)
                    .unwrap_or_default();
                (name, grid)
            });

            if cells.is_empty() {
                return view().into_element();
            }

            let week_starts_monday = store.week_starts_monday.get();
            let mon0 = usize::from(cells[0].weekday.index_mon0());
            let leading = if week_starts_monday {
                mon0
            } else {
                (mon0 + 1) % 7
            };
            let weekday_headers = if week_starts_monday {
                WEEKDAY_HEADERS_MON
            } else {
                WEEKDAY_HEADERS_SUN
            };
            let mut slots: Vec<Option<HeatmapCell>> = Vec::with_capacity(leading + cells.len() + 6);
            slots.resize(leading, None);
            for cell in cells {
                slots.push(Some(cell));
            }
            while !slots.len().is_multiple_of(7) {
                slots.push(None);
            }

            let rows: Vec<Vec<Option<HeatmapCell>>> =
                slots.chunks(7).map(ToOwned::to_owned).collect();

            view()
                .gap(px(5.0))
                .child(
                    view()
                        .flex_row()
                        .gap(px(5.0))
                        .children(weekday_headers.into_iter().map(move |day_label| {
                            view().w(px(30.0)).items_center().child(
                                text(day_label)
                                    .text_size(crate::ui::fpx(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || theme.get().palette().ink_40),
                            )
                        })),
                )
                .children(rows.into_iter().map(move |week| {
                    let row_title = title.clone();
                    view()
                        .flex_row()
                        .gap(px(5.0))
                        .children(week.into_iter().map(move |maybe_cell| {
                            match maybe_cell {
                                None => view().size(px(30.0)).into_element(),
                                Some(cell) => heatmap_day_cell(
                                    store,
                                    habit_id,
                                    row_title.clone(),
                                    cell,
                                    today,
                                )
                                .into_element(),
                            }
                        }))
                }))
                .into_element()
        }))
}

fn heatmap_day_cell(
    store: AppStore,
    habit_id: u64,
    habit_title: String,
    cell: HeatmapCell,
    today: NaiveDay,
) -> impl IntoElement {
    let theme = store.theme;
    let is_today = cell.day == today;
    let interactive = !matches!(
        cell.state,
        HeatmapCellState::BeforeStart | HeatmapCellState::AfterEnd
    ) && cell.day <= today;

    let label = format!(
        "{habit_title} on {} ({})",
        cell.day,
        heatmap_state_label(cell.state)
    );

    if interactive {
        button()
            .accessibility_label(label)
            .on_press(move || toggle_habit_on_day(store, habit_id, cell.day))
            .size(px(30.0))
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .border_1()
            .border_color(move || heatmap_cell_border(theme.get(), cell.state, is_today))
            .bg(move || heatmap_cell_bg(theme.get(), cell))
            .active(|s| s.opacity(0.8))
            .focus_visible(move |s| {
                s.outline(px(2.0))
                    .outline_color(move || theme.get().palette().accent)
            })
            .child(
                text(format!("{}", cell.day.day))
                    .text_size(crate::ui::fpx(10.5))
                    .font_weight(if is_today || cell.state == HeatmapCellState::Completed {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .tabular_nums()
                    .text_color(move || heatmap_cell_fg(theme.get(), cell.state)),
            )
            .into_element()
    } else {
        view()
            .size(px(30.0))
            .items_center()
            .justify_center()
            .rounded(px(6.0))
            .border_1()
            .border_color(move || heatmap_cell_border(theme.get(), cell.state, is_today))
            .bg(move || heatmap_cell_bg(theme.get(), cell))
            .child(
                text(format!("{}", cell.day.day))
                    .text_size(crate::ui::fpx(10.5))
                    .tabular_nums()
                    .text_color(move || heatmap_cell_fg(theme.get(), cell.state)),
            )
            .into_element()
    }
}

fn heatmap_legend(theme: Signal<ThemeId>) -> impl IntoElement {
    let swatch = move |label: &'static str, state: HeatmapCellState| {
        let sample = HeatmapCell {
            day: NaiveDay {
                year: 2026,
                month: 11,
                day: 1,
            },
            weekday: ecclesia_time_core::Weekday::Sun,
            value: 0,
            intensity: if state == HeatmapCellState::Partial {
                0.55
            } else if state == HeatmapCellState::Completed {
                1.0
            } else {
                0.0
            },
            state,
        };
        view()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(
                view()
                    .size(px(10.0))
                    .rounded(px(3.0))
                    .bg(move || heatmap_cell_bg(theme.get(), sample))
                    .border_1()
                    .border_color(move || heatmap_cell_border(theme.get(), state, false)),
            )
            .child(
                text(label)
                    .text_size(crate::ui::fpx(11.0))
                    .text_color(move || theme.get().palette().ink_55),
            )
    };

    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .child(swatch("Missed", HeatmapCellState::Missed))
        .child(swatch("Partial", HeatmapCellState::Partial))
        .child(swatch("Grace", HeatmapCellState::Grace))
        .child(swatch("Done", HeatmapCellState::Completed))
}

// ============================================================================
// Store mutations & pure helpers
// ============================================================================

fn target_value_for(habit: &Habit) -> u32 {
    match &habit.kind {
        HabitKind::Check => 1,
        HabitKind::Count { target, .. } => *target,
        HabitKind::Timed { target_minutes } => u32::from(*target_minutes),
    }
}

fn habit_is_done_on(tracker: &HabitTracker, habit: &Habit, day: NaiveDay) -> bool {
    matches!(
        tracker.entry(habit.id, day).map(|e| e.kind),
        Some(HabitEntryKind::Logged { value }) if habit.is_value_complete(value)
    )
}

fn logged_value_on(tracker: &HabitTracker, habit_id: u64, day: NaiveDay) -> u32 {
    match tracker.entry(habit_id, day).map(|e| e.kind) {
        Some(HabitEntryKind::Logged { value }) => value,
        _ => 0,
    }
}

fn toggle_habit_done(store: AppStore, habit_id: u64) {
    let today = store.today.get_untracked();
    toggle_habit_on_day(store, habit_id, today);
}

fn toggle_habit_on_day(store: AppStore, habit_id: u64, day: NaiveDay) {
    store.habits.update(|tracker| {
        let Some(habit) = tracker.habit(habit_id).cloned() else {
            return;
        };
        let next_value = if habit_is_done_on(tracker, &habit, day) {
            0
        } else {
            target_value_for(&habit)
        };
        let _ = tracker.log_entry(habit_id, day, next_value, None);
    });
}

fn adjust_habit_value(store: AppStore, habit_id: u64, delta: i32) {
    let today = store.today.get_untracked();
    store.habits.update(|tracker| {
        let current = logged_value_on(tracker, habit_id, today);
        let next = if delta >= 0 {
            current.saturating_add(delta.unsigned_abs())
        } else {
            current.saturating_sub(delta.unsigned_abs())
        };
        let _ = tracker.log_entry(habit_id, today, next, None);
    });
}

fn mark_grace_day(store: AppStore, habit_id: u64) {
    let today = store.today.get_untracked();
    store.habits.update(|tracker| {
        let _ = tracker.log_grace_day(habit_id, today, Some("Grace day".to_owned()));
    });
}

fn today_completion_counts(tracker: &HabitTracker, today: NaiveDay) -> (usize, usize) {
    let mut done = 0_usize;
    let mut total = 0_usize;
    for habit in tracker.habits() {
        total += 1;
        if habit_is_done_on(tracker, habit, today) {
            done += 1;
        }
    }
    (done, total)
}

fn average_strength(tracker: &HabitTracker, today: NaiveDay) -> f64 {
    let mut sum = 0.0_f64;
    let mut count = 0_usize;
    for habit in tracker.habits() {
        count += 1;
        sum += tracker.habit_strength(habit.id, today).unwrap_or(0.0);
    }
    if count == 0 {
        0.0
    } else {
        (sum / count as f64).clamp(0.0, 1.0)
    }
}

fn format_habit_subtitle(tracker: &HabitTracker, habit: &Habit, today: NaiveDay) -> String {
    let schedule = format_schedule(habit.schedule);
    let entry_kind = tracker.entry(habit.id, today).map(|e| e.kind);
    let current = match entry_kind {
        Some(HabitEntryKind::Logged { value }) => value,
        _ => 0,
    };
    let kind_text = match &habit.kind {
        HabitKind::Check => {
            if matches!(entry_kind, Some(HabitEntryKind::GraceDay)) {
                "Check | Grace day".to_owned()
            } else if current >= 1 {
                "Check | Completed today".to_owned()
            } else {
                "Check".to_owned()
            }
        }
        HabitKind::Count { target, unit } => format!("{current} / {target} {unit}"),
        HabitKind::Timed { target_minutes } => {
            if current > 0 {
                format!("{current}m / {target_minutes}m timed")
            } else {
                format!("{target_minutes}m timed")
            }
        }
    };
    if habit.grace_days_per_week > 0 {
        format!(
            "{schedule} | {kind_text} | {} grace/wk",
            habit.grace_days_per_week
        )
    } else {
        format!("{schedule} | {kind_text}")
    }
}

fn format_schedule(schedule: HabitSchedule) -> String {
    match schedule {
        HabitSchedule::Daily => "Daily".to_owned(),
        HabitSchedule::TimesPerWeek(n) => format!("{n}× / week"),
        HabitSchedule::Weekdays(mask) => {
            if mask == WEEKDAY_WORKDAYS {
                return "Mon – Fri".to_owned();
            }
            if mask == WEEKDAY_WEEKENDS {
                return "Weekends".to_owned();
            }
            let days = [
                (WEEKDAY_MON, "Mon"),
                (WEEKDAY_TUE, "Tue"),
                (WEEKDAY_WED, "Wed"),
                (WEEKDAY_THU, "Thu"),
                (WEEKDAY_FRI, "Fri"),
                (WEEKDAY_SAT, "Sat"),
                (WEEKDAY_SUN, "Sun"),
            ];
            let mut active = Vec::new();
            for (bit, name) in days {
                if (mask & bit) != 0 {
                    active.push(name);
                }
            }
            active.join(", ")
        }
    }
}

fn month_name(month: u8) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Month",
    }
}

fn heatmap_state_label(state: HeatmapCellState) -> &'static str {
    match state {
        HeatmapCellState::BeforeStart => "before start",
        HeatmapCellState::AfterEnd => "after challenge end",
        HeatmapCellState::Unscheduled => "rest day",
        HeatmapCellState::Missed => "missed",
        HeatmapCellState::Grace => "grace day",
        HeatmapCellState::Partial => "partial progress",
        HeatmapCellState::Completed => "completed",
    }
}

fn heatmap_cell_bg(theme_id: ThemeId, cell: HeatmapCell) -> Hsla {
    let p = theme_id.palette();
    match cell.state {
        HeatmapCellState::Completed => p.success,
        HeatmapCellState::Partial => {
            let alpha = (0.24 + 0.52 * cell.intensity as f32).clamp(0.24, 0.76);
            p.success.opacity(alpha)
        }
        HeatmapCellState::Grace => p.accent_soft,
        HeatmapCellState::Missed => p.well,
        HeatmapCellState::Unscheduled => p.well.opacity(0.45),
        HeatmapCellState::BeforeStart | HeatmapCellState::AfterEnd => p.paper,
    }
}

fn heatmap_cell_border(theme_id: ThemeId, state: HeatmapCellState, is_today: bool) -> Hsla {
    let p = theme_id.palette();
    if is_today {
        return p.accent;
    }
    match state {
        HeatmapCellState::Grace => p.accent.opacity(0.55),
        HeatmapCellState::Completed => p.success,
        _ => p.line,
    }
}

fn heatmap_cell_fg(theme_id: ThemeId, state: HeatmapCellState) -> Hsla {
    let p = theme_id.palette();
    match state {
        HeatmapCellState::Completed => p.on_accent,
        HeatmapCellState::Grace => p.accent,
        HeatmapCellState::Partial => p.ink,
        HeatmapCellState::Missed => p.ink_55,
        HeatmapCellState::Unscheduled
        | HeatmapCellState::BeforeStart
        | HeatmapCellState::AfterEnd => p.ink_40,
    }
}

fn reactive_badge(
    theme: Signal<ThemeId>,
    tone: impl Fn() -> BadgeTone + Copy + 'static,
    label: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    view()
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(radius::PILL))
        .bg(move || {
            let p = theme.get().palette();
            match tone() {
                BadgeTone::Neutral => p.well,
                BadgeTone::Accent => p.accent_soft,
                BadgeTone::Danger => p.danger_soft,
                BadgeTone::Success => p.success_soft,
            }
        })
        .child(
            text(label)
                .text_size(crate::ui::fpx(11.0))
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .text_color(move || {
                    let p = theme.get().palette();
                    match tone() {
                        BadgeTone::Neutral => p.ink_70,
                        BadgeTone::Accent => p.accent,
                        BadgeTone::Danger => p.danger,
                        BadgeTone::Success => p.success,
                    }
                }),
        )
}
