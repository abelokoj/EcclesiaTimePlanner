//! Event Reminders & Live Countdowns workspace (`NavSection::Reminders`).
//!
//! Records exact scheduled event timestamps (date + local time, stored drift-free
//! as UTC epoch milliseconds in the encrypted vault) and renders live
//! `Time left to <eventname>` countdowns with days, hours, minutes, seconds, and
//! configurable microsecond precision (`0..=6` digits).

use ecclesia_temporal::{AbsoluteInstant, instant_to_local};
use ecclesia_time_core::NaiveDay;
use nsh_base::button;
use nsh_core::prelude::*;

use crate::features::tasks::{format_deadline_tuple, parse_deadline_input};
use crate::state::{AppStore, EventReminder, local_tz_offset_minutes, now_instant};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab, ec_progress_bar,
    },
    current_tickmark_shape, format_clock_hm, fpx,
    icons::{IconKind, icon, tickmark_indicator},
    theme::radius,
};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_MINUTE: i64 = 60_000;
const MILLIS_PER_HOUR: i64 = 3_600_000;
const MILLIS_PER_DAY: i64 = 86_400_000;

const REMINDER_CATEGORIES: [&str; 5] = ["General", "Meeting", "Deadline", "Travel", "Personal"];
const LEAD_ALERT_OPTIONS: [(u16, &str); 5] = [
    (0, "At event time"),
    (5, "5m before"),
    (15, "15m before"),
    (30, "30m before"),
    (60, "1h before"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ReminderFilter {
    #[default]
    Upcoming,
    DueOrPast,
    Completed,
    All,
}

impl ReminderFilter {
    const ALL: [Self; 4] = [Self::Upcoming, Self::DueOrPast, Self::Completed, Self::All];

    const fn label(self) -> &'static str {
        match self {
            Self::Upcoming => "Upcoming",
            Self::DueOrPast => "Due & Past",
            Self::Completed => "Completed",
            Self::All => "All",
        }
    }
}

/// Parses a wall-clock time string (`14:30`, `9:05`, `2:30 PM`, `9am`, `12:00am`) into `(hour, minute)`.
pub(crate) fn parse_time_of_day(raw: &str) -> Option<(u8, u8)> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    let (meridiem, core) = if let Some(s) = trimmed.strip_suffix("am") {
        (Some(false), s.trim())
    } else if let Some(s) = trimmed.strip_suffix("pm") {
        (Some(true), s.trim())
    } else {
        (None, trimmed.as_str())
    };

    let (hour_raw, min_raw) = match core.split_once(':') {
        Some((h, m)) => (h.trim().parse::<u8>().ok()?, m.trim().parse::<u8>().ok()?),
        None => (core.parse::<u8>().ok()?, 0_u8),
    };
    if min_raw > 59 {
        return None;
    }
    let hour = match meridiem {
        Some(is_pm) => {
            if hour_raw == 0 || hour_raw > 12 {
                return None;
            }
            if is_pm {
                if hour_raw == 12 { 12 } else { hour_raw + 12 }
            } else if hour_raw == 12 {
                0
            } else {
                hour_raw
            }
        }
        None => {
            if hour_raw > 23 {
                return None;
            }
            hour_raw
        }
    };
    Some((hour, min_raw))
}

/// Converts a local `(year, month, day)` + `(hour, minute)` into UTC epoch milliseconds
/// using the current local timezone offset.
fn local_date_time_to_utc_ms(
    date: (i32, u8, u8),
    time: (u8, u8),
    reference_now: AbsoluteInstant,
) -> Option<i64> {
    let day = NaiveDay::try_new(date.0, date.1, date.2).ok()?;
    let tz_offset_min = local_tz_offset_minutes(reference_now);
    let local_midnight_ms = day.to_epoch_days().saturating_mul(MILLIS_PER_DAY);
    let time_ms = i64::from(time.0)
        .saturating_mul(MILLIS_PER_HOUR)
        .saturating_add(i64::from(time.1).saturating_mul(MILLIS_PER_MINUTE));
    Some(
        local_midnight_ms
            .saturating_add(time_ms)
            .saturating_sub(i64::from(tz_offset_min).saturating_mul(MILLIS_PER_MINUTE)),
    )
}

