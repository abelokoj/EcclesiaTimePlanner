//! Comprehensive unit & integration tests for W1-W4 pure-Rust work-time, billing,
//! local-timezone analytics, and opt-in passive activity domain models.

use ecclesia_time_core::{
    ActiveWorkShift, ActivityCategoryKind, ActivityCrumb, ActivityPrivacyPolicy, ActivityRule,
    AnalyticsFilter, AnalyticsReport, BillingContext, BreakDeductionRule, BreakInterval,
    BudgetKind, Client, CurrencyCode, DateRangePreset, ExpenseEntry, IdleDisposition,
    LeaveAllowance, LeaveEntry, LeaveKind, NaiveDay, Project, ProjectBillingConfig, ProjectMode,
    RichTask, RoundingDirection, RoundingIncrement, RoundingRule, TagModifier, TagModifierRule,
    TaskGraph, TimeLogEntry, TimeLogSource, WorkFavorite, WorkSchedule, classify_activity_crumbs,
    cluster_activity_blocks, compute_budget_burn, compute_entry_billing, compute_focus_quality,
    compute_overtime_summary, export_timesheet_html, lock_entries_for_invoice, milestone_work_pace,
    prune_expired_crumbs, resolve_effective_rate_cents,
};

fn utc_ms(day: NaiveDay, hour: u8, minute: u8) -> i64 {
    day.to_epoch_days() * 86_400_000 + i64::from(hour) * 3_600_000 + i64::from(minute) * 60_000
}

// ============================================================================
// W1: TimeLogEntry extensions, breaks, rounding, local TZ analytics & filters
// ============================================================================

#[test]
fn w1_time_log_backward_compat_serde_and_breaks_and_rounding() {
    // Legacy v0.1 JSON without notes/billable/client_id/invoiced_ref/breaks must deserialize cleanly.
    let legacy_json = r#"{
        "id": 7,
        "task_id": 1,
        "project_id": 10,
        "tags": ["rust"],
        "start_utc_ms": 1700000000000,
        "end_utc_ms": 1700003600000,
        "billable_cents_per_hour": 12000,
        "source": "Pomodoro"
    }"#;
    let parsed: TimeLogEntry = serde_json::from_str(legacy_json).expect("legacy json deserializes");
    assert_eq!(parsed.id, 7);
    assert_eq!(parsed.notes, "");
    assert!(!parsed.billable);
    assert_eq!(parsed.client_id, None);
    assert_eq!(parsed.invoiced_ref, None);
    assert!(parsed.breaks.is_empty());
    assert_eq!(parsed.duration_secs(), 3_600);
    assert_eq!(parsed.net_duration_secs(), 3_600);

    // Entry with overlapping breaks + clamping + rounding rules.
    let day = NaiveDay::try_new(2026, 11, 20).unwrap();
    let entry = TimeLogEntry {
        id: 1,
        task_id: None,
        project_id: Some(10),
        tags: vec!["dev".to_owned()],
        start_utc_ms: utc_ms(day, 9, 0),
        end_utc_ms: utc_ms(day, 10, 37),       // 97m gross
        billable_cents_per_hour: Some(12_000), // $120/hr = $2/min
        source: TimeLogSource::WorkClock,
        notes: "Core refactor".to_owned(),
        billable: true,
        client_id: Some(5),
        invoiced_ref: None,
        breaks: vec![
            BreakInterval::new(utc_ms(day, 9, 20), utc_ms(day, 9, 30)), // 10m
            BreakInterval::new(utc_ms(day, 9, 25), utc_ms(day, 9, 35)), // overlaps -> merged = 15m
        ],
    };
    entry.validate().unwrap();
    assert_eq!(entry.duration_secs(), 97 * 60);
    assert_eq!(entry.break_duration_secs(), 15 * 60);
    assert_eq!(entry.net_duration_secs(), 82 * 60); // 82m net

    // Rounding increments & directions on 82m = 4920s.
    let r_15_up = RoundingRule::new(RoundingIncrement::Min15, RoundingDirection::Up);
    assert_eq!(entry.rounded_secs_with_rule(r_15_up), 90 * 60);
    assert_eq!(entry.billable_cents_with_rounding(r_15_up), 18_000); // 1.5h * $120 = $180

    let r_15_down = RoundingRule::new(RoundingIncrement::Min15, RoundingDirection::Down);
    assert_eq!(entry.rounded_secs_with_rule(r_15_down), 75 * 60);
    assert_eq!(entry.billable_cents_with_rounding(r_15_down), 15_000); // 1.25h * $120 = $150

    let r_15_near = RoundingRule::new(RoundingIncrement::Min15, RoundingDirection::Nearest);
    assert_eq!(entry.rounded_secs_with_rule(r_15_near), 75 * 60); // 82m is 7m above 75m (< 7.5m)

    let r_6_up = RoundingRule::new(RoundingIncrement::Min6, RoundingDirection::Up);
    assert_eq!(entry.rounded_secs_with_rule(r_6_up), 84 * 60); // 1.4h
    assert_eq!(entry.billable_cents_with_rounding(r_6_up), 16_800); // 1.4 * $120 = $168

    // Non-billable entry yields 0 billable cents even with a rate attached.
    let mut non_billable = entry.clone();
    non_billable.billable = false;
    assert_eq!(non_billable.billable_cents(), 0);
    assert_eq!(non_billable.billable_cents_with_rounding(r_15_up), 0);

    // Invalid break interval fails validation.
    let mut bad_break = entry;
    bad_break
        .breaks
        .push(BreakInterval::new(utc_ms(day, 10, 0), utc_ms(day, 9, 55)));
    assert!(bad_break.validate().is_err());
}

