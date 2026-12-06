//! Local-only Time Analytics, Local-Timezone Attribution, Date-Range & Billable Filters,
//! 24-Hour Peak Productivity Histogram, 365-Day Activity Heatmap (52×7), Focus Quality KPI,
//! Project & Tag Breakdown, and Real Clipboard/File Report Exports (`Markdown` / `CSV` / `JSON` / `HTML Timesheet`).

use ecclesia_clocks::FocusTimer;
use ecclesia_temporal::{AbsoluteInstant, format_utc_offset};
use ecclesia_time_core::{
    AnalyticsFilter, AnalyticsReport, BillingContext, DateRangePreset, NaiveDay, TimeLogEntry,
    export_entries_csv, export_timesheet_html,
};
use nsh_core::file_dialog::{FileFilter, SaveDialog};
use nsh_core::prelude::*;

use crate::state::{AppStore, local_tz_offset_minutes};
use crate::ui::{
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_pill_tab, ec_progress_bar},
    fpx,
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

/// Active format tab for the live local report export preview & save/copy actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ExportFormat {
    Markdown,
    Csv,
    Json,
    HtmlTimesheet,
}

impl ExportFormat {
    const fn all() -> [Self; 4] {
        [Self::Markdown, Self::Csv, Self::Json, Self::HtmlTimesheet]
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Csv => "CSV",
            Self::Json => "JSON",
            Self::HtmlTimesheet => "HTML Timesheet",
        }
    }

    const fn default_filename(self) -> &'static str {
        match self {
            Self::Markdown => "ecclesia-analytics.md",
            Self::Csv => "ecclesia-time-logs.csv",
            Self::Json => "ecclesia-analytics.json",
            Self::HtmlTimesheet => "ecclesia-timesheet.html",
        }
    }

    fn file_filter(self) -> FileFilter {
        match self {
            Self::Markdown => FileFilter::new("Markdown", ["md", "markdown"]),
            Self::Csv => FileFilter::new("CSV Spreadsheet", ["csv"]),
            Self::Json => FileFilter::new("JSON", ["json"]),
            Self::HtmlTimesheet => FileFilter::new("HTML Timesheet", ["html", "htm"]),
        }
    }
}

/// Date-range filter presets exposed on the Analytics toolbar.
const ANALYTICS_RANGES: [DateRangePreset; 6] = [
    DateRangePreset::Today,
    DateRangePreset::ThisWeek,
    DateRangePreset::LastWeek,
    DateRangePreset::ThisMonth,
    DateRangePreset::ThisQuarter,
    DateRangePreset::AllTime,
];

/// Computes the live local-timezone [`AnalyticsReport`] for the selected date range & filter.
fn compute_live_report(
    store: AppStore,
    range: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> Option<AnalyticsReport> {
    let logs = store.time_logs.get();
    let graph = store.task_graph.get();
    let today = store.today.get();
    let tz_offset = local_tz_offset_minutes(store.clock_now.get());
    let filter = AnalyticsFilter {
        billable_only: billable_only.get(),
        ..AnalyticsFilter::default()
    };
    AnalyticsReport::compute_with_filter(
        &logs,
        Some(&graph),
        today,
        tz_offset,
        range.get(),
        &filter,
    )
    .ok()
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
    let range_preset = signal(DateRangePreset::AllTime);
    let billable_only = signal(false);
    let export_status: Signal<Option<String>> = signal(None);

    view()
        .w_full()
        .gap(px(24.0))
        .child(header_row(store, range_preset, billable_only))
        .child(filter_toolbar(theme, range_preset, billable_only))
        .child(kpi_strip(store, range_preset, billable_only))
        .child(heatmap_365_card(store, range_preset, billable_only))
        .child(peak_histogram_card(store, range_preset, billable_only))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(20.0))
                .items_start()
                .child(project_breakdown_card(store, range_preset, billable_only))
                .child(tag_breakdown_card(store, range_preset, billable_only)),
        )
        .child(export_preview_card(
            store,
            theme,
            export_format,
            range_preset,
            billable_only,
            export_status,
        ))
}