/// Formats a scheduled UTC timestamp into local `YYYY-MM-DD | HH:MM` (respecting 12h/24h setting).
fn format_scheduled_local(utc_ms: i64, use_24h: bool) -> String {
    let loc = instant_to_local(AbsoluteInstant::from_utc_ms(utc_ms));
    format!(
        "{:04}-{:02}-{:02} | {}",
        loc.year,
        loc.month,
        loc.day,
        format_clock_hm(loc.hour, loc.minute, use_24h)
    )
}

/// Splits a remaining (or overdue) millisecond delta into `(is_past, primary_hms, subsec_ms, summary)`.
fn format_countdown_parts(delta_ms: i64) -> (bool, String, u32, String) {
    let is_past = delta_ms <= 0;
    let abs_ms = delta_ms.unsigned_abs();
    let total_secs = abs_ms / 1_000;
    let subsec_ms = (abs_ms % 1_000) as u32;
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;

    let primary = if days > 0 {
        format!("{days}d {hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{hours:02}:{mins:02}:{secs:02}")
    };

    let human = if is_past {
        if days > 0 {
            format!("Passed {days}d {hours}h ago")
        } else if hours > 0 {
            format!("Passed {hours}h {mins}m ago")
        } else if mins > 0 {
            format!("Passed {mins}m {secs}s ago")
        } else {
            "Happening now".to_owned()
        }
    } else if days > 0 {
        format!("{days}d {hours}h {mins}m left")
    } else if hours > 0 {
        format!("{hours}h {mins}m {secs}s left")
    } else {
        format!("{mins}m {secs}s left")
    };

    (is_past, primary, subsec_ms, human)
}

fn reminder_micros_suffix(store: AppStore, delta_ms: i64, is_active: bool) -> String {
    if !is_active {
        return store.format_subsec_suffix(0);
    }
    let abs_ms = delta_ms.unsigned_abs();
    let subsec_ms = (abs_ms % 1_000) as u32;
    let fine_us = store.focus_subsec_micros.get() % 1_000;
    // Count down fine microseconds for upcoming events so it visually ticks downward cleanly.
    let fine_adjusted = if delta_ms > 0 {
        999_u32.saturating_sub(fine_us)
    } else {
        fine_us
    };
    let total_micros = subsec_ms
        .saturating_mul(1_000)
        .saturating_add(fine_adjusted);
    store.format_subsec_suffix(total_micros)
}

fn reminder_progress(acknowledged: bool, created_ms: i64, scheduled_ms: i64, now_ms: i64) -> f32 {
    if acknowledged || now_ms >= scheduled_ms {
        return 1.0;
    }
    let total = scheduled_ms
        .saturating_sub(created_ms)
        .max(MILLIS_PER_SECOND);
    let elapsed = now_ms.saturating_sub(created_ms).max(0);
    (elapsed as f64 / total as f64).clamp(0.0, 1.0) as f32
}

/// Top-level Event Reminders & Live Countdowns workspace (`NavSection::Reminders`).
pub(crate) fn reminders_view(store: AppStore) -> impl IntoElement {
    let filter = signal(ReminderFilter::Upcoming);
    let draft_name = signal(String::new());
    let draft_date = signal(format_deadline_tuple(
        store.today.get_untracked().add_days(1).to_tuple(),
    ));
    let draft_time = signal("09:00".to_owned());
    let draft_notes = signal(String::new());
    let draft_lead = signal(15_u16);
    let draft_category = signal("General".to_owned());
    let form_feedback: Signal<Option<String>> = signal(None);

    view()
        .w_full()
        .gap(px(20.0))
        .child(reminders_header(store))
        .child(next_event_hero_card(store))
        .child(add_reminder_card(
            store,
            draft_name,
            draft_date,
            draft_time,
            draft_notes,
            draft_lead,
            draft_category,
            form_feedback,
        ))
        .child(reminders_list_section(store, filter))
}

