//! Pure-Rust recurrence engine: RFC 5545 `RRULE`, after-completion rules,
//! period quotas, solar anchors, and sparse virtual occurrence expansion.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::civil::{CivilDate, CivilTime, Weekday};
use crate::solar::{GeoCoordinates, SolarEvent, compute_solar_times_in_tz};
use crate::{FloatingLocal, TemporalError, days_in_month};

/// Maximum calendar steps scanned while advancing an unbounded rule to prevent runaway loops.
const MAX_SCAN_STEPS: usize = 200_000;

/// Base frequency of an RFC 5545 recurrence rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Frequency {
    /// Repeats every `interval` days.
    Daily,
    /// Repeats every `interval` weeks.
    Weekly,
    /// Repeats every `interval` months.
    Monthly,
    /// Repeats every `interval` years.
    Yearly,
}

impl Frequency {
    /// Returns the uppercase RFC 5545 token (`"DAILY"`, `"WEEKLY"`, `"MONTHLY"`, `"YEARLY"`).
    #[must_use]
    pub const fn rrule_code(self) -> &'static str {
        match self {
            Self::Daily => "DAILY",
            Self::Weekly => "WEEKLY",
            Self::Monthly => "MONTHLY",
            Self::Yearly => "YEARLY",
        }
    }

    /// Parses an RFC 5545 `FREQ` token (case-insensitive).
    #[must_use]
    pub fn parse_rrule_code(code: &str) -> Option<Self> {
        if code.eq_ignore_ascii_case("DAILY") {
            Some(Self::Daily)
        } else if code.eq_ignore_ascii_case("WEEKLY") {
            Some(Self::Weekly)
        } else if code.eq_ignore_ascii_case("MONTHLY") {
            Some(Self::Monthly)
        } else if code.eq_ignore_ascii_case("YEARLY") {
            Some(Self::Yearly)
        } else {
            None
        }
    }
}

impl fmt::Display for Frequency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.rrule_code())
    }
}

/// A weekday selector for `BYDAY`, optionally qualified by an ordinal (e.g., `2TU`, `-1FR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WeekdayRule {
    /// Optional ordinal within the month (`1..=5` from start, `-5..=-1` from end).
    pub nth: Option<i8>,
    /// Target day of the week.
    pub weekday: Weekday,
}

impl WeekdayRule {
    /// Matches every occurrence of `weekday` within the active period.
    #[must_use]
    pub const fn every(weekday: Weekday) -> Self {
        Self { nth: None, weekday }
    }

    /// Matches the `nth` occurrence of `weekday` within the month (`1..=5` or `-5..=-1`).
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if `nth == 0` or `|nth| > 5`.
    pub fn nth(nth: i8, weekday: Weekday) -> Result<Self, TemporalError> {
        if nth == 0 || !(-5..=5).contains(&nth) {
            return Err(TemporalError::OutOfRange {
                field: "weekday_nth",
                value: i32::from(nth),
            });
        }
        Ok(Self {
            nth: Some(nth),
            weekday,
        })
    }
}

impl fmt::Display for WeekdayRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(n) = self.nth {
            write!(f, "{n}{}", self.weekday.rrule_code())
        } else {
            f.write_str(self.weekday.rrule_code())
        }
    }
}

impl FromStr for WeekdayRule {
    type Err = TemporalError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.len() < 2 {
            return Err(TemporalError::InvalidRRule(format!(
                "invalid BYDAY token '{trimmed}'"
            )));
        }
        let split_at = trimmed.len() - 2;
        if !trimmed.is_char_boundary(split_at) {
            return Err(TemporalError::InvalidRRule(format!(
                "invalid BYDAY token '{trimmed}'"
            )));
        }
        let (prefix, code) = trimmed.split_at(split_at);
        let weekday = Weekday::parse_rrule_code(code).ok_or_else(|| {
            TemporalError::InvalidRRule(format!("unknown weekday code '{code}' in BYDAY"))
        })?;
        if prefix.is_empty() {
            return Ok(Self::every(weekday));
        }
        let nth = prefix.parse::<i8>().map_err(|_| {
            TemporalError::InvalidRRule(format!("invalid ordinal '{prefix}' in BYDAY"))
        })?;
        Self::nth(nth, weekday)
    }
}

/// Strategy for selecting day-of-month dates in a [`Frequency::Monthly`] rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MonthlyRule {
    /// Standard day-of-month (`by_month_day` / `by_weekday` / `dtstart.day` with EOM clamping).
    #[default]
    Standard,
    /// Last business day (Monday through Friday) of each active month.
    LastBusinessDay,
}

