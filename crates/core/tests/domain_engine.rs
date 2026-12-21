//! End-to-end tests for the Phase 3, Phase 4 & Phase 7 unified productivity domain engine.

use ecclesia_time_core::analytics::{
    AnalyticsReport, IdleDisposition, TimeLogEntry, TimeLogSource, export_entries_csv,
    recover_idle_time,
};
use ecclesia_time_core::date::{NaiveDay, Weekday};
use ecclesia_time_core::habits::{
    Habit, HabitKind, HabitSchedule, HabitTracker, HeatmapCellState, WEEKDAY_WORKDAYS,
};
use ecclesia_time_core::query::{
    EisenhowerMatrix, EisenhowerQuadrant, GroupBy, KanbanBoard, KanbanGroupBy, PerspectiveQuery,
    SortBy, SortDirection, SuggestionReason, WeeklyReviewState, classify_eisenhower,
    suggest_for_today,
};
use ecclesia_time_core::tasks::{
    Area, ChecklistItem, ChecklistState, DomainError, EnergyLevel, Project, ProjectMode,
    ProjectSection, ProjectStatus, RichTask, TaskGraph, TaskStatus,
};
use ecclesia_time_core::timeline::{
    CapacityStatus, ConflictKind, ConflictScope, TimeBlock, build_evening_shutdown,
    build_morning_planning, compute_daily_capacity, detect_conflicts, find_free_gaps,
    format_free_slots,
};
use ecclesia_time_core::{DayBucket, Priority, TaskItem, phase0_sample_tasks, summarize_minutes};

fn utc_ms(day: NaiveDay, hour: u8, minute: u8) -> i64 {
    let day_ms = day.to_epoch_days() * 86_400_000;
    day_ms + i64::from(hour) * 3_600_000 + i64::from(minute) * 60_000
}

#[test]
fn preserves_phase0_exports_and_naive_day_math() {
    let sample: Vec<TaskItem> = phase0_sample_tasks();
    assert_eq!(summarize_minutes(&sample), (75, 210));
    assert_eq!(Priority::P1.badge(), "P1");
    assert_eq!(DayBucket::Evening.label(), "This Evening");

    let rich = RichTask::from_task_item(&sample[0]);
    assert_eq!(rich.status, TaskStatus::Completed);
    assert_eq!(rich.estimate_minutes, Some(75));

    // Leap-year validation via ecclesia-temporal.
    let leap = NaiveDay::try_new(2024, 2, 29).unwrap();
    assert!(leap.is_leap_year());
    assert_eq!(leap.weekday(), Weekday::Thu);
    assert!(NaiveDay::try_new(2026, 2, 29).is_err());

    let parsed: NaiveDay = "2026-11-28".parse().unwrap();
    assert_eq!(parsed.to_string(), "2026-11-28");
    assert_eq!(parsed.weekday(), Weekday::Sat);
    assert_eq!(
        parsed.week_start_monday(),
        NaiveDay::try_new(2026, 11, 23).unwrap()
    );
    assert_eq!(
        parsed.at_time(9, 30, 0).unwrap().to_string(),
        "2026-11-28 09:30:00"
    );
}