fn header_row(
    store: AppStore,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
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
                        .text_size(fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Local-timezone focus telemetry, 365-day activity heatmap, focus quality, and portable exports")
                        .text_size(fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let tz_offset = local_tz_offset_minutes(store.clock_now.get());
                    format!(
                        "As of {} · {}",
                        store.today.get(),
                        format_utc_offset(tz_offset * 60)
                    )
                }))
                .child(ec_badge(
                    theme,
                    BadgeTone::Accent,
                    move || match compute_live_report(store, range_preset, billable_only).and_then(
                        |r| {
                            r.peak_hour()
                                .map(|h| (h, r.hourly_histogram[usize::from(h)]))
                        },
                    ) {
                        Some((hour, mins)) => format!(
                            "Peak {} Local ({mins}m)",
                            crate::ui::format_clock_hm(hour, 0, store.use_24h_clock.get())
                        ),
                        None => "Peak —".to_owned(),
                    },
                )),
        )
}

fn filter_toolbar(
    theme: Signal<ThemeId>,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
    ec_card(theme)
        .w_full()
        .py(px(12.0))
        .px(px(16.0))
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
                    text("Range:")
                        .text_size(fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .children(ANALYTICS_RANGES.into_iter().map(move |preset| {
                    ec_pill_tab(
                        theme,
                        preset.label(),
                        move || range_preset.get() == preset,
                        move || range_preset.set(preset),
                    )
                })),
        )
        .child(ec_pill_tab(
            theme,
            "Billable Only",
            move || billable_only.get(),
            move || billable_only.update(|b| *b = !*b),
        ))
}

