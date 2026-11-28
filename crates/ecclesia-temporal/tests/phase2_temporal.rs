//! Comprehensive Phase 2 integration and property tests for `ecclesia-temporal`.

use std::collections::BTreeMap;

use ecclesia_temporal::{
    AbsoluteInstant, ByteSpan, CivilDate, CivilTime, DstAdjustment, DstDirection, FloatingLocal,
    Frequency, GeoCoordinates, MonthlyRule, OccurrenceOverride, OccurrenceStatus, OverlapQuality,
    PinnedCity, QuotaPeriod, RRuleSpec, RecurrenceRule, RecurrenceUnit, ReminderSpec,
    SolarAnchorContext, SolarEvent, TaskPriority, TemporalError, TimeMathKind, TimeMathValue,
    TimeRange, TokenKind, Weekday, WeekdayRule, WorkingBand, WorkingHours, ZonedDateTime,
    compute_solar_times, compute_solar_times_in_tz, convert_instant,
    convert_instant_with_reference, evaluate_time_math, expand_occurrences,
    expand_occurrences_with_solar, next_after_completion, parse_task_input,
    parse_task_input_with_escaped, remaining_quota, resolve_floating, upcoming_dst_transition,
    world_overlap_strip,
};
use proptest::prelude::*;

fn date(y: i32, m: u8, d: u8) -> CivilDate {
    CivilDate::try_new(y, m, d).expect("valid test date")
}

fn dt(y: i32, m: u8, d: u8, h: u8, min: u8, s: u8) -> FloatingLocal {
    FloatingLocal::try_new(y, m, d, h, min, s).expect("valid test datetime")
}

fn time(h: u8, m: u8) -> CivilTime {
    CivilTime::try_new(h, m, 0).expect("valid test time")
}

fn minutes_diff(actual: FloatingLocal, expected_hour: u8, expected_minute: u8) -> i32 {
    let a = i32::from(actual.hour) * 60 + i32::from(actual.minute);
    let e = i32::from(expected_hour) * 60 + i32::from(expected_minute);
    (a - e).abs()
}

// ============================================================================
// 1. Offline IANA Timezone, DST, Flights & World Clock
// ============================================================================

#[test]
fn dst_america_new_york_spring_gap_and_fall_fold() {
    // Spring forward: 2026-03-08 02:00 EST -> 03:00 EDT.
    // 02:30 does not exist -> resolves to exact transition instant 03:00 EDT.
    let gap = resolve_floating(dt(2026, 3, 8, 2, 30, 0), "America/New_York").unwrap();
    assert_eq!(gap.adjustment, DstAdjustment::GapShifted);
    assert_eq!(gap.resolved_local, dt(2026, 3, 8, 3, 0, 0));
    assert_eq!(gap.utc_offset_seconds, -4 * 3_600);
    assert_eq!(gap.abbreviation, "EDT");
    assert!(gap.is_dst);

    // Fall back: 2026-11-01 02:00 EDT -> 01:00 EST.
    // 01:30 occurs twice -> resolves to FIRST occurrence (EDT, -04:00).
    let fold = resolve_floating(dt(2026, 11, 1, 1, 30, 0), "America/New_York").unwrap();
    assert_eq!(fold.adjustment, DstAdjustment::FoldFirst);
    assert_eq!(fold.resolved_local, dt(2026, 11, 1, 1, 30, 0));
    assert_eq!(fold.utc_offset_seconds, -4 * 3_600);
    assert_eq!(fold.abbreviation, "EDT");
    assert!(fold.is_dst);

    // One hour later in physical time is the second 01:30 (EST, -05:00).
    let second_occurrence = AbsoluteInstant::from_utc_ms(fold.instant.utc_ms() + 3_600_000);
    let reading = convert_instant(second_occurrence, "America/New_York").unwrap();
    assert_eq!(reading.local, dt(2026, 11, 1, 1, 30, 0));
    assert_eq!(reading.utc_offset_seconds, -5 * 3_600);
    assert_eq!(reading.abbreviation, "EST");
    assert!(!reading.is_dst);
}

#[test]
fn dst_europe_london_spring_gap_and_fall_fold() {
    // 2026-03-29 01:00 GMT -> 02:00 BST.
    let gap = resolve_floating(dt(2026, 3, 29, 1, 30, 0), "Europe/London").unwrap();
    assert_eq!(gap.adjustment, DstAdjustment::GapShifted);
    assert_eq!(gap.resolved_local, dt(2026, 3, 29, 2, 0, 0));
    assert_eq!(gap.utc_offset_seconds, 3_600);
    assert_eq!(gap.abbreviation, "BST");

    // 2026-10-25 02:00 BST -> 01:00 GMT.
    let fold = resolve_floating(dt(2026, 10, 25, 1, 30, 0), "Europe/London").unwrap();
    assert_eq!(fold.adjustment, DstAdjustment::FoldFirst);
    assert_eq!(fold.resolved_local, dt(2026, 10, 25, 1, 30, 0));
    assert_eq!(fold.utc_offset_seconds, 3_600);
    assert_eq!(fold.abbreviation, "BST");
}

