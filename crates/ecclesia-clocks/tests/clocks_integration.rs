//! Integration tests exercising public APIs across all `ecclesia-clocks` engines.

use std::time::Duration;

use ecclesia_clocks::alarm::{
    AlarmError, AlarmSpec, DEFAULT_FALL_ASLEEP_LATENCY_MINUTES, DismissalMission, MathDifficulty,
    MissionChallenge, MissionResponse, NagReschedule, NagSchedule, OccurrenceAck, OccurrenceAckLog,
    TimeOfDay, Weekday, WeekdaySet, suggest_bedtimes, suggest_wake_times,
};
use ecclesia_clocks::milestone::{CalendarDate, DayCountMode, Milestone, MilestoneError};
use ecclesia_clocks::multi_timer::{
    MultiTimerBoard, TimerColor, TimerError, TimerExtendStep, TimerId, TimerPresetKind,
    TimerPresetLibrary,
};
use ecclesia_clocks::routine::{
    AdvanceMode, CueKind, RoutineChain, RoutineEvent, RoutineRunner, RoutineStatus, RoutineStep,
};
use ecclesia_clocks::stopwatch::{Stopwatch, format_hh_mm_ss_cc, format_mm_ss_cc};
use ecclesia_clocks::{
    BreakKind, FocusMode, FocusPhase, FocusPreset, FocusSessionDraft, FocusTimer, GardenSpecies,
    format_mm_ss,
};
use ecclesia_temporal::{AbsoluteInstant, FloatingLocal};

#[test]
fn phase0_root_exports_and_flowtime_pause_resume_work() {
    let t0 = AbsoluteInstant::from_utc_ms(1_750_000_000_000);
    assert_eq!(format_mm_ss(Duration::from_millis(60_001)), "01:01");

    let mut timer = FocusTimer::default();
    assert_eq!(timer.preset(), FocusPreset::Pomodoro);
    timer.select_preset(FocusPreset::DeepWork);
    assert_eq!(timer.format_readout(t0), "50:00");

    // Switch into Flowtime (1/4 earned break = 25%) and pause/resume mid-flow.
    timer
        .select_mode(FocusMode::Flowtime { break_divisor: 4 })
        .unwrap();
    timer.toggle(t0);
    let t1 = t0.saturating_add(Duration::from_secs(20 * 60));
    timer.toggle(t1); // pause at 20m
    let t2 = t1.saturating_add(Duration::from_secs(30 * 60)); // paused for 30m
    assert_eq!(timer.elapsed(t2), Duration::from_secs(20 * 60));
    timer.toggle(t2); // resume
    let t3 = t2.saturating_add(Duration::from_secs(60 * 60)); // +60m -> 80m total
    assert_eq!(timer.elapsed(t3), Duration::from_secs(80 * 60));
    assert_eq!(timer.earned_break_at(t3), Duration::from_secs(20 * 60));

    let log = timer
        .complete_focus_session(
            t3,
            FocusSessionDraft {
                task_id: Some(100),
                intention: "Deep kernel debugging".into(),
                reflection: "Root cause isolated".into(),
                distraction_tags: vec!["email".into(), "noise".into()],
                garden_species: None,
            },
        )
        .unwrap();
    assert_eq!(log.garden_species, GardenSpecies::IlluminatedDome);
    assert_eq!(timer.phase(), FocusPhase::Break);
    assert_eq!(timer.break_kind(), BreakKind::Earned);
    assert_eq!(timer.format_readout(t3), "20:00");
}

#[test]
fn multi_timer_handles_all_extend_steps_pause_all_and_missing_ids() {
    let t0 = AbsoluteInstant::from_utc_ms(1_750_000_000_000);
    let mut board = MultiTimerBoard::new();
    let lib = TimerPresetLibrary::default();
    let nap = lib.find_by_kind(TimerPresetKind::PowerNap).unwrap();

    let id1 = board.add_from_preset(nap).unwrap();
    let id2 = board
        .add_timer(
            "Roast",
            Duration::from_secs(10 * 60),
            TimerColor::Terracotta,
        )
        .unwrap();

    board.toggle(id1, t0).unwrap();
    board.start(id2, t0).unwrap();
    board
        .extend_by_step(id2, TimerExtendStep::FiveMinutes)
        .unwrap();
    board
        .extend_by_step(id2, TimerExtendStep::TenMinutes)
        .unwrap();
    assert_eq!(
        board.get(id2).unwrap().target_duration(),
        Duration::from_secs(25 * 60)
    );

    let t1 = t0.saturating_add(Duration::from_secs(5 * 60));
    board.pause_all(t1);
    assert!(!board.get(id1).unwrap().is_running());
    assert!(!board.get(id2).unwrap().is_running());

    let missing = TimerId::new(999);
    assert_eq!(board.start(missing, t1), Err(TimerError::NotFound(missing)));
}