#[test]
fn w1_local_timezone_attribution_and_date_presets_and_filters() {
    // 2026-11-28 02:00..03:00 UTC is 2026-11-27 21:00..22:00 in UTC-5 (-300 mins).
    let nov_28 = NaiveDay::try_new(2026, 11, 28).unwrap();
    let nov_27 = NaiveDay::try_new(2026, 11, 27).unwrap();

    let late_evening_entry = TimeLogEntry {
        id: 1,
        task_id: None,
        project_id: Some(10),
        tags: vec!["deep".to_owned()],
        start_utc_ms: utc_ms(nov_28, 2, 0),
        end_utc_ms: utc_ms(nov_28, 3, 0),
        billable_cents_per_hour: Some(10_000),
        source: TimeLogSource::WorkClock,
        notes: "Late night work".to_owned(),
        billable: true,
        client_id: Some(1),
        invoiced_ref: None,
        breaks: Vec::new(),
    };

    let daytime_entry = TimeLogEntry {
        id: 2,
        task_id: None,
        project_id: Some(20),
        tags: vec!["admin".to_owned()],
        start_utc_ms: utc_ms(nov_28, 15, 0), // 10:00 local in UTC-5
        end_utc_ms: utc_ms(nov_28, 15, 30),
        billable_cents_per_hour: None,
        source: TimeLogSource::Manual,
        notes: "Admin".to_owned(),
        billable: false,
        client_id: Some(2),
        invoiced_ref: None,
        breaks: Vec::new(),
    };

    let entries = vec![late_evening_entry, daytime_entry];

    // In UTC (tz = 0): both entries land on Nov 28, peak hour is 02:00 UTC.
    let utc_report = AnalyticsReport::compute(&entries, None, nov_28).unwrap();
    assert_eq!(utc_report.daily_total_minutes, 90);
    assert_eq!(utc_report.hourly_histogram[2], 60);
    assert_eq!(utc_report.hourly_histogram[15], 30);

    // In US Eastern (UTC-5 = -300): entry 1 lands on Nov 27 at 21:00 local; entry 2 on Nov 28 at 10:00 local!
    let est_report = AnalyticsReport::compute_with_filter(
        &entries,
        None,
        nov_28,
        -300,
        DateRangePreset::AllTime,
        &AnalyticsFilter::default(),
    )
    .unwrap();
    assert_eq!(
        est_report.daily_total_minutes, 30,
        "only daytime entry on local Nov 28"
    );
    assert_eq!(est_report.weekly_total_minutes, 90);
    assert_eq!(
        est_report.hourly_histogram[21], 60,
        "21:00 local hour bucket"
    );
    assert_eq!(
        est_report.hourly_histogram[10], 30,
        "10:00 local hour bucket"
    );
    assert_eq!(
        est_report.hourly_histogram[2], 0,
        "UTC hour 02 must be empty in EST"
    );
    let nov27_cell = est_report
        .heatmap_365
        .iter()
        .find(|d| d.day == nov_27)
        .unwrap();
    assert_eq!(nov27_cell.total_minutes, 60);
    assert_eq!(nov27_cell.session_count, 1);

    // DateRangePreset::Yesterday relative to Nov 28 in EST captures entry 1 only.
    let yest_report = AnalyticsReport::compute_with_filter(
        &entries,
        None,
        nov_28,
        -300,
        DateRangePreset::Yesterday,
        &AnalyticsFilter::default(),
    )
    .unwrap();
    assert_eq!(yest_report.range_total_minutes, 60);
    assert_eq!(yest_report.billable_minutes, 60);
    assert_eq!(yest_report.non_billable_minutes, 0);

    // AnalyticsFilter by billable_only + client_id + tag + source.
    let filter = AnalyticsFilter {
        client_id: Some(1),
        project_id: Some(10),
        tag: Some("#DEEP".to_owned()),
        billable_only: true,
        source: Some(TimeLogSource::WorkClock),
    };
    let filtered = AnalyticsReport::compute_with_filter(
        &entries,
        None,
        nov_28,
        -300,
        DateRangePreset::AllTime,
        &filter,
    )
    .unwrap();
    assert_eq!(filtered.range_total_minutes, 60);
    assert_eq!(filtered.total_billable_cents, 10_000);

    // Verify DateRangePreset bounds across month/quarter/year boundaries (Jan 2026 -> LastMonth Dec 2025).
    let jan_15 = NaiveDay::try_new(2026, 1, 15).unwrap();
    assert_eq!(
        DateRangePreset::LastMonth.bounds(jan_15),
        Some((
            NaiveDay::try_new(2025, 12, 1).unwrap(),
            NaiveDay::try_new(2025, 12, 31).unwrap(),
        ))
    );
    assert_eq!(
        DateRangePreset::ThisQuarter.bounds(jan_15),
        Some((
            NaiveDay::try_new(2026, 1, 1).unwrap(),
            NaiveDay::try_new(2026, 3, 31).unwrap(),
        ))
    );
    assert_eq!(
        DateRangePreset::YearToDate.bounds(jan_15),
        Some((NaiveDay::try_new(2026, 1, 1).unwrap(), jan_15))
    );
}