#[test]
fn dst_australia_lord_howe_30_minute_shift() {
    // Australia/Lord_Howe shifts by 30 minutes (+10:30 <-> +11:00).
    // Spring forward: 2026-10-04 02:00 (+10:30) -> 02:30 (+11:00).
    let gap = resolve_floating(dt(2026, 10, 4, 2, 15, 0), "Australia/Lord_Howe").unwrap();
    assert_eq!(gap.adjustment, DstAdjustment::GapShifted);
    assert_eq!(gap.resolved_local, dt(2026, 10, 4, 2, 30, 0));
    assert_eq!(gap.utc_offset_seconds, 11 * 3_600);

    // Fall back: 2026-04-05 02:00 (+11:00) -> 01:30 (+10:30).
    let fold = resolve_floating(dt(2026, 4, 5, 1, 45, 0), "Australia/Lord_Howe").unwrap();
    assert_eq!(fold.adjustment, DstAdjustment::FoldFirst);
    assert_eq!(fold.resolved_local, dt(2026, 4, 5, 1, 45, 0));
    assert_eq!(fold.utc_offset_seconds, 11 * 3_600);

    // Upcoming transition check verifies exact +30m delta.
    let before_spring = resolve_floating(dt(2026, 10, 1, 12, 0, 0), "Australia/Lord_Howe").unwrap();
    let info = upcoming_dst_transition(before_spring.instant, "Australia/Lord_Howe", 7)
        .unwrap()
        .expect("spring transition within 7 days");
    assert_eq!(info.direction, DstDirection::SpringForward);
    assert_eq!(info.delta_minutes, 30);
    assert_eq!(info.local_after, dt(2026, 10, 4, 2, 30, 0));

    // Fall-back upcoming transition verifies -30m delta.
    let before_fall = resolve_floating(dt(2026, 4, 1, 12, 0, 0), "Australia/Lord_Howe").unwrap();
    let fall_info = upcoming_dst_transition(before_fall.instant, "Australia/Lord_Howe", 7)
        .unwrap()
        .expect("fall transition within 7 days");
    assert_eq!(fall_info.direction, DstDirection::FallBack);
    assert_eq!(fall_info.delta_minutes, -30);
}

#[test]
fn timezone_flight_simulation_floating_vs_zoned() {
    // 1. Floating wake-up alarm at 07:00 stays 07:00 local after flying NYC -> Tokyo.
    let wakeup = dt(2026, 11, 28, 7, 0, 0);
    let nyc_alarm = resolve_floating(wakeup, "America/New_York").unwrap();
    let tokyo_alarm = resolve_floating(wakeup, "Asia/Tokyo").unwrap();
    assert_eq!(nyc_alarm.resolved_local.time(), time(7, 0));
    assert_eq!(tokyo_alarm.resolved_local.time(), time(7, 0));
    // Tokyo is 14 hours ahead of EST (-05:00 vs +09:00), so Tokyo 07:00 occurs 14h earlier in UTC.
    assert_eq!(
        nyc_alarm.instant.utc_ms() - tokyo_alarm.instant.utc_ms(),
        14 * 3_600_000
    );

    // 2. Zoned international meeting at 14:00 EST maps to one fixed physical instant.
    let meeting = ZonedDateTime::try_new(dt(2026, 11, 28, 14, 0, 0), "America/New_York").unwrap();
    let resolved = meeting.resolve().unwrap();
    let in_tokyo =
        convert_instant_with_reference(resolved.instant, "Asia/Tokyo", "America/New_York").unwrap();
    assert_eq!(in_tokyo.local, dt(2026, 11, 29, 4, 0, 0));
    assert_eq!(in_tokyo.day_delta, 1);
    assert_eq!(in_tokyo.working_band, WorkingBand::Sleep);

    let in_london =
        convert_instant_with_reference(resolved.instant, "Europe/London", "America/New_York")
            .unwrap();
    assert_eq!(in_london.local, dt(2026, 11, 28, 19, 0, 0));
    assert_eq!(in_london.day_delta, 0);
    assert_eq!(in_london.working_band, WorkingBand::Evening);
}

#[test]
fn world_overlap_strip_finds_transatlantic_business_overlap_and_formats_summary() {
    let cities = vec![
        PinnedCity::new("New York", "America/New_York"),
        PinnedCity::new("London", "Europe/London"),
    ];
    let strip = world_overlap_strip(&cities, date(2026, 11, 28)).unwrap();
    assert_eq!(strip.slices.len(), 24);

    // In winter: NYC is UTC-5, London is UTC+0.
    // 14:00Z..17:00Z -> NYC 09:00..12:00 (Business), London 14:00..17:00 (Business).
    let ideal_hours: Vec<u8> = strip
        .slices
        .iter()
        .filter(|s| s.quality == OverlapQuality::Ideal)
        .map(|s| s.utc_hour)
        .collect();
    assert_eq!(ideal_hours, vec![14, 15, 16, 17]);

    let summary = strip.format_meeting_summary(15, 60).unwrap();
    assert!(summary.contains("New York 10:00-11:00 EST"), "{summary}");
    assert!(summary.contains("London 15:00-16:00 GMT"), "{summary}");

    // Custom working hours validation.
    assert!(WorkingHours::try_new(7, 9, 17, 22).is_ok());
    assert!(WorkingHours::try_new(10, 9, 17, 22).is_err());
}

