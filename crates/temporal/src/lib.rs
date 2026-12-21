//! Pure-Rust temporal engine for Ecclesia Time Planner.
//!
//! Enforces strict separation between physical instants ([`AbsoluteInstant`]),
//! floating wall-clock schedules ([`FloatingLocal`]), IANA zoned timestamps
//! ([`ZonedDateTime`]), and drift-free [`RunningAnchor`] timer math, alongside
//! offline IANA timezone/DST resolution, RFC 5545 + after-completion recurrence,
//! offline NOAA solar ephemeris, natural language task parsing, and command-palette
//! time math.

pub mod civil;
pub mod math;
pub mod nlp;
pub mod rrule;
pub mod solar;
pub mod timezone;

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub use civil::{CivilDate, CivilTime, Weekday};
pub use math::{
    TimeMathKind, TimeMathResult, TimeMathValue, evaluate_time_math, evaluate_time_math_with_clock,
};
pub use nlp::{
    ByteSpan, HighlightToken, ParsedTaskInput, ReminderSpec, TaskPriority, TimeRange, TokenKind,
    parse_task_input, parse_task_input_with_escaped,
};
pub use rrule::{
    Frequency, MonthlyRule, OccurrenceOverride, OccurrenceStatus, QuotaPeriod, RRuleSpec,
    RecurrenceRule, RecurrenceUnit, SolarAnchorContext, VirtualOccurrence, WeekdayRule,
    expand_occurrences, expand_occurrences_with_solar, next_after_completion, quota_period_bounds,
    remaining_quota,
};
pub use solar::{
    GeoCoordinates, SolarEvent, SolarTimes, compute_solar_times, compute_solar_times_in_tz,
};
pub use timezone::{
    CityHourSlice, DstAdjustment, DstDirection, DstResolution, DstTransitionInfo, OverlapHourSlice,
    OverlapQuality, PinnedCity, WorkingBand, WorkingHours, WorldClockReading, WorldOverlapStrip,
    convert_instant, convert_instant_with_reference, format_multi_tz_meeting,
    format_multi_tz_meeting_with_clock, format_utc_offset, instant_to_local, is_valid_timezone,
    resolve_floating, resolve_timezone_alias, system_timezone_id, upcoming_dst_transition,
    world_overlap_strip,
};

/// An immutable point in physical time measured in UTC milliseconds since the
/// Unix epoch (`1970-01-01T00:00:00Z`).
///
/// Used for active countdown targets, completed focus logs, and CRDT clocks.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[repr(transparent)]
pub struct AbsoluteInstant(i64);

impl AbsoluteInstant {
    /// Creates an [`AbsoluteInstant`] from UTC milliseconds since the Unix epoch.
    #[must_use]
    pub const fn from_utc_ms(utc_ms: i64) -> Self {
        Self(utc_ms)
    }

    /// Returns the UTC milliseconds since the Unix epoch.
    #[must_use]
    pub const fn utc_ms(self) -> i64 {
        self.0
    }

    /// Returns a new instant offset forward by `duration`, saturating on overflow.
    #[must_use]
    pub fn saturating_add(self, duration: Duration) -> Self {
        let delta = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        Self(self.0.saturating_add(delta))
    }

    /// Returns the non-negative elapsed duration from `earlier` to `self`.
    ///
    /// Clamps to [`Duration::ZERO`] if `self` precedes `earlier` (for example,
    /// during a backward wall-clock NTP adjustment).
    #[must_use]
    pub fn saturating_elapsed_since(self, earlier: Self) -> Duration {
        let diff = self.0.saturating_sub(earlier.0);
        if diff <= 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(diff.unsigned_abs())
        }
    }
}

/// A timezone-less civil date and time (`YYYY-MM-DD HH:MM:SS`).
///
/// Used for wake-up alarms, daily habits, and routines that stay fixed to the
/// user's local clock across timezone flights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FloatingLocal {
    /// Calendar year (e.g., `2026`).
    pub year: i32,
    /// Month in `1..=12`.
    pub month: u8,
    /// Day of month in `1..=31`.
    pub day: u8,
    /// Hour in `0..=23`.
    pub hour: u8,
    /// Minute in `0..=59`.
    pub minute: u8,
    /// Second in `0..=59`.
    pub second: u8,
}

/// Validation or resolution failure in the temporal engine.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TemporalError {
    /// A date or time component was outside its valid calendar range.
    #[error("invalid {field}: {value}")]
    OutOfRange {
        /// Name of the invalid component.
        field: &'static str,
        /// Rejected value.
        value: i32,
    },
    /// The IANA timezone identifier was empty.
    #[error("timezone identifier must not be empty")]
    EmptyTimezone,
    /// The IANA timezone identifier was not found in the bundled tzdb.
    #[error("unknown IANA timezone: {0}")]
    UnknownTimezone(String),
    /// A UTC millisecond timestamp fell outside the supported range.
    #[error("timestamp out of supported range: {0} ms")]
    TimestampOutOfRange(i64),
    /// An RFC 5545 recurrence rule string or specification was invalid.
    #[error("invalid recurrence rule: {0}")]
    InvalidRRule(String),
    /// Geographic coordinates for solar calculation were non-finite or out of bounds.
    #[error("invalid geographic coordinates: {0}")]
    InvalidCoordinates(String),
    /// A date or time string did not match the expected format.
    #[error("invalid temporal format: {0}")]
    InvalidFormat(String),
}

