//! Timezone-free civil calendar dates, wall-clock times, and weekdays.
//!
//! Provides exact proleptic Gregorian date arithmetic, weekday resolution,
//! business-day counting, and smart end-of-month clamping without leaking
//! third-party date types into the public API.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{FloatingLocal, TemporalError, days_in_month};

/// Days of the ISO-8601 week, ordered from Monday (`1`) through Sunday (`7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Weekday {
    /// Monday (ISO day 1).
    Monday,
    /// Tuesday (ISO day 2).
    Tuesday,
    /// Wednesday (ISO day 3).
    Wednesday,
    /// Thursday (ISO day 4).
    Thursday,
    /// Friday (ISO day 5).
    Friday,
    /// Saturday (ISO day 6).
    Saturday,
    /// Sunday (ISO day 7).
    Sunday,
}

impl Weekday {
    /// All seven weekdays in Monday-first ISO order.
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    /// Standard Monday-through-Friday business days.
    pub const BUSINESS_DAYS: [Self; 5] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
    ];

    /// Returns the ISO-8601 weekday number (`1` for Monday .. `7` for Sunday).
    #[must_use]
    pub const fn iso_number(self) -> u8 {
        match self {
            Self::Monday => 1,
            Self::Tuesday => 2,
            Self::Wednesday => 3,
            Self::Thursday => 4,
            Self::Friday => 5,
            Self::Saturday => 6,
            Self::Sunday => 7,
        }
    }

    /// Creates a [`Weekday`] from an ISO-8601 weekday number (`1..=7`).
    #[must_use]
    pub const fn from_iso_number(iso: u8) -> Option<Self> {
        match iso {
            1 => Some(Self::Monday),
            2 => Some(Self::Tuesday),
            3 => Some(Self::Wednesday),
            4 => Some(Self::Thursday),
            5 => Some(Self::Friday),
            6 => Some(Self::Saturday),
            7 => Some(Self::Sunday),
            _ => None,
        }
    }

    /// Returns whether this day is a standard weekday (Monday through Friday).
    #[must_use]
    pub const fn is_business_day(self) -> bool {
        !matches!(self, Self::Saturday | Self::Sunday)
    }

    /// Returns whether this day falls on the weekend (Saturday or Sunday).
    #[must_use]
    pub const fn is_weekend(self) -> bool {
        matches!(self, Self::Saturday | Self::Sunday)
    }

    /// Returns the two-letter RFC 5545 weekday code (`"MO"`..`"SU"`).
    #[must_use]
    pub const fn rrule_code(self) -> &'static str {
        match self {
            Self::Monday => "MO",
            Self::Tuesday => "TU",
            Self::Wednesday => "WE",
            Self::Thursday => "TH",
            Self::Friday => "FR",
            Self::Saturday => "SA",
            Self::Sunday => "SU",
        }
    }

    /// Returns the three-letter English abbreviation (`"Mon"`..`"Sun"`).
    #[must_use]
    pub const fn short_name(self) -> &'static str {
        match self {
            Self::Monday => "Mon",
            Self::Tuesday => "Tue",
            Self::Wednesday => "Wed",
            Self::Thursday => "Thu",
            Self::Friday => "Fri",
            Self::Saturday => "Sat",
            Self::Sunday => "Sun",
        }
    }

    /// Parses an RFC 5545 two-letter weekday code (case-insensitive).
    #[must_use]
    pub fn parse_rrule_code(code: &str) -> Option<Self> {
        if code.eq_ignore_ascii_case("MO") {
            Some(Self::Monday)
        } else if code.eq_ignore_ascii_case("TU") {
            Some(Self::Tuesday)
        } else if code.eq_ignore_ascii_case("WE") {
            Some(Self::Wednesday)
        } else if code.eq_ignore_ascii_case("TH") {
            Some(Self::Thursday)
        } else if code.eq_ignore_ascii_case("FR") {
            Some(Self::Friday)
        } else if code.eq_ignore_ascii_case("SA") {
            Some(Self::Saturday)
        } else if code.eq_ignore_ascii_case("SU") {
            Some(Self::Sunday)
        } else {
            None
        }
    }

    /// Parses a full or abbreviated English weekday name (case-insensitive).
    #[must_use]
    pub fn parse_name(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "mon" | "monday" | "mondays" => Some(Self::Monday),
            "tue" | "tues" | "tuesday" | "tuesdays" => Some(Self::Tuesday),
            "wed" | "weds" | "wednesday" | "wednesdays" => Some(Self::Wednesday),
            "thu" | "thur" | "thurs" | "thursday" | "thursdays" => Some(Self::Thursday),
            "fri" | "friday" | "fridays" => Some(Self::Friday),
            "sat" | "saturday" | "saturdays" => Some(Self::Saturday),
            "sun" | "sunday" | "sundays" => Some(Self::Sunday),
            _ => None,
        }
    }

    /// Returns the number of days forward (`1..=7`) to reach `target`,
    /// or `0..=6` when including the current day via [`Self::days_until_inclusive`].
    #[must_use]
    pub const fn days_until_next(self, target: Self) -> u8 {
        let diff = (target.iso_number() + 7 - self.iso_number()) % 7;
        if diff == 0 { 7 } else { diff }
    }

    /// Returns the number of days forward (`0..=6`) to reach `target`.
    #[must_use]
    pub const fn days_until_inclusive(self, target: Self) -> u8 {
        (target.iso_number() + 7 - self.iso_number()) % 7
    }
}