#[test]
fn invalid_timezones_return_clear_errors() {
    assert_eq!(
        resolve_floating(dt(2026, 1, 1, 9, 0, 0), ""),
        Err(TemporalError::EmptyTimezone)
    );
    assert!(matches!(
        resolve_floating(dt(2026, 1, 1, 9, 0, 0), "Nowhere/Unknown"),
        Err(TemporalError::UnknownTimezone(_))
    ));
}

// ============================================================================
// 2. Pure-Rust Recurrence Engine
// ============================================================================

#[test]
fn rrule_rfc5545_parse_format_round_trip() {
    let cases = [
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,FR",
        "FREQ=MONTHLY;BYDAY=2TU",
        "FREQ=MONTHLY;BYDAY=-1FR",
        "FREQ=MONTHLY;BYMONTHDAY=31;COUNT=6",
        "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
        "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=29;UNTIL=20321231",
    ];
    for raw in cases {
        let parsed = RRuleSpec::parse_rfc5545(raw).unwrap();
        assert_eq!(parsed.to_rfc5545(), raw, "round-trip mismatch for {raw}");
    }
    assert_eq!(
        RRuleSpec::parse_rfc5545("RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1")
            .unwrap()
            .monthly_rule,
        MonthlyRule::LastBusinessDay
    );
}

#[test]
fn rrule_expansion_nth_weekday_eom_clamping_last_business_day_and_leap_day() {
    let empty = BTreeMap::new();

    // 2nd Tuesday of each month in Q1 2026.
    let second_tue = RRuleSpec::parse_rfc5545("FREQ=MONTHLY;BYDAY=2TU").unwrap();
    let occs = expand_occurrences(
        &RecurrenceRule::RRule(second_tue),
        dt(2026, 1, 1, 9, 0, 0),
        date(2026, 1, 1),
        date(2026, 3, 31),
        &empty,
        50,
    )
    .unwrap();
    let dates: Vec<CivilDate> = occs.iter().map(|o| o.original_date).collect();
    assert_eq!(
        dates,
        vec![date(2026, 1, 13), date(2026, 2, 10), date(2026, 3, 10)]
    );

    // Last Friday (-1FR) of each month in Q1 2026.
    let last_fri = RRuleSpec::parse_rfc5545("FREQ=MONTHLY;BYDAY=-1FR").unwrap();
    let occs = expand_occurrences(
        &RecurrenceRule::RRule(last_fri),
        dt(2026, 1, 1, 16, 0, 0),
        date(2026, 1, 1),
        date(2026, 3, 31),
        &empty,
        50,
    )
    .unwrap();
    let dates: Vec<CivilDate> = occs.iter().map(|o| o.original_date).collect();
    assert_eq!(
        dates,
        vec![date(2026, 1, 30), date(2026, 2, 27), date(2026, 3, 27)]
    );

    // Smart EOM clamping for day 31 across Jan-May 2024 (leap year!) and Feb 2025.
    let eom31 = RRuleSpec::parse_rfc5545("FREQ=MONTHLY;BYMONTHDAY=31").unwrap();
    let occs = expand_occurrences(
        &RecurrenceRule::RRule(eom31),
        dt(2024, 1, 31, 8, 0, 0),
        date(2024, 1, 1),
        date(2024, 5, 31),
        &empty,
        50,
    )
    .unwrap();
    let dates: Vec<CivilDate> = occs.iter().map(|o| o.original_date).collect();
    assert_eq!(
        dates,
        vec![
            date(2024, 1, 31),
            date(2024, 2, 29),
            date(2024, 3, 31),
            date(2024, 4, 30),
            date(2024, 5, 31),
        ]
    );

    // Last business day: May 2026 ends on Sunday May 31 -> Friday May 29!
    let mut lbd = RRuleSpec::new(Frequency::Monthly);
    lbd.monthly_rule = MonthlyRule::LastBusinessDay;
    let occs = expand_occurrences(
        &RecurrenceRule::RRule(lbd),
        dt(2026, 4, 1, 9, 0, 0),
        date(2026, 4, 1),
        date(2026, 6, 30),
        &empty,
        50,
    )
    .unwrap();
    let dates: Vec<CivilDate> = occs.iter().map(|o| o.original_date).collect();
    assert_eq!(
        dates,
        vec![date(2026, 4, 30), date(2026, 5, 29), date(2026, 6, 30)]
    );

    // Yearly leap-day Feb 29 clamps to Feb 28 in non-leap years and returns to Feb 29 in 2028.
    let yearly = RRuleSpec::new(Frequency::Yearly);
    let occs = expand_occurrences(
        &RecurrenceRule::RRule(yearly),
        dt(2024, 2, 29, 10, 0, 0),
        date(2024, 1, 1),
        date(2028, 12, 31),
        &empty,
        50,
    )
    .unwrap();
    let dates: Vec<CivilDate> = occs.iter().map(|o| o.original_date).collect();
    assert_eq!(
        dates,
        vec![
            date(2024, 2, 29),
            date(2025, 2, 28),
            date(2026, 2, 28),
            date(2027, 2, 28),
            date(2028, 2, 29),
        ]
    );
}