impl FloatingLocal {
    /// Validates and constructs a [`FloatingLocal`].
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if any component is invalid.
    pub fn try_new(
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> Result<Self, TemporalError> {
        if !(1..=12).contains(&month) {
            return Err(TemporalError::OutOfRange {
                field: "month",
                value: i32::from(month),
            });
        }
        let max_day = days_in_month(year, month);
        if day == 0 || day > max_day {
            return Err(TemporalError::OutOfRange {
                field: "day",
                value: i32::from(day),
            });
        }
        if hour > 23 {
            return Err(TemporalError::OutOfRange {
                field: "hour",
                value: i32::from(hour),
            });
        }
        if minute > 59 {
            return Err(TemporalError::OutOfRange {
                field: "minute",
                value: i32::from(minute),
            });
        }
        if second > 59 {
            return Err(TemporalError::OutOfRange {
                field: "second",
                value: i32::from(second),
            });
        }
        Ok(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }

    /// Combines a [`CivilDate`] and [`CivilTime`] into a [`FloatingLocal`].
    #[must_use]
    pub const fn from_date_time(date: CivilDate, time: CivilTime) -> Self {
        date.at_time(time)
    }

    /// Returns the civil date component.
    #[must_use]
    pub const fn date(self) -> CivilDate {
        CivilDate::from_floating(self)
    }

    /// Returns the civil wall-clock time component.
    #[must_use]
    pub const fn time(self) -> CivilTime {
        CivilTime::from_floating(self)
    }
}

impl fmt::Display for FloatingLocal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// A civil date-time anchored to a named IANA timezone (e.g., `"America/New_York"`).
///
/// Used for international meetings, flight departures, and cross-timezone deadlines.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ZonedDateTime {
    /// Civil date and time in `tz_id`.
    pub local: FloatingLocal,
    /// Canonical IANA timezone identifier validated against the bundled tzdb.
    pub tz_id: String,
}

impl ZonedDateTime {
    /// Creates a [`ZonedDateTime`] from a validated [`FloatingLocal`] and IANA zone ID.
    ///
    /// # Errors
    /// Returns [`TemporalError::EmptyTimezone`] if `tz_id` is blank or
    /// [`TemporalError::UnknownTimezone`] if `tz_id` is not in the bundled IANA database.
    pub fn try_new(local: FloatingLocal, tz_id: impl Into<String>) -> Result<Self, TemporalError> {
        let tz_id = tz_id.into();
        let tz = timezone::lookup_tz(&tz_id)?;
        let canonical = timezone::canonical_tz_name(&tz, &tz_id);
        Ok(Self {
            local,
            tz_id: canonical,
        })
    }

    /// Resolves this zoned date-time to a physical [`AbsoluteInstant`] with deterministic DST rules.
    ///
    /// # Errors
    /// Returns [`TemporalError`] if the underlying date-time or timezone cannot be resolved.
    pub fn resolve(&self) -> Result<DstResolution, TemporalError> {
        resolve_floating(self.local, &self.tz_id)
    }
}

/// Lifecycle state of a drift-free [`RunningAnchor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnchorState {
    /// Paused or idle; elapsed time is frozen at `accumulated`.
    Paused,
    /// Actively advancing since `started_at`.
    Running {
        /// Wall-clock UTC instant when the active segment started.
        started_at: AbsoluteInstant,
    },
}

/// Drift-free, sleep-resilient anchor state for timers, Pomodoros, routines, and stopwatches.
///
/// Instead of decrementing a counter every second (which drifts under load or OS sleep),
/// elapsed and remaining durations are always computed deterministically from the anchor
/// and the current instant. Syncing this tiny state converges live clocks across devices
/// with zero tick traffic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RunningAnchor {
    accumulated: Duration,
    state: AnchorState,
    target_duration: Option<Duration>,
}

impl RunningAnchor {
    /// Creates a paused countdown anchor with a target `duration`.
    #[must_use]
    pub const fn countdown(duration: Duration) -> Self {
        Self {
            accumulated: Duration::ZERO,
            state: AnchorState::Paused,
            target_duration: Some(duration),
        }
    }

    /// Creates a paused open-ended stopwatch or Flowtime anchor.
    #[must_use]
    pub const fn stopwatch() -> Self {
        Self {
            accumulated: Duration::ZERO,
            state: AnchorState::Paused,
            target_duration: None,
        }
    }

