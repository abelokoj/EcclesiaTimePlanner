//! Civil calendar day utilities built on `ecclesia-temporal` Phase 0 primitives.
//!
//! Provides [`NaiveDay`] and [`Weekday`] for deterministic, timezone-independent
//! day arithmetic across tasks, weekly reviews, habit streaks, and 365-day analytics.

use std::fmt;
use std::str::FromStr;

use ecclesia_temporal::{AbsoluteInstant, FloatingLocal, days_in_month, is_leap_year};
use serde::{Deserialize, Serialize};

use crate::tasks::DomainError;

const MILLIS_PER_DAY: i64 = 86_400_000;

/// Day of the week ordered ISO-8601 style (`Mon` = 0 through `Sun` = 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Weekday {
    /// Monday (bit 0).
    Mon = 0,
    /// Tuesday (bit 1).
    Tue = 1,
    /// Wednesday (bit 2).
    Wed = 2,
    /// Thursday (bit 3).
    Thu = 3,
    /// Friday (bit 4).
    Fri = 4,
    /// Saturday (bit 5).
    Sat = 5,
    /// Sunday (bit 6).
    Sun = 6,
}

impl Weekday {
    /// Returns the zero-based ISO weekday index (`0` = Monday, `6` = Sunday).
    #[must_use]
    pub const fn index_mon0(self) -> u8 {
        self as u8
    }

    /// Returns the bitmask flag for this weekday (`1 << index_mon0`).
    #[must_use]
    pub const fn bit(self) -> u8 {
        1_u8 << (self as u8)
    }

    /// Converts a zero-based Monday index (`0..=6`) into a [`Weekday`].
    #[must_use]
    pub const fn from_mon0(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Mon),
            1 => Some(Self::Tue),
            2 => Some(Self::Wed),
            3 => Some(Self::Thu),
            4 => Some(Self::Fri),
            5 => Some(Self::Sat),
            6 => Some(Self::Sun),
            _ => None,
        }
    }
}

/// A validated proleptic Gregorian calendar date (`YYYY-MM-DD`) without timezone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NaiveDay {
    /// Calendar year (e.g., `2026`).
    pub year: i32,
    /// Calendar month in `1..=12`.
    pub month: u8,
    /// Day of month in `1..=31`.
    pub day: u8,
}

impl NaiveDay {
    /// Validates and constructs a [`NaiveDay`] using `ecclesia_temporal::days_in_month`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidDate`] if `month` or `day` is out of range.
    pub fn try_new(year: i32, month: u8, day: u8) -> Result<Self, DomainError> {
        let max_day = days_in_month(year, month);
        if max_day == 0 || day == 0 || day > max_day {
            return Err(DomainError::InvalidDate { year, month, day });
        }
        Ok(Self { year, month, day })
    }

    /// Returns whether this date falls in a Gregorian leap year.
    #[must_use]
    pub const fn is_leap_year(self) -> bool {
        is_leap_year(self.year)
    }

    /// Converts this date into a `(year, month, day)` tuple.
    #[must_use]
    pub const fn to_tuple(self) -> (i32, u8, u8) {
        (self.year, self.month, self.day)
    }

    /// Converts this date at the given wall-clock time into a [`FloatingLocal`].
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeRange`] if the clock components are out of range.
    pub fn at_time(self, hour: u8, minute: u8, second: u8) -> Result<FloatingLocal, DomainError> {
        FloatingLocal::try_new(self.year, self.month, self.day, hour, minute, second).map_err(
            |_| DomainError::InvalidTimeRange {
                start_minute: u16::from(hour)
                    .saturating_mul(60)
                    .saturating_add(u16::from(minute)),
                end_minute: 1_440,
            },
        )
    }

    /// Converts this date to days since the Unix epoch (`1970-01-01` = `0`).
    ///
    /// Uses Howard Hinnant's proleptic Gregorian civil-to-days algorithm.
    #[must_use]
    pub const fn to_epoch_days(self) -> i64 {
        let y = if self.month <= 2 {
            (self.year as i64) - 1
        } else {
            self.year as i64
        };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let m = self.month as i64;
        let d = self.day as i64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// Constructs a [`NaiveDay`] from days since the Unix epoch (`1970-01-01` = `0`).
    ///
    /// Uses Howard Hinnant's proleptic Gregorian days-to-civil algorithm.
    #[must_use]
    pub const fn from_epoch_days(epoch_days: i64) -> Self {
        let z = epoch_days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };
        Self {
            year: year as i32,
            month: m as u8,
            day: d as u8,
        }
    }

    /// Extracts the UTC calendar day of an [`AbsoluteInstant`].
    #[must_use]
    pub const fn from_utc_instant(instant: AbsoluteInstant) -> Self {
        Self::from_epoch_days(instant.utc_ms().div_euclid(MILLIS_PER_DAY))
    }

    /// Returns a new [`NaiveDay`] shifted by `delta_days` (positive or negative).
    #[must_use]
    pub const fn add_days(self, delta_days: i64) -> Self {
        Self::from_epoch_days(self.to_epoch_days().saturating_add(delta_days))
    }

    /// Returns signed whole days elapsed from `earlier` to `self` (`self - earlier`).
    #[must_use]
    pub const fn days_since(self, earlier: Self) -> i64 {
        self.to_epoch_days().saturating_sub(earlier.to_epoch_days())
    }

    /// Returns the [`Weekday`] for this calendar date.
    #[must_use]
    pub const fn weekday(self) -> Weekday {
        // 1970-01-01 (epoch_days = 0) was a Thursday (index 3 in Mon=0..Sun=6).
        let idx = (self.to_epoch_days() + 3).rem_euclid(7) as u8;
        match idx {
            0 => Weekday::Mon,
            1 => Weekday::Tue,
            2 => Weekday::Wed,
            3 => Weekday::Thu,
            4 => Weekday::Fri,
            5 => Weekday::Sat,
            _ => Weekday::Sun,
        }
    }

    /// Returns the Monday starting the ISO week that contains `self`.
    #[must_use]
    pub const fn week_start_monday(self) -> Self {
        let offset = self.weekday().index_mon0() as i64;
        self.add_days(-offset)
    }
}

impl TryFrom<(i32, u8, u8)> for NaiveDay {
    type Error = DomainError;

    fn try_from(value: (i32, u8, u8)) -> Result<Self, Self::Error> {
        Self::try_new(value.0, value.1, value.2)
    }
}

impl From<NaiveDay> for (i32, u8, u8) {
    fn from(value: NaiveDay) -> Self {
        value.to_tuple()
    }
}

impl fmt::Display for NaiveDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl FromStr for NaiveDay {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.trim().split('-');
        let (Some(y), Some(m), Some(d), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(DomainError::InvalidDate {
                year: 0,
                month: 0,
                day: 0,
            });
        };
        let year = y.parse::<i32>().map_err(|_| DomainError::InvalidDate {
            year: 0,
            month: 0,
            day: 0,
        })?;
        let month = m.parse::<u8>().map_err(|_| DomainError::InvalidDate {
            year,
            month: 0,
            day: 0,
        })?;
        let day = d.parse::<u8>().map_err(|_| DomainError::InvalidDate {
            year,
            month,
            day: 0,
        })?;
        Self::try_new(year, month, day)
    }
}
