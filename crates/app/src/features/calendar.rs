//! Calendar workspace screen: Week and Month 7-column schedule grids with
//! clickable date circles, colored reminder pills, scheduled time-block chips,
//! and per-day quick block creation.

use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{
    AppStore, CalendarMode, DialogKind, NavSection, add_days_iso, day_of_month, days_from_iso,
    format_long_date_with_year, format_month_year, format_short_date, format_time_of_day,
    monday_of_iso, parse_hm, parse_iso_date, reminder_display_title, reminders_for_day,
    week_days_iso, weekday_short,
};
use crate::ui::{
    controls::{
        icon_button, page_header, panel_card, primary_button, segmented_control, subtle_button,
    },
    icons::{IconKind, icon},
    theme::radius,
};

/// Shifts an ISO `YYYY-MM-DD` date by `delta_months` months (landing on day `01`).
fn shift_month_iso(iso: &str, delta_months: i32) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    let total = d.year * 12 + (i32::from(d.month) - 1) + delta_months;
    let y = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u8;
    format!("{y:04}-{m:02}-01")
}

/// Renders the v3 Calendar workspace screen.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let range_sub = text(move || {
        let day = store.selected_day.get();
        match store.calendar_mode.get() {
            CalendarMode::Week => {
                let start = monday_of_iso(&day);
                let dates = week_days_iso(&start);
                let end = dates.last().map_or(start.as_str(), String::as_str);
                let year = parse_iso_date(end).map_or(2026, |d| d.year);
                format!(
                    "{} - {}, {}",
                    format_short_date(&start),
                    format_short_date(end),
                    year
                )
            }
            CalendarMode::Month => format_month_year(&day),
        }
    })
    .text_size(px(13.0))
    .text_color(move || theme.get().palette().muted)
    .into_element();

    let new_task_btn = primary_button(theme, Some(IconKind::Plus), "New task", move || {
        store.open_dialog(DialogKind::Task {
            task_id: None,
            day: store.selected_day.get_untracked(),
            start_min: None,
            len_min: 30,
            schedule_mode: false,
        });
    });

    let step_calendar = move |dir: i32| {
        let cur = store.selected_day.get_untracked();
        let next = match store.calendar_mode.get_untracked() {
            CalendarMode::Week => add_days_iso(&cur, i64::from(dir) * 7),
            CalendarMode::Month => shift_month_iso(&cur, dir),
        };
        store.selected_day.set(next);
    };

    view()
        .w_full()
        .child(page_header(
            theme,
            "Calendar",
            Some(range_sub),
            new_task_btn,
        ))
        // Tools row: Week/Month segmented toggle + Today / Prev / Next
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .mb(px(18.0))
                .child(segmented_control(
                    theme,
                    vec![(CalendarMode::Week, "Week"), (CalendarMode::Month, "Month")],
                    move || store.calendar_mode.get(),
                    move |next| store.calendar_mode.set(next),
                ))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(subtle_button(theme, None, "Today", true, move || {
                            store.selected_day.set(store.today.get_untracked());
                        }))
                        .child(icon_button(
                            theme,
                            IconKind::ChevronLeft,
                            16.0,
                            "Previous",
                            true,
                            move || step_calendar(-1),
                        ))
                        .child(icon_button(
                            theme,
                            IconKind::ChevronRight,
                            16.0,
                            "Next",
                            true,
                            move || step_calendar(1),
                        )),
                ),
        )
        // 7-column calendar grid inside elevated panel
        .child(
            panel_card(theme)
                .w_full()
                .overflow_hidden()
                .child(dynamic(move || {
                    let day = store.selected_day.get();
                    let today = store.today.get();
                    let mode = store.calendar_mode.get();
                    let h24 = store.settings.with(|s| s.h24);
                    let tasks = store.tasks.get();
                    let reminders = store.reminders.get();

                    let dates = match mode {
                        CalendarMode::Week => week_days_iso(&monday_of_iso(&day)),
                        CalendarMode::Month => {
                            let first = if day.len() >= 7 {
                                format!("{}-01", &day[..7])
                            } else {
                                day.clone()
                            };
                            let start = monday_of_iso(&first);
                            days_from_iso(&start, 42)
                        }
                    };
                    let active_month = day.get(5..7).unwrap_or("");

                    // Weekday header row
                    let mut col_header = view().w_full().flex_row().items_center();
                    for d in dates.iter().take(7) {
                        col_header = col_header.child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .py(px(12.0))
                                .items_center()
                                .justify_center()
                                .child(
                                    text(weekday_short(d))
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().muted),
                                ),
                        );
                    }

                    let mut grid = view().w_full().child(col_header);

                    for week_slice in dates.chunks(7) {
                        let mut row = view()
                            .w_full()
                            .flex_row()
                            .items_stretch()
                            .border_t_1()
                            .border_color(move || theme.get().palette().line);

                        for (col_idx, cell_day) in week_slice.iter().enumerate() {
                            let is_today = cell_day == &today;
                            let is_faded = mode == CalendarMode::Month
                                && cell_day.get(5..7).unwrap_or("") != active_month;
                            let cell_rems = reminders_for_day(&reminders, &tasks, cell_day);
                            let mut cell_planned: Vec<_> = tasks
                                .iter()
                                .filter(|t| t.day == *cell_day && t.start_min.is_some())
                                .cloned()
                                .collect();
                            cell_planned.sort_by_key(|t| t.start_min.unwrap_or(1440));
                            let total_planned = cell_planned.len();
                            let max_blocks = match mode {
                                CalendarMode::Week => usize::MAX,
                                CalendarMode::Month => 2,
                            };

                            let mut cell = view()
                                .flex_1()
                                .min_w(px(0.0))
                                .min_h(px(if mode == CalendarMode::Week {
                                    420.0
                                } else {
                                    136.0
                                }))
                                .p(px(7.0))
                                .gap(px(5.0))
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if is_today {
                                        p.tint.opacity(0.32)
                                    } else {
                                        p.panel
                                    }
                                });

                            if col_idx > 0 {
                                cell = cell
                                    .border_l_1()
                                    .border_color(move || theme.get().palette().line);
                            }
                            if is_faded {
                                cell = cell.opacity(0.55);
                            }

                            // Cell top bar: date circle + quick add button
                            let jump_day = cell_day.clone();
                            let add_day = cell_day.clone();
                            let dom_str = day_of_month(cell_day).to_string();
                            let long_label = format_long_date_with_year(cell_day);

                            cell = cell.child(
                                view()
                                    .w_full()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        button()
                                            .accessibility_label(long_label.clone())
                                            .cursor(Cursor::Pointer)
                                            .on_press(move || {
                                                store.selected_day.set(jump_day.clone());
                                                store.nav.set(NavSection::Today);
                                            })
                                            .w(px(30.0))
                                            .h(px(30.0))
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(radius::PILL))
                                            .bg(move || {
                                                let p = theme.get().palette();
                                                if is_today {
                                                    p.accent
                                                } else {
                                                    p.panel.opacity(0.0)
                                                }
                                            })
                                            .hover(move |s| {
                                                s.bg(move || {
                                                    let p = theme.get().palette();
                                                    if is_today { p.accent } else { p.well }
                                                })
                                            })
                                            .child(
                                                text(dom_str)
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .tabular_nums()
                                                    .text_color(move || {
                                                        let p = theme.get().palette();
                                                        if is_today { p.on } else { p.ink }
                                                    }),
                                            ),
                                    )
                                    .child(icon_button(
                                        theme,
                                        IconKind::Plus,
                                        14.0,
                                        format!("Add on {long_label}"),
                                        false,
                                        move || {
                                            let slot = store.next_free_slot(&add_day, 45);
                                            store.open_dialog(DialogKind::Task {
                                                task_id: None,
                                                day: add_day.clone(),
                                                start_min: Some(slot),
                                                len_min: 45,
                                                schedule_mode: true,
                                            });
                                        },
                                    )),
                            );

                            // Colored reminder pills
                            for rem in cell_rems {
                                let rtone = rem.kind.tone();
                                let ricon = rem.kind.icon();
                                let rid = rem.id.clone();
                                let title = reminder_display_title(&rem, &tasks);
                                let label = if rem.kind.is_annual() {
                                    title.clone()
                                } else {
                                    format!(
                                        "{} {}",
                                        format_time_of_day(parse_hm(&rem.time_hm), h24),
                                        title
                                    )
                                };

                                cell = cell.child(
                                    button()
                                        .accessibility_label(format!("Edit reminder {title}"))
                                        .cursor(Cursor::Pointer)
                                        .on_press(move || {
                                            store.open_dialog(DialogKind::Reminder {
                                                reminder_id: Some(rid.clone()),
                                                default_date: None,
                                            });
                                        })
                                        .w_full()
                                        .px(px(7.0))
                                        .py(px(5.0))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(5.0))
                                        .rounded(px(7.0))
                                        .bg(move || rtone.wash_for(&theme.get().palette()))
                                        .border_l(px(2.5))
                                        .border_l_color(rtone.tone())
                                        .child(icon(ricon, 13.0, move || {
                                            rtone.deep_for(&theme.get().palette())
                                        }))
                                        .child(
                                            text(label)
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .truncate()
                                                .text_color(move || {
                                                    rtone.deep_for(&theme.get().palette())
                                                }),
                                        ),
                                );
                            }

                            // Scheduled task blocks
                            for task in cell_planned.into_iter().take(max_blocks) {
                                let proj = store.project_by_id(&task.project_id);
                                let ttone = proj.tone;
                                let time_str = format_time_of_day(task.start_min, h24);
                                let title_str = task.title.clone();
                                let edit_task = task.clone();

                                let mut title_el = text(title_str.clone())
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || ttone.deep_for(&theme.get().palette()));
                                if mode == CalendarMode::Month {
                                    title_el = title_el.truncate();
                                }

                                cell = cell.child(
                                    button()
                                        .accessibility_label(format!("Edit {title_str}"))
                                        .cursor(Cursor::Pointer)
                                        .on_press(move || {
                                            store.open_dialog(DialogKind::Task {
                                                task_id: Some(edit_task.id.clone()),
                                                day: edit_task.day.clone(),
                                                start_min: edit_task.start_min,
                                                len_min: edit_task.len_min,
                                                schedule_mode: false,
                                            });
                                        })
                                        .w_full()
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .items_start()
                                        .gap(px(2.0))
                                        .rounded(px(7.0))
                                        .bg(move || ttone.wash_for(&theme.get().palette()))
                                        .hover(move |s| {
                                            s.border_l(px(3.0)).border_l_color(ttone.tone())
                                        })
                                        .child(
                                            text(time_str)
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .tabular_nums()
                                                .text_color(move || {
                                                    ttone.deep_for(&theme.get().palette())
                                                }),
                                        )
                                        .child(title_el),
                                );
                            }

                            // Month overflow "+N more" link
                            if mode == CalendarMode::Month && total_planned > 2 {
                                let more_day = cell_day.clone();
                                let extra = total_planned - 2;
                                cell = cell.child(
                                    button()
                                        .accessibility_label(format!("Show {extra} more tasks"))
                                        .cursor(Cursor::Pointer)
                                        .on_press(move || {
                                            store.selected_day.set(more_day.clone());
                                            store.nav.set(NavSection::Today);
                                        })
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .child(
                                            text(format!("+{extra} more"))
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || theme.get().palette().muted),
                                        ),
                                );
                            }

                            row = row.child(cell);
                        }
                        grid = grid.child(row);
                    }
                    grid
                })),
        )
}