#[test]
fn task_graph_detects_dependency_cycles_and_builds_topological_order() {
    let mut graph = TaskGraph::new();
    for id in 1..=4 {
        let mut t = RichTask::new(id, format!("Task {id}"));
        t.status = TaskStatus::Active;
        graph.add_task(t).unwrap();
    }

    // Self-loop must fail.
    assert_eq!(
        graph.add_dependency(1, 1),
        Err(DomainError::DependencyCycle)
    );

    // Chain: 3 blocked by 2, 2 blocked by 1.
    graph.add_dependency(2, 1).unwrap();
    graph.add_dependency(3, 2).unwrap();

    // Direct 2-cycle: 1 blocked by 2 -> cycle.
    assert_eq!(
        graph.add_dependency(1, 2),
        Err(DomainError::DependencyCycle)
    );
    // Transitive 3-cycle: 1 blocked by 3 -> cycle (1 -> 3 -> 2 -> 1).
    assert_eq!(
        graph.add_dependency(1, 3),
        Err(DomainError::DependencyCycle)
    );

    // Diamond edge: 4 blocked by 2 and 3 (acyclic).
    graph.add_dependency(4, 2).unwrap();
    graph.add_dependency(4, 3).unwrap();

    let order = graph.topological_order().unwrap();
    let pos = |id: u64| order.iter().position(|&x| x == id).unwrap();
    assert!(pos(1) < pos(2));
    assert!(pos(2) < pos(3));
    assert!(pos(3) < pos(4));

    // Arbitrary subtask hierarchy + parent cycle guard.
    graph.set_parent(2, Some(1)).unwrap();
    graph.set_parent(3, Some(2)).unwrap();
    assert_eq!(
        graph.set_parent(1, Some(3)),
        Err(DomainError::DependencyCycle)
    );
    let descendants: Vec<u64> = graph.descendants_of(1).iter().map(|t| t.id).collect();
    assert_eq!(descendants, vec![2, 3]);
}

#[test]
fn gtd_available_filter_enforces_defer_blockers_and_sequential_gating() {
    let today = (2026, 11, 28);
    let mut graph = TaskGraph::new();

    graph
        .add_area(Area {
            id: 1,
            name: "Engineering".to_owned(),
            color_hex: "#2B5B84".to_owned(),
            sort_order: 1,
        })
        .unwrap();

    let mut seq = Project::new(10, "Release Pipeline", ProjectMode::Sequential);
    seq.area_id = Some(1);
    seq.sections.push(ProjectSection {
        id: 100,
        title: "Checklist".to_owned(),
        sort_order: 1,
    });
    graph.add_project(seq).unwrap();

    let mut par = Project::new(20, "Docs & Guides", ProjectMode::Parallel);
    par.area_id = Some(1);
    graph.add_project(par).unwrap();

    let mut hold = Project::new(30, "Paused Initiative", ProjectMode::SingleActions);
    hold.status = ProjectStatus::OnHold;
    graph.add_project(hold).unwrap();

    // Sequential tasks 1 -> 2 -> 3
    for (idx, id) in [1_u64, 2, 3].into_iter().enumerate() {
        let mut t = RichTask::new(id, format!("Step {id}"));
        t.project_id = Some(10);
        t.section_id = Some(100);
        t.status = TaskStatus::Active;
        t.sort_order = idx as u32;
        graph.add_task(t).unwrap();
    }

    // Parallel tasks: 4 active, 5 deferred to tomorrow, 6 blocked by 4, 7 waiting_for.
    let mut t4 = RichTask::new(4, "Write API guide");
    t4.project_id = Some(20);
    t4.status = TaskStatus::Active;
    t4.sort_order = 10;
    graph.add_task(t4).unwrap();

    let mut t5 = RichTask::new(5, "Publish release blog");
    t5.project_id = Some(20);
    t5.status = TaskStatus::Active;
    t5.defer_until = Some((2026, 11, 29));
    t5.sort_order = 11;
    graph.add_task(t5).unwrap();

    let mut t6 = RichTask::new(6, "Announce docs");
    t6.project_id = Some(20);
    t6.status = TaskStatus::Active;
    t6.blocked_by = vec![4];
    t6.sort_order = 12;
    graph.add_task(t6).unwrap();

    let mut t7 = RichTask::new(7, "Await security signoff");
    t7.project_id = Some(20);
    t7.status = TaskStatus::WaitingFor("Security Team".to_owned());
    t7.sort_order = 13;
    graph.add_task(t7).unwrap();

    // OnHold project task must not surface.
    let mut t8 = RichTask::new(8, "On-hold task");
    t8.project_id = Some(30);
    t8.status = TaskStatus::Active;
    graph.add_task(t8).unwrap();

    let avail_ids: Vec<u64> = graph.available_tasks(today).iter().map(|t| t.id).collect();
    assert_eq!(
        avail_ids,
        vec![1, 4],
        "only sequential head #1 and unblocked #4"
    );

    // Completing sequential head #1 surfaces #2 (still gating #3); completing #4 unblocks #6.
    graph.complete_task(1).unwrap();
    graph.complete_task(4).unwrap();
    let avail_after: Vec<u64> = graph.available_tasks(today).iter().map(|t| t.id).collect();
    assert_eq!(avail_after, vec![2, 6]);

    // Advancing to tomorrow also unlocks deferred #5.
    let tomorrow_ids: Vec<u64> = graph
        .available_tasks((2026, 11, 29))
        .iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(tomorrow_ids, vec![2, 5, 6]);

    // Checklist state toggle without bool parameters.
    let mut item = ChecklistItem {
        id: 1,
        title: "Verify SHA256".to_owned(),
        completed: false,
    };
    item.set_state(ChecklistState::Done);
    assert!(item.completed);
}

