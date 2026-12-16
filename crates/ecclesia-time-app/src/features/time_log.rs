//! Time Log workspace with concurrent live counters, chronological Entries list,
//! and interactive 9-column weekly Project x Mon-Sun Timesheet matrix.

use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{
    AppStore, DialogKind, LogTab, TimeLogItem, add_days_iso, day_of_month, format_clock_ms,
    format_short_date, format_time_of_day, monday_of_iso, week_days_iso, weekday_short,
};
use crate::ui::{
    controls::{
        count_pill, empty_state, icon_button, page_header, panel_card, primary_button,
        section_head, segmented_control, subtle_button,
    },
    icons::{IconKind, icon, project_icon},
    theme::radius,
};

fn format_sheet_hm(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let total_mins = ms / 60_000;
    let h = total_mins / 60;
    let m = total_mins % 60;
    format!("{h}:{m:02}")
}

/// Renders the Time Log workspace.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let subtitle = text(move || {
        let start = monday_of_iso(&store.selected_day.get());
        let end = add_days_iso(&start, 6);
        format!(
            "{} - {}",
            format_short_date(&start),
            format_short_date(&end)
        )
    })
    .text_size(px(14.0))
    .text_color(move || theme.get().palette().muted)
    .into_element();

    let header_actions = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(subtle_button(
            theme,
            Some(IconKind::Plus),
            "Entry",
            false,
            move || {
                store.open_dialog(DialogKind::TimeEntry {
                    log_id: None,
                    project_id: None,
                    day: None,
                });
            },
        ))
        .child(primary_button(
            theme,
            Some(IconKind::Play),
            "Track time",
            move || {
                store.open_dialog(DialogKind::TrackTime {
                    preselect_task_id: None,
                });
            },
        ));

    // Running counters panel
    let running_panel = panel_card(theme)
        .w_full()
        .p(px(20.0))
        .mb(px(24.0))
        .gap(px(6.0))
        .child(section_head(
            theme,
            "Running",
            Some(
                count_pill(theme, move || store.running.with(Vec::len).to_string()).into_element(),
            ),
            Some(
                when(
                    move || store.running.with(|list| list.len() > 1),
                    move || {
                        subtle_button(theme, None, "Stop all", true, move || {
                            store.stop_all_running_counters();
                        })
                    },
                )
                .into_element(),
            ),
        ))
        .child(dynamic(move || {
            let list = store.running.get();
            if list.is_empty() {
                return text("Start a counter for a task or enter a past session.")
                    .text_size(px(13.0))
                    .text_color(move || theme.get().palette().muted)
                    .pt(px(8.0))
                    .into_element();
            }

            let count = list.len();
            let mut col = view().w_full();
            for (idx, counter) in list.into_iter().enumerate() {
                let proj = store.project_by_id(&counter.project_id);
                let tid = counter.task_id.clone();
                let tid_pause = tid.clone();
                let tid_stop = tid.clone();
                let is_running = counter.is_running();
                let row_counter = counter.clone();

                let mut row = view()
                    .w_full()
                    .py(px(14.0))
                    .flex_row()
                    .items_center()
                    .gap(px(14.0));
                if idx + 1 < count {
                    row = row
                        .border_b_1()
                        .border_color(move || theme.get().palette().line);
                }

                row = row
                    .child(project_icon(&proj.icon, proj.tone, 20.0))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap(px(2.0))
                            .child(
                                text(counter.title.clone())
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .text_color(move || theme.get().palette().ink),
                            )
                            .child(
                                text(proj.title)
                                    .text_size(px(12.5))
                                    .text_color(move || theme.get().palette().muted),
                            ),
                    )
                    .child(
                        text(move || {
                            let now = store.now_ms.get();
                            format_clock_ms(row_counter.elapsed_ms(now), true)
                        })
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().green),
                    )
                    .child(icon_button(
                        theme,
                        if is_running {
                            IconKind::Pause
                        } else {
                            IconKind::Play
                        },
                        15.0,
                        if is_running { "Pause" } else { "Resume" },
                        true,
                        move || store.toggle_running_counter(&tid_pause),
                    ))
                    .child(icon_button(
                        theme,
                        IconKind::Square,
                        14.0,
                        "Stop and save",
                        true,
                        move || store.stop_running_counter(&tid_stop),
                    ));
                col = col.child(row);
            }
            col.into_element()
        }));

    // Tools row: Entries / Timesheet segmented toggle + Week stepper
    let tools_row = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(segmented_control(
            theme,
            vec![
                (LogTab::Entries, "Entries"),
                (LogTab::Timesheet, "Timesheet"),
            ],
            move || store.log_tab.get(),
            move |tab| store.log_tab.set(tab),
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
                    "Previous week",
                    true,
                    move || {
                        let cur = store.selected_day.get_untracked();
                        store.selected_day.set(add_days_iso(&cur, -7));
                    },
                ))
                .child(icon_button(
                    theme,
                    IconKind::ChevronRight,
                    16.0,
                    "Next week",
                    true,
                    move || {
                        let cur = store.selected_day.get_untracked();
                        store.selected_day.set(add_days_iso(&cur, 7));
                    },
                )),
        );

    // Weekly summary stat
    let week_stat = view()
        .w_full()
        .mt(px(20.0))
        .mb(px(12.0))
        .flex_row()
        .items_baseline()
        .gap(px(8.0))
        .child(
            text(move || {
                let start = monday_of_iso(&store.selected_day.get());
                let end = add_days_iso(&start, 6);
                let total_ms: i64 = store.logs.with(|logs| {
                    logs.iter()
                        .filter(|l| l.day >= start && l.day <= end)
                        .map(|l| l.duration_ms.max(0))
                        .sum()
                });
                format_clock_ms(total_ms, true)
            })
            .text_size(px(21.0))
            .font_weight(FontWeight::BOLD)
            .tabular_nums()
            .text_color(move || theme.get().palette().ink),
        )
        .child(
            text("logged this week")
                .text_size(px(13.5))
                .text_color(move || theme.get().palette().muted),
        );

    // Main tab content: Entries list or Timesheet matrix
    let body = dynamic(move || {
        let tab = store.log_tab.get();
        let start = monday_of_iso(&store.selected_day.get());
        let end = add_days_iso(&start, 6);
        let h24 = store.settings.with(|s| s.h24);
        let mut week_logs: Vec<TimeLogItem> = store.logs.with(|logs| {
            logs.iter()
                .filter(|l| l.day >= start && l.day <= end)
                .cloned()
                .collect()
        });
        week_logs.sort_by(|a, b| {
            b.day
                .cmp(&a.day)
                .then_with(|| b.start_min.cmp(&a.start_min))
        });

        match tab {
            LogTab::Entries => {
                if week_logs.is_empty() {
                    return panel_card(theme)
                        .w_full()
                        .child(empty_state(
                            theme,
                            store.tickmark_style,
                            "No time entries",
                            "Start a counter above or log a completed session.",
                        ))
                        .into_element();
                }

                let total_rows = week_logs.len();
                let mut list_box = panel_card(theme).w_full().px(px(20.0));
                for (idx, entry) in week_logs.into_iter().enumerate() {
                    let proj = store.project_by_id(&entry.project_id);
                    let log_id = entry.id.clone();
                    let meta = format!(
                        "{}, {}, {} | {}",
                        weekday_short(&entry.day),
                        format_short_date(&entry.day),
                        format_time_of_day(Some(entry.start_min), h24),
                        proj.title
                    );

                    let mut row = view()
                        .w_full()
                        .py(px(15.0))
                        .flex_row()
                        .items_center()
                        .gap(px(14.0));
                    if idx + 1 < total_rows {
                        row = row
                            .border_b_1()
                            .border_color(move || theme.get().palette().line);
                    }
                    row = row
                        .child(project_icon(&proj.icon, proj.tone, 20.0))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .gap(px(3.0))
                                .child(
                                    text(entry.title)
                                        .text_size(px(14.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .truncate()
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(meta)
                                        .text_size(px(12.5))
                                        .text_color(move || theme.get().palette().muted),
                                ),
                        )
                        .child(
                            text(format_clock_ms(entry.duration_ms, true))
                                .text_size(px(15.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(icon_button(
                            theme,
                            IconKind::Pencil,
                            15.0,
                            "Edit entry",
                            false,
                            move || {
                                store.open_dialog(DialogKind::TimeEntry {
                                    log_id: Some(log_id.clone()),
                                    project_id: None,
                                    day: None,
                                });
                            },
                        ));
                    list_box = list_box.child(row);
                }
                list_box.into_element()
            }
            LogTab::Timesheet => {
                let dates = week_days_iso(&start);
                let projects = store.projects.get();

                let sum_ms = |proj_id: Option<&str>, day_iso: Option<&str>| -> i64 {
                    week_logs
                        .iter()
                        .filter(|entry| {
                            proj_id.is_none_or(|p| entry.project_id == p)
                                && day_iso.is_none_or(|d| entry.day == d)
                        })
                        .map(|entry| entry.duration_ms.max(0))
                        .sum()
                };

                // Header row (9 columns)
                let mut header = view()
                    .w_full()
                    .min_h(px(46.0))
                    .px(px(14.0))
                    .flex_row()
                    .items_center()
                    .bg(move || theme.get().palette().well)
                    .border_b_1()
                    .border_color(move || theme.get().palette().line)
                    .child(
                        view().w(px(170.0)).flex_shrink(0.0).child(
                            text("Project")
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                    );
                for d in &dates {
                    header = header.child(
                        view().flex_1().items_center().child(
                            text(format!("{} {}", weekday_short(d), day_of_month(d)))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().muted),
                        ),
                    );
                }
                header = header.child(
                    view().w(px(72.0)).flex_shrink(0.0).items_center().child(
                        text("Week")
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                    ),
                );

                let mut matrix = panel_card(theme).w_full().overflow_hidden().child(header);

                // Project rows
                for proj in &projects {
                    let mut row = view()
                        .w_full()
                        .min_h(px(58.0))
                        .px(px(14.0))
                        .flex_row()
                        .items_center()
                        .border_b_1()
                        .border_color(move || theme.get().palette().line)
                        .child(
                            view()
                                .w(px(170.0))
                                .flex_shrink(0.0)
                                .flex_row()
                                .items_center()
                                .gap(px(9.0))
                                .child(project_icon(&proj.icon, proj.tone, 17.0))
                                .child(
                                    text(proj.title.clone())
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                ),
                        );

                    for d in &dates {
                        let cell_ms = sum_ms(Some(&proj.id), Some(d));
                        let cell_text = format_sheet_hm(cell_ms);
                        let pid = proj.id.clone();
                        let day_s = d.clone();
                        let label =
                            format!("Add time for {} on {}", proj.title, format_short_date(d));

                        let cell_btn = button()
                            .accessibility_label(label)
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                store.open_dialog(DialogKind::TimeEntry {
                                    log_id: None,
                                    project_id: Some(pid.clone()),
                                    day: Some(day_s.clone()),
                                });
                            })
                            .flex_1()
                            .min_h(px(38.0))
                            .mx(px(2.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(radius::CHIP))
                            .hover(move |s| s.bg(move || theme.get().palette().tint))
                            .focus_visible(move |s| {
                                s.outline(px(2.0))
                                    .outline_color(move || theme.get().palette().accent)
                            })
                            .child(if cell_text.is_empty() {
                                icon(IconKind::Plus, 14.0, move || theme.get().palette().muted)
                                    .into_element()
                            } else {
                                text(cell_text)
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink)
                                    .into_element()
                            });
                        row = row.child(cell_btn);
                    }

                    let proj_week = format_sheet_hm(sum_ms(Some(&proj.id), None));
                    row = row.child(
                        view().w(px(72.0)).flex_shrink(0.0).items_center().child(
                            text(if proj_week.is_empty() {
                                "0:00".to_owned()
                            } else {
                                proj_week
                            })
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        ),
                    );
                    matrix = matrix.child(row);
                }

                // Total bottom row
                let mut total_row = view()
                    .w_full()
                    .min_h(px(48.0))
                    .px(px(14.0))
                    .flex_row()
                    .items_center()
                    .bg(move || theme.get().palette().well)
                    .child(
                        view().w(px(170.0)).flex_shrink(0.0).child(
                            text("Total")
                                .text_size(px(13.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                    );
                for d in &dates {
                    let day_sum = format_sheet_hm(sum_ms(None, Some(d)));
                    total_row = total_row.child(
                        view().flex_1().items_center().child(
                            text(day_sum)
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        ),
                    );
                }
                let grand_total = format_sheet_hm(sum_ms(None, None));
                total_row = total_row.child(
                    view().w(px(72.0)).flex_shrink(0.0).items_center().child(
                        text(if grand_total.is_empty() {
                            "0:00".to_owned()
                        } else {
                            grand_total
                        })
                        .text_size(px(13.5))
                        .font_weight(FontWeight::BOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink),
                    ),
                );
                matrix = matrix.child(total_row);

                view()
                    .w_full()
                    .gap(px(10.0))
                    .child(matrix)
                    .child(
                        text("Select a cell to add time. Use Entries to edit an existing log.")
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().muted),
                    )
                    .into_element()
            }
        }
    });

    view()
        .w_full()
        .child(page_header(
            theme,
            "Time log",
            Some(subtitle),
            header_actions,
        ))
        .child(running_panel)
        .child(tools_row)
        .child(week_stat)
        .child(body)
}