/// RFC 5545 recurrence rule specification (subset tailored for task & calendar planning).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RRuleSpec {
    /// Primary recurrence frequency.
    pub frequency: Frequency,
    /// Repeat interval (`>= 1`).
    pub interval: u16,
    /// Weekday filters or monthly nth-weekday selectors (`BYDAY`).
    pub by_weekday: Vec<WeekdayRule>,
    /// Day-of-month selectors (`1..=31` with smart EOM clamping, or `-31..=-1` from month end).
    pub by_month_day: Vec<i8>,
    /// Month-of-year filters (`1..=12`, `BYMONTH`).
    pub by_month: Vec<u8>,
    /// Special monthly selection rule (standard vs. last business day).
    pub monthly_rule: MonthlyRule,
    /// Maximum total occurrences starting from `dtstart` (after excluding `exdates`).
    pub count: Option<u32>,
    /// Inclusive calendar-date upper bound (`UNTIL`).
    pub until: Option<CivilDate>,
    /// Explicit calendar dates excluded from the series (`EXDATE`).
    pub exdates: Vec<CivilDate>,
    /// Explicit additional calendar dates included in the series (`RDATE`).
    pub rdates: Vec<CivilDate>,
}

impl RRuleSpec {
    /// Creates a new [`RRuleSpec`] with `interval = 1` and no filters or bounds.
    #[must_use]
    pub const fn new(frequency: Frequency) -> Self {
        Self {
            frequency,
            interval: 1,
            by_weekday: Vec::new(),
            by_month_day: Vec::new(),
            by_month: Vec::new(),
            monthly_rule: MonthlyRule::Standard,
            count: None,
            until: None,
            exdates: Vec::new(),
            rdates: Vec::new(),
        }
    }

    /// Validates internal invariants of this [`RRuleSpec`].
    ///
    /// # Errors
    /// Returns [`TemporalError::InvalidRRule`] if `interval == 0` or any selector is out of range.
    pub fn validate(&self) -> Result<(), TemporalError> {
        if self.interval == 0 {
            return Err(TemporalError::InvalidRRule(
                "INTERVAL must be at least 1".to_owned(),
            ));
        }
        for &m in &self.by_month {
            if !(1..=12).contains(&m) {
                return Err(TemporalError::InvalidRRule(format!(
                    "BYMONTH value {m} out of range 1..=12"
                )));
            }
        }
        for &d in &self.by_month_day {
            if d == 0 || !(-31..=31).contains(&d) {
                return Err(TemporalError::InvalidRRule(format!(
                    "BYMONTHDAY value {d} out of range -31..=31 (non-zero)"
                )));
            }
        }
        for rule in &self.by_weekday {
            if let Some(n) = rule.nth
                && (n == 0 || !(-5..=5).contains(&n))
            {
                return Err(TemporalError::InvalidRRule(format!(
                    "BYDAY ordinal {n} out of range -5..=5 (non-zero)"
                )));
            }
        }
        Ok(())
    }

