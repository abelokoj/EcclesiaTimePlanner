//! Reports workspace screen: weekly time-logged summary with goal progress,
//! 7-day proportional bar chart, per-project horizontal meters, and CSV export.

use nsh_core::prelude::*;

use crate::state::{
    AppStore, add_days_iso, format_clock_ms, format_duration_min, format_short_date, monday_of_iso,
    week_days_iso, weekday_short,
};
use crate::ui::{
    controls::{icon_button, page_header, panel_card, subtle_button},
    icons::{IconKind, project_icon},
};

/// Renders the v3 Reports workspace screen.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let range_sub = text(move || {
        let mon = monday_of_iso(&store.selected_day.get());
        let dates = week_days_iso(&mon);
        let end = dates.last().map_or(mon.as_str(), String::as_str);
        format!("{} - {}", format_short_date(&mon), format_short_date(end))
    })
    .text_size(px(13.0))
    .text_color(move || theme.get().palette().muted)
    .into_element();

    let export_btn = subtle_button(
        theme,
        Some(IconKind::Download),
        "Export CSV",
        false,
        move || {
            let csv = store.export_week_csv();
            let row_count = csv.lines().count().saturating_sub(1);
            drop(set_clipboard_text(csv));
            store.notify(
                format!("Exported {row_count} weekly entries as CSV to clipboard"),
                false,
            );
        },
    );

    view()
        .w_full()
        .child(page_header(theme, "Reports", Some(range_sub), export_btn))
        // Tools row: Today + Previous/Next week stepper
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .mb(px(18.0))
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
                                let next = add_days_iso(&store.selected_day.get_untracked(), -7);
                                store.selected_day.set(next);
                            },
                        ))
                        .child(icon_button(
                            theme,
                            IconKind::ChevronRight,
                            16.0,
                            "Next week",
                            true,
                            move || {
                                let next = add_days_iso(&store.selected_day.get_untracked(), 7);
                                store.selected_day.set(next);
                            },
                        )),
                ),
        )
        // 2-column report tile grid
        .child(dynamic(move || {
            let selected = store.selected_day.get();
            let mon = monday_of_iso(&selected);
            let dates = week_days_iso(&mon);
            let logs = store.logs.get();
            let projects = store.projects.get();
            let goal_hours = store.settings.with(|s| s.weekly_goal_hours).max(1);

            let week_logs: Vec<_> = logs
                .iter()
                .filter(|l| dates.contains(&l.day))
                .cloned()
                .collect();
            let total_ms: i64 = week_logs.iter().map(|l| l.duration_ms.max(0)).sum();
            let goal_ms = i64::from(goal_hours) * 3_600_000;
            let pct = (((total_ms as f64) * 100.0) / (goal_ms as f64)).round() as u32;

            let day_totals: Vec<(String, i64)> = dates
                .iter()
                .map(|d| {
                    let sum: i64 = week_logs
                        .iter()
                        .filter(|l| &l.day == d)
                        .map(|l| l.duration_ms.max(0))
                        .sum();
                    (d.clone(), sum)
                })
                .collect();

            let max_ms: i64 = day_totals
                .iter()
                .map(|(_, ms)| *ms)
                .fold(3_600_000_i64, i64::max);

            // Panel 1: Time logged + 7-day vertical bar chart
            let mut chart_row = view()
                .w_full()
                .h(px(180.0))
                .mt(px(20.0))
                .mb(px(4.0))
                .flex_row()
                .items_end()
                .justify_between()
                .gap(px(6.0));

            for (d, ms) in day_totals {
                let mins = ((ms as f64) / 60_000.0).round() as u32;
                let bar_h = (((ms as f64) / (max_ms as f64)) * 110.0).max(2.0) as f32;
                let wd = weekday_short(&d);

                chart_row = chart_row.child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .items_center()
                        .justify_end()
                        .gap(px(7.0))
                        .child(
                            text(format_duration_min(mins))
                                .text_size(px(11.0))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(
                            view()
                                .w(percentage(0.65))
                                .h(px(bar_h))
                                .rounded(px(5.0))
                                .bg(move || theme.get().palette().accent),
                        )
                        .child(
                            text(wd)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().text),
                        ),
                );
            }

            let time_logged_card = panel_card(theme)
                .flex_1()
                .min_w(px(280.0))
                .p(px(24.0))
                .child(
                    text("Time logged")
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(format_clock_ms(total_ms, true))
                        .text_size(px(44.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .mt(px(10.0))
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(format!("{pct}% of {goal_hours}h weekly goal"))
                        .text_size(px(13.0))
                        .tabular_nums()
                        .mt(px(4.0))
                        .text_color(move || theme.get().palette().muted),
                )
                .child(chart_row);

            // Panel 2: By project horizontal meters
            let mut project_card = panel_card(theme)
                .flex_1()
                .min_w(px(280.0))
                .p(px(24.0))
                .child(
                    text("By project")
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .mb(px(6.0))
                        .text_color(move || theme.get().palette().ink),
                );

            let denom = total_ms.max(1) as f64;
            for proj in projects {
                let proj_ms: i64 = week_logs
                    .iter()
                    .filter(|l| l.project_id == proj.id)
                    .map(|l| l.duration_ms.max(0))
                    .sum();
                let mins = ((proj_ms as f64) / 60_000.0).round() as u32;
                let frac = ((proj_ms as f64) / denom).clamp(0.0, 1.0) as f32;
                let tone = proj.tone;

                project_card = project_card.child(
                    view()
                        .w_full()
                        .my(px(10.0))
                        .child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .gap(px(9.0))
                                .child(project_icon(&proj.icon, tone, 15.0))
                                .child(
                                    text(proj.title)
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(view().flex_1())
                                .child(
                                    text(format_duration_min(mins))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink),
                                ),
                        )
                        .child(
                            view()
                                .w_full()
                                .h(px(8.0))
                                .mt(px(8.0))
                                .rounded(px(10.0))
                                .overflow_hidden()
                                .bg(move || theme.get().palette().well)
                                .child(
                                    view()
                                        .h_full()
                                        .w(percentage(frac))
                                        .rounded(px(10.0))
                                        .bg(tone.tone()),
                                ),
                        ),
                );
            }

            project_card = project_card.child(
                text("Parallel sessions count separately.")
                    .text_size(px(13.0))
                    .mt(px(12.0))
                    .text_color(move || theme.get().palette().muted),
            );

            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_stretch()
                .gap(px(20.0))
                .child(time_logged_card)
                .child(project_card)
        }))
}