#[test]
fn perspective_query_parses_evaluates_sorts_and_groups() {
    let today = (2026, 11, 28);
    let mut graph = TaskGraph::new();
    graph
        .add_project(Project::new(1, "Core Engine", ProjectMode::Parallel))
        .unwrap();
    graph
        .add_project(Project::new(2, "Admin", ProjectMode::SingleActions))
        .unwrap();

    let mut blocker = RichTask::new(100, "Upstream blocker");
    blocker.status = TaskStatus::Active;
    blocker.priority = Priority::P3;
    graph.add_task(blocker).unwrap();

    let mut t1 = RichTask::new(1, "Ship GTD query parser");
    t1.status = TaskStatus::Active;
    t1.project_id = Some(1);
    t1.priority = Priority::P1;
    t1.energy = EnergyLevel::Medium;
    t1.estimate_minutes = Some(45);
    t1.tags = vec!["work".to_owned(), "rust".to_owned()];
    graph.add_task(t1).unwrap();

    let mut t2 = RichTask::new(2, "Triage #work inbox");
    t2.status = TaskStatus::Active;
    t2.project_id = Some(2);
    t2.priority = Priority::P2;
    t2.energy = EnergyLevel::Low;
    t2.estimate_minutes = Some(15);
    t2.tags = vec!["#work".to_owned()];
    graph.add_task(t2).unwrap();

    // Excluded: energy == high
    let mut t3 = RichTask::new(3, "Deep crypto proof");
    t3.status = TaskStatus::Active;
    t3.project_id = Some(1);
    t3.priority = Priority::P1;
    t3.energy = EnergyLevel::High;
    t3.tags = vec!["work".to_owned()];
    graph.add_task(t3).unwrap();

    // Excluded: blocked
    let mut t4 = RichTask::new(4, "Blocked work item");
    t4.status = TaskStatus::Active;
    t4.project_id = Some(1);
    t4.priority = Priority::P2;
    t4.energy = EnergyLevel::Low;
    t4.tags = vec!["work".to_owned()];
    t4.blocked_by = vec![100];
    graph.add_task(t4).unwrap();

    // Excluded: priority == P3
    let mut t5 = RichTask::new(5, "Low-prio work cleanup");
    t5.status = TaskStatus::Active;
    t5.project_id = Some(2);
    t5.priority = Priority::P3;
    t5.energy = EnergyLevel::Low;
    t5.tags = vec!["work".to_owned()];
    graph.add_task(t5).unwrap();

    let query = PerspectiveQuery::parse(
        "priority <= P2 AND energy != high AND NOT blocked AND tag:#work SORT BY estimate ASC GROUP BY project",
    )
    .unwrap();
    assert_eq!(query.sort_by, SortBy::EstimateMinutes);
    assert_eq!(query.sort_direction, SortDirection::Ascending);
    assert_eq!(query.group_by, GroupBy::Project);

    let flat_ids: Vec<u64> = query.evaluate(&graph, today).iter().map(|t| t.id).collect();
    assert_eq!(flat_ids, vec![2, 1], "15m task sorts before 45m task");

    let groups = query.evaluate_grouped(&graph, today);
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].label, "Admin");
    assert_eq!(groups[1].label, "Core Engine");

    // Syntax error returns structured QueryParse error.
    let err = PerspectiveQuery::parse("priority <= P9").unwrap_err();
    assert!(matches!(err, DomainError::QueryParse { .. }));
}