    /// Parses an RFC 5545 `RRULE` string (with or without a leading `"RRULE:"` prefix).
    ///
    /// Recognizes `FREQ`, `INTERVAL`, `BYDAY`, `BYMONTHDAY`, `BYMONTH`, `COUNT`, `UNTIL`,
    /// and last-business-day encoding (`BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1` or
    /// `X-MONTHLY=LAST-BUSINESS-DAY`).
    ///
    /// # Errors
    /// Returns [`TemporalError::InvalidRRule`] if required keys are missing or malformed.
    pub fn parse_rfc5545(input: &str) -> Result<Self, TemporalError> {
        let raw = input.trim();
        let body = if raw.len() >= 6 && raw[..6].eq_ignore_ascii_case("RRULE:") {
            &raw[6..]
        } else {
            raw
        };
        if body.is_empty() {
            return Err(TemporalError::InvalidRRule("empty RRULE string".to_owned()));
        }

        let mut frequency: Option<Frequency> = None;
        let mut interval: u16 = 1;
        let mut by_weekday: Vec<WeekdayRule> = Vec::new();
        let mut by_month_day: Vec<i8> = Vec::new();
        let mut by_month: Vec<u8> = Vec::new();
        let mut monthly_rule = MonthlyRule::Standard;
        let mut by_set_pos: Option<i8> = None;
        let mut count: Option<u32> = None;
        let mut until: Option<CivilDate> = None;

        for part in body.split(';').filter(|p| !p.trim().is_empty()) {
            let Some((key_raw, val_raw)) = part.split_once('=') else {
                return Err(TemporalError::InvalidRRule(format!(
                    "missing '=' in RRULE segment '{part}'"
                )));
            };
            let key = key_raw.trim().to_ascii_uppercase();
            let val = val_raw.trim();

            match key.as_str() {
                "FREQ" => {
                    frequency = Some(Frequency::parse_rrule_code(val).ok_or_else(|| {
                        TemporalError::InvalidRRule(format!("unsupported FREQ '{val}'"))
                    })?);
                }
                "INTERVAL" => {
                    interval = val.parse::<u16>().map_err(|_| {
                        TemporalError::InvalidRRule(format!("invalid INTERVAL '{val}'"))
                    })?;
                    if interval == 0 {
                        return Err(TemporalError::InvalidRRule(
                            "INTERVAL must be >= 1".to_owned(),
                        ));
                    }
                }
                "BYDAY" => {
                    by_weekday.clear();
                    for item in val.split(',') {
                        by_weekday.push(WeekdayRule::from_str(item)?);
                    }
                }
                "BYMONTHDAY" => {
                    by_month_day.clear();
                    for item in val.split(',') {
                        let d = item.trim().parse::<i8>().map_err(|_| {
                            TemporalError::InvalidRRule(format!("invalid BYMONTHDAY '{item}'"))
                        })?;
                        by_month_day.push(d);
                    }
                }
                "BYMONTH" => {
                    by_month.clear();
                    for item in val.split(',') {
                        let m = item.trim().parse::<u8>().map_err(|_| {
                            TemporalError::InvalidRRule(format!("invalid BYMONTH '{item}'"))
                        })?;
                        by_month.push(m);
                    }
                }
                "BYSETPOS" => {
                    let pos = val.parse::<i8>().map_err(|_| {
                        TemporalError::InvalidRRule(format!("invalid BYSETPOS '{val}'"))
                    })?;
                    by_set_pos = Some(pos);
                }
                "X-MONTHLY" => {
                    if val.eq_ignore_ascii_case("LAST-BUSINESS-DAY") {
                        monthly_rule = MonthlyRule::LastBusinessDay;
                    } else if val.eq_ignore_ascii_case("STANDARD") {
                        monthly_rule = MonthlyRule::Standard;
                    } else {
                        return Err(TemporalError::InvalidRRule(format!(
                            "unsupported X-MONTHLY '{val}'"
                        )));
                    }
                }
                "COUNT" => {
                    let c = val.parse::<u32>().map_err(|_| {
                        TemporalError::InvalidRRule(format!("invalid COUNT '{val}'"))
                    })?;
                    count = Some(c);
                }
                "UNTIL" => {
                    until = Some(parse_rfc5545_until(val)?);
                }
                "WKST" => {
                    // ISO Monday week-start is accepted cleanly.
                    if Weekday::parse_rrule_code(val).is_none() {
                        return Err(TemporalError::InvalidRRule(format!("invalid WKST '{val}'")));
                    }
                }
                other => {
                    return Err(TemporalError::InvalidRRule(format!(
                        "unsupported RRULE property '{other}'"
                    )));
                }
            }
        }

        let frequency = frequency.ok_or_else(|| {
            TemporalError::InvalidRRule("RRULE missing required FREQ property".to_owned())
        })?;

        if frequency == Frequency::Monthly
            && by_set_pos == Some(-1)
            && is_all_business_days(&by_weekday)
        {
            monthly_rule = MonthlyRule::LastBusinessDay;
            by_weekday.clear();
        } else if let Some(pos) = by_set_pos
            && pos != -1
        {
            return Err(TemporalError::InvalidRRule(format!(
                "unsupported BYSETPOS={pos} combination"
            )));
        }

        let spec = Self {
            frequency,
            interval,
            by_weekday,
            by_month_day,
            by_month,
            monthly_rule,
            count,
            until,
            exdates: Vec::new(),
            rdates: Vec::new(),
        };
        spec.validate()?;
        Ok(spec)
    }

    /// Formats this rule as a canonical RFC 5545 string (without the `"RRULE:"` prefix).
    #[must_use]
    pub fn to_rfc5545(&self) -> String {
        let mut out = format!("FREQ={}", self.frequency.rrule_code());
        if self.interval > 1 {
            let _ = write!(out, ";INTERVAL={}", self.interval);
        }
        if !self.by_month.is_empty() {
            out.push_str(";BYMONTH=");
            for (idx, m) in self.by_month.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{m}");
            }
        }
        if !self.by_month_day.is_empty() {
            out.push_str(";BYMONTHDAY=");
            for (idx, d) in self.by_month_day.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{d}");
            }
        }
        if self.frequency == Frequency::Monthly && self.monthly_rule == MonthlyRule::LastBusinessDay
        {
            out.push_str(";BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1");
        } else if !self.by_weekday.is_empty() {
            out.push_str(";BYDAY=");
            for (idx, wd) in self.by_weekday.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{wd}");
            }
        }
        if let Some(c) = self.count {
            let _ = write!(out, ";COUNT={c}");
        }
        if let Some(u) = self.until {
            let _ = write!(out, ";UNTIL={:04}{:02}{:02}", u.year, u.month, u.day);
        }
        out
    }
}

impl fmt::Display for RRuleSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc5545())
    }
}

impl FromStr for RRuleSpec {
    type Err = TemporalError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_rfc5545(s)
    }
}

/// Calendar unit used by [`RecurrenceRule::AfterCompletion`] (`every!`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RecurrenceUnit {
    /// Advance by exact calendar days.
    Days,
    /// Advance by 7-day weeks.
    Weeks,
    /// Advance by calendar months with end-of-month clamping.
    Months,
    /// Advance by calendar years with leap-day clamping.
    Years,
}