impl fmt::Display for Weekday {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Monday => "Monday",
            Self::Tuesday => "Tuesday",
            Self::Wednesday => "Wednesday",
            Self::Thursday => "Thursday",
            Self::Friday => "Friday",
            Self::Saturday => "Saturday",
            Self::Sunday => "Sunday",
        };
        f.write_str(label)
    }
}

/// A timezone-less civil calendar date (`YYYY-MM-DD`) in the proleptic Gregorian calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CivilDate {
    /// Calendar year (e.g., `2026`).
    pub year: i32,
    /// Month in `1..=12`.
    pub month: u8,
    /// Day of month in `1..=31`.
    pub day: u8,
}

impl CivilDate {
    /// Validates and constructs a [`CivilDate`].
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if `month` or `day` is outside valid Gregorian bounds.
    pub fn try_new(year: i32, month: u8, day: u8) -> Result<Self, TemporalError> {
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
        Ok(Self { year, month, day })
    }

    /// Extracts the date component of a [`FloatingLocal`].
    #[must_use]
    pub const fn from_floating(dt: FloatingLocal) -> Self {
        Self {
            year: dt.year,
            month: dt.month,
            day: dt.day,
        }
    }

    /// Combines this date with a [`CivilTime`] into a [`FloatingLocal`].
    #[must_use]
    pub const fn at_time(self, time: CivilTime) -> FloatingLocal {
        FloatingLocal {
            year: self.year,
            month: self.month,
            day: self.day,
            hour: time.hour,
            minute: time.minute,
            second: time.second,
        }
    }

    /// Combines this date with validated `(hour, minute, second)` components.
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if any time component is invalid.
    pub fn at_hms(self, hour: u8, minute: u8, second: u8) -> Result<FloatingLocal, TemporalError> {
        let time = CivilTime::try_new(hour, minute, second)?;
        Ok(self.at_time(time))
    }

    /// Converts this civil date to days since the Unix epoch (`1970-01-01 = 0`).
    ///
    /// Uses Howard Hinnant's proleptic Gregorian algorithm in exact integer arithmetic.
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

    /// Converts days since the Unix epoch (`1970-01-01 = 0`) back to a [`CivilDate`].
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

    /// Returns the [`Weekday`] of this date.
    #[must_use]
    pub const fn weekday(self) -> Weekday {
        // 1970-01-01 was Thursday (ISO 4). Shift so Monday = 0.
        let idx = (self.to_epoch_days() + 3).rem_euclid(7);
        match idx {
            0 => Weekday::Monday,
            1 => Weekday::Tuesday,
            2 => Weekday::Wednesday,
            3 => Weekday::Thursday,
            4 => Weekday::Friday,
            5 => Weekday::Saturday,
            _ => Weekday::Sunday,
        }
    }

