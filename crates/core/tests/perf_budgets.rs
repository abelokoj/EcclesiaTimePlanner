//! Deterministic hot-path performance budget regression tests for `ecclesia-time-core`.
//!
//! Runs cleanly under `cargo test -p ecclesia-time-core --test perf_budgets -- --nocapture`
//! with generous CI-safe debug thresholds while verifying real algorithmic speed and
//! printing exact measured timings.

use std::hint::black_box;
use std::time::{Duration, Instant};

use ecclesia_time_core::{
    AnalyticsReport, Area, ConflictScope, DayBucket, EisenhowerMatrix, EnergyLevel, Habit,
    HabitKind, HabitSchedule, HabitTracker, MINUTES_PER_DAY, NaiveDay, Priority, Project,
    ProjectMode, ProjectStatus, RichTask, TaskGraph, TaskStatus, TimeBlock, TimeLogEntry,
    TimeLogSource, WEEKDAY_WORKDAYS, detect_conflicts, find_free_gaps,
};

/// Reference civil day used across all deterministic fixtures (`2026-11-28`).
const TODAY_TUPLE: (i32, u8, u8) = (2026, 11, 28);

/// Generous CI-safe debug-build budget for 1,000-task GTD availability traversal.
const BUDGET_AVAILABLE_TASKS_MS: u128 = 250;

/// Generous CI-safe debug-build budget for 1,000-task Eisenhower Matrix partitioning.
const BUDGET_EISENHOWER_MS: u128 = 150;

/// Generous CI-safe debug-build budget for 500-block 24h overlap detection (with buffers).
const BUDGET_DETECT_CONFLICTS_MS: u128 = 250;

/// Generous CI-safe debug-build budget for 500-block 24h free-gap discovery.
const BUDGET_FIND_FREE_GAPS_MS: u128 = 100;

/// Generous CI-safe debug-build budget for 365-day exponential habit strength scoring.
const BUDGET_HABIT_STRENGTH_MS: u128 = 150;

/// Generous CI-safe debug-build budget for 500-entry analytics & 365-day heatmap rollup.
const BUDGET_ANALYTICS_REPORT_MS: u128 = 250;

/// Builds a realistic 1,000-task GTD graph spanning 10 areas, 40 mixed projects,
/// defer dates, deadlines, and acyclic dependency chains.
fn build_thousand_task_graph() -> (TaskGraph, usize) {
    let mut graph = TaskGraph::new();

    for area_id in 1..=10_u64 {
        graph
            .add_area(Area {
                id: area_id,
                name: format!("Area {area_id}"),
                color_hex: "#3B7A57".to_owned(),
                sort_order: area_id as u32,
            })
            .expect("insert unique area");
    }

    for project_id in 1..=40_u64 {
        let mode = match project_id % 3 {
            0 => ProjectMode::Sequential,
            1 => ProjectMode::Parallel,
            _ => ProjectMode::SingleActions,
        };
        let mut project = Project::new(project_id, format!("Project {project_id}"), mode);
        project.area_id = Some(((project_id - 1) % 10) + 1);
        if project_id % 13 == 0 {
            project.status = ProjectStatus::OnHold;
        }
        graph.add_project(project).expect("insert unique project");
    }

    let mut open_count = 0_usize;
    for task_id in 1..=1_000_u64 {
        let mut task = RichTask::new(task_id, format!("Task #{task_id} deliverable"));
        task.project_id = Some(((task_id - 1) % 40) + 1);
        task.area_id = Some(((task_id - 1) % 10) + 1);
        task.sort_order = task_id as u32;
        task.estimate_minutes = Some(15 + ((task_id % 6) as u16) * 15);
        task.priority = match task_id % 4 {
            0 => Priority::P1,
            1 => Priority::P2,
            2 => Priority::P3,
            _ => Priority::P4,
        };
        task.energy = match task_id % 3 {
            0 => EnergyLevel::High,
            1 => EnergyLevel::Medium,
            _ => EnergyLevel::Low,
        };
        task.bucket = match task_id % 3 {
            0 => DayBucket::Morning,
            1 => DayBucket::Afternoon,
            _ => DayBucket::Evening,
        };
        task.status = match task_id % 10 {
            0 => TaskStatus::Completed,
            9 => TaskStatus::WaitingFor("External Review".to_owned()),
            8 => TaskStatus::Someday,
            1 => TaskStatus::Inbox,
            _ => TaskStatus::Active,
        };
        if task.status.is_open() {
            open_count += 1;
        }
        if task_id % 5 == 0 {
            task.do_date = Some(TODAY_TUPLE);
        }
        if task_id % 7 == 0 {
            task.hard_deadline = Some((2026, 11, 29));
        }
        if task_id % 11 == 0 {
            task.defer_until = Some((2026, 12, 15));
        }
        task.tags = vec![format!("ctx-{}", task_id % 8)];

        graph.add_task(task).expect("insert unique task");

        // Add acyclic backward dependencies within small clusters (guarantees DAG invariant).
        if task_id > 4 && task_id % 4 == 0 {
            graph
                .add_dependency(task_id, task_id - 1)
                .expect("acyclic dependency edge");
        }
    }

    (graph, open_count)
}