#[test]
fn rrule_exdates_rdates_and_sparse_overrides() {
    let mut spec = RRuleSpec::new(Frequency::Daily);
    spec.exdates = vec![date(2026, 11, 3)];
    spec.rdates = vec![date(2026, 11, 10)];
    spec.until = Some(date(2026, 11, 5));

    let mut overrides = BTreeMap::new();
    overrides.insert(date(2026, 11, 1), OccurrenceOverride::Completed);
    overrides.insert(date(2026, 11, 2), OccurrenceOverride::Skipped);
    // Snooze Nov 4 to Nov 7 at 15:30.
    overrides.insert(
        date(2026, 11, 4),
        OccurrenceOverride::SnoozedTo(dt(2026, 11, 7, 15, 30, 0)),
    );

    let occs = expand_occurrences(
        &RecurrenceRule::RRule(spec),
        dt(2026, 11, 1, 9, 0, 0),
        date(2026, 11, 1),
        date(2026, 11, 12),
        &overrides,
        50,
    )
    .unwrap();

    // Expected:
    // - Nov 1: Completed
    // - Nov 2: Skipped (omitted)
    // - Nov 3: EXDATE (omitted)
    // - Nov 5: Scheduled
    // - Nov 4 -> Snoozed to Nov 7 15:30
    // - Nov 10: RDATE Scheduled
    assert_eq!(occs.len(), 4);
    assert_eq!(occs[0].original_date, date(2026, 11, 1));
    assert_eq!(occs[0].status, OccurrenceStatus::Completed);
    assert_eq!(occs[1].original_date, date(2026, 11, 5));
    assert_eq!(occs[1].status, OccurrenceStatus::Scheduled);
    assert_eq!(occs[2].original_date, date(2026, 11, 4));
    assert_eq!(occs[2].effective_local, dt(2026, 11, 7, 15, 30, 0));
    assert_eq!(occs[2].status, OccurrenceStatus::Snoozed);
    assert_eq!(occs[3].original_date, date(2026, 11, 10));
    assert_eq!(occs[3].status, OccurrenceStatus::Scheduled);
}

#[test]
fn after_completion_times_per_period_and_solar_anchor_rules() {
    // AfterCompletion (`every! 10 days`): completed Nov 5 -> next due Nov 15.
    assert_eq!(
        next_after_completion(date(2026, 11, 5), 10, RecurrenceUnit::Days),
        date(2026, 11, 15)
    );
    let mut overrides = BTreeMap::new();
    overrides.insert(date(2026, 11, 5), OccurrenceOverride::Completed);
    let rule = RecurrenceRule::AfterCompletion {
        amount: 10,
        unit: RecurrenceUnit::Days,
    };
    let occs = expand_occurrences(
        &rule,
        dt(2026, 11, 1, 8, 0, 0),
        date(2026, 11, 1),
        date(2026, 11, 30),
        &overrides,
        20,
    )
    .unwrap();
    assert_eq!(occs.len(), 2);
    assert_eq!(occs[0].status, OccurrenceStatus::Completed);
    assert_eq!(occs[1].original_date, date(2026, 11, 15));
    assert_eq!(occs[1].status, OccurrenceStatus::Scheduled);

    // TimesPerPeriod (`3 times per week`): 2 done in week -> 1 remaining.
    let done = vec![date(2026, 11, 23), date(2026, 11, 25)];
    assert_eq!(
        remaining_quota(&done, date(2026, 11, 28), 3, QuotaPeriod::Week),
        1
    );

    // SolarAnchor: 30 minutes before NYC sunrise.
    let solar_rule = RecurrenceRule::SolarAnchor {
        event: SolarEvent::Sunrise,
        offset_minutes: -30,
    };
    let ctx = SolarAnchorContext {
        coordinates: GeoCoordinates::try_new(40.7128, -74.0060).unwrap(),
        tz_id: "America/New_York".to_owned(),
    };
    let solar_occs = expand_occurrences_with_solar(
        &solar_rule,
        dt(2026, 6, 21, 0, 0, 0),
        date(2026, 6, 21),
        date(2026, 6, 21),
        &BTreeMap::new(),
        5,
        Some(&ctx),
    )
    .unwrap();
    assert_eq!(solar_occs.len(), 1);
    // NYC sunrise on June 21 is ~05:25 EDT -> -30m is ~04:55 EDT.
    assert!(
        minutes_diff(solar_occs[0].effective_local, 4, 55) <= 5,
        "got {}",
        solar_occs[0].effective_local
    );
}

// ============================================================================
// 3. Offline NOAA Solar Ephemeris
// ============================================================================

