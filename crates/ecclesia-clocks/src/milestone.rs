//! Milestones engine supporting "Days Until" countdowns, "Days Since" counters,
//! workday-only counting, progress tracking, and reset history logs.

use std::fmt;

use ecclesia_temporal::{AbsoluteInstant, FloatingLocal};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::date_util::{
    count_workdays_non_negative, days_from_civil, is_valid_date, utc_date_from_instant,
};
use crate::serde_util;

/// Validation errors when constructing or updating a [`Milestone`] or [`CalendarDate`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MilestoneError {
    /// A Gregorian calendar date was invalid (e.g., Feb 29 on a non-leap year).
    #[error("invalid calendar date: {year:04}-{month:02}-{day:02}")]
    InvalidDate {
        /// Rejected year.
        year: i32,
        /// Rejected month.
        month: u8,
        /// Rejected day.
        day: u8,
    },
    /// Milestone title was empty or whitespace-only.
    #[error("milestone title must not be empty")]
    EmptyTitle,
    /// A [`MilestoneDirection::CountDown`] target date preceded its start date.
    #[error("countdown target date {target} must not precede start date {start}")]
    TargetBeforeStart {
        /// Configured start date.
        start: CalendarDate,
        /// Configured target date.
        target: CalendarDate,
    },
}

/// A validated timezone-less Gregorian calendar date (`YYYY-MM-DD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CalendarDate {
    year: i32,
    month: u8,
    day: u8,
}

impl CalendarDate {
    /// Validates and constructs a [`CalendarDate`].
    ///
    /// # Errors
    /// Returns [`MilestoneError::InvalidDate`] if `(year, month, day)` is not a valid date.
    pub const fn try_new(year: i32, month: u8, day: u8) -> Result<Self, MilestoneError> {
        if !is_valid_date(year, month, day) {
            return Err(MilestoneError::InvalidDate { year, month, day });
        }
        Ok(Self { year, month, day })
    }

    /// Returns the calendar year.
    #[must_use]
    pub const fn year(self) -> i32 {
        self.year
    }

    /// Returns the month in `1..=12`.
    #[must_use]
    pub const fn month(self) -> u8 {
        self.month
    }

    /// Returns the day of month in `1..=31`.
    #[must_use]
    pub const fn day(self) -> u8 {
        self.day
    }

    /// Returns the UTC calendar date corresponding to `instant`.
    #[must_use]
    pub fn from_utc_instant(instant: AbsoluteInstant) -> Self {
        let (year, month, day) = utc_date_from_instant(instant, 0);
        Self { year, month, day }
    }

    /// Converts this date into a midnight [`FloatingLocal`].
    #[must_use]
    pub const fn to_floating_midnight(self) -> FloatingLocal {
        FloatingLocal {
            year: self.year,
            month: self.month,
            day: self.day,
            hour: 0,
            minute: 0,
            second: 0,
        }
    }

