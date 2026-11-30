//! Local-only Time Analytics, 24-Hour Peak Productivity Histogram, Project & Tag
//! Breakdown, and Portable Report Exports (`Markdown` / `CSV` / `JSON`).

use ecclesia_clocks::FocusTimer;
use ecclesia_time_core::{AnalyticsReport, export_entries_csv};
use nsh_core::prelude::*;

use crate::state::AppStore;
use crate::ui::{
    controls::{BadgeTone, ec_badge, ec_card, ec_pill_tab, ec_progress_bar},
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

/// Active format tab for the live local report export preview strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ExportFormat {
    Markdown,
    Csv,
    Json,
}

impl ExportFormat {
    const fn all() -> [Self; 3] {
        [Self::Markdown, Self::Csv, Self::Json]
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Csv => "CSV",
            Self::Json => "JSON",
        }
    }
}

/// Computes the live [`AnalyticsReport`] from reactive `AppStore` signals without
/// ever panicking on malformed entries.
fn compute_live_report(store: AppStore) -> Option<AnalyticsReport> {
    let logs = store.time_logs.get();
    let graph = store.task_graph.get();
    let today = store.today.get();
    AnalyticsReport::compute(&logs, Some(&graph), today).ok()
}

/// Formats local-only minor currency units (`cents`) as `$X.YY`.
fn format_usd_cents(cents: u64) -> String {
    let dollars = cents / 100;
    let rem = cents % 100;
    format!("${dollars}.{rem:02}")
}

/// Formats whole minutes as compact hours and minutes (`2h 45m` or `45m`).
fn format_hours_minutes(total_minutes: u64) -> String {
    let hours = total_minutes / 60;
    let mins = total_minutes % 60;
    if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else {
        format!("{mins}m")
    }
}

/// Local Time Analytics workspace screen.
pub(crate) fn analytics_view(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let export_format = signal(ExportFormat::Markdown);

    view()
        .w_full()
        .gap(px(24.0))
        .child(header_row(store))
        .child(kpi_strip(store))
        .child(peak_histogram_card(store))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(20.0))
                .items_start()
                .child(project_breakdown_card(store))
                .child(tag_breakdown_card(store)),
        )
        .child(export_preview_card(store, theme, export_format))
}

fn header_row(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Analytics")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Local-only focus telemetry, estimate calibration, and portable exports")
                        .text_size(crate::ui::fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("As of {}", store.today.get())
                }))
                .child(ec_badge(
                    theme,
                    BadgeTone::Accent,
                    move || match compute_live_report(store).and_then(|r| {
                        r.peak_hour()
                            .map(|h| (h, r.hourly_histogram[usize::from(h)]))
                    }) {
                        Some((hour, mins)) => format!(
                            "Peak {} UTC ({mins}m)",
                            crate::ui::format_clock_hm(hour, 0, store.use_24h_clock.get())
                        ),
                        None => "Peak —".to_owned(),
                    },
                )),
        )
}

fn kpi_strip(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    view()
        .flex_row()
        .flex_wrap()
        .gap(px(16.0))
        .child(kpi_tile(
            theme,
            IconKind::Clock,
            "Total Focused Minutes",
            move || {
                let mins =
                    compute_live_report(store).map_or(0, |report| report.total_logged_minutes);
                format!("{mins}m").into()
            },
            move || {
                compute_live_report(store).map_or_else(
                    || "0m today · 0m (7d)".into(),
                    |report| {
                        format!(
                            "{} total · {}m (7d)",
                            format_hours_minutes(report.total_logged_minutes),
                            report.weekly_total_minutes
                        )
                        .into()
                    },
                )
            },
        ))
        .child(kpi_tile(
            theme,
            IconKind::Target,
            "Estimate Accuracy",
            move || {
                let ratio = compute_live_report(store).and_then(|r| r.estimate_accuracy.ratio);
                match ratio {
                    Some(r) => format!("{:.0}%", r * 100.0).into(),
                    None => "—".into(),
                }
            },
            move || {
                compute_live_report(store).map_or_else(
                    || "No matched task estimates".into(),
                    |report| {
                        let acc = report.estimate_accuracy;
                        format!(
                            "{}m actual / {}m est",
                            acc.actual_minutes, acc.estimated_minutes
                        )
                        .into()
                    },
                )
            },
        ))
        .child(kpi_tile(
            theme,
            IconKind::BarChart,
            "Billable Total (Local)",
            move || {
                let cents = compute_live_report(store).map_or(0, |r| r.total_billable_cents);
                format_usd_cents(cents).into()
            },
            move || {
                let billable_entries = store.time_logs.with(|logs| {
                    logs.iter()
                        .filter(|entry| entry.billable_cents_per_hour.is_some())
                        .count()
                });
                format!("{billable_entries} billable entries · on-device").into()
            },
        ))
        .child(kpi_tile(
            theme,
            IconKind::Flame,
            "Active Focus Sessions",
            move || {
                let logged = store.focus_logs.with(Vec::len);
                let live = usize::from(store.focus_timer.with(FocusTimer::is_running));
                format!("{}", logged + live).into()
            },
            move || {
                let running = store.focus_timer.with(FocusTimer::is_running);
                let completed = store.focus_logs.with(Vec::len);
                let log_count = store.time_logs.with(Vec::len);
                if running {
                    format!("1 running · {completed} completed · {log_count} logs").into()
                } else {
                    format!("{completed} completed · {log_count} time logs").into()
                }
            },
        ))
}