/// Rolling quota window for [`RecurrenceRule::TimesPerPeriod`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuotaPeriod {
    /// Monday-through-Sunday ISO calendar week.
    Week,
    /// Full Gregorian calendar month.
    Month,
}

/// Unified recurrence model supporting calendar `RRULE`, completion-anchored intervals,
/// period quotas, and offline solar anchors.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RecurrenceRule {
    /// Standard RFC 5545 calendar recurrence rule.
    RRule(RRuleSpec),
    /// Reschedules `amount` `unit`s after the most recent completion date (`every! 10 days`).
    AfterCompletion {
        /// Positive step size (`>= 1`).
        amount: u16,
        /// Calendar unit for the offset.
        unit: RecurrenceUnit,
    },
    /// Flexible target frequency within a rolling calendar period (`3 times per week`).
    TimesPerPeriod {
        /// Target completions per period (`>= 1`).
        count: u8,
        /// Calendar period window.
        period: QuotaPeriod,
    },
    /// Daily occurrence anchored to a local solar milestone shifted by `offset_minutes`.
    SolarAnchor {
        /// Solar event (`CivilDawn`, `Sunrise`, `SolarNoon`, `Sunset`, `CivilDusk`).
        event: SolarEvent,
        /// Signed offset in minutes relative to the solar event (e.g., `-30` for 30m before).
        offset_minutes: i16,
    },
}

/// Sparse per-instance override stored without expanding infinite series onto disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OccurrenceOverride {
    /// Occurrence was completed on schedule.
    Completed,
    /// Occurrence was explicitly skipped and suppressed from active views.
    Skipped,
    /// Occurrence was rescheduled/snoozed to a different local date and time.
    SnoozedTo(FloatingLocal),
}

/// Effective lifecycle status of a [`VirtualOccurrence`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OccurrenceStatus {
    /// Unmodified scheduled occurrence.
    Scheduled,
    /// Marked completed via a sparse [`OccurrenceOverride::Completed`].
    Completed,
    /// Rescheduled via a sparse [`OccurrenceOverride::SnoozedTo`].
    Snoozed,
}

/// A single materialized virtual occurrence produced by [`expand_occurrences`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VirtualOccurrence {
    /// Effective local date/time (equals `snoozed` target if snoozed, else original date + time).
    pub effective_local: FloatingLocal,
    /// Original scheduled series date before any snooze override.
    pub original_date: CivilDate,
    /// Lifecycle status after applying sparse overrides.
    pub status: OccurrenceStatus,
}

/// Geographic location and IANA timezone needed to resolve [`RecurrenceRule::SolarAnchor`] times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolarAnchorContext {
    /// Observer geographic coordinates.
    pub coordinates: GeoCoordinates,
    /// Observer IANA timezone identifier.
    pub tz_id: String,
}

/// Computes the next due date for a [`RecurrenceRule::AfterCompletion`] rule completed on `completed_on`.
#[must_use]
pub const fn next_after_completion(
    completed_on: CivilDate,
    amount: u16,
    unit: RecurrenceUnit,
) -> CivilDate {
    let step = amount as i64;
    match unit {
        RecurrenceUnit::Days => completed_on.add_days(step),
        RecurrenceUnit::Weeks => completed_on.add_days(step * 7),
        RecurrenceUnit::Months => completed_on.add_months_clamped(amount as i32),
        RecurrenceUnit::Years => completed_on.add_years_clamped(amount as i32),
    }
}

/// Returns the inclusive `(start, end)` calendar bounds for the quota period containing `date`.
#[must_use]
pub const fn quota_period_bounds(date: CivilDate, period: QuotaPeriod) -> (CivilDate, CivilDate) {
    match period {
        QuotaPeriod::Week => {
            let start = date.start_of_iso_week();
            (start, start.add_days(6))
        }
        QuotaPeriod::Month => {
            let start = CivilDate {
                year: date.year,
                month: date.month,
                day: 1,
            };
            let end = CivilDate {
                year: date.year,
                month: date.month,
                day: days_in_month(date.year, date.month),
            };
            (start, end)
        }
    }
}

/// Returns how many completions remain in the [`QuotaPeriod`] containing `reference_date`.
#[must_use]
pub fn remaining_quota(
    completed_dates: &[CivilDate],
    reference_date: CivilDate,
    target_count: u8,
    period: QuotaPeriod,
) -> u8 {
    let (start, end) = quota_period_bounds(reference_date, period);
    let done = completed_dates
        .iter()
        .filter(|&&d| d >= start && d <= end)
        .count();
    let done_u8 = u8::try_from(done).unwrap_or(u8::MAX);
    target_count.saturating_sub(done_u8)
}

