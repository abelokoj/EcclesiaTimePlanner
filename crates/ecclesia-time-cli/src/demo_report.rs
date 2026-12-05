//! Analytics demo report exporter (`ecclesia-time demo-report`).

use std::fs;
use std::io::Write;
use std::path::Path;

use ecclesia_temporal::AbsoluteInstant;
use ecclesia_time_core::Priority;
use ecclesia_time_core::analytics::{
    AnalyticsReport, TimeLogEntry, TimeLogSource, export_entries_csv,
};
use ecclesia_time_core::date::NaiveDay;
use ecclesia_time_core::tasks::{Project, ProjectMode, RichTask, TaskGraph, TaskStatus};

use crate::cli::{DemoReportArgs, ReportFormat};
use crate::error::CliError;

const MILLIS_PER_DAY: i64 = 86_400_000;
const MILLIS_PER_HOUR: i64 = 3_600_000;
const MILLIS_PER_MINUTE: i64 = 60_000;

/// Executes `ecclesia-time demo-report`.
pub(crate) fn run<W: Write>(
    args: &DemoReportArgs,
    now: AbsoluteInstant,
    out: &mut W,
) -> Result<(), CliError> {
    let as_of = NaiveDay::from_utc_instant(now);
    let (graph, entries) = build_demo_dataset(as_of)?;
    let report = AnalyticsReport::compute(&entries, Some(&graph), as_of)?;

    let rendered = match args.format {
        ReportFormat::Markdown => report.export_weekly_markdown(Some(&graph)),
        ReportFormat::Csv => export_entries_csv(&entries),
        ReportFormat::Json => {
            let mut json = report.export_json()?;
            json.push('\n');
            json
        }
    };

    match &args.output {
        Some(path) => {
            write_report_file(path, rendered.as_bytes())?;
            writeln!(
                out,
                "Wrote {} demo report ({} bytes) to {}",
                format_label(args.format),
                rendered.len(),
                path.display()
            )?;
        }
        None => {
            out.write_all(rendered.as_bytes())?;
        }
    }

    Ok(())
}

fn write_report_file(path: &Path, content: &[u8]) -> Result<(), CliError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| CliError::FileWrite {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::write(path, content).map_err(|source| CliError::FileWrite {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(())
}

fn format_label(format: ReportFormat) -> &'static str {
    match format {
        ReportFormat::Markdown => "Markdown",
        ReportFormat::Csv => "CSV",
        ReportFormat::Json => "JSON",
    }
}

fn build_demo_dataset(as_of: NaiveDay) -> Result<(TaskGraph, Vec<TimeLogEntry>), CliError> {
    let mut graph = TaskGraph::new();
    graph.add_project(Project::new(1, "Ecclesia Core", ProjectMode::Parallel))?;
    graph.add_project(Project::new(2, "Security Audit", ProjectMode::Sequential))?;
    graph.add_project(Project::new(3, "Temporal Engine", ProjectMode::Parallel))?;

    let mut task_cli = RichTask::new(101, "Build sealed inbox CLI workflow");
    task_cli.project_id = Some(1);
    task_cli.estimate_minutes = Some(90);
    task_cli.priority = Priority::P1;
    task_cli.status = TaskStatus::Completed;
    graph.add_task(task_cli)?;

    let mut task_crypto = RichTask::new(102, "Audit BIP-39 & AEAD tamper resistance");
    task_crypto.project_id = Some(2);
    task_crypto.estimate_minutes = Some(60);
    task_crypto.priority = Priority::P1;
    task_crypto.status = TaskStatus::Completed;
    graph.add_task(task_crypto)?;

    let mut task_temporal = RichTask::new(103, "Verify NOAA solar & DST edge cases");
    task_temporal.project_id = Some(3);
    task_temporal.estimate_minutes = Some(75);
    task_temporal.priority = Priority::P2;
    task_temporal.status = TaskStatus::Active;
    graph.add_task(task_temporal)?;

    let day_0 = as_of;
    let day_minus_1 = as_of.add_days(-1);
    let day_minus_3 = as_of.add_days(-3);
    let day_minus_5 = as_of.add_days(-5);

    let entries = vec![
        TimeLogEntry {
            id: 1,
            task_id: Some(101),
            project_id: Some(1),
            tags: vec!["deep-work".to_owned(), "cli".to_owned()],
            start_utc_ms: utc_ms(day_0, 9, 0),
            end_utc_ms: utc_ms(day_0, 10, 30),
            billable_cents_per_hour: Some(15_000),
            source: TimeLogSource::Pomodoro,
            billable: true,
            ..TimeLogEntry::default()
        },
        TimeLogEntry {
            id: 2,
            task_id: Some(102),
            project_id: Some(2),
            tags: vec!["crypto".to_owned(), "audit".to_owned()],
            start_utc_ms: utc_ms(day_minus_1, 10, 0),
            end_utc_ms: utc_ms(day_minus_1, 11, 15),
            billable_cents_per_hour: Some(18_000),
            source: TimeLogSource::Flowtime,
            billable: true,
            ..TimeLogEntry::default()
        },
        TimeLogEntry {
            id: 3,
            task_id: Some(103),
            project_id: Some(3),
            tags: vec!["temporal".to_owned(), "deep-work".to_owned()],
            start_utc_ms: utc_ms(day_minus_3, 14, 0),
            end_utc_ms: utc_ms(day_minus_3, 15, 0),
            billable_cents_per_hour: None,
            source: TimeLogSource::Stopwatch,
            ..TimeLogEntry::default()
        },
        TimeLogEntry {
            id: 4,
            task_id: None,
            project_id: Some(1),
            tags: vec!["planning".to_owned()],
            start_utc_ms: utc_ms(day_minus_5, 9, 15),
            end_utc_ms: utc_ms(day_minus_5, 9, 45),
            billable_cents_per_hour: None,
            source: TimeLogSource::Manual,
            ..TimeLogEntry::default()
        },
    ];

    Ok((graph, entries))
}

const fn utc_ms(day: NaiveDay, hour: i64, minute: i64) -> i64 {
    day.to_epoch_days() * MILLIS_PER_DAY + hour * MILLIS_PER_HOUR + minute * MILLIS_PER_MINUTE
}