    /// Returns whether this anchor is currently running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        matches!(self.state, AnchorState::Running { .. })
    }

    /// Returns the configured countdown target, if any.
    #[must_use]
    pub const fn target_duration(&self) -> Option<Duration> {
        self.target_duration
    }

    /// Starts or resumes the anchor at `now`. No-op if already running.
    pub fn start(&mut self, now: AbsoluteInstant) {
        if !self.is_running() {
            self.state = AnchorState::Running { started_at: now };
        }
    }

    /// Pauses the anchor at `now`, freezing elapsed time cleanly.
    pub fn pause(&mut self, now: AbsoluteInstant) {
        if let AnchorState::Running { started_at } = self.state {
            self.accumulated = self
                .accumulated
                .saturating_add(now.saturating_elapsed_since(started_at));
            self.state = AnchorState::Paused;
        }
    }

    /// Resets accumulated elapsed time back to zero and pauses the anchor.
    pub fn reset(&mut self) {
        self.accumulated = Duration::ZERO;
        self.state = AnchorState::Paused;
    }

    /// Extends a countdown's target duration by `extra` (no-op for stopwatches).
    pub fn extend(&mut self, extra: Duration) {
        if let Some(target) = self.target_duration.as_mut() {
            *target = target.saturating_add(extra);
        }
    }

    /// Returns total elapsed duration at `now`.
    #[must_use]
    pub fn elapsed(&self, now: AbsoluteInstant) -> Duration {
        match self.state {
            AnchorState::Paused => self.accumulated,
            AnchorState::Running { started_at } => self
                .accumulated
                .saturating_add(now.saturating_elapsed_since(started_at)),
        }
    }

    /// Returns remaining countdown duration at `now`, or `None` for stopwatches.
    #[must_use]
    pub fn remaining(&self, now: AbsoluteInstant) -> Option<Duration> {
        let target = self.target_duration?;
        Some(target.saturating_sub(self.elapsed(now)))
    }

    /// Returns overtime elapsed past a countdown target at `now`.
    #[must_use]
    pub fn overtime(&self, now: AbsoluteInstant) -> Duration {
        let Some(target) = self.target_duration else {
            return Duration::ZERO;
        };
        self.elapsed(now).saturating_sub(target)
    }

    /// Returns normalized completion progress in `0.0..=1.0` for a countdown.
    #[must_use]
    pub fn progress(&self, now: AbsoluteInstant) -> f32 {
        let Some(target) = self.target_duration else {
            return 0.0;
        };
        let total = target.as_secs_f64();
        if total <= 0.0 {
            return 1.0;
        }
        (self.elapsed(now).as_secs_f64() / total).clamp(0.0, 1.0) as f32
    }
}

/// Returns the number of calendar days in `(year, month)` under the proleptic Gregorian calendar.
#[must_use]
pub const fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// Returns whether `year` is a Gregorian leap year.
#[must_use]
pub const fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_year_and_floating_validation() {
        assert!(FloatingLocal::try_new(2024, 2, 29, 7, 30, 0).is_ok());
        assert!(FloatingLocal::try_new(2026, 2, 29, 7, 30, 0).is_err());
        assert!(FloatingLocal::try_new(2026, 11, 28, 24, 0, 0).is_err());

        let local = FloatingLocal::try_new(2026, 11, 28, 7, 0, 0).unwrap();
        assert_eq!(local.to_string(), "2026-11-28 07:00:00");
        assert!(ZonedDateTime::try_new(local, "America/New_York").is_ok());
        assert!(ZonedDateTime::try_new(local, "   ").is_err());
        assert!(ZonedDateTime::try_new(local, "Mars/Olympus_Mons").is_err());
    }

    #[test]
    fn running_anchor_survives_sleep_pause_extend_and_overtime() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut anchor = RunningAnchor::countdown(Duration::from_secs(25 * 60));

        anchor.start(t0);
        // Simulate 10 minutes passing during laptop sleep.
        let t1 = t0.saturating_add(Duration::from_secs(10 * 60));
        assert_eq!(anchor.elapsed(t1), Duration::from_secs(10 * 60));
        assert_eq!(anchor.remaining(t1), Some(Duration::from_secs(15 * 60)));

        // Pause for 30 minutes: elapsed must not move.
        anchor.pause(t1);
        let t2 = t1.saturating_add(Duration::from_secs(30 * 60));
        assert_eq!(anchor.elapsed(t2), Duration::from_secs(10 * 60));

        // Extend by +5m, resume, and run 22m past resume -> 2m overtime.
        anchor.extend(Duration::from_secs(5 * 60));
        anchor.start(t2);
        let t3 = t2.saturating_add(Duration::from_secs(22 * 60));
        assert_eq!(anchor.remaining(t3), Some(Duration::ZERO));
        assert_eq!(anchor.overtime(t3), Duration::from_secs(2 * 60));
        assert!((anchor.progress(t3) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn backward_wall_clock_skew_never_produces_negative_elapsed() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_100_000);
        let mut anchor = RunningAnchor::stopwatch();
        anchor.start(t0);
        let skewed = AbsoluteInstant::from_utc_ms(1_700_000_050_000);
        assert_eq!(anchor.elapsed(skewed), Duration::ZERO);
    }
}