/// Expands virtual occurrences of `rule` over the inclusive `[window_start, window_end]` range.
///
/// Applies sparse `overrides` (`Completed`, `Skipped`, `SnoozedTo`) without mutating or
/// storing expanded instances. For [`RecurrenceRule::SolarAnchor`] with real solar clock
/// resolution, use [`expand_occurrences_with_solar`].
///
/// # Errors
/// Returns [`TemporalError`] if the rule is invalid (e.g., `interval == 0` or `amount == 0`).
pub fn expand_occurrences(
    rule: &RecurrenceRule,
    dtstart: FloatingLocal,
    window_start: CivilDate,
    window_end: CivilDate,
    overrides: &BTreeMap<CivilDate, OccurrenceOverride>,
    max_occurrences: usize,
) -> Result<Vec<VirtualOccurrence>, TemporalError> {
    expand_occurrences_with_solar(
        rule,
        dtstart,
        window_start,
        window_end,
        overrides,
        max_occurrences,
        None,
    )
}

/// Internal window and override parameters shared across recurrence expanders.
struct ExpandWindow<'a> {
    dtstart: CivilDate,
    default_time: CivilTime,
    window_start: CivilDate,
    window_end: CivilDate,
    overrides: &'a BTreeMap<CivilDate, OccurrenceOverride>,
    max_occurrences: usize,
}

/// Expands virtual occurrences over `[window_start, window_end]`, optionally resolving
/// [`RecurrenceRule::SolarAnchor`] times via offline NOAA solar ephemeris.
///
/// # Errors
/// Returns [`TemporalError`] if the rule or solar context is invalid.
pub fn expand_occurrences_with_solar(
    rule: &RecurrenceRule,
    dtstart: FloatingLocal,
    window_start: CivilDate,
    window_end: CivilDate,
    overrides: &BTreeMap<CivilDate, OccurrenceOverride>,
    max_occurrences: usize,
    solar_ctx: Option<&SolarAnchorContext>,
) -> Result<Vec<VirtualOccurrence>, TemporalError> {
    if window_end < window_start || max_occurrences == 0 {
        return Ok(Vec::new());
    }
    let window = ExpandWindow {
        dtstart: CivilDate::from_floating(dtstart),
        default_time: CivilTime::from_floating(dtstart),
        window_start,
        window_end,
        overrides,
        max_occurrences,
    };

    match rule {
        RecurrenceRule::RRule(spec) => expand_rrule(spec, &window),
        RecurrenceRule::AfterCompletion { amount, unit } => {
            if *amount == 0 {
                return Err(TemporalError::InvalidRRule(
                    "AfterCompletion amount must be >= 1".to_owned(),
                ));
            }
            expand_after_completion(*amount, *unit, &window)
        }
        RecurrenceRule::TimesPerPeriod { count, period } => {
            if *count == 0 {
                return Err(TemporalError::InvalidRRule(
                    "TimesPerPeriod count must be >= 1".to_owned(),
                ));
            }
            expand_times_per_period(*count, *period, &window)
        }
        RecurrenceRule::SolarAnchor {
            event,
            offset_minutes,
        } => expand_solar_anchor(*event, *offset_minutes, &window, solar_ctx),
    }
}

fn expand_rrule(
    spec: &RRuleSpec,
    window: &ExpandWindow<'_>,
) -> Result<Vec<VirtualOccurrence>, TemporalError> {
    spec.validate()?;
    let dtstart = window.dtstart;
    let default_time = window.default_time;
    let window_start = window.window_start;
    let window_end = window.window_end;
    let overrides = window.overrides;
    let max_occurrences = window.max_occurrences;

    let exdates: BTreeSet<CivilDate> = spec.exdates.iter().copied().collect();
    let effective_end = match spec.until {
        Some(until) if until < window_end => until,
        _ => window_end,
    };

    // Determine how far back we must scan so snoozed occurrences originating before
    // `window_start` whose target lands inside `[window_start, window_end]` are found.
    let earliest_snoozed_origin = overrides
        .iter()
        .filter_map(|(&orig, ov)| match ov {
            OccurrenceOverride::SnoozedTo(target) => {
                let d = CivilDate::from_floating(*target);
                if d >= window_start && d <= window_end {
                    Some(orig)
                } else {
                    None
                }
            }
            OccurrenceOverride::Completed | OccurrenceOverride::Skipped => None,
        })
        .min();

    let scan_from = match (spec.count, earliest_snoozed_origin) {
        (Some(_), _) => dtstart,
        (None, Some(orig)) => orig.min(window_start).max(dtstart),
        (None, None) => window_start.max(dtstart),
    };

    // Collect generated candidate dates in sorted order up to `effective_end`.
    let mut generated = BTreeSet::new();
    collect_rrule_dates(spec, dtstart, scan_from, effective_end, &mut generated);

    // Merge explicit RDATEs within `[dtstart, effective_end]` (or any RDATE in window).
    for &rdate in &spec.rdates {
        if rdate <= window_end && !exdates.contains(&rdate) {
            generated.insert(rdate);
        }
    }

    let mut emitted_count: u32 = 0;
    let mut results = Vec::new();

    for orig_date in generated {
        if exdates.contains(&orig_date) {
            continue;
        }
        if let Some(until) = spec.until
            && orig_date > until
            && !spec.rdates.contains(&orig_date)
        {
            break;
        }
        if let Some(limit) = spec.count {
            if emitted_count >= limit {
                break;
            }
            emitted_count += 1;
        }

        if let Some(occ) = apply_override(
            orig_date,
            orig_date.at_time(default_time),
            window_start,
            window_end,
            overrides.get(&orig_date),
        ) {
            results.push(occ);
            if results.len() >= max_occurrences {
                break;
            }
        }
    }

    results.sort_by_key(|o| (o.effective_local, o.original_date));
    Ok(results)
}