#[test]
fn eisenhower_kanban_my_day_and_weekly_review() {
    let today = (2026, 11, 28);
    let mut graph = TaskGraph::new();

    let mut stale_proj = Project::new(1, "Stale Project", ProjectMode::Parallel);
    stale_proj.review_interval_days = 7;
    stale_proj.last_reviewed_date = Some((2026, 11, 15));
    graph.add_project(stale_proj).unwrap();

    let mut fresh_proj = Project::new(2, "Fresh Project", ProjectMode::Parallel);
    fresh_proj.review_interval_days = 7;
    fresh_proj.last_reviewed_date = Some((2026, 11, 26));
    graph.add_project(fresh_proj).unwrap();

    let mut overdue = RichTask::new(1, "Overdue tax filing");
    overdue.status = TaskStatus::Active;
    overdue.project_id = Some(1);
    overdue.priority = Priority::P1;
    overdue.hard_deadline = Some((2026, 11, 25));
    graph.add_task(overdue).unwrap();

    let mut schedule_important = RichTask::new(2, "Plan Q1 architecture");
    schedule_important.status = TaskStatus::Active;
    schedule_important.project_id = Some(2);
    schedule_important.priority = Priority::P2;
    schedule_important.hard_deadline = Some((2026, 12, 3)); // within 7 days (5 days)
    graph.add_task(schedule_important).unwrap();

    let mut delegate_urgent = RichTask::new(3, "Order office supplies");
    delegate_urgent.status = TaskStatus::Active;
    delegate_urgent.priority = Priority::P3;
    delegate_urgent.do_date = Some((2026, 11, 26)); // stale carryover
    graph.add_task(delegate_urgent).unwrap();

    let mut eliminate_override = RichTask::new(4, "Reorganize old bookmarks");
    eliminate_override.status = TaskStatus::Inbox;
    eliminate_override.priority = Priority::P4;
    eliminate_override.eisenhower_override = Some(EisenhowerQuadrant::Schedule);
    graph.add_task(eliminate_override).unwrap();

    let mut eliminate_plain = RichTask::new(5, "Random backlog curiosity");
    eliminate_plain.status = TaskStatus::Active;
    eliminate_plain.priority = Priority::P4;
    graph.add_task(eliminate_plain).unwrap();

    // Eisenhower classification + explicit override.
    assert_eq!(
        classify_eisenhower(graph.task(4).unwrap(), today),
        EisenhowerQuadrant::Schedule
    );
    let matrix = EisenhowerMatrix::from_graph(&graph, today);
    assert_eq!(matrix.do_first, vec![1]);
    assert_eq!(matrix.schedule, vec![2, 4]);
    assert_eq!(matrix.delegate, vec![3]);
    assert_eq!(matrix.eliminate, vec![5]);

    // Kanban grouping by Status, Priority, Project.
    let by_status = KanbanBoard::build(&graph, KanbanGroupBy::Status);
    assert_eq!(by_status.columns[0].task_ids, vec![4]); // Inbox
    let by_prio = KanbanBoard::build(&graph, KanbanGroupBy::Priority);
    assert_eq!(by_prio.columns[0].task_ids, vec![1]); // P1
    let by_proj = KanbanBoard::build(&graph, KanbanGroupBy::Project);
    assert_eq!(by_proj.columns.len(), 3); // 2 projects + No Project

    // My Day deterministic suggestions.
    let suggestions = suggest_for_today(&graph, today, 5);
    assert_eq!(suggestions.len(), 2);
    assert_eq!(suggestions[0].task_id, 1);
    assert_eq!(
        suggestions[0].reason,
        SuggestionReason::OverdueDeadline { days_overdue: 3 }
    );
    assert_eq!(suggestions[1].task_id, 3);
    assert_eq!(
        suggestions[1].reason,
        SuggestionReason::StaleCarryover {
            days_past_do_date: 2
        }
    );

    // Weekly Review Wizard.
    let review = WeeklyReviewState::compute(&graph, today).unwrap();
    assert_eq!(review.stale_projects.len(), 1);
    assert_eq!(review.stale_projects[0].project_id, 1);
    assert_eq!(review.stale_projects[0].days_since_review, Some(13));
    assert_eq!(review.inbox_count, 1);
    assert_eq!(review.overdue_task_ids, vec![1]);
    assert_eq!(review.upcoming_7day_deadline_ids, vec![2]);
}