#[test]
fn routine_extend_during_manual_wait_resumes_cleanly() {
    let chain = RoutineChain::new("Evening Wind-Down")
        .with_linked_habit(12)
        .with_step(RoutineStep::new(
            "Reading",
            Duration::from_secs(600),
            AdvanceMode::Manual,
            CueKind::VoicePrompt,
        ));
    let t0 = AbsoluteInstant::from_utc_ms(1_750_000_000_000);
    let mut runner = RoutineRunner::try_new(&chain).unwrap();
    runner.start(t0);

    let t1 = t0.saturating_add(Duration::from_secs(610));
    let events = runner.advance_if_due(t1);
    assert_eq!(
        events,
        vec![RoutineEvent::AwaitingManualAdvance {
            step_index: 0,
            label: "Reading".into(),
        }]
    );
    assert_eq!(runner.status(), RoutineStatus::AwaitingManualAdvance);

    // Extending by +120s puts the step back into Running with 110s left!
    runner.extend_current_step(Duration::from_secs(120));
    assert_eq!(runner.status(), RoutineStatus::Running);
    assert_eq!(runner.remaining_current_step(t1), Duration::from_secs(110));

    let t2 = t1.saturating_add(Duration::from_secs(110));
    let events2 = runner.advance_if_due(t2);
    assert_eq!(events2.len(), 1);
    let done = runner.confirm_manual_advance(t2).unwrap();
    assert_eq!(
        done,
        RoutineEvent::Completed {
            linked_habit_id: Some(12),
            total_elapsed: Duration::from_secs(720),
        }
    );
}

#[test]
fn stopwatch_pause_resume_reset_and_csv_quoting() {
    let t0 = AbsoluteInstant::from_utc_ms(1_750_000_000_000);
    let mut sw = Stopwatch::new();
    sw.toggle(t0);
    let t1 = t0.saturating_add(Duration::from_millis(12_340));
    sw.pause(t1);
    let t2 = t1.saturating_add(Duration::from_secs(60)); // paused
    sw.start(t2);
    let t3 = t2.saturating_add(Duration::from_millis(7_660)); // total 20.00s

    let lap = sw.record_lap(t3, Some("Split \"A\"".into()));
    assert_eq!(lap.split_ms, 20_000);
    assert_eq!(format_mm_ss_cc(sw.elapsed(t3)), "00:20.00");
    assert_eq!(format_hh_mm_ss_cc(sw.elapsed(t3)), "00:00:20.00");

    let csv = sw.to_csv();
    assert!(csv.contains("\"Split \"\"A\"\"\""));

    sw.reset();
    assert!(sw.laps().is_empty());
    assert_eq!(sw.elapsed(t3), Duration::ZERO);
}

#[test]
fn milestone_handles_year_boundary_workdays_and_validation() {
    let dec31 = CalendarDate::try_new(2026, 12, 31).unwrap(); // Thursday
    let jan04 = CalendarDate::try_new(2027, 1, 4).unwrap(); // Monday
    // Calendar days: 4 (Thu, Fri, Sat, Sun -> 2 workdays: Thu & Fri).
    assert_eq!(
        dec31.signed_days_until(jan04, DayCountMode::CalendarDays),
        4
    );
    assert_eq!(
        dec31.signed_days_until(jan04, DayCountMode::WorkdaysOnly),
        2
    );

    let local = FloatingLocal::try_new(2027, 1, 4, 9, 30, 0).unwrap();
    assert_eq!(CalendarDate::from(local), jan04);

    assert_eq!(
        Milestone::try_countdown(1, "Bad", jan04, dec31, DayCountMode::CalendarDays),
        Err(MilestoneError::TargetBeforeStart {
            start: jan04,
            target: dec31,
        })
    );
}