#[test]
fn noaa_solar_accuracy_nyc_london_sydney_and_polar_handling() {
    // New York City (40.7128 N, -74.0060 W)
    // Summer solstice 2026-06-21 (EDT): sunrise ~05:25, sunset ~20:31.
    let nyc_summer =
        compute_solar_times_in_tz(40.7128, -74.0060, 2026, 6, 21, "America/New_York").unwrap();
    assert!(
        minutes_diff(nyc_summer.sunrise.unwrap(), 5, 25) <= 5,
        "NYC summer sunrise: {:?}",
        nyc_summer.sunrise
    );
    assert!(
        minutes_diff(nyc_summer.sunset.unwrap(), 20, 31) <= 5,
        "NYC summer sunset: {:?}",
        nyc_summer.sunset
    );
    assert!(nyc_summer.civil_dawn.unwrap() < nyc_summer.sunrise.unwrap());
    assert!(nyc_summer.sunset.unwrap() < nyc_summer.civil_dusk.unwrap());

    // NYC vernal equinox 2026-03-20 (EDT): sunrise ~06:58, sunset ~19:08.
    let nyc_eq =
        compute_solar_times_in_tz(40.7128, -74.0060, 2026, 3, 20, "America/New_York").unwrap();
    assert!(
        minutes_diff(nyc_eq.sunrise.unwrap(), 6, 58) <= 5,
        "NYC equinox sunrise: {:?}",
        nyc_eq.sunrise
    );
    assert!(
        minutes_diff(nyc_eq.sunset.unwrap(), 19, 8) <= 5,
        "NYC equinox sunset: {:?}",
        nyc_eq.sunset
    );

    // London (51.5074 N, -0.1278 W)
    // Summer solstice 2026-06-21 (BST): sunrise ~04:43, sunset ~21:21.
    let lon_summer =
        compute_solar_times_in_tz(51.5074, -0.1278, 2026, 6, 21, "Europe/London").unwrap();
    assert!(
        minutes_diff(lon_summer.sunrise.unwrap(), 4, 43) <= 5,
        "London summer sunrise: {:?}",
        lon_summer.sunrise
    );
    assert!(
        minutes_diff(lon_summer.sunset.unwrap(), 21, 21) <= 5,
        "London summer sunset: {:?}",
        lon_summer.sunset
    );

    // Sydney (-33.8688 S, +151.2093 E)
    // Southern winter solstice 2026-06-21 (AEST): sunrise ~07:00, sunset ~16:54.
    let syd_winter =
        compute_solar_times_in_tz(-33.8688, 151.2093, 2026, 6, 21, "Australia/Sydney").unwrap();
    assert!(
        minutes_diff(syd_winter.sunrise.unwrap(), 7, 0) <= 5,
        "Sydney winter sunrise: {:?}",
        syd_winter.sunrise
    );
    assert!(
        minutes_diff(syd_winter.sunset.unwrap(), 16, 54) <= 5,
        "Sydney winter sunset: {:?}",
        syd_winter.sunset
    );

    // Southern summer solstice 2026-12-21 (AEDT): sunrise ~05:40, sunset ~20:06.
    let syd_summer =
        compute_solar_times_in_tz(-33.8688, 151.2093, 2026, 12, 21, "Australia/Sydney").unwrap();
    assert!(
        minutes_diff(syd_summer.sunrise.unwrap(), 5, 40) <= 5,
        "Sydney summer sunrise: {:?}",
        syd_summer.sunrise
    );
    assert!(
        minutes_diff(syd_summer.sunset.unwrap(), 20, 6) <= 5,
        "Sydney summer sunset: {:?}",
        syd_summer.sunset
    );

    // Polar Day (Longyearbyen, Svalbard 78.2232 N, 15.6267 E on June 21): sun never sets!
    let polar_day = compute_solar_times(78.2232, 15.6267, 2026, 6, 21).unwrap();
    assert!(polar_day.sunrise.is_none());
    assert!(polar_day.sunset.is_none());
    assert!(polar_day.civil_dawn.is_none());
    assert!(polar_day.civil_dusk.is_none());

    // Polar Night (Longyearbyen on Dec 21): sun never rises or reaches civil twilight!
    let polar_night = compute_solar_times(78.2232, 15.6267, 2026, 12, 21).unwrap();
    assert!(polar_night.sunrise.is_none());
    assert!(polar_night.sunset.is_none());
    assert!(polar_night.civil_dawn.is_none());
    assert!(polar_night.civil_dusk.is_none());
}

// ============================================================================
// 4. Natural Language Task Parser (25+ cases)
// ============================================================================