#[test]
fn timeline_detects_conflicts_free_gaps_capacity_and_rituals() {
    let mut b1 = TimeBlock::try_new(1, "Standup", 8 * 60 + 30, 9 * 60, "Work", "#2E7D32").unwrap();
    b1.buffer_after_min = 10; // effective end 09:10

    let mut b2 = TimeBlock::try_new(
        2,
        "Deep Design",
        10 * 60 + 15,
        12 * 60,
        "Deep Work",
        "#1565C0",
    )
    .unwrap();
    b2.task_id = Some(1);

    let b3 = TimeBlock::try_new(
        3,
        "Overlapping Sync",
        11 * 60 + 30,
        12 * 60 + 30,
        "Work",
        "#C62828",
    )
    .unwrap();

    // Direct conflict between b2 and b3 (11:30..12:00 = 30m).
    let core_conflicts = detect_conflicts(
        &[b1.clone(), b2.clone(), b3.clone()],
        ConflictScope::CoreBlocksOnly,
    );
    assert_eq!(core_conflicts.len(), 1);
    assert_eq!(core_conflicts[0].kind, ConflictKind::DirectOverlap);
    assert_eq!(core_conflicts[0].overlap_minutes, 30);

    // Buffer-only conflict test.
    let mut b_buf = TimeBlock::try_new(
        4,
        "Next Meeting",
        9 * 60 + 5,
        9 * 60 + 30,
        "Work",
        "#6A1B9A",
    )
    .unwrap();
    b_buf.buffer_before_min = 0;
    let buf_conflicts = detect_conflicts(&[b1.clone(), b_buf], ConflictScope::IncludeBuffers);
    assert_eq!(buf_conflicts.len(), 1);
    assert_eq!(buf_conflicts[0].kind, ConflictKind::BufferOverlap);
    assert_eq!(buf_conflicts[0].overlap_minutes, 5);

    // Free gaps between 08:30 and 13:00 (core blocks only -> 09:00-10:15 = 75m free, 12:30-13:00 = 30m free).
    let gaps = find_free_gaps(
        &[b1.clone(), b2.clone(), b3.clone()],
        8 * 60 + 30,
        13 * 60,
        15,
        ConflictScope::CoreBlocksOnly,
    );
    assert_eq!(gaps.len(), 2);
    assert_eq!(gaps[0].format_label(), "09:00\u{2013}10:15 (75m free)");
    assert!(format_free_slots(&gaps).contains("09:00\u{2013}10:15 (75m free)"));

    // Daily capacity budget: 30 + 105 + 60 = 195m vs 180m capacity -> Overbooked by 15m.
    let budget = compute_daily_capacity(&[b1.clone(), b2.clone(), b3.clone()], 180);
    assert_eq!(budget.status, CapacityStatus::Overbooked);
    assert_eq!(budget.planned_minutes, 195);
    assert_eq!(budget.overbooked_minutes, 15);
    assert!(
        budget
            .warning
            .as_deref()
            .unwrap()
            .contains("Overbooked by 15m")
    );

    // Morning planning & Evening shutdown rituals.
    let date = NaiveDay::try_new(2026, 11, 28).unwrap();
    let mut graph = TaskGraph::new();
    let mut t1 = RichTask::new(1, "Deep Design");
    t1.status = TaskStatus::Completed;
    t1.do_date = Some(date.to_tuple());
    t1.estimate_minutes = Some(90);
    graph.add_task(t1).unwrap();

    let mut t2 = RichTask::new(2, "Review PR");
    t2.status = TaskStatus::Active;
    t2.do_date = Some(date.to_tuple());
    t2.estimate_minutes = Some(30);
    graph.add_task(t2).unwrap();

    let morning = build_morning_planning(
        date,
        &graph,
        &[b1.clone(), b2.clone()],
        480,
        8 * 60,
        17 * 60,
    );
    assert_eq!(morning.available_task_count, 1);
    assert_eq!(morning.capacity.status, CapacityStatus::UnderCapacity);

    let evening = build_evening_shutdown(date, &graph, &[b1, b2]);
    assert_eq!(evening.completed_task_ids, vec![1]);
    assert_eq!(evening.unfinished_today_task_ids, vec![2]);
    assert_eq!(evening.completed_minutes, 90);
    assert_eq!(evening.planned_minutes, 120);
    assert!((evening.completion_rate - 0.5).abs() < 1e-9);
}

