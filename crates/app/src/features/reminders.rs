//! Reminders workspace with 6-type filtering, grouped live countdowns,
//! expandable multi-notification details, Next Up Scene Spotlight card,
//! and interactive Mini Monthly Calendar.

use std::collections::BTreeSet;

use ecclesia_temporal::{CivilDate, days_in_month};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{
    AppStore, ConfirmAction, DialogKind, ReminderItem, ReminderType, RemindersTab, day_diff_iso,
    day_of_month, day_on_or_after, days_from_iso, format_date_clock, format_iso_date,
    format_long_date, format_month_year, format_short_date, format_time_of_day, monday_of_iso,
    parse_hm, parse_iso_date, reminder_alert_instant_ms, reminder_detail, reminder_display_title,
    reminder_is_done, reminder_next_day, reminder_occurrence_ms, reminders_for_day,
    time_to_reminder, weekday_short,
};
use crate::ui::{
    controls::{
        checkbox_circle, count_pill, empty_state, icon_button, page_header, panel_card,
        primary_button, segmented_control, subtle_button,
    },
    icons::{IconKind, icon},
    theme::{ProjectTone, radius},
};

fn shift_month_iso(month_iso: &str, delta_months: i32) -> String {
    let Some(d) = parse_iso_date(month_iso) else {
        return month_iso.to_owned();
    };
    let total = (d.year * 12 + (i32::from(d.month) - 1)) + delta_months;
    let ny = total.div_euclid(12);
    let nm = (total.rem_euclid(12) + 1) as u8;
    format!("{ny:04}-{nm:02}-01")
}

fn render_next_up_spotlight(
    store: AppStore,
    rem: ReminderItem,
    day_iso: String,
    title: String,
) -> impl IntoElement {
    let theme = store.theme;
    let rem_id = rem.id.clone();
    let rem_count = rem.clone();
    let day_count = day_iso.clone();
    let kind_icon = rem.kind.icon();
    let is_annual = rem.kind.is_annual();
    let time_hm = rem.time_hm.clone();
    let label = format!("Edit next reminder, {title}");

    button()
        .accessibility_label(label)
        .cursor(Cursor::Pointer)
        .on_press(move || {
            store.open_dialog(DialogKind::Reminder {
                reminder_id: Some(rem_id.clone()),
                default_date: None,
            });
        })
        .w_full()
        .min_h(px(214.0))
        .relative()
        .overflow_hidden()
        .rounded(px(radius::PANEL))
        .bg(move || theme.get().palette().base)
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            image(move || store.active_scene.get().data_uri())
                .absolute()
                .inset(px(1.0))
                .rounded(px(radius::PANEL - 1.0))
                .object_fit(ResizeMode::Cover)
                .pointer_events(PointerEvents::None),
        )
        .child(
            view()
                .absolute()
                .inset(px(1.0))
                .rounded(px(radius::PANEL - 1.0))
                .pointer_events(PointerEvents::None)
                .bg(move || {
                    let p = theme.get().palette();
                    p.panel.opacity(if p.is_dark { 0.80 } else { 0.64 })
                }),
        )
        .child(
            view()
                .relative()
                .w_full()
                .p(px(20.0))
                .gap(px(8.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(kind_icon, 17.0, move || theme.get().palette().ink))
                        .child(
                            text("Next up")
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(view().flex_1())
                        .child(icon(IconKind::ArrowUpRight, 17.0, move || {
                            theme.get().palette().ink
                        })),
                )
                .child(
                    text(move || {
                        let now = store.now_ms.get();
                        time_to_reminder(&rem_count, &day_count, now, true)
                    })
                    .mt(px(10.0))
                    .text_size(px(36.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(title)
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        let today = store.today.get();
                        let h24 = store.settings.with(|s| s.h24);
                        let day_part = if day_iso == today {
                            "Today".to_owned()
                        } else {
                            format_short_date(&day_iso)
                        };
                        if is_annual {
                            day_part
                        } else {
                            format!(
                                "{day_part} at {}",
                                format_time_of_day(parse_hm(&time_hm), h24)
                            )
                        }
                    })
                    .text_size(px(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme.get().palette().text),
                ),
        )
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(px(radius::PANEL))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .pointer_events(PointerEvents::None),
        )
}