fn collect_rrule_dates(
    spec: &RRuleSpec,
    dtstart: CivilDate,
    scan_from: CivilDate,
    scan_end: CivilDate,
    out: &mut BTreeSet<CivilDate>,
) {
    if scan_end < dtstart {
        return;
    }
    let interval = i64::from(spec.interval);
    let mut steps = 0_usize;

    match spec.frequency {
        Frequency::Daily => {
            let offset_days = dtstart.days_until(scan_from).max(0);
            let aligned = if offset_days % interval == 0 {
                offset_days
            } else {
                offset_days + (interval - (offset_days % interval))
            };
            let mut cur = dtstart.add_days(aligned);
            while cur <= scan_end && steps < MAX_SCAN_STEPS {
                steps += 1;
                let month_ok = spec.by_month.is_empty() || spec.by_month.contains(&cur.month);
                let wd_ok = spec.by_weekday.is_empty()
                    || spec.by_weekday.iter().any(|w| w.weekday == cur.weekday());
                if month_ok && wd_ok {
                    out.insert(cur);
                }
                cur = cur.add_days(interval);
            }
        }
        Frequency::Weekly => {
            let target_days: Vec<Weekday> = if spec.by_weekday.is_empty() {
                vec![dtstart.weekday()]
            } else {
                spec.by_weekday.iter().map(|r| r.weekday).collect()
            };
            let start_week = dtstart.start_of_iso_week();
            let scan_week = scan_from.start_of_iso_week();
            let weeks_diff = (start_week.days_until(scan_week) / 7).max(0);
            let aligned_weeks = if weeks_diff % interval == 0 {
                weeks_diff
            } else {
                weeks_diff + (interval - (weeks_diff % interval))
            };
            let mut week_monday = start_week.add_days(aligned_weeks * 7);
            while week_monday <= scan_end && steps < MAX_SCAN_STEPS {
                steps += 1;
                for &wd in &target_days {
                    let cand = week_monday.add_days(i64::from(wd.iso_number() - 1));
                    if cand < dtstart || cand > scan_end {
                        continue;
                    }
                    let month_ok = spec.by_month.is_empty() || spec.by_month.contains(&cand.month);
                    if month_ok {
                        out.insert(cand);
                    }
                }
                week_monday = week_monday.add_days(interval * 7);
            }
        }
        Frequency::Monthly => {
            let start_ym = i64::from(dtstart.year) * 12 + i64::from(dtstart.month - 1);
            let scan_ym = i64::from(scan_from.year) * 12 + i64::from(scan_from.month - 1);
            let end_ym = i64::from(scan_end.year) * 12 + i64::from(scan_end.month - 1);
            let diff = (scan_ym - start_ym).max(0);
            let aligned = if diff % interval == 0 {
                diff
            } else {
                diff + (interval - (diff % interval))
            };
            let mut ym = start_ym + aligned;
            while ym <= end_ym && steps < MAX_SCAN_STEPS {
                steps += 1;
                let year = ym.div_euclid(12) as i32;
                let month = (ym.rem_euclid(12) + 1) as u8;
                if spec.by_month.is_empty() || spec.by_month.contains(&month) {
                    emit_month_candidates(spec, dtstart, year, month, scan_end, out);
                }
                ym += interval;
            }
        }
        Frequency::Yearly => {
            let start_year = i64::from(dtstart.year);
            let scan_year = i64::from(scan_from.year);
            let end_year = i64::from(scan_end.year);
            let diff = (scan_year - start_year).max(0);
            let aligned = if diff % interval == 0 {
                diff
            } else {
                diff + (interval - (diff % interval))
            };
            let months: Vec<u8> = if spec.by_month.is_empty() {
                vec![dtstart.month]
            } else {
                spec.by_month.clone()
            };
            let mut year = start_year + aligned;
            while year <= end_year && steps < MAX_SCAN_STEPS {
                steps += 1;
                for &month in &months {
                    emit_month_candidates(spec, dtstart, year as i32, month, scan_end, out);
                }
                year += interval;
            }
        }
    }
}