fn kpi_tile(
    theme: Signal<ThemeId>,
    icon_kind: IconKind,
    title: &'static str,
    metric: impl Fn() -> SharedString + 'static,
    detail: impl Fn() -> SharedString + 'static,
) -> impl IntoElement {
    ec_card(theme)
        .flex_1()
        .min_w(px(200.0))
        .gap(px(10.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text(title)
                        .text_size(crate::ui::fpx(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                )
                .child(icon(icon_kind, 16.0, move || theme.get().palette().accent)),
        )
        .child(
            text(metric)
                .text_size(crate::ui::fpx(26.0))
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            text(detail)
                .text_size(crate::ui::fpx(12.0))
                .tabular_nums()
                .text_color(move || theme.get().palette().ink_55),
        )
}

fn peak_histogram_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let chart_width = 624.0_f32;
    let chart_height = 152.0_f32;

    ec_card(theme)
        .gap(px(16.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(3.0))
                        .child(
                            text("24-Hour Peak Productivity Histogram")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Focused minutes attributed per UTC hour (00..23)")
                                .text_size(crate::ui::fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let max_mins = compute_live_report(store)
                        .and_then(|r| r.hourly_histogram.into_iter().max())
                        .unwrap_or(0);
                    format!("Max hour: {max_mins}m")
                })),
        )
        .child(
            view()
                .p(px(14.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().paper)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(8.0))
                .child(
                    canvas(move || {
                        let p = theme.get().palette();
                        let histogram = compute_live_report(store)
                            .map_or([0_u32; 24], |report| report.hourly_histogram);
                        let peak_mins = histogram.into_iter().max().unwrap_or(0);

                        let pad_x = 12.0_f32;
                        let pad_top = 12.0_f32;
                        let base_y = chart_height - 10.0;
                        let plot_w = chart_width - pad_x * 2.0;
                        let plot_h = base_y - pad_top;
                        let slot_w = plot_w / 24.0;
                        let bar_w = (slot_w - 6.0).max(8.0);

                        let mut painter = Painter::new();

                        // Subtle horizontal reference lines at 33%, 66%, and 100%.
                        for step in [0.0_f32, 0.33, 0.66] {
                            let y = pad_top + plot_h * step;
                            painter = painter
                                .stroke_color(p.line)
                                .line_width(1.0)
                                .begin_path()
                                .move_to(pad_x, y)
                                .line_to(chart_width - pad_x, y)
                                .stroke();
                        }

                        // Baseline rule.
                        painter = painter
                            .stroke_color(p.ink_40)
                            .line_width(1.0)
                            .begin_path()
                            .move_to(pad_x, base_y)
                            .line_to(chart_width - pad_x, base_y)
                            .stroke();

                        // 24 crisp hourly bars (`00..23`) in theme `well` / `accent`.
                        for (hour, &mins) in histogram.iter().enumerate() {
                            let x = pad_x + (hour as f32) * slot_w + (slot_w - bar_w) * 0.5;
                            // Recessed full-height column track in theme `well`.
                            painter = painter
                                .fill_color(p.well)
                                .fill_rect(x, pad_top, bar_w, plot_h);

                            if mins > 0 && peak_mins > 0 {
                                let frac = (mins as f32 / peak_mins as f32).clamp(0.08, 1.0);
                                let bar_h = (plot_h * frac).max(6.0);
                                let y = base_y - bar_h;
                                let bar_color = if mins == peak_mins {
                                    p.accent
                                } else {
                                    p.accent.opacity(0.78)
                                };
                                painter =
                                    painter.fill_color(bar_color).fill_rect(x, y, bar_w, bar_h);
                            }
                        }

                        painter
                    })
                    .w(px(chart_width))
                    .h(px(chart_height)),
                )
                .child(
                    view()
                        .w(px(chart_width))
                        .px(px(12.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .children((0..24_u8).step_by(3).map(move |hour| {
                            text(format!("{hour:02}"))
                                .text_size(crate::ui::fpx(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_55)
                        }))
                        .child(
                            text("23")
                                .text_size(crate::ui::fpx(11.0))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                ),
        )
}

fn project_breakdown_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .flex_1()
        .min_w(px(300.0))
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Project Breakdown")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let count = compute_live_report(store).map_or(0, |r| r.project_minutes.len());
                    format!("{count} projects")
                })),
        )
        .child(dynamic(move || {
            let graph = store.task_graph.get();
            let Some(report) = compute_live_report(store) else {
                return empty_breakdown_note(theme, "No project time logged yet.");
            };
            if report.project_minutes.is_empty() {
                return empty_breakdown_note(theme, "No project time logged yet.");
            }
            let total = report.total_logged_minutes.max(1);
            let mut rows: Vec<(String, u64)> = report
                .project_minutes
                .into_iter()
                .map(|(pid, mins)| {
                    let title = match pid {
                        Some(id) => graph
                            .project(id)
                            .map_or_else(|| format!("Project #{id}"), |proj| proj.title.clone()),
                        None => "Unassigned".to_owned(),
                    };
                    (title, mins)
                })
                .collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

            view()
                .gap(px(12.0))
                .children(rows.into_iter().map(move |(label, mins)| {
                    let frac = (mins as f32 / total as f32).clamp(0.0, 1.0);
                    let pct = (frac * 100.0).round() as u32;
                    view()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    text(label)
                                        .text_size(crate::ui::fpx(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!("{mins}m · {pct}%"))
                                        .text_size(crate::ui::fpx(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_progress_bar(theme, move || frac, BadgeTone::Accent))
                }))
        }))
}

fn tag_breakdown_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .flex_1()
        .min_w(px(300.0))
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Tag Breakdown")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let count = compute_live_report(store).map_or(0, |r| r.tag_minutes.len());
                    format!("{count} tags")
                })),
        )
        .child(dynamic(move || {
            let Some(report) = compute_live_report(store) else {
                return empty_breakdown_note(theme, "No tagged sessions recorded yet.");
            };
            if report.tag_minutes.is_empty() {
                return empty_breakdown_note(theme, "No tagged sessions recorded yet.");
            }
            let total: u64 = report.tag_minutes.values().copied().sum::<u64>().max(1);
            let mut rows: Vec<(String, u64)> = report.tag_minutes.into_iter().collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

            view()
                .gap(px(12.0))
                .children(rows.into_iter().map(move |(tag, mins)| {
                    let frac = (mins as f32 / total as f32).clamp(0.0, 1.0);
                    let pct = (frac * 100.0).round() as u32;
                    view()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    text(format!("#{tag}"))
                                        .text_size(crate::ui::fpx(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!("{mins}m · {pct}%"))
                                        .text_size(crate::ui::fpx(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_progress_bar(theme, move || frac, BadgeTone::Success))
                }))
        }))
}

fn empty_breakdown_note(theme: Signal<ThemeId>, message: &'static str) -> View {
    view()
        .p(px(14.0))
        .rounded(px(radius::WELL))
        .bg(move || theme.get().palette().well)
        .child(
            text(message)
                .text_size(crate::ui::fpx(13.0))
                .text_color(move || theme.get().palette().ink_55),
        )
}

fn export_preview_card(
    store: AppStore,
    theme: Signal<ThemeId>,
    export_format: Signal<ExportFormat>,
) -> impl IntoElement {
    let build_export = move || -> String {
        let logs = store.time_logs.get();
        let graph = store.task_graph.get();
        let today = store.today.get();
        let report = match AnalyticsReport::compute(&logs, Some(&graph), today) {
            Ok(report) => report,
            Err(err) => return format!("Analytics export unavailable: {err}"),
        };
        match export_format.get() {
            ExportFormat::Markdown => report.export_weekly_markdown(Some(&graph)),
            ExportFormat::Csv => export_entries_csv(&logs),
            ExportFormat::Json => report
                .export_json()
                .unwrap_or_else(|err| format!("{{\"error\": \"{err}\"}}")),
        }
    };

    ec_card(theme)
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(3.0))
                        .child(
                            text("Export Preview")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Generated purely in-memory with zero cloud upload")
                                .text_size(crate::ui::fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .children(ExportFormat::all().into_iter().map(move |fmt| {
                            ec_pill_tab(
                                theme,
                                fmt.label(),
                                move || export_format.get() == fmt,
                                move || export_format.set(fmt),
                            )
                        }))
                        .child(ec_badge(theme, BadgeTone::Neutral, move || {
                            format!("{} B", build_export().len())
                        })),
                ),
        )
        .child(
            view()
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .overflow_hidden()
                .child(
                    scroll().h(px(220.0)).child(
                        view().p(px(14.0)).child(
                            text(build_export)
                                .text_size(crate::ui::fpx(12.0))
                                .font_family("JetBrains Mono, Consolas, monospace")
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        ),
                    ),
                ),
        )
}