fn reminders_header(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Reminders & Event Countdowns")
                        .text_size(fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Record upcoming events and track exact time left down to the second and microsecond.")
                        .text_size(fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_badge(theme, BadgeTone::Accent, move || {
            let now_ms = store.clock_now.get().utc_ms();
            let (upcoming, due) = store.reminders.with(|list| {
                let up = list
                    .iter()
                    .filter(|r| !r.acknowledged && r.scheduled_utc_ms > now_ms)
                    .count();
                let past = list
                    .iter()
                    .filter(|r| !r.acknowledged && r.scheduled_utc_ms <= now_ms)
                    .count();
                (up, past)
            });
            if due > 0 {
                format!("{upcoming} upcoming | {due} due")
            } else {
                format!("{upcoming} upcoming")
            }
        }))
}

/// Dark-contrast spotlight card highlighting the soonest upcoming event with live countdown.
fn next_event_hero_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    dynamic(move || {
        let now_ms = store.clock_now.get().utc_ms();
        let next_event = store.reminders.with(|list| {
            list.iter()
                .filter(|r| !r.acknowledged)
                .min_by_key(|r| (r.scheduled_utc_ms <= now_ms, r.scheduled_utc_ms))
                .cloned()
        });

        let Some(rem) = next_event else {
            return ec_card(theme)
                .w_full()
                .gap(px(6.0))
                .child(
                    text("All caught up")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("No active event reminders scheduled. Add an upcoming event below to start a live countdown.")
                        .text_size(fpx(13.0))
                        .text_color(move || theme.get().palette().ink_55),
                )
                .into_element();
        };

        let rid = rem.id;
        let event_name = rem.event_name.clone();
        let notes = rem.notes.clone();
        let scheduled_ms = rem.scheduled_utc_ms;
        let created_ms = rem.created_utc_ms;
        let acknowledged = rem.acknowledged;
        let category = rem.category.clone();
        let lead = rem.lead_alert_minutes;

        view()
            .w_full()
            .p(px(22.0))
            .gap(px(14.0))
            .rounded(px(radius::CARD))
            .bg(move || theme.get().palette().hero_bg)
            .border_1()
            .border_color(move || theme.get().palette().hero_line)
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                view()
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(radius::PILL))
                                    .bg(move || theme.get().palette().rung_vermilion_soft)
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(icon(IconKind::Bell, 13.0, move || {
                                        theme.get().palette().rung_vermilion
                                    }))
                                    .child(
                                        text("NEXT UP")
                                            .text_size(fpx(11.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(move || theme.get().palette().hero_ink),
                                    ),
                            )
                            .child(
                                view()
                                    .px(px(9.0))
                                    .py(px(3.0))
                                    .rounded(px(radius::PILL))
                                    .bg(move || theme.get().palette().hero_surface)
                                    .child(
                                        text(category)
                                            .text_size(fpx(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().hero_ink),
                                    ),
                            )
                            .child(
                                text(if lead == 0 {
                                    "Alert: At event time".to_owned()
                                } else {
                                    format!("Alert: {lead}m before")
                                })
                                .text_size(fpx(11.5))
                                .text_color(move || theme.get().palette().hero_ink_70),
                            ),
                    )
                    .child(
                        text(move || {
                            format!(
                                "Scheduled: {}",
                                format_scheduled_local(scheduled_ms, store.use_24h_clock.get())
                            )
                        })
                        .text_size(fpx(12.0))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().hero_ink_70),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        view()
                            .gap(px(6.0))
                            .child(
                                text(format!("Time left to {event_name}"))
                                    .text_size(fpx(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().hero_ink),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_baseline()
                                    .gap(px(2.0))
                                    .child(
                                        text(move || {
                                            let delta = scheduled_ms
                                                .saturating_sub(store.clock_now.get().utc_ms());
                                            let (past, primary, _, _) =
                                                format_countdown_parts(delta);
                                            if past { format!("-{primary}") } else { primary }
                                        })
                                        .text_size(fpx(42.0))
                                        .font_weight(FontWeight::BOLD)
                                        .tabular_nums()
                                        .text_color(
                                            move || {
                                                let p = theme.get().palette();
                                                let delta = scheduled_ms
                                                    .saturating_sub(store.clock_now.get().utc_ms());
                                                if delta <= 0 {
                                                    p.rung_vermilion
                                                } else {
                                                    p.hero_ink
                                                }
                                            },
                                        ),
                                    )
                                    .child(
                                        text(move || {
                                            let delta = scheduled_ms
                                                .saturating_sub(store.clock_now.get().utc_ms());
                                            reminder_micros_suffix(store, delta, true)
                                        })
                                        .text_size(fpx(42.0))
                                        .font_weight(FontWeight::BOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().hero_ink_70),
                                    ),
                            )
                            .child(
                                text(move || {
                                    let delta =
                                        scheduled_ms.saturating_sub(store.clock_now.get().utc_ms());
                                    let (_, _, _, human) = format_countdown_parts(delta);
                                    if notes.trim().is_empty() {
                                        human
                                    } else {
                                        format!("{human} | {notes}")
                                    }
                                })
                                .text_size(fpx(12.5))
                                .text_color(move || theme.get().palette().hero_ink_70),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(ec_button(
                                theme,
                                ButtonTone::Secondary,
                                "+15m Snooze",
                                move || {
                                    let now = now_instant();
                                    store.clock_now.set(now);
                                    store.reminders.update(|list| {
                                        if let Some(item) = list.iter_mut().find(|r| r.id == rid) {
                                            let base = item.scheduled_utc_ms.max(now.utc_ms());
                                            item.scheduled_utc_ms = base + 15 * MILLIS_PER_MINUTE;
                                            item.snoozed_until_utc_ms = None;
                                        }
                                    });
                                },
                            ))
                            .child(ec_button(
                                theme,
                                ButtonTone::Primary,
                                "Mark Done",
                                move || {
                                    store.reminders.update(|list| {
                                        if let Some(item) = list.iter_mut().find(|r| r.id == rid) {
                                            item.acknowledged = true;
                                        }
                                    });
                                },
                            )),
                    ),
            )
            .child(ec_progress_bar(
                theme,
                move || {
                    reminder_progress(
                        acknowledged,
                        created_ms,
                        scheduled_ms,
                        store.clock_now.get().utc_ms(),
                    )
                },
                BadgeTone::Accent,
            ))
            .into_element()
    })
}