// ============================================================================
// W2: ActiveWorkShift, Auto-Break, Overtime Bank, Leave/PTO & Milestone Pace
// ============================================================================

#[test]
fn w2_active_work_shift_breaks_switch_idle_and_auto_deduction() {
    let day = NaiveDay::try_new(2026, 11, 23).unwrap(); // Monday

    let fav = WorkFavorite {
        id: 1,
        label: "Client A - Backend".to_owned(),
        task_id: Some(42),
        project_id: Some(10),
        client_id: Some(3),
        tags: vec!["rust".to_owned()],
        billable: true,
        billable_cents_per_hour: Some(15_000),
    };

    let mut shift = fav.start_shift(utc_ms(day, 8, 0));
    assert!(!shift.is_paused());

    // Pause for 15m coffee break (10:00 -> 10:15).
    shift.pause_break(utc_ms(day, 10, 0)).unwrap();
    assert!(shift.is_paused());
    assert!(shift.pause_break(utc_ms(day, 10, 5)).is_err());
    let brk = shift.resume_break(utc_ms(day, 10, 15)).unwrap();
    assert_eq!(brk.duration_secs(), 15 * 60);
    assert_eq!(shift.elapsed_net_secs(utc_ms(day, 11, 0)), 165 * 60); // 180 - 15 = 165m

    // Switch tasks at 11:00 -> emits segment 1 and starts segment 2 seamlessly.
    let seg1 = shift
        .switch_task(utc_ms(day, 11, 0), 100, Some(99), Some(20), Some(4))
        .unwrap();
    assert_eq!(seg1.id, 100);
    assert_eq!(seg1.source, TimeLogSource::WorkClock);
    assert_eq!(seg1.net_duration_secs(), 165 * 60);
    assert_eq!(shift.started_utc_ms, utc_ms(day, 11, 0));
    assert_eq!(shift.task_id, Some(99));
    assert!(shift.breaks.is_empty());

    // In-shift idle recovery (12:00 -> 12:20 reassigned as break).
    let idle_brk = shift
        .recover_idle(
            utc_ms(day, 12, 0),
            utc_ms(day, 12, 20),
            IdleDisposition::ReassignBreak,
            101,
        )
        .unwrap()
        .expect("break entry created");
    assert_eq!(idle_brk.id, 101);
    assert_eq!(idle_brk.rounded_minutes(), 20);
    assert!(!idle_brk.billable);

    // Clock out at 18:00 (7h gross = 420m > 360m threshold, only 20m recorded break -> auto-deduct 10m more!).
    let rule = BreakDeductionRule {
        enabled: true,
        threshold_minutes: 360,
        deduct_minutes: 30,
        warn_after_minutes: Some(300),
    };
    assert!(rule.should_warn(310));
    let seg2 = shift
        .clock_out(utc_ms(day, 18, 0), 102, Some(&rule))
        .unwrap();
    assert_eq!(seg2.duration_secs(), 420 * 60);
    assert_eq!(
        seg2.break_duration_secs(),
        30 * 60,
        "20m recorded + 10m auto-deducted"
    );
    assert_eq!(seg2.net_duration_secs(), 390 * 60);

    // Direct punch_in + clock_out_with_idle_recovery (Discard).
    let quick_shift = ActiveWorkShift::punch_in(utc_ms(day, 19, 0), None, Some(10), None);
    let rec = quick_shift
        .clock_out_with_idle_recovery(
            utc_ms(day, 19, 45),
            utc_ms(day, 20, 0),
            IdleDisposition::Discard,
            103,
            104,
        )
        .unwrap();
    assert_eq!(rec.updated_entry.unwrap().rounded_minutes(), 45);
    assert!(rec.break_entry.is_none());
}