#[test]
fn nlp_comprehensive_25_plus_cases() {
    // Reference date: Saturday, 2026-11-28.
    let ref_date = date(2026, 11, 28);

    // 1. Full kitchen-sink task.
    let p = parse_task_input(
        "Prepare Q4 board deck tomorrow 9am..11am !p1 #work @desk ~2h remind 1d before nag 5m",
        ref_date,
    );
    assert_eq!(p.clean_title, "Prepare Q4 board deck");
    assert_eq!(p.due_date, Some(date(2026, 11, 29)));
    assert_eq!(
        p.time_range,
        Some(TimeRange {
            start: time(9, 0),
            end: Some(time(11, 0))
        })
    );
    assert_eq!(p.priority, Some(TaskPriority::P1));
    assert_eq!(p.project.as_deref(), Some("work"));
    assert_eq!(p.contexts, vec!["desk"]);
    assert_eq!(p.estimate_minutes, Some(120));
    assert_eq!(
        p.reminders,
        vec![
            ReminderSpec::Before { minutes: 1_440 },
            ReminderSpec::Nag {
                interval_minutes: 5
            },
        ]
    );

    // 2. Today + 24h time.
    let p = parse_task_input("Call plumber today 14:30 @phone", ref_date);
    assert_eq!(p.clean_title, "Call plumber");
    assert_eq!(p.due_date, Some(ref_date));
    assert_eq!(
        p.time_range,
        Some(TimeRange {
            start: time(14, 30),
            end: None
        })
    );
    assert_eq!(p.contexts, vec!["phone"]);

    // 3. `at 4pm` + bare priority `p2`.
    let p = parse_task_input("Dentist appointment at 4pm p2", ref_date);
    assert_eq!(p.clean_title, "Dentist appointment");
    assert_eq!(
        p.time_range,
        Some(TimeRange {
            start: time(16, 0),
            end: None
        })
    );
    assert_eq!(p.priority, Some(TaskPriority::P2));

    // 4. `every day` recurrence.
    let p = parse_task_input("Morning prayer every day at 6:30am @home ~30m", ref_date);
    assert_eq!(p.clean_title, "Morning prayer");
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::RRule(RRuleSpec::new(Frequency::Daily)))
    );
    assert_eq!(p.estimate_minutes, Some(30));

    // 5. `every weekday`.
    let p = parse_task_input("Standup every weekday 09:00..09:15 #eng", ref_date);
    assert_eq!(p.clean_title, "Standup");
    assert_eq!(p.project.as_deref(), Some("eng"));
    assert!(matches!(
        p.recurrence,
        Some(RecurrenceRule::RRule(ref s)) if s.by_weekday.len() == 5
    ));

    // 6. `every fri`.
    let p = parse_task_input("Weekly review every fri ~1h 30m", ref_date);
    assert_eq!(p.clean_title, "Weekly review");
    assert_eq!(p.estimate_minutes, Some(90));
    assert!(matches!(
        p.recurrence,
        Some(RecurrenceRule::RRule(ref s)) if s.by_weekday == vec![WeekdayRule::every(Weekday::Friday)]
    ));

    // 7. `every 2 weeks`.
    let p = parse_task_input("Sprint retro every 2 weeks #product", ref_date);
    assert_eq!(p.clean_title, "Sprint retro");
    assert!(matches!(
        p.recurrence,
        Some(RecurrenceRule::RRule(ref s)) if s.frequency == Frequency::Weekly && s.interval == 2
    ));

    // 8. `every! 10 days` (after completion).
    let p = parse_task_input("Water monstera every! 10 days @home", ref_date);
    assert_eq!(p.clean_title, "Water monstera");
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::AfterCompletion {
            amount: 10,
            unit: RecurrenceUnit::Days
        })
    );

    // 9. `every! 2 weeks`.
    let p = parse_task_input("Replace HVAC filter every! 2 weeks", ref_date);
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::AfterCompletion {
            amount: 2,
            unit: RecurrenceUnit::Weeks
        })
    );

    // 10. `every! 1 month`.
    let p = parse_task_input("Back up cold storage every! 1 month", ref_date);
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::AfterCompletion {
            amount: 1,
            unit: RecurrenceUnit::Months
        })
    );

    // 11. `every last business day`.
    let p = parse_task_input("Run payroll every last business day #finance !p1", ref_date);
    assert_eq!(p.clean_title, "Run payroll");
    assert!(matches!(
        p.recurrence,
        Some(RecurrenceRule::RRule(ref s)) if s.monthly_rule == MonthlyRule::LastBusinessDay
    ));

    // 12. `every 2nd tue`.
    let p = parse_task_input("Patch Tuesday audit every 2nd tue", ref_date);
    assert!(matches!(
        p.recurrence,
        Some(RecurrenceRule::RRule(ref s))
            if s.frequency == Frequency::Monthly
                && s.by_weekday == vec![WeekdayRule::nth(2, Weekday::Tuesday).unwrap()]
    ));

    // 13. `every mon,wed,fri`.
    let p = parse_task_input("Strength training every mon,wed,fri ~45m", ref_date);
    assert_eq!(p.estimate_minutes, Some(45));
    assert!(matches!(
        p.recurrence,
        Some(RecurrenceRule::RRule(ref s)) if s.by_weekday.len() == 3
    ));

    // 14. `3 times per week`.
    let p = parse_task_input("Run 5k 3 times per week #health", ref_date);
    assert_eq!(p.clean_title, "Run 5k");
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::TimesPerPeriod {
            count: 3,
            period: QuotaPeriod::Week
        })
    );

    // 15. `10x/month`.
    let p = parse_task_input("Read papers 10x/month #research", ref_date);
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::TimesPerPeriod {
            count: 10,
            period: QuotaPeriod::Month
        })
    );

    // 16. `every sunrise`.
    let p = parse_task_input("Open blinds every sunrise @home", ref_date);
    assert_eq!(
        p.recurrence,
        Some(RecurrenceRule::SolarAnchor {
            event: SolarEvent::Sunrise,
            offset_minutes: 0
        })
    );

    // 17. Explicit ISO date.
    let p = parse_task_input("File taxes 2027-04-15 !p1", ref_date);
    assert_eq!(p.due_date, Some(date(2027, 4, 15)));
    assert_eq!(p.clean_title, "File taxes");

    // 18. Month + day (upcoming year inference: Mar 15 after Nov 28 -> 2027-03-15).
    let p = parse_task_input("Renew passport mar 15", ref_date);
    assert_eq!(p.due_date, Some(date(2027, 3, 15)));

    // 19. Day + month + year.
    let p = parse_task_input("Conference talk 12 dec 2026 #speaking", ref_date);
    assert_eq!(p.due_date, Some(date(2026, 12, 12)));

    // 20. Relative `in 3 days`.
    let p = parse_task_input("Follow up with vendor in 3 days", ref_date);
    assert_eq!(p.due_date, Some(date(2026, 12, 1)));

    // 21. Compact `+2w`.
    let p = parse_task_input("Check shipment +2w", ref_date);
    assert_eq!(p.due_date, Some(date(2026, 12, 12)));

    // 22. `next mon` (from Saturday Nov 28 -> Monday Nov 30).
    let p = parse_task_input("Ship v0.2 next mon", ref_date);
    assert_eq!(p.due_date, Some(date(2026, 11, 30)));

    // 23. `end of month` + `remind 30m before`.
    let p = parse_task_input(
        "Submit expense report end of month remind 30m before",
        ref_date,
    );
    assert_eq!(p.due_date, Some(date(2026, 11, 30)));
    assert_eq!(p.reminders, vec![ReminderSpec::Before { minutes: 30 }]);

    // 24. `from 9am to 11am` + `~1.5h` + multiple `@contexts`.
    let p = parse_task_input(
        "Deep design block from 9am to 11am @desk @quiet ~1.5h",
        ref_date,
    );
    assert_eq!(p.clean_title, "Deep design block");
    assert_eq!(
        p.time_range,
        Some(TimeRange {
            start: time(9, 0),
            end: Some(time(11, 0))
        })
    );
    assert_eq!(p.contexts, vec!["desk", "quiet"]);
    assert_eq!(p.estimate_minutes, Some(90));

    // 25. Email address is NOT mistaken for `@context`.
    let p = parse_task_input("Email alice@example.com about invoice !p3", ref_date);
    assert_eq!(p.clean_title, "Email alice@example.com about invoice");
    assert!(p.contexts.is_empty());
    assert_eq!(p.priority, Some(TaskPriority::P3));

    // 26. Double-quoted literal text is preserved untouched.
    let p = parse_task_input("Read \"every day\" article tomorrow #reading", ref_date);
    assert_eq!(p.clean_title, "Read \"every day\" article");
    assert!(p.recurrence.is_none());
    assert_eq!(p.due_date, Some(date(2026, 11, 29)));

    // 27. Click-to-escape byte span turns any highlighted token back into literal text.
    let input = "Draft memo tomorrow #work !p1";
    let first = parse_task_input(input, ref_date);
    let tomorrow_tok = first
        .tokens
        .iter()
        .find(|t| t.kind == TokenKind::DueDate)
        .expect("tomorrow token");
    assert_eq!(&input[tomorrow_tok.start..tomorrow_tok.end], "tomorrow");

    let escaped = parse_task_input_with_escaped(
        input,
        ref_date,
        &[ByteSpan::new(tomorrow_tok.start, tomorrow_tok.end)],
    );
    assert!(escaped.due_date.is_none());
    assert_eq!(escaped.clean_title, "Draft memo tomorrow");
    assert_eq!(escaped.project.as_deref(), Some("work"));
    assert_eq!(escaped.priority, Some(TaskPriority::P1));

    // 28. Unicode / emoji title preserves exact byte offsets.
    let unicode_in = "☕ Café sync — 日本語 tomorrow 14:30 #global !p4";
    let pu = parse_task_input(unicode_in, ref_date);
    assert_eq!(pu.clean_title, "☕ Café sync — 日本語");
    assert_eq!(pu.priority, Some(TaskPriority::P4));
    for tok in &pu.tokens {
        assert_eq!(&unicode_in[tok.start..tok.end], tok.raw);
    }
}