#[allow(clippy::too_many_arguments)]
fn add_reminder_card(
    store: AppStore,
    draft_name: Signal<String>,
    draft_date: Signal<String>,
    draft_time: Signal<String>,
    draft_notes: Signal<String>,
    draft_lead: Signal<u16>,
    draft_category: Signal<String>,
    form_feedback: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let set_preset_offset = move |offset_ms: i64| {
        let now = now_instant();
        store.clock_now.set(now);
        let target = AbsoluteInstant::from_utc_ms(now.utc_ms().saturating_add(offset_ms));
        let loc = instant_to_local(target);
        draft_date.set(format_deadline_tuple((loc.year, loc.month, loc.day)));
        draft_time.set(format!("{:02}:{:02}", loc.hour, loc.minute));
        form_feedback.set(None);
    };

    let set_preset_day_hm = move |days_ahead: i64, hour: u8, minute: u8| {
        let target_day = store.today.get_untracked().add_days(days_ahead);
        draft_date.set(format_deadline_tuple(target_day.to_tuple()));
        draft_time.set(format!("{hour:02}:{minute:02}"));
        form_feedback.set(None);
    };

    let submit = move || {
        let name = draft_name.get_untracked().trim().to_owned();
        if name.is_empty() {
            form_feedback.set(Some("Enter an event name first.".to_owned()));
            return;
        }
        let now = now_instant();
        store.clock_now.set(now);
        let today = store.today.get_untracked();
        let Some(date_tuple) = parse_deadline_input(&draft_date.get_untracked(), today) else {
            form_feedback.set(Some(
                "Invalid date. Use YYYY-MM-DD, MM/DD/YYYY, today, tomorrow, or +3d.".to_owned(),
            ));
            return;
        };
        let Some(time_tuple) = parse_time_of_day(&draft_time.get_untracked()) else {
            form_feedback.set(Some(
                "Invalid time. Use HH:MM (e.g. 14:30) or 12-hour (e.g. 2:30 PM).".to_owned(),
            ));
            return;
        };
        let Some(scheduled_utc_ms) = local_date_time_to_utc_ms(date_tuple, time_tuple, now) else {
            form_feedback.set(Some("Could not resolve event date and time.".to_owned()));
            return;
        };

        let id = store.alloc_id();
        let reminder = EventReminder {
            id,
            event_name: name.clone(),
            notes: draft_notes.get_untracked().trim().to_owned(),
            scheduled_utc_ms,
            lead_alert_minutes: draft_lead.get_untracked(),
            category: draft_category.get_untracked(),
            acknowledged: false,
            snoozed_until_utc_ms: None,
            created_utc_ms: now.utc_ms(),
        };
        let _ = draft_name.try_set(String::new());
        let _ = draft_notes.try_set(String::new());
        store.reminders.update(|list| {
            list.push(reminder);
            list.sort_by_key(|r| (r.acknowledged, r.scheduled_utc_ms, r.id));
        });
        form_feedback.set(Some(format!(
            "Scheduled reminder for '{name}' ({})",
            format_scheduled_local(scheduled_utc_ms, store.use_24h_clock.get_untracked())
        )));
    };

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text("Add Event Reminder")
                        .text_size(fpx(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(dynamic(move || {
                    let now = store.clock_now.get();
                    let today = store.today.get();
                    let date_opt = parse_deadline_input(&draft_date.get(), today);
                    let time_opt = parse_time_of_day(&draft_time.get());
                    let label_name = draft_name.get();
                    let target_name = if label_name.trim().is_empty() {
                        "event"
                    } else {
                        label_name.trim()
                    };
                    if let (Some(d), Some(t)) = (date_opt, time_opt)
                        && let Some(ms) = local_date_time_to_utc_ms(d, t, now)
                    {
                        let delta = ms.saturating_sub(now.utc_ms());
                        let (past, _, _, human) = format_countdown_parts(delta);
                        return ec_badge(
                            theme,
                            if past {
                                BadgeTone::Danger
                            } else {
                                BadgeTone::Accent
                            },
                            format!("Time left to {target_name}: {human}"),
                        )
                        .into_element();
                    }
                    ec_badge(
                        theme,
                        BadgeTone::Neutral,
                        "Enter date & time to preview countdown",
                    )
                    .into_element()
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(view().flex_1().min_w(px(220.0)).child(ec_input(
                    theme,
                    "Event name (e.g. Board Review, Flight to London)...",
                    draft_name,
                    move |_| submit(),
                )))
                .child(view().w(px(158.0)).child(ec_input(
                    theme,
                    "Date (YYYY-MM-DD)",
                    draft_date,
                    move |_| submit(),
                )))
                .child(view().w(px(142.0)).child(ec_input(
                    theme,
                    "Time (14:30 / 2:30 PM)",
                    draft_time,
                    move |_| submit(),
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "+ Add Reminder",
                    submit,
                )),
        )
        .child(ec_input(
            theme,
            "Optional notes, link, or location...",
            draft_notes,
            move |_| submit(),
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    text("Quick schedule:")
                        .text_size(fpx(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .child(ec_button(theme, ButtonTone::Secondary, "+15m", move || {
                    set_preset_offset(15 * MILLIS_PER_MINUTE);
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+1h", move || {
                    set_preset_offset(MILLIS_PER_HOUR);
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Today 17:00",
                    move || set_preset_day_hm(0, 17, 0),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Tomorrow 09:00",
                    move || set_preset_day_hm(1, 9, 0),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "+3 Days",
                    move || set_preset_day_hm(3, 9, 0),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "+1 Week",
                    move || set_preset_day_hm(7, 9, 0),
                )),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Alert:")
                                .text_size(fpx(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .children(LEAD_ALERT_OPTIONS.into_iter().map(move |(mins, label)| {
                            ec_pill_tab(
                                theme,
                                label,
                                move || draft_lead.get() == mins,
                                move || draft_lead.set(mins),
                            )
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Category:")
                                .text_size(fpx(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .children(REMINDER_CATEGORIES.into_iter().map(move |cat| {
                            ec_pill_tab(
                                theme,
                                cat,
                                move || draft_category.with(|c| c == cat),
                                move || draft_category.set(cat.to_owned()),
                            )
                        })),
                ),
        )
        .child(dynamic(move || {
            form_feedback.get().map(|msg| {
                ec_badge(
                    theme,
                    if msg.starts_with("Scheduled") {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Danger
                    },
                    msg,
                )
            })
        }))
}

fn reminders_list_section(store: AppStore, filter: Signal<ReminderFilter>) -> impl IntoElement {
    let theme = store.theme;

    view()
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .children(ReminderFilter::ALL.into_iter().map(move |tab| {
                            ec_pill_tab(
                                theme,
                                tab.label(),
                                move || filter.get() == tab,
                                move || filter.set(tab),
                            )
                        })),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("{} total", store.reminders.with(Vec::len))
                })),
        )
        .child(dynamic(move || {
            let active_filter = filter.get();
            let now_ms = store.clock_now.get().utc_ms();
            let mut items: Vec<EventReminder> = store.reminders.with(|list| {
                list.iter()
                    .filter(|r| match active_filter {
                        ReminderFilter::Upcoming => !r.acknowledged && r.scheduled_utc_ms > now_ms,
                        ReminderFilter::DueOrPast => {
                            !r.acknowledged && r.scheduled_utc_ms <= now_ms
                        }
                        ReminderFilter::Completed => r.acknowledged,
                        ReminderFilter::All => true,
                    })
                    .cloned()
                    .collect()
            });
            items.sort_by_key(|r| (r.acknowledged, r.scheduled_utc_ms, r.id));

            if items.is_empty() {
                return ec_card(theme)
                    .w_full()
                    .child(
                        text("No reminders in this filter. Add a scheduled event above to track its countdown.")
                            .text_size(fpx(13.0))
                            .text_color(move || theme.get().palette().ink_55),
                    )
                    .into_element();
            }

            let mut grid = view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(16.0));
            for rem in items {
                grid = grid.child(reminder_card(store, rem));
            }
            grid.into_element()
        }))
}

fn reminder_card(store: AppStore, rem: EventReminder) -> impl IntoElement {
    let theme = store.theme;
    let rid = rem.id;
    let event_name = rem.event_name.clone();
    let notes = rem.notes.clone();
    let category = if rem.category.is_empty() {
        "General".to_owned()
    } else {
        rem.category.clone()
    };
    let scheduled_ms = rem.scheduled_utc_ms;
    let created_ms = rem.created_utc_ms;
    let lead = rem.lead_alert_minutes;
    let done = rem.acknowledged;

    ec_card(theme)
        .flex_1()
        .min_w(px(330.0))
        .max_w(px(540.0))
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_start()
                        .gap(px(10.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(
                            button()
                                .accessibility_label(format!("Toggle reminder {event_name}"))
                                .on_press(move || {
                                    store.reminders.update(|list| {
                                        if let Some(item) = list.iter_mut().find(|r| r.id == rid) {
                                            item.acknowledged = !item.acknowledged;
                                        }
                                    });
                                })
                                .cursor(Cursor::Pointer)
                                .pt(px(2.0))
                                .child(tickmark_indicator(
                                    24.0,
                                    current_tickmark_shape,
                                    move || done,
                                    move || {
                                        let p = theme.get().palette();
                                        if done { p.success } else { p.ink_40 }
                                    },
                                    move || {
                                        let p = theme.get().palette();
                                        if done { p.success } else { p.card }
                                    },
                                    move || theme.get().palette().on_accent,
                                )),
                        )
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(3.0))
                                .child(
                                    text(format!("Time left to {event_name}"))
                                        .text_size(fpx(14.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if done { p.ink_55 } else { p.ink }
                                        }),
                                )
                                .child(
                                    text(move || {
                                        format_scheduled_local(
                                            scheduled_ms,
                                            store.use_24h_clock.get(),
                                        )
                                    })
                                    .text_size(fpx(12.0))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_badge(theme, BadgeTone::Neutral, category))
                        .child(ec_badge(
                            theme,
                            if done {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Accent
                            },
                            move || {
                                if done {
                                    "Done".to_owned()
                                } else if scheduled_ms <= store.clock_now.get().utc_ms() {
                                    "Due".to_owned()
                                } else if lead == 0 {
                                    "At time".to_owned()
                                } else {
                                    format!("-{lead}m alert")
                                }
                            },
                        )),
                ),
        )
        .child(
            view()
                .w_full()
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_baseline()
                        .gap(px(2.0))
                        .child(
                            text(move || {
                                if done {
                                    return "Completed".to_owned();
                                }
                                let delta =
                                    scheduled_ms.saturating_sub(store.clock_now.get().utc_ms());
                                let (past, primary, _, _) = format_countdown_parts(delta);
                                if past { format!("-{primary}") } else { primary }
                            })
                            .text_size(fpx(28.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || {
                                let p = theme.get().palette();
                                if done {
                                    p.success
                                } else if scheduled_ms <= store.clock_now.get().utc_ms() {
                                    p.danger
                                } else {
                                    p.ink
                                }
                            }),
                        )
                        .child(
                            text(move || {
                                if done {
                                    return String::new();
                                }
                                let delta =
                                    scheduled_ms.saturating_sub(store.clock_now.get().utc_ms());
                                reminder_micros_suffix(store, delta, true)
                            })
                            .text_size(fpx(28.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    text(move || {
                        if done {
                            return "Reminder acknowledged".to_owned();
                        }
                        let delta = scheduled_ms.saturating_sub(store.clock_now.get().utc_ms());
                        let (_, _, _, human) = format_countdown_parts(delta);
                        human
                    })
                    .text_size(fpx(12.0))
                    .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child((!notes.trim().is_empty()).then(|| {
            text(notes)
                .text_size(fpx(12.5))
                .text_color(move || theme.get().palette().ink_70)
        }))
        .child(ec_progress_bar(
            theme,
            move || {
                reminder_progress(
                    done,
                    created_ms,
                    scheduled_ms,
                    store.clock_now.get().utc_ms(),
                )
            },
            if done {
                BadgeTone::Success
            } else {
                BadgeTone::Accent
            },
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_button(theme, ButtonTone::Secondary, "+15m", move || {
                            let now = now_instant();
                            store.clock_now.set(now);
                            store.reminders.update(|list| {
                                if let Some(item) = list.iter_mut().find(|r| r.id == rid) {
                                    let base = item.scheduled_utc_ms.max(now.utc_ms());
                                    item.scheduled_utc_ms = base + 15 * MILLIS_PER_MINUTE;
                                    item.acknowledged = false;
                                    item.snoozed_until_utc_ms = None;
                                }
                            });
                        }))
                        .child(ec_button(theme, ButtonTone::Secondary, "+1h", move || {
                            let now = now_instant();
                            store.clock_now.set(now);
                            store.reminders.update(|list| {
                                if let Some(item) = list.iter_mut().find(|r| r.id == rid) {
                                    let base = item.scheduled_utc_ms.max(now.utc_ms());
                                    item.scheduled_utc_ms = base + MILLIS_PER_HOUR;
                                    item.acknowledged = false;
                                    item.snoozed_until_utc_ms = None;
                                }
                            });
                        }))
                        .child(ec_button(theme, ButtonTone::Secondary, "+1d", move || {
                            let now = now_instant();
                            store.clock_now.set(now);
                            store.reminders.update(|list| {
                                if let Some(item) = list.iter_mut().find(|r| r.id == rid) {
                                    let base = item.scheduled_utc_ms.max(now.utc_ms());
                                    item.scheduled_utc_ms = base + MILLIS_PER_DAY;
                                    item.acknowledged = false;
                                    item.snoozed_until_utc_ms = None;
                                }
                            });
                        })),
                )
                .child(ec_button(theme, ButtonTone::Danger, "Delete", move || {
                    store.reminders.update(|list| list.retain(|r| r.id != rid));
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_of_day_parser_supports_24h_and_12h_inputs() {
        assert_eq!(parse_time_of_day("14:30"), Some((14, 30)));
        assert_eq!(parse_time_of_day("09:05"), Some((9, 5)));
        assert_eq!(parse_time_of_day("2:30 PM"), Some((14, 30)));
        assert_eq!(parse_time_of_day("12:00 am"), Some((0, 0)));
        assert_eq!(parse_time_of_day("12:15 pm"), Some((12, 15)));
        assert_eq!(parse_time_of_day("9am"), Some((9, 0)));
        assert_eq!(parse_time_of_day("25:00"), None);
        assert_eq!(parse_time_of_day("14:99"), None);
    }

    #[test]
    fn countdown_formatter_handles_future_and_past_deltas() {
        let (past, primary, _, human) = format_countdown_parts(
            2 * MILLIS_PER_DAY + 3 * MILLIS_PER_HOUR + 4 * MILLIS_PER_MINUTE + 5_000,
        );
        assert!(!past);
        assert_eq!(primary, "2d 03:04:05");
        assert_eq!(human, "2d 3h 4m left");

        let (past2, primary2, _, human2) = format_countdown_parts(-90_000);
        assert!(past2);
        assert_eq!(primary2, "00:01:30");
        assert_eq!(human2, "Passed 1m 30s ago");
    }
}