fn render_mini_calendar(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    panel_card(theme)
        .w_full()
        .p(px(16.0))
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    text(move || format_month_year(&store.reminders_cal_month.get()))
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(view().flex_1())
                .child(icon_button(
                    theme,
                    IconKind::ChevronLeft,
                    16.0,
                    "Previous month",
                    false,
                    move || {
                        let cur = store.reminders_cal_month.get_untracked();
                        store.reminders_cal_month.set(shift_month_iso(&cur, -1));
                    },
                ))
                .child(icon_button(
                    theme,
                    IconKind::ChevronRight,
                    16.0,
                    "Next month",
                    false,
                    move || {
                        let cur = store.reminders_cal_month.get_untracked();
                        store.reminders_cal_month.set(shift_month_iso(&cur, 1));
                    },
                )),
        )
        .child(dynamic(move || {
            let month_anchor = store.reminders_cal_month.get();
            let today = store.today.get();
            let picked = store.reminders_date_filter.get();
            let reminders = store.reminders.get();
            let tasks = store.tasks.get();

            let start = monday_of_iso(&month_anchor);
            let last_iso = parse_iso_date(&month_anchor).map_or_else(
                || month_anchor.clone(),
                |d| {
                    let max_d = days_in_month(d.year, d.month);
                    CivilDate::try_new(d.year, d.month, max_d)
                        .map_or_else(|_| month_anchor.clone(), format_iso_date)
                },
            );
            let span = (day_diff_iso(&last_iso, &start) + 1).max(7);
            let weeks = ((span + 6) / 7) as usize;
            let visible = days_from_iso(&start, weeks * 7);
            let month_prefix = &month_anchor[..7.min(month_anchor.len())];

            // Weekday header row
            let mut head = view().w_full().flex_row().mb(px(4.0));
            for wd in ["M", "T", "W", "T", "F", "S", "S"] {
                head = head.child(
                    view().flex_1().items_center().child(
                        text(wd)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().muted),
                    ),
                );
            }

            let mut grid = view().w_full().gap(px(3.0)).child(head);
            for week_slice in visible.chunks(7) {
                let mut row = view().w_full().flex_row().gap(px(2.0));
                for d in week_slice {
                    let day_rems = reminders_for_day(&reminders, &tasks, d);
                    let mut seen_tones: Vec<ProjectTone> = Vec::new();
                    for r in &day_rems {
                        let t = r.kind.tone();
                        if !seen_tones.contains(&t) {
                            seen_tones.push(t);
                            if seen_tones.len() == 3 {
                                break;
                            }
                        }
                    }

                    let is_today = d == &today;
                    let is_picked = picked.as_deref() == Some(d.as_str());
                    let is_outside = !d.starts_with(month_prefix);
                    let day_num = day_of_month(d).to_string();
                    let click_day = d.clone();
                    let label = format!("{}, {} reminders", format_long_date(d), day_rems.len());

                    let mut dots = view()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .h(px(5.0));
                    for tone in seen_tones {
                        dots = dots.child(view().w(px(4.0)).h(px(4.0)).rounded(px(2.0)).bg(
                            move || {
                                let p = theme.get().palette();
                                if is_picked { p.on } else { tone.tone() }
                            },
                        ));
                    }

                    row = row.child(
                        button()
                            .accessibility_label(label)
                            .selected(is_picked)
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                let cur = store.reminders_date_filter.get_untracked();
                                if cur.as_deref() == Some(click_day.as_str()) {
                                    store.reminders_date_filter.set(None);
                                } else {
                                    store.reminders_date_filter.set(Some(click_day.clone()));
                                    store
                                        .reminders_cal_month
                                        .set(format!("{}-01", &click_day[..7]));
                                    store.reminders_tab.set(RemindersTab::Upcoming);
                                }
                            })
                            .flex_1()
                            .min_h(px(36.0))
                            .py(px(3.0))
                            .items_center()
                            .justify_center()
                            .gap(px(2.0))
                            .rounded(px(9.0))
                            .bg(move || {
                                let p = theme.get().palette();
                                if is_picked {
                                    p.accent
                                } else if is_today {
                                    p.tint
                                } else {
                                    p.panel.opacity(0.0)
                                }
                            })
                            .hover(move |s| {
                                s.border_1()
                                    .border_color(move || theme.get().palette().accent)
                            })
                            .child(
                                text(day_num)
                                    .text_size(px(12.5))
                                    .font_weight(if is_today || is_picked {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .tabular_nums()
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_picked {
                                            p.on
                                        } else if is_today {
                                            p.accent
                                        } else if is_outside {
                                            p.muted
                                        } else {
                                            p.ink
                                        }
                                    }),
                            )
                            .child(dots),
                    );
                }
                grid = grid.child(row);
            }
            grid
        }))
        .child(
            view()
                .w_full()
                .pt(px(10.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .justify_between()
                .child(subtle_button(theme, None, "Today", true, move || {
                    let today = store.today.get_untracked();
                    store.reminders_cal_month.set(format!("{}-01", &today[..7]));
                    store.reminders_date_filter.set(Some(today));
                    store.reminders_tab.set(RemindersTab::Upcoming);
                }))
                .child(
                    button()
                        .accessibility_label("All dates")
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.reminders_date_filter.set(None))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(radius::CHIP))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .child(
                            text("All dates")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().muted),
                        ),
                ),
        )
}