    /// Returns signed days since `1970-01-01`.
    #[must_use]
    pub(crate) const fn days_since_epoch(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    /// Counts signed days from `self` to `other` using `mode`.
    #[must_use]
    pub const fn signed_days_until(self, other: Self, mode: DayCountMode) -> i64 {
        let start = self.days_since_epoch();
        let end = other.days_since_epoch();
        match mode {
            DayCountMode::CalendarDays => end - start,
            DayCountMode::WorkdaysOnly => {
                if end >= start {
                    count_workdays_non_negative(start, end) as i64
                } else {
                    -(count_workdays_non_negative(end, start) as i64)
                }
            }
        }
    }
}

impl From<FloatingLocal> for CalendarDate {
    fn from(local: FloatingLocal) -> Self {
        Self {
            year: local.year,
            month: local.month,
            day: local.day,
        }
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Counting direction of a [`Milestone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MilestoneDirection {
    /// "Days Until" countdown toward a target date.
    CountDown,
    /// "Days Since" count-up from an origin or last reset date.
    CountUp,
}

/// Day-counting policy applied to a [`Milestone`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DayCountMode {
    /// Count every calendar day (Monday through Sunday).
    CalendarDays,
    /// Count weekdays only (Monday through Friday), skipping Saturday and Sunday.
    WorkdaysOnly,
}

/// Immutable audit entry recorded whenever a milestone is reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilestoneReset {
    /// UTC timestamp when the reset was recorded.
    #[serde(with = "serde_util::instant")]
    pub reset_at: AbsoluteInstant,
    /// Anchor date prior to this reset.
    pub previous_anchor: CalendarDate,
    /// New anchor date established by this reset.
    pub new_anchor: CalendarDate,
    /// Optional note describing why the milestone was reset.
    pub note: String,
}

/// Tracks a "Days Until" countdown or "Days Since" counter with reset history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Milestone {
    id: u64,
    title: String,
    direction: MilestoneDirection,
    count_mode: DayCountMode,
    start_date: CalendarDate,
    target_date: CalendarDate,
    goal_days: Option<u64>,
    reset_history: Vec<MilestoneReset>,
}

impl Milestone {
    /// Creates a [`MilestoneDirection::CountDown`] ("Days Until") milestone.
    ///
    /// # Errors
    /// Returns [`MilestoneError::EmptyTitle`] if `title` is blank, or
    /// [`MilestoneError::TargetBeforeStart`] if `target_date < start_date`.
    pub fn try_countdown(
        id: u64,
        title: impl Into<String>,
        start_date: CalendarDate,
        target_date: CalendarDate,
        count_mode: DayCountMode,
    ) -> Result<Self, MilestoneError> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(MilestoneError::EmptyTitle);
        }
        if target_date < start_date {
            return Err(MilestoneError::TargetBeforeStart {
                start: start_date,
                target: target_date,
            });
        }
        Ok(Self {
            id,
            title,
            direction: MilestoneDirection::CountDown,
            count_mode,
            start_date,
            target_date,
            goal_days: None,
            reset_history: Vec::new(),
        })
    }

    /// Creates a [`MilestoneDirection::CountUp`] ("Days Since") milestone anchored at `origin_date`.
    ///
    /// # Errors
    /// Returns [`MilestoneError::EmptyTitle`] if `title` is blank.
    pub fn try_countup(
        id: u64,
        title: impl Into<String>,
        origin_date: CalendarDate,
        count_mode: DayCountMode,
        goal_days: Option<u64>,
    ) -> Result<Self, MilestoneError> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(MilestoneError::EmptyTitle);
        }
        Ok(Self {
            id,
            title,
            direction: MilestoneDirection::CountUp,
            count_mode,
            start_date: origin_date,
            target_date: origin_date,
            goal_days,
            reset_history: Vec::new(),
        })
    }

    /// Returns the milestone identifier.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Returns the milestone title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Returns whether this milestone counts down or counts up.
    #[must_use]
    pub const fn direction(&self) -> MilestoneDirection {
        self.direction
    }

    /// Returns whether days are counted across all calendar days or workdays only.
    #[must_use]
    pub const fn count_mode(&self) -> DayCountMode {
        self.count_mode
    }

    /// Returns the current anchor/start date.
    #[must_use]
    pub const fn start_date(&self) -> CalendarDate {
        self.start_date
    }

    /// Returns the target date (equal to `start_date` for [`MilestoneDirection::CountUp`]).
    #[must_use]
    pub const fn target_date(&self) -> CalendarDate {
        self.target_date
    }

    /// Returns the optional goal day count used for [`MilestoneDirection::CountUp`] progress.
    #[must_use]
    pub const fn goal_days(&self) -> Option<u64> {
        self.goal_days
    }

    /// Returns the chronological log of resets recorded on this milestone.
    #[must_use]
    pub fn reset_history(&self) -> &[MilestoneReset] {
        &self.reset_history
    }

    /// Returns the signed day readout on `today`:
    /// - For [`MilestoneDirection::CountDown`]: positive days remaining until `target_date`
    ///   (negative once `today` is past `target_date`).
    /// - For [`MilestoneDirection::CountUp`]: positive days elapsed since `start_date`
    ///   (negative if `today` precedes `start_date`).
    #[must_use]
    pub const fn signed_days(&self, today: CalendarDate) -> i64 {
        match self.direction {
            MilestoneDirection::CountDown => {
                today.signed_days_until(self.target_date, self.count_mode)
            }
            MilestoneDirection::CountUp => {
                self.start_date.signed_days_until(today, self.count_mode)
            }
        }
    }

    /// Returns normalized elapsed progress in `0.0..=1.0` on `today`.
    ///
    /// - For [`MilestoneDirection::CountDown`]: fraction of days elapsed from `start_date`
    ///   to `target_date` under `count_mode`.
    /// - For [`MilestoneDirection::CountUp`]: fraction of `goal_days` elapsed if a positive
    ///   goal is configured, or `1.0` once at least one day has elapsed (`0.0` otherwise).
    #[must_use]
    pub fn progress(&self, today: CalendarDate) -> f32 {
        match self.direction {
            MilestoneDirection::CountDown => {
                let total = self
                    .start_date
                    .signed_days_until(self.target_date, self.count_mode);
                if total <= 0 {
                    return if today >= self.target_date { 1.0 } else { 0.0 };
                }
                let elapsed = self
                    .start_date
                    .signed_days_until(today, self.count_mode)
                    .clamp(0, total);
                (elapsed as f64 / total as f64).clamp(0.0, 1.0) as f32
            }
            MilestoneDirection::CountUp => {
                let elapsed = self.signed_days(today).max(0) as u64;
                match self.goal_days {
                    Some(goal) if goal > 0 => (elapsed as f64 / goal as f64).clamp(0.0, 1.0) as f32,
                    _ => {
                        if elapsed > 0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                }
            }
        }
    }

    /// Resets the milestone's anchor date to the UTC date of `instant` and appends an entry
    /// to [`Self::reset_history`].
    pub fn reset_at(&mut self, instant: AbsoluteInstant, note: impl Into<String>) {
        let new_anchor = CalendarDate::from_utc_instant(instant);
        self.reset_on_date(new_anchor, instant, note);
    }

    /// Resets the milestone's anchor date to an explicit local `new_anchor` date while
    /// recording the physical `instant` and `note` in [`Self::reset_history`].
    pub fn reset_on_date(
        &mut self,
        new_anchor: CalendarDate,
        instant: AbsoluteInstant,
        note: impl Into<String>,
    ) {
        let previous_anchor = self.start_date;
        self.start_date = new_anchor;
        if self.direction == MilestoneDirection::CountUp || self.target_date < new_anchor {
            self.target_date = new_anchor;
        }
        self.reset_history.push(MilestoneReset {
            reset_at: instant,
            previous_anchor,
            new_anchor,
            note: note.into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_supports_calendar_days_and_workdays_progress() {
        // 2026-11-02 (Monday) to 2026-11-16 (Monday): 14 calendar days, 10 workdays.
        let start = CalendarDate::try_new(2026, 11, 2).unwrap();
        let target = CalendarDate::try_new(2026, 11, 16).unwrap();
        let mid_mon = CalendarDate::try_new(2026, 11, 9).unwrap();

        let cal = Milestone::try_countdown(
            1,
            "Product Launch",
            start,
            target,
            DayCountMode::CalendarDays,
        )
        .unwrap();
        assert_eq!(cal.signed_days(start), 14);
        assert_eq!(cal.signed_days(mid_mon), 7);
        assert!((cal.progress(mid_mon) - 0.5).abs() < 1e-6);

        let work = Milestone::try_countdown(
            2,
            "Sprint Freeze",
            start,
            target,
            DayCountMode::WorkdaysOnly,
        )
        .unwrap();
        assert_eq!(work.signed_days(start), 10);
        assert_eq!(work.signed_days(mid_mon), 5);
        assert!((work.progress(mid_mon) - 0.5).abs() < 1e-6);

        // Saturday 2026-11-07 still has 5 workdays left until Monday 2026-11-16.
        let mid_sat = CalendarDate::try_new(2026, 11, 7).unwrap();
        assert_eq!(work.signed_days(mid_sat), 5);

        // Past target produces negative remaining days and clamps progress to 1.0.
        let after = CalendarDate::try_new(2026, 11, 19).unwrap();
        assert_eq!(cal.signed_days(after), -3);
        assert!((cal.progress(after) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn countup_tracks_days_since_and_records_reset_history() {
        let origin = CalendarDate::try_new(2026, 1, 1).unwrap();
        let mut sobriety = Milestone::try_countup(
            3,
            "Zero Caffeine",
            origin,
            DayCountMode::CalendarDays,
            Some(30),
        )
        .unwrap();

        let day_15 = CalendarDate::try_new(2026, 1, 16).unwrap();
        assert_eq!(sobriety.signed_days(day_15), 15);
        assert!((sobriety.progress(day_15) - 0.5).abs() < 1e-6);

        // Reset at 2026-01-20T12:00:00Z -> UTC epoch days = days_from_civil(2026, 1, 20).
        let reset_days = days_from_civil(2026, 1, 20);
        let reset_instant = AbsoluteInstant::from_utc_ms(reset_days * 86_400_000 + 43_200_000);
        sobriety.reset_at(reset_instant, "Had espresso on travel day");

        assert_eq!(sobriety.reset_history().len(), 1);
        assert_eq!(sobriety.reset_history()[0].previous_anchor, origin);
        assert_eq!(
            sobriety.reset_history()[0].new_anchor,
            CalendarDate::try_new(2026, 1, 20).unwrap()
        );
        assert_eq!(
            sobriety.reset_history()[0].note,
            "Had espresso on travel day"
        );

        let day_25 = CalendarDate::try_new(2026, 1, 25).unwrap();
        assert_eq!(sobriety.signed_days(day_25), 5);
    }

    #[test]
    fn calendar_date_validates_leap_years() {
        assert!(CalendarDate::try_new(2024, 2, 29).is_ok());
        assert!(CalendarDate::try_new(2026, 2, 29).is_err());
        assert!(CalendarDate::try_new(2026, 13, 1).is_err());
    }
}