    /// Returns a new [`CivilDate`] shifted by `delta_days` calendar days.
    #[must_use]
    pub const fn add_days(self, delta_days: i64) -> Self {
        Self::from_epoch_days(self.to_epoch_days().saturating_add(delta_days))
    }

    /// Returns the signed number of calendar days from `self` to `other`.
    #[must_use]
    pub const fn days_until(self, other: Self) -> i64 {
        other.to_epoch_days() - self.to_epoch_days()
    }

    /// Adds `delta_months` months, clamping the day to the target month's length.
    ///
    /// For example, `2026-01-31` plus 1 month yields `2026-02-28`, and `2024-01-31`
    /// plus 1 month yields `2024-02-29`.
    #[must_use]
    pub const fn add_months_clamped(self, delta_months: i32) -> Self {
        let total = (self.year as i64) * 12 + (self.month as i64 - 1) + (delta_months as i64);
        let target_year = total.div_euclid(12) as i32;
        let target_month = (total.rem_euclid(12) + 1) as u8;
        let max_day = days_in_month(target_year, target_month);
        let clamped_day = if self.day > max_day {
            max_day
        } else {
            self.day
        };
        Self {
            year: target_year,
            month: target_month,
            day: clamped_day,
        }
    }

    /// Adds `delta_years` years, clamping February 29 to February 28 in non-leap years.
    #[must_use]
    pub const fn add_years_clamped(self, delta_years: i32) -> Self {
        let target_year = self.year.saturating_add(delta_years);
        let max_day = days_in_month(target_year, self.month);
        let clamped_day = if self.day > max_day {
            max_day
        } else {
            self.day
        };
        Self {
            year: target_year,
            month: self.month,
            day: clamped_day,
        }
    }

    /// Returns whether this date falls on Monday through Friday.
    #[must_use]
    pub const fn is_business_day(self) -> bool {
        self.weekday().is_business_day()
    }

    /// Returns the Monday of the ISO week containing this date.
    #[must_use]
    pub const fn start_of_iso_week(self) -> Self {
        let offset = (self.weekday().iso_number() - 1) as i64;
        self.add_days(-offset)
    }

    /// Returns the last business day (Monday through Friday) in `(year, month)`.
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if `month` is not in `1..=12`.
    pub fn last_business_day_of_month(year: i32, month: u8) -> Result<Self, TemporalError> {
        let max_day = days_in_month(year, month);
        if max_day == 0 {
            return Err(TemporalError::OutOfRange {
                field: "month",
                value: i32::from(month),
            });
        }
        let last = Self {
            year,
            month,
            day: max_day,
        };
        let retreat = match last.weekday() {
            Weekday::Saturday => 1,
            Weekday::Sunday => 2,
            _ => 0,
        };
        Ok(Self {
            year,
            month,
            day: max_day - retreat,
        })
    }

    /// Returns the `nth` occurrence of `weekday` in `(year, month)`.
    ///
    /// Positive `nth` (`1..=5`) counts forward from the start of the month (e.g., `2`
    /// for the second Tuesday); negative `nth` (`-5..=-1`) counts backward from the
    /// end of the month (e.g., `-1` for the last Friday). Returns `None` if `nth == 0`,
    /// `month` is invalid, or that occurrence does not exist in the month.
    #[must_use]
    pub fn nth_weekday_of_month(year: i32, month: u8, weekday: Weekday, nth: i8) -> Option<Self> {
        let max_day = days_in_month(year, month);
        if max_day == 0 || nth == 0 {
            return None;
        }
        if nth > 0 {
            let first = Self {
                year,
                month,
                day: 1,
            };
            let delta = first.weekday().days_until_inclusive(weekday);
            let day = 1_u16 + u16::from(delta) + u16::from((nth - 1) as u8) * 7;
            if day <= u16::from(max_day) {
                Some(Self {
                    year,
                    month,
                    day: day as u8,
                })
            } else {
                None
            }
        } else {
            let last = Self {
                year,
                month,
                day: max_day,
            };
            let back = (last.weekday().iso_number() + 7 - weekday.iso_number()) % 7;
            let steps = u16::from(back) + u16::from(nth.unsigned_abs() - 1) * 7;
            if steps < u16::from(max_day) {
                Some(Self {
                    year,
                    month,
                    day: max_day - steps as u8,
                })
            } else {
                None
            }
        }
    }