/// Renders the Reminders workspace.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let expanded_id: Signal<Option<String>> = signal(None);

    let subtitle = text(move || {
        let now = store.now_ms.get();
        let today = store.today.get();
        let reminders = store.reminders.get();
        let tasks = store.tasks.get();
        let mut active = 0_usize;
        let mut next7 = 0_usize;
        for r in &reminders {
            if !reminder_is_done(r, &tasks) {
                active += 1;
                if let Some(d) = reminder_next_day(r, now) {
                    let diff = day_diff_iso(&d, &today);
                    if (0..=7).contains(&diff) {
                        next7 += 1;
                    }
                }
            }
        }
        format!("{active} active | {next7} in the next 7 days")
    })
    .text_size(px(14.0))
    .text_color(move || theme.get().palette().muted)
    .into_element();

    let header_actions = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(when(
            move || store.reminders.with(|list| !list.is_empty()),
            move || {
                subtle_button(
                    theme,
                    Some(IconKind::Trash2),
                    "Clear reminders",
                    false,
                    move || {
                        store.open_dialog(DialogKind::Confirm {
                            title: "Clear all reminders?".to_owned(),
                            message: "All preinstalled and custom reminders will be removed. You can undo right after."
                                .to_owned(),
                            ok_label: "Clear all reminders".to_owned(),
                            action: ConfirmAction::ClearReminders,
                        });
                    },
                )
            },
        ))
        .child(primary_button(
            theme,
            Some(IconKind::Plus),
            "New reminder",
            move || {
                let default_date = store.reminders_date_filter.get_untracked();
                store.open_dialog(DialogKind::Reminder {
                    reminder_id: None,
                    default_date,
                });
            },
        ));

    // Type filter chips row
    let type_filter_bar = {
        let mut row = view().flex_row().flex_wrap().items_center().gap(px(6.0));
        let all_sel = move || store.reminders_type_filter.get().is_none();
        row = row.child(
            button()
                .accessibility_label("All types")
                .selected(all_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.reminders_type_filter.set(None);
                    expanded_id.set(None);
                })
                .px(px(11.0))
                .py(px(6.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if all_sel() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if all_sel() { p.tint } else { p.panel }
                })
                .child(
                    text("All types")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if all_sel() { p.accent } else { p.text }
                        }),
                ),
        );

        for kind in ReminderType::all() {
            let is_sel = move || store.reminders_type_filter.get() == Some(kind);
            let tone = kind.tone();
            row = row.child(
                button()
                    .accessibility_label(kind.label())
                    .selected(is_sel)
                    .cursor(Cursor::Pointer)
                    .on_press(move || {
                        store.reminders_type_filter.set(Some(kind));
                        expanded_id.set(None);
                    })
                    .px(px(10.0))
                    .py(px(6.0))
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .rounded(px(radius::CHIP))
                    .border_1()
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_sel() { tone.tone() } else { p.line }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_sel() { tone.wash_for(&p) } else { p.panel }
                    })
                    .child(icon(kind.icon(), 13.0, move || {
                        let p = theme.get().palette();
                        if is_sel() { tone.deep_for(&p) } else { p.muted }
                    }))
                    .child(
                        text(kind.label())
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                let p = theme.get().palette();
                                if is_sel() { tone.deep_for(&p) } else { p.text }
                            }),
                    ),
            );
        }
        row
    };

    let tools_bar = view()
        .w_full()
        .gap(px(10.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(segmented_control(
                    theme,
                    vec![
                        (RemindersTab::Upcoming, "Upcoming"),
                        (RemindersTab::Completed, "Completed"),
                    ],
                    move || store.reminders_tab.get(),
                    move |tab| {
                        store.reminders_tab.set(tab);
                        expanded_id.set(None);
                    },
                )),
        )
        .child(type_filter_bar);

    let date_filter_chip = dynamic(move || {
        let Some(date_iso) = store.reminders_date_filter.get() else {
            return view().into_element();
        };
        view()
            .mt(px(12.0))
            .flex_row()
            .child(
                button()
                    .accessibility_label("Show all dates")
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.reminders_date_filter.set(None))
                    .px(px(10.0))
                    .py(px(5.0))
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(px(radius::CHIP))
                    .bg(move || theme.get().palette().tint)
                    .child(
                        text(format_short_date(&date_iso))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().accent),
                    )
                    .child(icon(IconKind::X, 13.0, move || {
                        theme.get().palette().accent
                    })),
            )
            .into_element()
    });

    // Main grouped reminders list (rebuilds at most once per minute for occurrence sorting,
    // never on 33ms/250ms sub-second ticks so button clicks are never swallowed).
    let minute_bucket = computed(move || store.now_ms.get() / 60_000);
    let list_body = dynamic(move || {
        let now = minute_bucket.get() * 60_000;
        let today = store.today.get();
        let tab = store.reminders_tab.get();
        let type_filter = store.reminders_type_filter.get();
        let date_filter = store.reminders_date_filter.get();
        let h24 = store.settings.with(|s| s.h24);
        let reminders = store.reminders.get();
        let tasks = store.tasks.get();
        let exp = expanded_id.get();

        let mut entries: Vec<(ReminderItem, String, i64, bool)> = Vec::new();
        for rem in reminders {
            let done = reminder_is_done(&rem, &tasks);
            let matches_tab = match tab {
                RemindersTab::Upcoming => !done,
                RemindersTab::Completed => done,
            };
            if !matches_tab {
                continue;
            }
            if let Some(tf) = type_filter
                && rem.kind != tf
            {
                continue;
            }
            let day_iso = if let Some(ref df) = date_filter {
                if day_on_or_after(&rem, df).as_deref() != Some(df.as_str()) {
                    continue;
                }
                df.clone()
            } else {
                reminder_next_day(&rem, now).unwrap_or_else(|| rem.date.clone())
            };
            let occ_ms = reminder_occurrence_ms(&rem, &day_iso);
            entries.push((rem, day_iso, occ_ms, done));
        }

        if tab == RemindersTab::Completed {
            entries.sort_by_key(|a| std::cmp::Reverse(a.2));
        } else {
            entries.sort_by_key(|x| x.2);
        }

        if entries.is_empty() {
            let empty_title = if let Some(ref df) = date_filter {
                format!("Nothing on {}", format_short_date(df))
            } else if tab == RemindersTab::Completed {
                "No completed reminders".to_owned()
            } else {
                "No matching reminders".to_owned()
            };
            let add_label = if let Some(ref df) = date_filter {
                format!("Add for {}", format_short_date(df))
            } else {
                "Add reminder".to_owned()
            };
            let df_clone = date_filter.clone();
            return panel_card(theme)
                .w_full()
                .mt(px(18.0))
                .pb(px(22.0))
                .items_center()
                .child(empty_state(theme, store.tickmark_style, empty_title, ""))
                .child(when(
                    move || tab == RemindersTab::Upcoming,
                    move || {
                        let d = df_clone.clone();
                        subtle_button(
                            theme,
                            Some(IconKind::Plus),
                            add_label.clone(),
                            false,
                            move || {
                                store.open_dialog(DialogKind::Reminder {
                                    reminder_id: None,
                                    default_date: d.clone(),
                                });
                            },
                        )
                    },
                ))
                .into_element();
        }

        // Preserve insertion order of headings
        let mut group_order: Vec<String> = Vec::new();
        let mut seen_groups: BTreeSet<String> = BTreeSet::new();
        let mut keyed: Vec<(String, ReminderItem, String, bool)> = Vec::new();
        for (rem, d, _, done) in entries {
            let heading = if let Some(ref df) = date_filter {
                format_long_date(df)
            } else if tab == RemindersTab::Completed {
                "Completed".to_owned()
            } else {
                let diff = day_diff_iso(&d, &today);
                if diff < 0 {
                    "Earlier".to_owned()
                } else if diff == 0 {
                    "Today".to_owned()
                } else if diff == 1 {
                    "Tomorrow".to_owned()
                } else if diff <= 7 {
                    "Next 7 days".to_owned()
                } else {
                    "Later".to_owned()
                }
            };
            if seen_groups.insert(heading.clone()) {
                group_order.push(heading.clone());
            }
            keyed.push((heading, rem, d, done));
        }

        let mut stack = view().w_full().mt(px(18.0)).gap(px(22.0));
        for group_title in group_order {
            let group_items: Vec<&(String, ReminderItem, String, bool)> =
                keyed.iter().filter(|x| x.0 == group_title).collect();

            let mut panel = panel_card(theme).w_full().px(px(18.0));
            let total = group_items.len();

            for (idx, (_, rem, d, done)) in group_items.iter().enumerate() {
                let tone = rem.kind.tone();
                let name = reminder_display_title(rem, &tasks);
                let detail = reminder_detail(rem, d, h24);
                let kind_label = rem.kind.label();
                let notice_count = rem.rules.len().max(1);
                let is_expanded = exp.as_deref() == Some(rem.id.as_str());
                let recurring = rem.repeat.repeats();
                let rem_id_edit = rem.id.clone();
                let rem_id_notice = rem.id.clone();
                let rem_id_done = rem.id.clone();
                let rem_id_skip = rem.id.clone();
                let skip_day = d.clone();
                let rem_countdown = rem.clone();
                let day_countdown = d.clone();
                let is_done = *done;

                let date_label = {
                    let same_year = d.get(..4) == today.get(..4);
                    if same_year {
                        format!("{}, {}", weekday_short(d), format_short_date(d))
                    } else {
                        format!(
                            "{}, {}, {}",
                            weekday_short(d),
                            format_short_date(d),
                            d.get(..4).unwrap_or("")
                        )
                    }
                };

                let mut wrap = view().w_full();
                if idx + 1 < total {
                    wrap = wrap
                        .border_b_1()
                        .border_color(move || theme.get().palette().line);
                }

                let finish_control = if recurring && !is_done {
                    icon_button(
                        theme,
                        IconKind::SkipForward,
                        15.0,
                        format!("Skip this occurrence of {name}"),
                        false,
                        move || store.skip_reminder_occurrence(&rem_id_skip, &skip_day),
                    )
                    .into_element()
                } else {
                    checkbox_circle(
                        theme,
                        store.tickmark_style,
                        Some(tone),
                        move || is_done,
                        move || store.settings.with(|s| s.task_circle_solid_open),
                        move || store.settings.with(|s| s.task_circle_solid_done),
                        if is_done {
                            format!("Reopen {name}")
                        } else {
                            format!("Complete {name}")
                        },
                        move || store.toggle_reminder_done(&rem_id_done),
                    )
                    .into_element()
                };

                let line = view()
                    .w_full()
                    .min_h(px(78.0))
                    .py(px(14.0))
                    .flex_row()
                    .items_center()
                    .gap(px(14.0))
                    .child(
                        button()
                            .accessibility_label(format!("Edit {name}"))
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                store.open_dialog(DialogKind::Reminder {
                                    reminder_id: Some(rem_id_edit.clone()),
                                    default_date: None,
                                });
                            })
                            .flex_1()
                            .min_w(px(0.0))
                            .flex_row()
                            .items_center()
                            .gap(px(13.0))
                            .rounded(px(radius::CONTROL))
                            .focus_visible(move |s| {
                                s.outline(px(2.0))
                                    .outline_color(move || theme.get().palette().accent)
                            })
                            .child(
                                view()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .flex_shrink(0.0)
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(radius::BLOCK))
                                    .bg(move || tone.wash_for(&theme.get().palette()))
                                    .child(icon(rem.kind.icon(), 20.0, move || {
                                        tone.deep_for(&theme.get().palette())
                                    })),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .gap(px(3.0))
                                    .child(
                                        text(name.clone())
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if is_done { p.muted } else { p.ink }
                                            }),
                                    )
                                    .child(
                                        text(format!("{kind_label} / {detail}"))
                                            .text_size(px(12.5))
                                            .truncate()
                                            .text_color(move || theme.get().palette().muted),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .items_end()
                            .flex_shrink(0.0)
                            .gap(px(3.0))
                            .child(
                                text(move || {
                                    if is_done {
                                        "Completed".to_owned()
                                    } else {
                                        time_to_reminder(
                                            &rem_countdown,
                                            &day_countdown,
                                            store.now_ms.get(),
                                            false,
                                        )
                                    }
                                })
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_done { p.muted } else { tone.deep_for(&p) }
                                }),
                            )
                            .child(
                                text(date_label)
                                    .text_size(px(12.0))
                                    .text_color(move || theme.get().palette().muted),
                            ),
                    )
                    .child(
                        button()
                            .accessibility_label(format!(
                                "{notice_count} notification{} for {name}",
                                if notice_count == 1 { "" } else { "s" }
                            ))
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                expanded_id.update(|cur| {
                                    if cur.as_deref() == Some(rem_id_notice.as_str()) {
                                        *cur = None;
                                    } else {
                                        *cur = Some(rem_id_notice.clone());
                                    }
                                });
                            })
                            .min_h(px(32.0))
                            .px(px(8.0))
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .rounded(px(9.0))
                            .bg(move || {
                                let p = theme.get().palette();
                                if is_expanded {
                                    tone.wash_for(&p)
                                } else {
                                    p.panel.opacity(0.0)
                                }
                            })
                            .hover(move |s| s.bg(move || tone.wash_for(&theme.get().palette())))
                            .child(icon(IconKind::Bell, 14.0, move || {
                                let p = theme.get().palette();
                                if is_expanded {
                                    tone.deep_for(&p)
                                } else {
                                    p.muted
                                }
                            }))
                            .child(
                                text(notice_count.to_string())
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .tabular_nums()
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_expanded {
                                            tone.deep_for(&p)
                                        } else {
                                            p.muted
                                        }
                                    }),
                            )
                            .child(icon(
                                if is_expanded {
                                    IconKind::ChevronUp
                                } else {
                                    IconKind::ChevronDown
                                },
                                12.0,
                                move || theme.get().palette().muted,
                            )),
                    )
                    .child(finish_control);

                wrap = wrap.child(line);

                if is_expanded {
                    let mut notices: Vec<(i64, String)> = rem
                        .rules
                        .iter()
                        .map(|r| (reminder_alert_instant_ms(rem, d, r), r.label(rem.kind)))
                        .collect();
                    if let Some(snooze_ms) = rem.snooze_at_ms {
                        notices.push((snooze_ms, "Snoozed".to_owned()));
                    }
                    notices.sort_by_key(|(ms, _)| *ms);

                    let mut detail_box = view()
                        .w_full()
                        .mb(px(14.0))
                        .px(px(13.0))
                        .py(px(8.0))
                        .gap(px(6.0))
                        .rounded(px(radius::CONTROL))
                        .bg(move || theme.get().palette().well);

                    for (fire_ms, r_label) in notices {
                        let when_text = if fire_ms < now {
                            format!("Passed | {}", format_date_clock(fire_ms, h24))
                        } else {
                            format_date_clock(fire_ms, h24)
                        };
                        detail_box = detail_box.child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(IconKind::Bell, 13.0, move || {
                                    theme.get().palette().muted
                                }))
                                .child(
                                    text(r_label)
                                        .text_size(px(12.0))
                                        .text_color(move || theme.get().palette().text),
                                )
                                .child(view().flex_1())
                                .child(
                                    text(when_text)
                                        .text_size(px(12.0))
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().muted),
                                ),
                        );
                    }
                    wrap = wrap.child(detail_box);
                }

                panel = panel.child(wrap);
            }

            stack = stack.child(
                view()
                    .w_full()
                    .gap(px(10.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                text(group_title)
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink),
                            )
                            .child(count_pill(theme, total.to_string())),
                    )
                    .child(panel),
            );
        }
        stack.into_element()
    });

    // Right side column: Next Up Spotlight + Mini Monthly Calendar + Info Note
    let side_column = view()
        .w(px(330.0))
        .flex_shrink(0.0)
        .gap(px(18.0))
        .child(dynamic(move || {
            let now = store.now_ms.get();
            let reminders = store.reminders.get();
            let tasks = store.tasks.get();
            let mut next_up: Option<(i64, ReminderItem, String)> = None;
            for r in reminders {
                if reminder_is_done(&r, &tasks) {
                    continue;
                }
                if let Some(d) = reminder_next_day(&r, now) {
                    let occ = reminder_occurrence_ms(&r, &d);
                    if occ > now && next_up.as_ref().is_none_or(|(best, _, _)| occ < *best) {
                        next_up = Some((occ, r, d));
                    }
                }
            }
            if let Some((_, rem, d)) = next_up {
                let title = reminder_display_title(&rem, &tasks);
                render_next_up_spotlight(store, rem, d, title).into_element()
            } else {
                view().into_element()
            }
        }))
        .child(render_mini_calendar(store))
        .child(
            view()
                .px(px(4.0))
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(icon(IconKind::Info, 15.0, move || {
                    theme.get().palette().muted
                }))
                .child(
                    text("Keep the planner open and active to receive alerts.")
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(move || theme.get().palette().muted),
                ),
        );

    view()
        .w_full()
        .child(page_header(
            theme,
            "Reminders",
            Some(subtitle),
            header_actions,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_start()
                .gap(px(26.0))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(tools_bar)
                        .child(date_filter_chip)
                        .child(list_body),
                )
                .child(side_column),
        )
}