// ============================================================================
// 5. Command Palette Time Math Evaluator
// ============================================================================

#[test]
fn time_math_evaluator_covers_all_modes() {
    // Anchor: 2026-11-28 12:00:00 UTC (EST = 07:00:00).
    let now = resolve_floating(dt(2026, 11, 28, 12, 0, 0), "UTC")
        .unwrap()
        .instant;

    // 1. Addition.
    let r = evaluate_time_math("09:15 + 3h 45m", now, "America/New_York").unwrap();
    assert_eq!(r.kind, TimeMathKind::TimeArithmetic);
    assert_eq!(r.display, "13:00");
    assert_eq!(
        r.value,
        TimeMathValue::TimeOfDay {
            time: time(13, 0),
            day_delta: 0
        }
    );

    // 2. Subtraction.
    let r = evaluate_time_math("17:00 - 1h 25m", now, "America/New_York").unwrap();
    assert_eq!(r.display, "15:35");

    // 3. Midnight wrap-around forward and backward.
    let r = evaluate_time_math("23:30 + 2h", now, "UTC").unwrap();
    assert_eq!(r.display, "01:30 (+1d)");
    let r = evaluate_time_math("01:00 - 2h 30m", now, "UTC").unwrap();
    assert_eq!(r.display, "22:30 (-1d)");

    // 4. Time difference.
    let r = evaluate_time_math("17:00 - 09:15", now, "UTC").unwrap();
    assert_eq!(r.kind, TimeMathKind::TimeDifference);
    assert_eq!(r.display, "7h 45m");
    assert_eq!(r.value, TimeMathValue::DurationMinutes(465));

    // 5. Cross-timezone conversion.
    let r = evaluate_time_math(
        "14:00 America/New_York to Asia/Tokyo",
        now,
        "America/New_York",
    )
    .unwrap();
    assert_eq!(r.kind, TimeMathKind::TimezoneConversion);
    assert_eq!(r.display, "04:00 JST (+1d)");

    // 6. Workdays count (2026-11-28 Sat .. 2026-12-31 Thu -> Nov 30 + 23 Dec weekdays = 24).
    let r = evaluate_time_math("workdays 2026-11-28..2026-12-31", now, "UTC").unwrap();
    assert_eq!(r.kind, TimeMathKind::WorkdayCount);
    assert_eq!(r.display, "24 workdays");
    assert_eq!(r.value, TimeMathValue::DayCount(24));

    // 7. Calendar day count.
    let r = evaluate_time_math("days 2026-11-28..2026-12-31", now, "UTC").unwrap();
    assert_eq!(r.kind, TimeMathKind::CalendarDayCount);
    assert_eq!(r.display, "33 days");

    // 8. Unix timestamp decoding (`1795758000` -> 2026-11-27 05:40:00 UTC).
    let r = evaluate_time_math("unix 1795758000", now, "America/New_York").unwrap();
    assert_eq!(r.kind, TimeMathKind::UnixTimestamp);
    assert!(
        r.display.contains("2026-11-27 05:40:00 UTC"),
        "{}",
        r.display
    );
    assert!(
        r.display.contains("2026-11-27 00:40:00 EST"),
        "{}",
        r.display
    );

    // 9. Plain search text falls through cleanly (`None`).
    assert!(evaluate_time_math("open settings", now, "America/New_York").is_none());
}