    /// Counts inclusive standard business days (Monday through Friday) in `[start, end]`.
    ///
    /// Returns `0` when `end < start`.
    #[must_use]
    pub fn workdays_inclusive(start: Self, end: Self) -> u32 {
        if end < start {
            return 0;
        }
        let total_days = (end.to_epoch_days() - start.to_epoch_days() + 1) as u64;
        let full_weeks = total_days / 7;
        let remainder = total_days % 7;
        let mut count = full_weeks * 5;
        let start_iso = start.weekday().iso_number() - 1; // 0=Mon..6=Sun
        for offset in 0..remainder {
            let wd = (u64::from(start_iso) + offset) % 7;
            if wd < 5 {
                count += 1;
            }
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }
}

impl fmt::Display for CivilDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl FromStr for CivilDate {
    type Err = TemporalError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        let mut parts = trimmed.split('-');
        let (Some(y_str), Some(m_str), Some(d_str), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(TemporalError::InvalidFormat(format!(
                "expected YYYY-MM-DD date, got '{trimmed}'"
            )));
        };
        let year = y_str.parse::<i32>().map_err(|_| {
            TemporalError::InvalidFormat(format!("invalid year in date '{trimmed}'"))
        })?;
        let month = m_str.parse::<u8>().map_err(|_| {
            TemporalError::InvalidFormat(format!("invalid month in date '{trimmed}'"))
        })?;
        let day = d_str.parse::<u8>().map_err(|_| {
            TemporalError::InvalidFormat(format!("invalid day in date '{trimmed}'"))
        })?;
        Self::try_new(year, month, day)
    }
}

/// A timezone-less civil wall-clock time (`HH:MM:SS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CivilTime {
    /// Hour in `0..=23`.
    pub hour: u8,
    /// Minute in `0..=59`.
    pub minute: u8,
    /// Second in `0..=59`.
    pub second: u8,
}

impl CivilTime {
    /// Midnight (`00:00:00`).
    pub const MIDNIGHT: Self = Self {
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// Validates and constructs a [`CivilTime`].
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if any component is outside its valid range.
    pub fn try_new(hour: u8, minute: u8, second: u8) -> Result<Self, TemporalError> {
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
            hour,
            minute,
            second,
        })
    }

    /// Extracts the time component of a [`FloatingLocal`].
    #[must_use]
    pub const fn from_floating(dt: FloatingLocal) -> Self {
        Self {
            hour: dt.hour,
            minute: dt.minute,
            second: dt.second,
        }
    }

    /// Constructs a [`CivilTime`] from whole minutes since midnight (`0..=1439`).
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if `minutes >= 1440`.
    pub fn from_minutes_since_midnight(minutes: u16) -> Result<Self, TemporalError> {
        if minutes >= 1_440 {
            return Err(TemporalError::OutOfRange {
                field: "minute",
                value: i32::from(minutes),
            });
        }
        Ok(Self {
            hour: (minutes / 60) as u8,
            minute: (minutes % 60) as u8,
            second: 0,
        })
    }

    /// Returns whole minutes elapsed since `00:00:00`.
    #[must_use]
    pub const fn minutes_since_midnight(self) -> u16 {
        (self.hour as u16) * 60 + (self.minute as u16)
    }

    /// Returns whole seconds elapsed since `00:00:00`.
    #[must_use]
    pub const fn seconds_since_midnight(self) -> u32 {
        (self.hour as u32) * 3_600 + (self.minute as u32) * 60 + (self.second as u32)
    }

    /// Formats this time as `HH:MM` (omitting seconds).
    #[must_use]
    pub fn format_hh_mm(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

impl fmt::Display for CivilTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }
}