fn emit_month_candidates(
    spec: &RRuleSpec,
    dtstart: CivilDate,
    year: i32,
    month: u8,
    scan_end: CivilDate,
    out: &mut BTreeSet<CivilDate>,
) {
    let max_day = days_in_month(year, month);
    if max_day == 0 {
        return;
    }

    if spec.monthly_rule == MonthlyRule::LastBusinessDay {
        if let Ok(d) = CivilDate::last_business_day_of_month(year, month)
            && d >= dtstart
            && d <= scan_end
        {
            out.insert(d);
        }
        return;
    }

    if !spec.by_weekday.is_empty() {
        for rule in &spec.by_weekday {
            if let Some(nth) = rule.nth {
                if let Some(d) = CivilDate::nth_weekday_of_month(year, month, rule.weekday, nth)
                    && d >= dtstart
                    && d <= scan_end
                {
                    out.insert(d);
                }
            } else {
                for day in 1..=max_day {
                    let cand = CivilDate { year, month, day };
                    if cand.weekday() == rule.weekday && cand >= dtstart && cand <= scan_end {
                        out.insert(cand);
                    }
                }
            }
        }
        return;
    }

    if !spec.by_month_day.is_empty() {
        for &md in &spec.by_month_day {
            let resolved_day = if md > 0 {
                // Smart end-of-month clamping (e.g., 31 -> Feb 28 / Feb 29 / Apr 30).
                (md as u8).min(max_day)
            } else {
                let offset = md.unsigned_abs();
                if offset <= max_day {
                    max_day - offset + 1
                } else {
                    continue;
                }
            };
            let cand = CivilDate {
                year,
                month,
                day: resolved_day,
            };
            if cand >= dtstart && cand <= scan_end {
                out.insert(cand);
            }
        }
        return;
    }

    // Default: clamp dtstart.day to this month's length (handles 31st and Feb 29 cleanly).
    let cand = CivilDate {
        year,
        month,
        day: dtstart.day.min(max_day),
    };
    if cand >= dtstart && cand <= scan_end {
        out.insert(cand);
    }
}

fn expand_after_completion(
    amount: u16,
    unit: RecurrenceUnit,
    window: &ExpandWindow<'_>,
) -> Result<Vec<VirtualOccurrence>, TemporalError> {
    let dtstart = window.dtstart;
    let default_time = window.default_time;
    let window_start = window.window_start;
    let window_end = window.window_end;
    let overrides = window.overrides;
    let max_occurrences = window.max_occurrences;

    let mut results = Vec::new();
    let mut last_completed: Option<CivilDate> = None;

    for (&date, &ov) in overrides {
        if ov == OccurrenceOverride::Completed {
            last_completed = Some(date);
            if date >= window_start && date <= window_end && results.len() < max_occurrences {
                results.push(VirtualOccurrence {
                    effective_local: date.at_time(default_time),
                    original_date: date,
                    status: OccurrenceStatus::Completed,
                });
            }
        }
    }

    let next_due = match last_completed {
        Some(done) => next_after_completion(done, amount, unit),
        None => dtstart,
    };

    if results.len() < max_occurrences
        && let Some(occ) = apply_override(
            next_due,
            next_due.at_time(default_time),
            window_start,
            window_end,
            overrides.get(&next_due),
        )
        && !results.iter().any(|r| r.original_date == occ.original_date)
    {
        results.push(occ);
    }

    results.sort_by_key(|o| (o.effective_local, o.original_date));
    Ok(results)
}

fn expand_times_per_period(
    count: u8,
    period: QuotaPeriod,
    window: &ExpandWindow<'_>,
) -> Result<Vec<VirtualOccurrence>, TemporalError> {
    let dtstart = window.dtstart;
    let default_time = window.default_time;
    let window_start = window.window_start;
    let window_end = window.window_end;
    let overrides = window.overrides;
    let max_occurrences = window.max_occurrences;

    let mut results = Vec::new();
    let completed: Vec<CivilDate> = overrides
        .iter()
        .filter_map(|(&d, &ov)| (ov == OccurrenceOverride::Completed).then_some(d))
        .collect();

    for &d in &completed {
        if d >= window_start && d <= window_end && results.len() < max_occurrences {
            results.push(VirtualOccurrence {
                effective_local: d.at_time(default_time),
                original_date: d,
                status: OccurrenceStatus::Completed,
            });
        }
    }

    // Emit one period-anchor virtual occurrence for each period overlapping the window
    // that still has remaining quota.
    let mut cursor = window_start.max(dtstart);
    let mut steps = 0_usize;
    while cursor <= window_end && results.len() < max_occurrences && steps < MAX_SCAN_STEPS {
        steps += 1;
        let (p_start, p_end) = quota_period_bounds(cursor, period);
        let remaining = remaining_quota(&completed, cursor, count, period);
        if remaining > 0 {
            let anchor = p_start.max(dtstart).max(window_start);
            if anchor <= window_end
                && !results.iter().any(|r| r.original_date == anchor)
                && let Some(occ) = apply_override(
                    anchor,
                    anchor.at_time(default_time),
                    window_start,
                    window_end,
                    overrides.get(&anchor),
                )
            {
                results.push(occ);
            }
        }
        cursor = p_end.add_days(1);
    }

    results.sort_by_key(|o| (o.effective_local, o.original_date));
    Ok(results)
}