// ============================================================================
// 6. Property-Based Invariants (proptest)
// ============================================================================

proptest! {
    #[test]
    fn prop_civil_date_epoch_round_trip(
        year in 1900_i32..=2200_i32,
        month in 1_u8..=12_u8,
        day_seed in 1_u8..=31_u8,
    ) {
        let max_day = ecclesia_temporal::days_in_month(year, month);
        let day = day_seed.min(max_day);
        let d = CivilDate::try_new(year, month, day).unwrap();
        let days = d.to_epoch_days();
        prop_assert_eq!(CivilDate::from_epoch_days(days), d);
        prop_assert_eq!(d.add_days(1).to_epoch_days(), days + 1);
    }

    #[test]
    fn prop_timezone_unambiguous_round_trip(
        year in 2000_i32..=2050_i32,
        month in 1_u8..=12_u8,
        day_seed in 1_u8..=28_u8,
        hour in 0_u8..=23_u8,
        minute in 0_u8..=59_u8,
        tz_idx in 0_usize..5_usize,
    ) {
        let zones = [
            "UTC",
            "America/New_York",
            "Europe/London",
            "Asia/Tokyo",
            "Australia/Lord_Howe",
        ];
        let tz = zones[tz_idx];
        let local = FloatingLocal::try_new(year, month, day_seed, hour, minute, 0).unwrap();
        let resolved = resolve_floating(local, tz).unwrap();
        let back = convert_instant(resolved.instant, tz).unwrap();
        prop_assert_eq!(back.local, resolved.resolved_local);
        if resolved.adjustment == DstAdjustment::Unambiguous {
            prop_assert_eq!(resolved.resolved_local, local);
        }
    }

    #[test]
    fn prop_rrule_rfc5545_round_trip(
        freq_idx in 0_usize..4_usize,
        interval in 1_u16..=12_u16,
        count in proptest::option::of(1_u32..=100_u32),
    ) {
        let freqs = [Frequency::Daily, Frequency::Weekly, Frequency::Monthly, Frequency::Yearly];
        let mut spec = RRuleSpec::new(freqs[freq_idx]);
        spec.interval = interval;
        spec.count = count;
        let encoded = spec.to_rfc5545();
        let decoded = RRuleSpec::parse_rfc5545(&encoded).unwrap();
        prop_assert_eq!(decoded, spec);
    }

    #[test]
    fn prop_nlp_never_panics_and_token_spans_are_valid(input in ".*") {
        let parsed = parse_task_input(&input, date(2026, 11, 28));
        let mut prev_end = 0_usize;
        for tok in &parsed.tokens {
            prop_assert!(tok.start < tok.end);
            prop_assert!(tok.end <= input.len());
            prop_assert!(input.is_char_boundary(tok.start));
            prop_assert!(input.is_char_boundary(tok.end));
            prop_assert!(tok.start >= prev_end);
            prop_assert_eq!(&input[tok.start..tok.end], tok.raw.as_str());
            prev_end = tok.end;
        }
    }

    #[test]
    fn prop_expand_occurrences_sorted_bounded_and_within_window(
        interval in 1_u16..=7_u16,
        window_days in 0_i64..=90_i64,
        max_occ in 1_usize..=50_usize,
    ) {
        let mut spec = RRuleSpec::new(Frequency::Daily);
        spec.interval = interval;
        let start = date(2026, 1, 1);
        let win_start = date(2026, 2, 1);
        let win_end = win_start.add_days(window_days);
        let occs = expand_occurrences(
            &RecurrenceRule::RRule(spec),
            start.at_time(time(9, 0)),
            win_start,
            win_end,
            &BTreeMap::new(),
            max_occ,
        )
        .unwrap();
        prop_assert!(occs.len() <= max_occ);
        for w in occs.windows(2) {
            prop_assert!(w[0].effective_local < w[1].effective_local);
        }
        for occ in &occs {
            let d = occ.effective_local.date();
            prop_assert!(d >= win_start && d <= win_end);
        }
    }
}