#[test]
fn habits_streaks_grace_days_strength_challenges_and_heatmaps() {
    let mut tracker = HabitTracker::new();
    let start = NaiveDay::try_new(2026, 11, 2).unwrap(); // Monday
    let end = start.add_days(39); // 40-day challenge

    // 1. Daily 40-day reading challenge with 1 weekly grace day.
    tracker
        .add_habit(Habit {
            id: 1,
            title: "Read 20 pages".to_owned(),
            kind: HabitKind::Count {
                target: 20,
                unit: "pages".to_owned(),
            },
            schedule: HabitSchedule::Daily,
            start_date: start,
            end_date: Some(end),
            grace_days_per_week: 1,
            color_hex: "#2E7D32".to_owned(),
            linked_routine_id: Some(7),
        })
        .unwrap();

    // Retroactively log days 0, 1, 2, skip day 3 (uses 1 weekly grace day!), log days 4, 5, 6.
    for offset in [0_i64, 1, 2, 4, 5, 6] {
        tracker
            .log_entry(1, start.add_days(offset), 25, None)
            .unwrap();
    }
    // Partial entry on day 7 (10 pages < 20 target) -> starts new week, uses 1 grace day!
    tracker.log_entry(1, start.add_days(7), 10, None).unwrap();
    // Day 8 completed.
    tracker.log_entry(1, start.add_days(8), 20, None).unwrap();

    let as_of = start.add_days(8);
    let stats = tracker.streak_stats(1, as_of).unwrap();
    assert_eq!(stats.total_completions, 7);
    assert_eq!(stats.grace_days_used, 2); // 1 in week 1, 1 in week 2
    assert_eq!(stats.current_streak, 7, "grace days preserve active streak");
    assert_eq!(stats.longest_streak, 7);

    // Fixed-period challenge countdown.
    let progress = tracker.challenge_progress(1, as_of).unwrap().unwrap();
    assert_eq!(progress.total_days, 40);
    assert_eq!(progress.elapsed_days, 9);
    assert_eq!(progress.remaining_days, 32);
    assert_eq!(progress.completed_days, 7);
    assert!(!progress.reached_finish_line);

    // Strength score is strictly in (0.0, 1.0) and increases after another streak.
    let s1 = tracker.habit_strength(1, as_of).unwrap();
    assert!(s1 > 0.2 && s1 < 0.6, "unexpected strength {s1}");
    for offset in 9_i64..25 {
        tracker
            .log_entry(1, start.add_days(offset), 20, None)
            .unwrap();
    }
    let s2 = tracker.habit_strength(1, start.add_days(24)).unwrap();
    assert!(s2 > s1 && s2 <= 1.0);

    // Explicit grace day freezes strength without decay.
    tracker
        .log_grace_day(1, start.add_days(25), Some("Travel day".to_owned()))
        .unwrap();
    let s_frozen = tracker.habit_strength(1, start.add_days(25)).unwrap();
    assert!((s_frozen - s2).abs() < 1e-12);

    // Month heatmap for November 2026 (30 days).
    let nov = tracker.month_heatmap(1, 2026, 11).unwrap();
    assert_eq!(nov.len(), 30);
    assert_eq!(nov[0].state, HeatmapCellState::BeforeStart); // Nov 1 < Nov 2
    assert_eq!(nov[1].state, HeatmapCellState::Completed); // Nov 2
    assert_eq!(nov[4].state, HeatmapCellState::Missed); // Nov 5 (day 3)
    assert_eq!(nov[8].state, HeatmapCellState::Partial); // Nov 9 (day 7, 10/20 pages)
    assert!((nov[8].intensity - 0.5).abs() < 1e-9);
    assert_eq!(nov[26].state, HeatmapCellState::Grace); // Nov 27 (day 25)

    // 2. Workdays habit ignores weekends without breaking streak.
    tracker
        .add_habit(Habit {
            id: 2,
            title: "Morning review".to_owned(),
            kind: HabitKind::Check,
            schedule: HabitSchedule::Weekdays(WEEKDAY_WORKDAYS),
            start_date: start, // Monday
            end_date: None,
            grace_days_per_week: 0,
            color_hex: "#1565C0".to_owned(),
            linked_routine_id: None,
        })
        .unwrap();
    // Complete Mon..Fri (0..5) and next Mon (7); skip Sat (5), Sun (6).
    for offset in [0_i64, 1, 2, 3, 4, 7] {
        tracker
            .log_entry(2, start.add_days(offset), 1, None)
            .unwrap();
    }
    let workday_stats = tracker.streak_stats(2, start.add_days(7)).unwrap();
    assert_eq!(workday_stats.current_streak, 6);

    // 3. TimesPerWeek(3) habit.
    tracker
        .add_habit(Habit {
            id: 3,
            title: "Strength training".to_owned(),
            kind: HabitKind::Timed { target_minutes: 45 },
            schedule: HabitSchedule::TimesPerWeek(3),
            start_date: start,
            end_date: None,
            grace_days_per_week: 0,
            color_hex: "#EF6C00".to_owned(),
            linked_routine_id: None,
        })
        .unwrap();
    for offset in [0_i64, 2, 4, 7, 9] {
        tracker
            .log_entry(3, start.add_days(offset), 45, None)
            .unwrap();
    }
    let tpw = tracker.streak_stats(3, start.add_days(9)).unwrap();
    assert_eq!(
        tpw.current_streak, 5,
        "3 last week + 2 so far in open current week"
    );
}