#[test]
fn perf_budget_thousand_task_graph_availability_and_eisenhower() {
    let (graph, expected_open) = build_thousand_task_graph();
    assert_eq!(graph.task_count(), 1_000);

    let start_avail = Instant::now();
    let available = black_box(graph.available_tasks(black_box(TODAY_TUPLE)));
    let avail_elapsed = start_avail.elapsed();

    let start_matrix = Instant::now();
    let matrix = black_box(EisenhowerMatrix::from_graph(
        black_box(&graph),
        black_box(TODAY_TUPLE),
    ));
    let matrix_elapsed = start_matrix.elapsed();

    let classified = matrix.do_first.len()
        + matrix.schedule.len()
        + matrix.delegate.len()
        + matrix.eliminate.len();
    assert_eq!(
        classified, expected_open,
        "Eisenhower matrix must classify every open task exactly once"
    );
    assert!(
        !available.is_empty() && available.len() < expected_open,
        "expected non-empty filtered availability subset, got {} of {expected_open}",
        available.len()
    );

    eprintln!(
        "[perf_budgets] 1,000 tasks: available_tasks={:?} ({} ready, budget <= {}ms), EisenhowerMatrix::from_graph={:?} ({} open, budget <= {}ms)",
        avail_elapsed,
        available.len(),
        BUDGET_AVAILABLE_TASKS_MS,
        matrix_elapsed,
        classified,
        BUDGET_EISENHOWER_MS,
    );

    assert!(
        avail_elapsed <= Duration::from_millis(BUDGET_AVAILABLE_TASKS_MS as u64),
        "TaskGraph::available_tasks(1,000 tasks) exceeded budget: {:?} > {}ms",
        avail_elapsed,
        BUDGET_AVAILABLE_TASKS_MS
    );
    assert!(
        matrix_elapsed <= Duration::from_millis(BUDGET_EISENHOWER_MS as u64),
        "EisenhowerMatrix::from_graph(1,000 tasks) exceeded budget: {:?} > {}ms",
        matrix_elapsed,
        BUDGET_EISENHOWER_MS
    );
}