#[test]
fn alarm_oneshot_disabled_invalid_missions_and_nag_caps() {
    let mut oneshot = AlarmSpec {
        id: 2,
        label: "Flight Check-in".into(),
        time_of_day: TimeOfDay::try_new(5, 15).unwrap(),
        repeat_weekdays: WeekdaySet::EMPTY,
        skip_next_date: None,
        crescendo_secs: 0,
        snooze_minutes: 5,
        max_snoozes: 1,
        wake_check_minutes: None,
        mission: DismissalMission::Standard,
        enabled: true,
    };
    let before = FloatingLocal::try_new(2026, 11, 28, 5, 14, 59).unwrap();
    assert_eq!(
        oneshot.next_fire_local(before),
        Some(FloatingLocal::try_new(2026, 11, 28, 5, 15, 0).unwrap())
    );
    let exact = FloatingLocal::try_new(2026, 11, 28, 5, 15, 0).unwrap();
    assert_eq!(
        oneshot.next_fire_local(exact),
        Some(FloatingLocal::try_new(2026, 11, 29, 5, 15, 0).unwrap())
    );
    oneshot.disable();
    assert_eq!(oneshot.next_fire_local(before), None);
    oneshot.enable();
    assert!(oneshot.next_fire_local(before).is_some());

    // WeekdaySet helper checks.
    let set = WeekdaySet::from_weekdays([Weekday::Mon, Weekday::Wed]).without(Weekday::Mon);
    assert!(!set.contains(Weekday::Mon));
    assert!(set.contains(Weekday::Wed));

    // Invalid mission configurations return typed AlarmError.
    assert!(matches!(
        DismissalMission::MemoryGrid {
            grid_size: 3,
            lit_cells: 10
        }
        .generate_challenge(1),
        Err(AlarmError::InvalidMemoryGrid { .. })
    ));
    assert_eq!(
        DismissalMission::TypingAffirmation {
            phrase: "   ".into()
        }
        .generate_challenge(1),
        Err(AlarmError::EmptyAffirmationPhrase)
    );
    assert_eq!(
        DismissalMission::ShakePhone { target_shakes: 0 }.generate_challenge(1),
        Err(AlarmError::ZeroShakeTarget)
    );
    assert_eq!(
        DismissalMission::QrBarcode {
            expected_token: "".into()
        }
        .generate_challenge(1),
        Err(AlarmError::EmptyQrToken)
    );

    // Math Hard determinism & verification.
    let hard = DismissalMission::Math {
        difficulty: MathDifficulty::Hard,
    }
    .generate_challenge(123_456)
    .unwrap();
    if let MissionChallenge::Math {
        expected_answer, ..
    } = &hard
    {
        assert!(
            hard.verify(&MissionResponse::Math {
                answer: *expected_answer
            })
            .is_dismissed()
        );
    } else {
        panic!("expected hard math challenge");
    }

    // Sleep cycle advisor sanity with custom latency.
    let wakes = suggest_wake_times(
        TimeOfDay::try_new(23, 0).unwrap(),
        DEFAULT_FALL_ASLEEP_LATENCY_MINUTES,
    );
    let beds = suggest_bedtimes(
        TimeOfDay::try_new(6, 30).unwrap(),
        DEFAULT_FALL_ASLEEP_LATENCY_MINUTES,
    );
    assert_eq!(wakes.len(), 3);
    assert_eq!(beds.len(), 3);

    // OccurrenceAckLog idempotence & tie-break.
    let mut acks = OccurrenceAckLog::new();
    let t0 = AbsoluteInstant::from_utc_ms(1_750_000_000_000);
    assert!(acks.record(OccurrenceAck {
        alarm_id: 2,
        occurrence_key: "2026-11-28T05:15".into(),
        dismissed_at: t0,
        device_id: "device-z".into(),
    }));
    assert!(acks.record(OccurrenceAck {
        alarm_id: 2,
        occurrence_key: "2026-11-28T05:15".into(),
        dismissed_at: t0,
        device_id: "device-a".into(),
    }));
    assert_eq!(
        acks.get(2, "2026-11-28T05:15").unwrap().device_id,
        "device-a"
    );

    // Nag validation & cap behavior.
    assert_eq!(
        NagSchedule::try_new(t0, Duration::ZERO, 3),
        Err(AlarmError::ZeroNagInterval)
    );
    assert_eq!(
        NagSchedule::try_new(t0, Duration::from_secs(60), 0),
        Err(AlarmError::ZeroMaxNags)
    );
    let mut nag = NagSchedule::try_new(t0, Duration::from_secs(60), 3).unwrap();
    let after_cap = t0.saturating_add(Duration::from_secs(121));
    assert_eq!(nag.next_trigger_at(after_cap), None);
    assert_eq!(nag.fired_count_at(after_cap), 3);

    nag.reschedule(after_cap, NagReschedule::Custom(after_cap), 0);
    assert_eq!(nag.next_trigger_at(after_cap), Some(after_cap));
}