#[test]
fn analytics_report_idle_recovery_and_csv_json_markdown_exports() {
    let as_of = NaiveDay::try_new(2026, 11, 28).unwrap();
    let prev_day = as_of.add_days(-2);

    let mut graph = TaskGraph::new();
    graph
        .add_project(Project::new(10, "Ecclesia Core", ProjectMode::Parallel))
        .unwrap();
    let mut t1 = RichTask::new(1, "Implement domain engine");
    t1.project_id = Some(10);
    t1.estimate_minutes = Some(90);
    graph.add_task(t1).unwrap();

    // Entry 1: crosses hour boundaries 09:30 -> 11:15 UTC (105m = 1.75h) at $120/h => $210.00 (21000 cents).
    let e1 = TimeLogEntry {
        id: 1,
        task_id: Some(1),
        project_id: Some(10),
        tags: vec!["rust".to_owned(), "deep,work".to_owned()],
        start_utc_ms: utc_ms(as_of, 9, 30),
        end_utc_ms: utc_ms(as_of, 11, 15),
        billable_cents_per_hour: Some(12_000),
        source: TimeLogSource::Pomodoro,
        billable: true,
        ..TimeLogEntry::default()
    };

    // Entry 2: 2 days earlier, 30m at 14:00 -> 14:30 UTC.
    let e2 = TimeLogEntry {
        id: 2,
        task_id: None,
        project_id: Some(10),
        tags: vec!["planning".to_owned()],
        start_utc_ms: utc_ms(prev_day, 14, 0),
        end_utc_ms: utc_ms(prev_day, 14, 30),
        billable_cents_per_hour: None,
        source: TimeLogSource::Manual,
        ..TimeLogEntry::default()
    };

    // Idle recovery tests.
    let idle_at = utc_ms(as_of, 11, 0);
    let kept = recover_idle_time(&e1, idle_at, IdleDisposition::Keep, 99).unwrap();
    assert_eq!(kept.updated_entry.unwrap().end_utc_ms, e1.end_utc_ms);
    assert!(kept.break_entry.is_none());

    let discarded = recover_idle_time(&e1, idle_at, IdleDisposition::Discard, 99).unwrap();
    assert_eq!(discarded.updated_entry.unwrap().rounded_minutes(), 90);
    assert!(discarded.break_entry.is_none());

    let reassigned = recover_idle_time(&e1, idle_at, IdleDisposition::ReassignBreak, 99).unwrap();
    assert_eq!(reassigned.updated_entry.unwrap().rounded_minutes(), 90);
    let brk = reassigned.break_entry.unwrap();
    assert_eq!(brk.id, 99);
    assert_eq!(brk.rounded_minutes(), 15);
    assert_eq!(brk.tags, vec!["break".to_owned()]);
    assert_eq!(brk.billable_cents_per_hour, None);

    // Full AnalyticsReport.
    let entries = vec![e1, e2];
    let report = AnalyticsReport::compute(&entries, Some(&graph), as_of).unwrap();
    assert_eq!(report.daily_total_minutes, 105);
    assert_eq!(report.weekly_total_minutes, 135);
    assert_eq!(report.total_logged_minutes, 135);
    assert_eq!(report.total_billable_cents, 21_000);
    assert_eq!(report.hourly_histogram[9], 30);
    assert_eq!(report.hourly_histogram[10], 60);
    assert_eq!(report.hourly_histogram[11], 15);
    assert_eq!(report.hourly_histogram[14], 30);
    assert_eq!(report.peak_hour(), Some(10));
    assert_eq!(report.heatmap_365.len(), 365);
    assert_eq!(report.heatmap_365.last().unwrap().day, as_of);
    assert_eq!(report.heatmap_365.last().unwrap().total_minutes, 105);
    assert_eq!(report.estimate_accuracy.estimated_minutes, 90);
    assert_eq!(report.estimate_accuracy.actual_minutes, 105);
    assert!((report.estimate_accuracy.ratio.unwrap() - (105.0 / 90.0)).abs() < 1e-9);

    // CSV exporter escapes commas in tags properly.
    let csv = export_entries_csv(&entries);
    assert!(csv.starts_with("id,task_id,project_id,tags,start_utc_ms,end_utc_ms"));
    assert!(csv.contains("\"rust;deep,work\""));
    assert!(csv.contains(",21000,pomodoro"));

    // JSON round-trip.
    let json = report.export_json().unwrap();
    let roundtrip: AnalyticsReport = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip.total_billable_cents, 21_000);

    // Markdown weekly report.
    let md = report.export_weekly_markdown(Some(&graph));
    assert!(md.contains("# Weekly Productivity Report (2026-11-28)"));
    assert!(md.contains("| Ecclesia Core | 135 |"));
    assert!(md.contains("$210.00"));
}