#[test]
fn w2_overtime_bank_leave_allowance_and_milestone_work_pace() {
    // Week of Mon 2026-11-23 .. Sun 2026-11-29.
    let mon = NaiveDay::try_new(2026, 11, 23).unwrap();
    let tue = mon.add_days(1);
    let wed = mon.add_days(2);
    let thu = mon.add_days(3);
    let fri = mon.add_days(4);

    let schedule = WorkSchedule {
        target_minutes_mon_sun: [480, 480, 480, 480, 480, 0, 0], // 8h Mon-Fri
        daily_overtime_threshold_minutes: 480,
        weekly_overtime_threshold_minutes: 2_400,
        carry_over_minutes: 60, // +1h opening carry-over
        effective_start_day: Some(mon),
        break_deduction: BreakDeductionRule::default(),
    };
    assert_eq!(schedule.weekly_target_minutes(), 2_400);

    // Mon: worked 9h (540m, +60m OT). Tue: worked 8h (480m). Wed: Public Holiday (0 target, 0 worked).
    // Thu: Vacation PTO (0 target, 0 worked). Fri: Comp-Time redeemed (480m target stays -> draws down bank!).
    let entries = vec![
        TimeLogEntry {
            id: 1,
            start_utc_ms: utc_ms(mon, 8, 0),
            end_utc_ms: utc_ms(mon, 17, 0), // 9h
            source: TimeLogSource::WorkClock,
            ..TimeLogEntry::default()
        },
        TimeLogEntry {
            id: 2,
            start_utc_ms: utc_ms(tue, 9, 0),
            end_utc_ms: utc_ms(tue, 17, 0), // 8h
            source: TimeLogSource::WorkClock,
            ..TimeLogEntry::default()
        },
    ];

    let leaves = vec![
        LeaveEntry {
            id: 1,
            kind: LeaveKind::PublicHoliday,
            start_day: wed,
            end_day: wed,
            day_fraction_bps: 10_000,
            note: "Holiday".to_owned(),
        },
        LeaveEntry {
            id: 2,
            kind: LeaveKind::VacationPto,
            start_day: thu,
            end_day: thu,
            day_fraction_bps: 10_000,
            note: "PTO".to_owned(),
        },
        LeaveEntry {
            id: 3,
            kind: LeaveKind::CompTime,
            start_day: fri,
            end_day: fri,
            day_fraction_bps: 10_000,
            note: "Redeem comp-time".to_owned(),
        },
    ];

    // Check as of Thu (before CompTime): worked 17h (1020m), target Mon+Tue = 16h (960m) -> week delta +60m, cumulative +120m (+60 carry-over).
    let thu_ot = compute_overtime_summary(&entries, &schedule, &leaves, thu, 0);
    assert_eq!(thu_ot.today_target_minutes, 0, "PTO zeroes target");
    assert_eq!(thu_ot.week_worked_minutes, 1_020);
    assert_eq!(thu_ot.week_target_minutes, 960);
    assert_eq!(thu_ot.week_delta_minutes, 60);
    assert_eq!(thu_ot.daily_overtime_minutes, 60);
    assert_eq!(thu_ot.cumulative_balance_minutes, 120);

    // Check as of Fri (CompTime redeemed): Fri target stays 480m so cumulative balance draws down by 480m!
    let fri_ot = compute_overtime_summary(&entries, &schedule, &leaves, fri, 0);
    assert_eq!(fri_ot.today_target_minutes, 480);
    assert_eq!(fri_ot.today_delta_minutes, -480);
    assert_eq!(fri_ot.cumulative_balance_minutes, -360);

    // PTO allowance tracking.
    let allowance = LeaveAllowance {
        year: 2026,
        annual_pto_days: 20.0,
        carry_over_pto_days: 2.5,
    };
    assert!((allowance.used_pto_days(&leaves) - 1.0).abs() < 1e-9);
    assert!((allowance.remaining_pto_days(&leaves) - 21.5).abs() < 1e-9);

    // Milestone work pace: Mon..=Fri (5 calendar days), Wed+Thu+Fri are leave/holiday -> 2 working days (Mon, Tue)!
    let pace = milestone_work_pace(mon, fri, 1_200, &schedule, &leaves);
    assert_eq!(pace.calendar_days_remaining, 5);
    assert_eq!(pace.working_days_remaining, 2);
    assert_eq!(pace.excluded_leave_days, 3);
    assert_eq!(pace.available_capacity_minutes, 960);
    assert!((pace.required_minutes_per_workday.unwrap() - 600.0).abs() < 1e-9);
    assert!(pace.over_capacity);
}