fn kpi_strip(
    store: AppStore,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
    let theme = store.theme;

    view()
        .w_full()
        .p(px(16.0))
        .rounded(px(16.0))
        .bg(move || theme.get().palette().hero_bg)
        .border_1()
        .border_color(move || theme.get().palette().hero_line)
        .flex_row()
        .flex_wrap()
        .gap(px(12.0))
        .child(kpi_tile(
            theme,
            IconKind::Clock,
            "Total Focused Minutes",
            move || {
                let mins = compute_live_report(store, range_preset, billable_only)
                    .map_or(0, |report| report.total_logged_minutes);
                format!("{mins}m").into()
            },
            move || {
                compute_live_report(store, range_preset, billable_only).map_or_else(
                    || "0m today · 0m (7d)".into(),
                    |report| {
                        format!(
                            "{} in {} · {}m (7d)",
                            format_hours_minutes(report.range_total_minutes),
                            range_preset.get().label(),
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
                let ratio = compute_live_report(store, range_preset, billable_only)
                    .and_then(|r| r.estimate_accuracy.ratio);
                match ratio {
                    Some(r) => format!("{:.0}%", r * 100.0).into(),
                    None => "—".into(),
                }
            },
            move || {
                compute_live_report(store, range_preset, billable_only).map_or_else(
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
                let cur = store.currency.get();
                let cents = compute_live_report(store, range_preset, billable_only)
                    .map_or(0, |r| r.total_billable_cents);
                cur.format_minor(i64::try_from(cents).unwrap_or(i64::MAX))
                    .into()
            },
            move || {
                compute_live_report(store, range_preset, billable_only).map_or_else(
                    || "0m billable · on-device".into(),
                    |report| {
                        format!(
                            "{}m billable · {}m non-billable",
                            report.billable_minutes, report.non_billable_minutes
                        )
                        .into()
                    },
                )
            },
        ))
        .child(kpi_tile(
            theme,
            IconKind::Shield,
            "Focus Quality",
            move || {
                let score = compute_live_report(store, range_preset, billable_only)
                    .map_or(0, |r| r.focus_quality.score_0_100);
                format!("{score} / 100").into()
            },
            move || {
                compute_live_report(store, range_preset, billable_only).map_or_else(
                    || "No sessions in range".into(),
                    |r| {
                        let fq = r.focus_quality;
                        let pace = if fq.burnout_warning {
                            "Burnout warning"
                        } else {
                            "Healthy pace"
                        };
                        format!("{:.0}% deep work · {pace}", fq.deep_work_ratio * 100.0).into()
                    },
                )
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
    view()
        .flex_1()
        .min_w(px(180.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(move || theme.get().palette().hero_surface)
        .border_1()
        .border_color(move || theme.get().palette().hero_line)
        .gap(px(8.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text(title)
                        .text_size(fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().hero_ink_70),
                )
                .child(icon(icon_kind, 15.0, move || {
                    theme.get().palette().highlight
                })),
        )
        .child(
            text(metric)
                .text_size(fpx(24.0))
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().hero_ink),
        )
        .child(
            text(detail)
                .text_size(fpx(11.5))
                .tabular_nums()
                .text_color(move || theme.get().palette().hero_ink_70),
        )
}

fn heatmap_365_card(
    store: AppStore,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
    let theme = store.theme;
    // 53 week columns × 7 weekday rows (365 chronological days).
    let cols = 53_usize;
    let rows = 7_usize;
    let cell = 10.0_f32;
    let gap = 3.0_f32;
    let pad = 6.0_f32;
    let grid_w = pad * 2.0 + (cols as f32) * (cell + gap) - gap;
    let grid_h = pad * 2.0 + (rows as f32) * (cell + gap) - gap;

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
                            text("365-Day Activity Heatmap")
                                .text_size(fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Local-timezone daily focus intensity across the past 52 weeks")
                                .text_size(fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Success, move || {
                    let active_days = compute_live_report(store, range_preset, billable_only)
                        .map_or(0, |r| {
                            r.heatmap_365.iter().filter(|d| d.total_minutes > 0).count()
                        });
                    format!("{active_days} / 365 active days")
                })),
        )
        .child(
            view()
                .p(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().paper)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(10.0))
                .child(
                    canvas(move || {
                        let p = theme.get().palette();
                        let days = compute_live_report(store, range_preset, billable_only)
                            .map(|r| r.heatmap_365)
                            .unwrap_or_default();
                        let max_mins = days
                            .iter()
                            .map(|d| d.total_minutes)
                            .max()
                            .unwrap_or(0)
                            .max(1);

                        let mut painter = Painter::new();
                        for (idx, cell_day) in days.iter().enumerate() {
                            let col = idx / 7;
                            let row = idx % 7;
                            if col >= cols {
                                break;
                            }
                            let x = pad + (col as f32) * (cell + gap);
                            let y = pad + (row as f32) * (cell + gap);
                            let fill = if cell_day.total_minutes == 0 {
                                p.well
                            } else {
                                let ratio = cell_day.total_minutes as f32 / max_mins as f32;
                                if ratio >= 0.75 {
                                    p.accent
                                } else if ratio >= 0.50 {
                                    p.accent.opacity(0.75)
                                } else if ratio >= 0.25 {
                                    p.accent.opacity(0.48)
                                } else {
                                    p.accent.opacity(0.28)
                                }
                            };
                            painter = painter.fill_color(fill).fill_rect(x, y, cell, cell);
                        }
                        painter
                    })
                    .w(px(grid_w))
                    .h(px(grid_h)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            text("52 weeks × 7 days · local calendar dates")
                                .text_size(fpx(11.5))
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    text("Less")
                                        .text_size(fpx(11.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                                .children([0.0_f32, 0.28, 0.48, 0.75, 1.0].into_iter().map(
                                    move |alpha| {
                                        view().size(px(10.0)).rounded(px(2.0)).bg(move || {
                                            let p = theme.get().palette();
                                            if alpha <= 0.0 {
                                                p.well
                                            } else {
                                                p.accent.opacity(alpha)
                                            }
                                        })
                                    },
                                ))
                                .child(
                                    text("More")
                                        .text_size(fpx(11.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        ),
                ),
        )
}

fn peak_histogram_card(
    store: AppStore,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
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
                                .text_size(fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                if store.use_24h_clock.get() {
                                    "Focused minutes attributed per local hour (00..23)"
                                } else {
                                    "Focused minutes attributed per local hour (12 AM..11 PM)"
                                }
                            })
                            .text_size(fpx(12.5))
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let max_mins = compute_live_report(store, range_preset, billable_only)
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
                        let histogram = compute_live_report(store, range_preset, billable_only)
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

                        painter = painter
                            .stroke_color(p.ink_40)
                            .line_width(1.0)
                            .begin_path()
                            .move_to(pad_x, base_y)
                            .line_to(chart_width - pad_x, base_y)
                            .stroke();

                        for (hour, &mins) in histogram.iter().enumerate() {
                            let x = pad_x + (hour as f32) * slot_w + (slot_w - bar_w) * 0.5;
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
                            text(move || {
                                crate::ui::format_hour_short(hour, store.use_24h_clock.get())
                            })
                            .text_size(fpx(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55)
                        }))
                        .child(
                            text(move || {
                                crate::ui::format_hour_short(23, store.use_24h_clock.get())
                            })
                            .text_size(fpx(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                ),
        )
}

fn project_breakdown_card(
    store: AppStore,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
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
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let count = compute_live_report(store, range_preset, billable_only)
                        .map_or(0, |r| r.project_minutes.len());
                    format!("{count} projects")
                })),
        )
        .child(dynamic(move || {
            let graph = store.task_graph.get();
            let Some(report) = compute_live_report(store, range_preset, billable_only) else {
                return empty_breakdown_note(theme, "No project time logged yet.");
            };
            if report.project_minutes.is_empty() {
                return empty_breakdown_note(theme, "No project time logged in this range.");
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
                                        .text_size(fpx(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!("{mins}m · {pct}%"))
                                        .text_size(fpx(12.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_progress_bar(theme, move || frac, BadgeTone::Accent))
                }))
        }))
}

fn tag_breakdown_card(
    store: AppStore,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
) -> impl IntoElement {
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
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let count = compute_live_report(store, range_preset, billable_only)
                        .map_or(0, |r| r.tag_minutes.len());
                    format!("{count} tags")
                })),
        )
        .child(dynamic(move || {
            let Some(report) = compute_live_report(store, range_preset, billable_only) else {
                return empty_breakdown_note(theme, "No tagged sessions recorded yet.");
            };
            if report.tag_minutes.is_empty() {
                return empty_breakdown_note(theme, "No tagged sessions in this range.");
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
                                        .text_size(fpx(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!("{mins}m · {pct}%"))
                                        .text_size(fpx(12.0))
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
                .text_size(fpx(13.0))
                .text_color(move || theme.get().palette().ink_55),
        )
}

fn export_preview_card(
    store: AppStore,
    theme: Signal<ThemeId>,
    export_format: Signal<ExportFormat>,
    range_preset: Signal<DateRangePreset>,
    billable_only: Signal<bool>,
    export_status: Signal<Option<String>>,
) -> impl IntoElement {
    let build_export = move || -> String {
        let logs = store.time_logs.get();
        let graph = store.task_graph.get();
        let today = store.today.get();
        let tz_offset = local_tz_offset_minutes(store.clock_now.get());
        let filter = AnalyticsFilter {
            billable_only: billable_only.get(),
            ..AnalyticsFilter::default()
        };
        let active_range = range_preset.get();
        let report = match AnalyticsReport::compute_with_filter(
            &logs,
            Some(&graph),
            today,
            tz_offset,
            active_range,
            &filter,
        ) {
            Ok(report) => report,
            Err(err) => return format!("Analytics export unavailable: {err}"),
        };
        let tz_offset_ms = i64::from(tz_offset).saturating_mul(60_000);
        let filtered_logs = || -> Vec<TimeLogEntry> {
            logs.iter()
                .filter(|entry| {
                    let resolved_project = entry.project_id.or_else(|| {
                        entry
                            .task_id
                            .and_then(|tid| graph.task(tid))
                            .and_then(|t| t.project_id)
                    });
                    if !filter.matches(entry, resolved_project) {
                        return false;
                    }
                    let shifted = entry.start_utc_ms.saturating_add(tz_offset_ms);
                    let local_day =
                        NaiveDay::from_utc_instant(AbsoluteInstant::from_utc_ms(shifted));
                    active_range.contains(local_day, today)
                })
                .cloned()
                .collect()
        };
        match export_format.get() {
            ExportFormat::Markdown => {
                report.export_weekly_markdown_with_clock(Some(&graph), store.use_24h_clock.get())
            }
            ExportFormat::Csv => export_entries_csv(&filtered_logs()),
            ExportFormat::Json => report
                .export_json()
                .unwrap_or_else(|err| format!("{{\"error\": \"{err}\"}}")),
            ExportFormat::HtmlTimesheet => {
                let matching_logs = filtered_logs();
                let exps: Vec<_> = store.expenses.with(|list| {
                    list.iter()
                        .filter(|e| {
                            (!filter.billable_only || e.billable)
                                && active_range.contains(e.day, today)
                        })
                        .cloned()
                        .collect()
                });
                let clients = store.clients.get();
                let cfgs = store.project_billing.get();
                let mods = store.tag_modifiers.get();
                let rounding = store.rounding_rule.get();
                let currency = store.currency.get();
                let ctx = BillingContext {
                    client: clients.first(),
                    project_billings: &cfgs,
                    workspace_default_rate_cents: None,
                    tag_modifiers: &mods,
                    rounding_rule: rounding,
                    tz_offset_minutes: tz_offset,
                };
                export_timesheet_html(
                    &format!("Ecclesia Timesheet ({})", active_range.label()),
                    &matching_logs,
                    &exps,
                    Some(&graph),
                    currency,
                    &ctx,
                )
            }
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
                                .text_size(fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Generated purely in-memory with local clipboard copy & native file save")
                                .text_size(fpx(12.5))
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
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Copy to Clipboard",
                            move || {
                                let payload = build_export();
                                let bytes = payload.len();
                                let label = export_format.get_untracked().label();
                                drop(set_clipboard(payload));
                                export_status.set(Some(format!(
                                    "Copied {label} export ({bytes} B) to clipboard."
                                )));
                            },
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Save File...",
                            move || {
                                let payload = build_export();
                                let fmt = export_format.get_untracked();
                                spawn(async move {
                                    let dialog = SaveDialog::new()
                                        .file_name(fmt.default_filename())
                                        .title(format!("Save {} Export", fmt.label()))
                                        .filter(fmt.file_filter());
                                    match pick_save_path(dialog).await {
                                        Ok(Some(path)) => match std::fs::write(&path, payload) {
                                            Ok(()) => export_status.set(Some(format!(
                                                "Saved {} export to {}.",
                                                fmt.label(),
                                                path.display()
                                            ))),
                                            Err(err) => export_status.set(Some(format!(
                                                "Failed to save file: {err}"
                                            ))),
                                        },
                                        Ok(None) => {}
                                        Err(err) => export_status.set(Some(format!(
                                            "Save dialog unavailable: {err}"
                                        ))),
                                    }
                                });
                            },
                        )),
                )
                .child(dynamic(move || {
                    export_status
                        .get()
                        .map(|msg| ec_badge(theme, BadgeTone::Success, msg))
                })),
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
                                .text_size(fpx(12.0))
                                .font_family("JetBrains Mono, Consolas, monospace")
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        ),
                    ),
                ),
        )
}