#[test]
fn perf_budget_five_hundred_blocks_conflicts_and_free_gaps() {
    let mut blocks = Vec::with_capacity(500);
    // Distribute 500 blocks across two active bands (06:00-12:00 and 13:30-21:30),
    // intentionally leaving a clean midday free gap (12:00-13:30) and night gaps,
    // while creating controlled local overlaps so conflict scanning does real work.
    for idx in 0..500_u64 {
        let in_morning = idx < 250;
        let band_start: u16 = if in_morning { 360 } else { 810 };
        let band_span: u16 = if in_morning { 330 } else { 450 };
        let offset = ((idx * 17) % u64::from(band_span)) as u16;
        let start = band_start + offset;
        let duration: u16 = 15 + ((idx % 4) as u16) * 5;
        let end = (start + duration).min(band_start + band_span + 30);

        let mut block = TimeBlock::try_new(
            idx + 1,
            format!("Block {}", idx + 1),
            start,
            end,
            if in_morning { "Deep Work" } else { "Meetings" },
            "#2B59C3",
        )
        .expect("valid time block");
        block.buffer_before_min = (idx % 3) as u16 * 5;
        block.buffer_after_min = ((idx + 1) % 3) as u16 * 5;
        blocks.push(block);
    }

    let start_conflicts = Instant::now();
    let conflicts = black_box(detect_conflicts(
        black_box(&blocks),
        ConflictScope::IncludeBuffers,
    ));
    let conflicts_elapsed = start_conflicts.elapsed();

    let start_gaps = Instant::now();
    let gaps = black_box(find_free_gaps(
        black_box(&blocks),
        0,
        MINUTES_PER_DAY,
        15,
        ConflictScope::IncludeBuffers,
    ));
    let gaps_elapsed = start_gaps.elapsed();

    assert!(
        !conflicts.is_empty(),
        "dense 500-block timeline must surface overlaps"
    );
    assert!(
        gaps.iter().all(|g| g.duration_minutes >= 15),
        "all returned free gaps must meet min_gap_minutes"
    );
    assert!(
        !gaps.is_empty(),
        "expected unscheduled early-morning, midday, and late-night gaps"
    );

    eprintln!(
        "[perf_budgets] 500 blocks: detect_conflicts={:?} ({} conflicts, budget <= {}ms), find_free_gaps={:?} ({} gaps, budget <= {}ms)",
        conflicts_elapsed,
        conflicts.len(),
        BUDGET_DETECT_CONFLICTS_MS,
        gaps_elapsed,
        gaps.len(),
        BUDGET_FIND_FREE_GAPS_MS,
    );

    assert!(
        conflicts_elapsed <= Duration::from_millis(BUDGET_DETECT_CONFLICTS_MS as u64),
        "detect_conflicts(500 blocks) exceeded budget: {:?} > {}ms",
        conflicts_elapsed,
        BUDGET_DETECT_CONFLICTS_MS
    );
    assert!(
        gaps_elapsed <= Duration::from_millis(BUDGET_FIND_FREE_GAPS_MS as u64),
        "find_free_gaps(500 blocks) exceeded budget: {:?} > {}ms",
        gaps_elapsed,
        BUDGET_FIND_FREE_GAPS_MS
    );
}