// ============================================================================
// W3: Currencies, Rate Cascade, Tag Modifiers, Budgets, Invoice Lock & HTML
// ============================================================================

#[test]
fn w3_currency_rate_cascade_tag_modifiers_budgets_invoice_lock_and_html() {
    assert_eq!(CurrencyCode::Usd.format_minor(12_550), "$125.50");
    assert_eq!(CurrencyCode::Usd.format_minor(-450), "-$4.50");
    assert_eq!(CurrencyCode::Eur.format_minor(9_900), "\u{20AC}99.00");
    assert_eq!(CurrencyCode::Gbp.format_minor(500), "\u{00A3}5.00");
    assert_eq!(CurrencyCode::Ngn.format_minor(250_000), "\u{20A6}2500.00");
    assert_eq!(CurrencyCode::Jpy.format_minor(12_500), "\u{00A5}12500");
    assert_eq!(CurrencyCode::Chf.format_minor(1_005), "CHF 10.05");

    let client = Client {
        id: 1,
        name: "Acme <Corp> & Co".to_owned(),
        currency: CurrencyCode::Usd,
        default_rate_cents_per_hour: Some(10_000), // $100/h
        billing_email: "billing@acme.example".to_owned(),
        billing_address: "100 Main St".to_owned(),
        rounding_rule: RoundingRule::new(RoundingIncrement::Min15, RoundingDirection::Up),
        archived: false,
    };

    let proj_cfg = ProjectBillingConfig {
        project_id: 10,
        client_id: Some(1),
        default_billable: true,
        billable_rate_cents_per_hour: Some(12_000), // $120/h
        cost_rate_cents_per_hour: Some(6_000),      // $60/h
        budget_kind: BudgetKind::Hours,
        budget_limit: 10, // 10 hours
        alert_threshold_pct: 80,
    };

    let day = NaiveDay::try_new(2026, 11, 20).unwrap();
    let e_base = TimeLogEntry {
        id: 1,
        project_id: Some(10),
        client_id: Some(1),
        tags: vec!["overtime".to_owned(), "callout".to_owned()],
        start_utc_ms: utc_ms(day, 9, 0),
        end_utc_ms: utc_ms(day, 17, 30), // 8.5h (85% of 10h budget -> warning_80!)
        billable: true,
        notes: "Emergency <fix> & deploy".to_owned(),
        source: TimeLogSource::WorkClock,
        ..TimeLogEntry::default()
    };

    // Cascade priority: Entry -> Task -> Project -> Client -> Workspace.
    assert_eq!(
        resolve_effective_rate_cents(&e_base, None, Some(&proj_cfg), Some(&client), Some(8_000)),
        Some(12_000)
    );
    assert_eq!(
        resolve_effective_rate_cents(
            &e_base,
            Some(14_000),
            Some(&proj_cfg),
            Some(&client),
            Some(8_000)
        ),
        Some(14_000)
    );
    assert_eq!(
        resolve_effective_rate_cents(&e_base, None, None, Some(&client), Some(8_000)),
        Some(10_000)
    );
    assert_eq!(
        resolve_effective_rate_cents(&e_base, None, None, None, Some(8_000)),
        Some(8_000)
    );

    // Tag modifiers: #overtime = 1.5x, #callout = +$50, #lunch = -30m.
    let modifiers = vec![
        TagModifierRule {
            tag: "overtime".to_owned(),
            modifier: TagModifier::RateMultiplierBps(15_000),
        },
        TagModifierRule {
            tag: "callout".to_owned(),
            modifier: TagModifier::FlatCents(5_000),
        },
        TagModifierRule {
            tag: "lunch".to_owned(),
            modifier: TagModifier::TimeDeltaMinutes(-30),
        },
    ];

    let breakdown =
        compute_entry_billing(&e_base, Some(12_000), &modifiers, RoundingRule::default());
    assert_eq!(breakdown.effective_rate_cents_per_hour, 18_000); // $180/h
    assert_eq!(breakdown.flat_adjustment_cents, 5_000);
    // 8.5h * $180 = $1,530.00 (153,000c) + $50.00 (5,000c) = $1,580.00 (158,000c).
    assert_eq!(breakdown.total_cents, 158_000);

    // Expenses + Hours budget burn at 85% triggers warning_80.
    let expenses = vec![ExpenseEntry {
        id: 1,
        project_id: Some(10),
        client_id: Some(1),
        day,
        category: "Cloud".to_owned(),
        description: "Test runner credit".to_owned(),
        amount_cents: 2_000,
        currency: CurrencyCode::Usd,
        billable: true,
        invoiced_ref: None,
    }];
    let proj_billings = [proj_cfg.clone()];
    let ctx = BillingContext {
        client: Some(&client),
        project_billings: &proj_billings,
        workspace_default_rate_cents: Some(8_000),
        tag_modifiers: &modifiers,
        rounding_rule: RoundingRule::default(),
        tz_offset_minutes: 0,
    };
    let burn = compute_budget_burn(
        &proj_cfg,
        std::slice::from_ref(&e_base),
        &expenses,
        &ctx,
        day,
    );
    assert!((burn.logged_hours - 8.5).abs() < 1e-9);
    assert!((burn.burn_pct - 85.0).abs() < 1e-9);
    assert!(burn.warning_80);
    assert!(!burn.exceeded_100);
    assert_eq!(burn.billed_cents, 160_000);
    assert_eq!(burn.cost_cents, 51_000); // 8.5h * $60

    // FixedFee effective hourly rate & MonthlyRetainerHours month scoping.
    let fixed_cfg = ProjectBillingConfig {
        budget_kind: BudgetKind::FixedFeeCents,
        budget_limit: 170_000, // $1,700 fixed fee
        ..proj_cfg.clone()
    };
    let fixed_burn = compute_budget_burn(&fixed_cfg, std::slice::from_ref(&e_base), &[], &ctx, day);
    assert_eq!(fixed_burn.effective_hourly_rate_cents, Some(20_000)); // $1700 / 8.5h = $200/h

    let retainer_cfg = ProjectBillingConfig {
        budget_kind: BudgetKind::MonthlyRetainerHours,
        budget_limit: 20,
        ..proj_cfg
    };
    let next_month = NaiveDay::try_new(2026, 12, 5).unwrap();
    let retainer_burn = compute_budget_burn(
        &retainer_cfg,
        std::slice::from_ref(&e_base),
        &expenses,
        &ctx,
        next_month,
    );
    assert!(
        (retainer_burn.logged_hours - 0.0).abs() < 1e-9,
        "monthly retainer resets in Dec"
    );

    // Invoice locking is immutable and rejects empty refs.
    let mut entries = vec![e_base];
    assert!(lock_entries_for_invoice(&mut entries, &[1], "   ").is_err());
    assert_eq!(
        lock_entries_for_invoice(&mut entries, &[1], "INV-2026-001").unwrap(),
        1
    );
    assert!(entries[0].is_locked());
    assert_eq!(entries[0].invoiced_ref.as_deref(), Some("INV-2026-001"));
    // Re-locking an already invoiced entry must NOT overwrite its reference.
    assert_eq!(
        lock_entries_for_invoice(&mut entries, &[1], "INV-2026-999").unwrap(),
        0
    );
    assert_eq!(entries[0].invoiced_ref.as_deref(), Some("INV-2026-001"));

    // HTML timesheet export escapes XSS characters and formats currency cleanly.
    let mut graph = TaskGraph::new();
    graph
        .add_project(Project::new(10, "Core <Engine>", ProjectMode::Parallel))
        .unwrap();
    graph.add_task(RichTask::new(1, "Task 1")).unwrap();
    let html = export_timesheet_html(
        "November Timesheet",
        &entries,
        &expenses,
        Some(&graph),
        CurrencyCode::Usd,
        &ctx,
    );
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Acme &lt;Corp&gt; &amp; Co"));
    assert!(html.contains("Emergency &lt;fix&gt; &amp; deploy"));
    assert!(html.contains("Core &lt;Engine&gt;"));
    assert!(html.contains("INV-2026-001"));
    assert!(html.contains("$1600.00"));
}

