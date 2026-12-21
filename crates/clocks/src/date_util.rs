//! Internal proleptic Gregorian calendar arithmetic helpers.

use ecclesia_temporal::{AbsoluteInstant, FloatingLocal, days_in_month};

/// Milliseconds in one 24-hour UTC day.
pub(crate) const MS_PER_DAY: i64 = 86_400_000;

/// Milliseconds in one minute.
pub(crate) const MS_PER_MINUTE: i64 = 60_000;

/// Converts a validated proleptic Gregorian date `(year, month, day)` into
/// signed days since `1970-01-01` (Howard Hinnant's `days_from_civil`).
pub(crate) const fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe as i64 - 719_468
}

/// Converts signed days since `1970-01-01` into `(year, month, day)`
/// (Howard Hinnant's `civil_from_days`).
pub(crate) const fn civil_from_days(days_since_epoch: i64) -> (i32, u8, u8) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u8, d as u8)
}

/// Returns ISO weekday index in `0..=6` where `0 = Monday` and `6 = Sunday`.
pub(crate) const fn weekday_index_from_days(days_since_epoch: i64) -> u8 {
    // 1970-01-01 was a Thursday (index 3).
    (days_since_epoch + 3).rem_euclid(7) as u8
}

/// Returns whether `(year, month, day)` is a valid Gregorian calendar date.
pub(crate) const fn is_valid_date(year: i32, month: u8, day: u8) -> bool {
    if month < 1 || month > 12 {
        return false;
    }
    let max_day = days_in_month(year, month);
    day >= 1 && day <= max_day
}

/// Counts weekdays (Monday..=Friday) in the half-open day interval `[start, end)`.
///
/// Requires `start <= end`; returns `0` if `start >= end`.
pub(crate) const fn count_workdays_non_negative(start: i64, end: i64) -> u64 {
    if end <= start {
        return 0;
    }
    let total = (end - start) as u64;
    let full_weeks = total / 7;
    let rem = total % 7;
    let mut workdays = full_weeks * 5;
    let mut offset = 0;
    while offset < rem {
        let wd = weekday_index_from_days(start + offset as i64);
        if wd < 5 {
            workdays += 1;
        }
        offset += 1;
    }
    workdays
}

/// Converts a UTC [`AbsoluteInstant`] plus fixed `utc_offset_minutes` into a civil
/// `(year, month, day)` date.
pub(crate) fn utc_date_from_instant(
    instant: AbsoluteInstant,
    utc_offset_minutes: i32,
) -> (i32, u8, u8) {
    let shifted_ms = instant
        .utc_ms()
        .saturating_add(i64::from(utc_offset_minutes).saturating_mul(MS_PER_MINUTE));
    let days = shifted_ms.div_euclid(MS_PER_DAY);
    civil_from_days(days)
}

/// Converts a [`FloatingLocal`] interpreted at `utc_offset_minutes` into an [`AbsoluteInstant`].
pub(crate) fn instant_from_local_with_offset(
    local: FloatingLocal,
    utc_offset_minutes: i32,
) -> AbsoluteInstant {
    let days = days_from_civil(local.year, local.month, local.day);
    let secs_in_day =
        i64::from(local.hour) * 3_600 + i64::from(local.minute) * 60 + i64::from(local.second);
    let local_ms = days
        .saturating_mul(MS_PER_DAY)
        .saturating_add(secs_in_day.saturating_mul(1_000));
    let utc_ms =
        local_ms.saturating_sub(i64::from(utc_offset_minutes).saturating_mul(MS_PER_MINUTE));
    AbsoluteInstant::from_utc_ms(utc_ms)
}