#[test]
fn perf_budget_habit_strength_365_days_and_analytics_500_logs() {
    let as_of = NaiveDay::try_new(2026, 11, 28).expect("valid as_of date");
    let start_day = as_of.add_days(-364);

    let mut tracker = HabitTracker::new();
    let habits = [
        Habit {
            id: 1,
            title: "Daily Morning Scripture & Planning".to_owned(),
            kind: HabitKind::Check,
            schedule: HabitSchedule::Daily,
            start_date: start_day,
            end_date: None,
            grace_days_per_week: 1,
            color_hex: "#2E7D32".to_owned(),
            linked_routine_id: None,
        },
        Habit {
            id: 2,
            title: "Deep Reading (pages)".to_owned(),
            kind: HabitKind::Count {
                target: 20,
                unit: "pages".to_owned(),
            },
            schedule: HabitSchedule::Weekdays(WEEKDAY_WORKDAYS),
            start_date: start_day,
            end_date: None,
            grace_days_per_week: 1,
            color_hex: "#3B6E8C".to_owned(),
            linked_routine_id: None,
        },
        Habit {
            id: 3,
            title: "Focused Study (minutes)".to_owned(),
            kind: HabitKind::Timed { target_minutes: 45 },
            schedule: HabitSchedule::TimesPerWeek(5),
            start_date: start_day,
            end_date: None,
            grace_days_per_week: 0,
            color_hex: "#8E44AD".to_owned(),
            linked_routine_id: None,
        },
    ];

    for habit in habits {
        tracker.add_habit(habit).expect("register valid habit");
    }

    for day_offset in 0..365_i64 {
        let day = start_day.add_days(day_offset);
        if day_offset % 14 == 6 {
            tracker
                .log_grace_day(1, day, None)
                .expect("log grace day for habit 1");
        } else if day_offset % 9 != 0 {
            tracker
                .log_entry(1, day, 1, None)
                .expect("log check entry for habit 1");
        }

        if day_offset % 5 != 0 {
            tracker
                .log_entry(2, day, 20, None)
                .expect("log count entry for habit 2");
        }
        if day_offset % 7 < 5 {
            tracker
                .log_entry(3, day, 45, None)
                .expect("log timed entry for habit 3");
        }
    }

    let start_habit = Instant::now();
    let mut strengths = [0.0_f64; 3];
    for (idx, habit_id) in [1_u64, 2, 3].into_iter().enumerate() {
        strengths[idx] = black_box(
            tracker
                .habit_strength(habit_id, black_box(as_of))
                .expect("compute 365-day habit strength"),
        );
    }
    let habit_elapsed = start_habit.elapsed();

    for (idx, score) in strengths.iter().enumerate() {
        assert!(
            score.is_finite() && *score > 0.5 && *score <= 1.0,
            "habit {} strength out of expected strong range: {score}",
            idx + 1
        );
    }

    // Build 500 deterministic time-log entries across the trailing 365-day window.
    let (graph, _) = build_thousand_task_graph();
    let base_day_ms = start_day.to_epoch_days() * 86_400_000;
    let mut logs = Vec::with_capacity(500);
    for idx in 0..500_u64 {
        let day_offset = ((idx * 365) / 500) as i64;
        let hour = 7 + ((idx % 12) as i64);
        let start_utc_ms = base_day_ms + day_offset * 86_400_000 + hour * 3_600_000;
        let duration_ms = (25 + ((idx % 4) as i64) * 15) * 60_000;
        let source = match idx % 5 {
            0 => TimeLogSource::Pomodoro,
            1 => TimeLogSource::Flowtime,
            2 => TimeLogSource::Stopwatch,
            3 => TimeLogSource::CalendarImport,
            _ => TimeLogSource::Manual,
        };
        logs.push(TimeLogEntry {
            id: idx + 1,
            task_id: Some((idx % 200) + 1),
            project_id: Some((idx % 20) + 1),
            tags: vec![format!("focus-{}", idx % 6), "deep-work".to_owned()],
            start_utc_ms,
            end_utc_ms: start_utc_ms + duration_ms,
            billable_cents_per_hour: if idx % 3 == 0 { Some(12_500) } else { None },
            source,
            billable: idx % 3 == 0,
            ..TimeLogEntry::default()
        });
    }

    let start_analytics = Instant::now();
    let report = black_box(
        AnalyticsReport::compute(black_box(&logs), Some(black_box(&graph)), black_box(as_of))
            .expect("compute 500-log analytics report"),
    );
    let analytics_elapsed = start_analytics.elapsed();

    assert_eq!(report.heatmap_365.len(), 365);
    assert!(report.total_logged_minutes > 0);
    assert!(report.total_billable_cents > 0);
    assert!(report.peak_hour().is_some());

    eprintln!(
        "[perf_budgets] 365d habits (3 habits): habit_strength={:?} (scores={:.3}/{:.3}/{:.3}, budget <= {}ms), 500 logs: AnalyticsReport::compute={:?} ({} total mins, budget <= {}ms)",
        habit_elapsed,
        strengths[0],
        strengths[1],
        strengths[2],
        BUDGET_HABIT_STRENGTH_MS,
        analytics_elapsed,
        report.total_logged_minutes,
        BUDGET_ANALYTICS_REPORT_MS,
    );

    assert!(
        habit_elapsed <= Duration::from_millis(BUDGET_HABIT_STRENGTH_MS as u64),
        "HabitTracker::habit_strength(365 days x 3) exceeded budget: {:?} > {}ms",
        habit_elapsed,
        BUDGET_HABIT_STRENGTH_MS
    );
    assert!(
        analytics_elapsed <= Duration::from_millis(BUDGET_ANALYTICS_REPORT_MS as u64),
        "AnalyticsReport::compute(500 logs) exceeded budget: {:?} > {}ms",
        analytics_elapsed,
        BUDGET_ANALYTICS_REPORT_MS
    );
}