// ============================================================================
// W4: Activity Privacy Policy, Rule Engine, Clustering, Focus Quality & Pruning
// ============================================================================

#[test]
fn w4_activity_privacy_policy_classification_clustering_focus_and_pruning() {
    let policy = ActivityPrivacyPolicy::default();
    assert!(
        !policy.enabled,
        "passive activity watcher MUST default to disabled"
    );
    assert_eq!(policy.retention_days, 30);
    for term in [
        "1password",
        "bitwarden",
        "keepass",
        "incognito",
        "inprivate",
    ] {
        assert!(
            policy.blocklist_terms.iter().any(|t| t == term),
            "default blocklist missing {term}"
        );
    }
    assert!(policy.is_blocked("1Password.exe", "Vault"));
    assert!(policy.is_blocked("chrome.exe", "Bank - Incognito"));
    assert!(!policy.is_blocked("Code.exe", "work_time.rs - EcclesiaTimePlanner"));

    let day = NaiveDay::try_new(2026, 11, 28).unwrap();
    let rules = vec![
        ActivityRule {
            id: 1,
            name: "Ecclesia Rust".to_owned(),
            app_contains: Some("code".to_owned()),
            title_contains: Some("ecclesia".to_owned()),
            category: ActivityCategoryKind::Productive,
            project_id: Some(10),
            tags: vec!["rust".to_owned()],
            priority: 100,
        },
        ActivityRule {
            id: 2,
            name: "Social Media".to_owned(),
            app_contains: Some("chrome".to_owned()),
            title_contains: Some("feed".to_owned()),
            category: ActivityCategoryKind::Distracting,
            project_id: None,
            tags: vec!["distraction".to_owned()],
            priority: 50,
        },
    ];

    let mut crumbs = vec![
        // Blocked by privacy policy (Bitwarden) -> must be dropped.
        ActivityCrumb {
            start_utc_ms: utc_ms(day, 9, 0),
            end_utc_ms: utc_ms(day, 9, 5),
            app_name: "Bitwarden.exe".to_owned(),
            window_title: "Unlock Vault".to_owned(),
            is_afk: false,
        },
        // AFK crumb -> must be dropped.
        ActivityCrumb {
            start_utc_ms: utc_ms(day, 9, 5),
            end_utc_ms: utc_ms(day, 9, 20),
            app_name: "Code.exe".to_owned(),
            window_title: "EcclesiaTimePlanner".to_owned(),
            is_afk: true,
        },
        // Two adjacent productive Code crumbs separated by 2 minutes (should cluster!).
        ActivityCrumb {
            start_utc_ms: utc_ms(day, 9, 20),
            end_utc_ms: utc_ms(day, 9, 50),
            app_name: "Code.exe".to_owned(),
            window_title: "analytics.rs - EcclesiaTimePlanner".to_owned(),
            is_afk: false,
        },
        ActivityCrumb {
            start_utc_ms: utc_ms(day, 9, 52),
            end_utc_ms: utc_ms(day, 10, 20),
            app_name: "Code.exe".to_owned(),
            window_title: "work_time.rs - EcclesiaTimePlanner".to_owned(),
            is_afk: false,
        },
        // Distracting browser crumb.
        ActivityCrumb {
            start_utc_ms: utc_ms(day, 10, 30),
            end_utc_ms: utc_ms(day, 10, 40),
            app_name: "chrome.exe".to_owned(),
            window_title: "Social Feed".to_owned(),
            is_afk: false,
        },
        // Expired crumb (45 days old).
        ActivityCrumb {
            start_utc_ms: utc_ms(day.add_days(-45), 10, 0),
            end_utc_ms: utc_ms(day.add_days(-45), 10, 15),
            app_name: "Code.exe".to_owned(),
            window_title: "Old EcclesiaTimePlanner".to_owned(),
            is_afk: false,
        },
    ];

    // Prune expired + blocked crumbs first.
    let pruned = prune_expired_crumbs(&mut crumbs, utc_ms(day, 12, 0), &policy);
    assert_eq!(pruned, 2, "Bitwarden blocked + 45d expired crumb pruned");
    assert_eq!(crumbs.len(), 4);

    // Classify drops AFK crumb, leaving 3 active blocks.
    let classified = classify_activity_crumbs(&crumbs, &rules, &policy);
    assert_eq!(classified.len(), 3);
    assert_eq!(classified[0].category, ActivityCategoryKind::Productive);
    assert_eq!(classified[0].project_id, Some(10));
    assert_eq!(classified[2].category, ActivityCategoryKind::Distracting);

    // Cluster with 5-minute max gap merges the two productive Code blocks into one 60-minute block.
    let clustered = cluster_activity_blocks(&classified, 300);
    assert_eq!(clustered.len(), 2);
    assert_eq!(clustered[0].crumb_count, 2);
    assert_eq!(clustered[0].duration_secs(), 60 * 60);

    // One-click conversion into TimeLogEntry.
    let converted = clustered[0].to_time_log_entry(500);
    assert_eq!(converted.id, 500);
    assert_eq!(converted.source, TimeLogSource::ActivityConvert);
    assert_eq!(converted.project_id, Some(10));
    assert_eq!(converted.tags, vec!["rust".to_owned()]);

    // Focus quality scoring + burnout warning on unbroken 4-hour stretch.
    let deep_entry = TimeLogEntry {
        id: 1,
        start_utc_ms: utc_ms(day, 9, 0),
        end_utc_ms: utc_ms(day, 10, 0),
        source: TimeLogSource::WorkClock,
        ..TimeLogEntry::default()
    };
    let fq = compute_focus_quality(std::slice::from_ref(&deep_entry), &clustered, 0);
    assert!(
        fq.score_0_100 >= 75,
        "high deep work ratio should score well: {}",
        fq.score_0_100
    );
    assert!((fq.avg_session_minutes - 60.0).abs() < 1e-9);
    assert!(!fq.burnout_warning);

    let marathon_entry = TimeLogEntry {
        id: 2,
        start_utc_ms: utc_ms(day, 12, 0),
        end_utc_ms: utc_ms(day, 16, 0), // 4h unbroken with zero breaks -> burnout warning!
        source: TimeLogSource::WorkClock,
        ..TimeLogEntry::default()
    };
    let fq_burnout = compute_focus_quality(&[marathon_entry], &[], 0);
    assert!(fq_burnout.burnout_warning);
}