fn expand_solar_anchor(
    event: SolarEvent,
    offset_minutes: i16,
    window: &ExpandWindow<'_>,
    solar_ctx: Option<&SolarAnchorContext>,
) -> Result<Vec<VirtualOccurrence>, TemporalError> {
    let dtstart = window.dtstart;
    let default_time = window.default_time;
    let window_start = window.window_start;
    let window_end = window.window_end;
    let overrides = window.overrides;
    let max_occurrences = window.max_occurrences;
    let mut results = Vec::new();
    let mut cur = window_start.max(dtstart);
    let mut steps = 0_usize;

    while cur <= window_end && results.len() < max_occurrences && steps < MAX_SCAN_STEPS {
        steps += 1;
        let base_local = if let Some(ctx) = solar_ctx {
            let times = compute_solar_times_in_tz(
                ctx.coordinates.latitude_deg,
                ctx.coordinates.longitude_deg,
                cur.year,
                cur.month,
                cur.day,
                &ctx.tz_id,
            )?;
            let Some(solar_local) = times.event_time(event) else {
                // Polar day/night where this solar event does not occur.
                cur = cur.add_days(1);
                continue;
            };
            shift_floating_minutes(solar_local, i64::from(offset_minutes))
        } else {
            shift_floating_minutes(cur.at_time(default_time), i64::from(offset_minutes))
        };

        if let Some(occ) = apply_override(
            cur,
            base_local,
            window_start,
            window_end,
            overrides.get(&cur),
        ) {
            results.push(occ);
        }
        cur = cur.add_days(1);
    }

    results.sort_by_key(|o| (o.effective_local, o.original_date));
    Ok(results)
}

fn apply_override(
    original_date: CivilDate,
    scheduled_local: FloatingLocal,
    window_start: CivilDate,
    window_end: CivilDate,
    override_entry: Option<&OccurrenceOverride>,
) -> Option<VirtualOccurrence> {
    match override_entry {
        Some(OccurrenceOverride::Skipped) => None,
        Some(OccurrenceOverride::Completed) => {
            let eff_date = CivilDate::from_floating(scheduled_local);
            if eff_date >= window_start && eff_date <= window_end {
                Some(VirtualOccurrence {
                    effective_local: scheduled_local,
                    original_date,
                    status: OccurrenceStatus::Completed,
                })
            } else {
                None
            }
        }
        Some(OccurrenceOverride::SnoozedTo(target)) => {
            let eff_date = CivilDate::from_floating(*target);
            if eff_date >= window_start && eff_date <= window_end {
                Some(VirtualOccurrence {
                    effective_local: *target,
                    original_date,
                    status: OccurrenceStatus::Snoozed,
                })
            } else {
                None
            }
        }
        None => {
            let eff_date = CivilDate::from_floating(scheduled_local);
            if eff_date >= window_start && eff_date <= window_end {
                Some(VirtualOccurrence {
                    effective_local: scheduled_local,
                    original_date,
                    status: OccurrenceStatus::Scheduled,
                })
            } else {
                None
            }
        }
    }
}

fn shift_floating_minutes(local: FloatingLocal, delta_minutes: i64) -> FloatingLocal {
    let base_days = CivilDate::from_floating(local).to_epoch_days();
    let total_secs = base_days * 86_400
        + i64::from(local.hour) * 3_600
        + i64::from(local.minute) * 60
        + i64::from(local.second)
        + delta_minutes * 60;
    let new_days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400) as u32;
    let date = CivilDate::from_epoch_days(new_days);
    FloatingLocal {
        year: date.year,
        month: date.month,
        day: date.day,
        hour: (secs_of_day / 3_600) as u8,
        minute: ((secs_of_day % 3_600) / 60) as u8,
        second: (secs_of_day % 60) as u8,
    }
}

fn is_all_business_days(rules: &[WeekdayRule]) -> bool {
    if rules.len() != 5 {
        return false;
    }
    Weekday::BUSINESS_DAYS
        .iter()
        .all(|&wd| rules.iter().any(|r| r.nth.is_none() && r.weekday == wd))
}

fn parse_rfc5545_until(val: &str) -> Result<CivilDate, TemporalError> {
    let date_part = val.split('T').next().unwrap_or(val);
    if date_part.len() == 10 && date_part.contains('-') {
        return date_part.parse::<CivilDate>();
    }
    if date_part.len() != 8 || !date_part.is_ascii() {
        return Err(TemporalError::InvalidRRule(format!(
            "invalid UNTIL date '{val}'"
        )));
    }
    let year = date_part[0..4]
        .parse::<i32>()
        .map_err(|_| TemporalError::InvalidRRule(format!("invalid UNTIL year in '{val}'")))?;
    let month = date_part[4..6]
        .parse::<u8>()
        .map_err(|_| TemporalError::InvalidRRule(format!("invalid UNTIL month in '{val}'")))?;
    let day = date_part[6..8]
        .parse::<u8>()
        .map_err(|_| TemporalError::InvalidRRule(format!("invalid UNTIL day in '{val}'")))?;
    CivilDate::try_new(year, month, day)
}
