//! Command Palette time-math evaluator for instant inline calculations.
//!
//! Evaluates clock arithmetic (`09:15 + 3h 45m`, `17:00 - 1h 25m`), timezone
//! conversions (`14:00 America/New_York to Asia/Tokyo`), business-day spans
//! (`workdays 2026-11-28..2026-12-31`), calendar day spans, and Unix timestamps
//! (`unix 1795758000`) completely offline.

use serde::{Deserialize, Serialize};

use crate::civil::{CivilDate, CivilTime};
use crate::nlp::{parse_compact_duration_minutes, parse_single_time_token};
use crate::timezone::{
    WorldClockReading, convert_instant, convert_instant_with_reference, format_utc_offset,
    nominal_day_seconds, resolve_floating, resolve_timezone_alias,
};
use crate::{AbsoluteInstant, FloatingLocal};

/// Category of an evaluated command-palette time expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeMathKind {
    /// Adding or subtracting a duration from a wall-clock time (`09:15 + 3h 45m`).
    TimeArithmetic,
    /// Elapsed duration between two wall-clock times (`17:00 - 09:15`).
    TimeDifference,
    /// Cross-timezone wall-clock conversion (`14:00 America/New_York to Asia/Tokyo`).
    TimezoneConversion,
    /// Business-day (Monday-Friday) count across a date range.
    WorkdayCount,
    /// Calendar-day span across a date range.
    CalendarDayCount,
    /// Unix timestamp decoded to UTC and local time.
    UnixTimestamp,
}

/// Typed payload accompanying a [`TimeMathResult`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeMathValue {
    /// Resulting wall-clock time and whole-day rollover (`-1`, `0`, `+1`, ...).
    TimeOfDay {
        /// Normalized local clock time.
        time: CivilTime,
        /// Signed day rollover from adding/subtracting past midnight.
        day_delta: i32,
    },
    /// Signed elapsed duration in minutes.
    DurationMinutes(i64),
    /// Converted world-clock snapshot in the destination timezone.
    ConvertedTime(WorldClockReading),
    /// Count of workdays or calendar days.
    DayCount(u32),
    /// Decoded Unix timestamp in UTC and the user's local timezone.
    Timestamp {
        /// Physical UTC instant.
        instant: AbsoluteInstant,
        /// UTC civil date/time.
        utc: FloatingLocal,
        /// Local world-clock reading in `local_tz`.
        local: WorldClockReading,
    },
}

/// Evaluated command-palette time-math answer ready for immediate display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeMathResult {
    /// Classification of the evaluated expression.
    pub kind: TimeMathKind,
    /// Primary concise answer string (e.g., `"13:00"`, `"15:35"`, `"24 workdays"`).
    pub display: String,
    /// Secondary human-readable context for the command-palette subtitle.
    pub detail: String,
    /// Structured typed payload for downstream callers.
    pub value: TimeMathValue,
}

/// Evaluates a Command Palette time-math expression offline.
///
/// Returns `None` if `expr` is not a recognized time-math expression (so the
/// Command Palette can seamlessly fall through to normal command/task search).
///
/// Supported forms:
/// - `"09:15 + 3h 45m"` -> `"13:00"`
/// - `"17:00 - 1h 25m"` -> `"15:35"`
/// - `"17:00 - 09:15"` -> `"7h 45m"`
/// - `"14:00 America/New_York to Asia/Tokyo"` -> formatted converted local time
/// - `"workdays 2026-11-28..2026-12-31"` -> inclusive Monday-Friday count
/// - `"days 2026-11-28..2026-12-31"` -> calendar day span
/// - `"unix 1795758000"` -> UTC + local formatted timestamp
#[must_use]
pub fn evaluate_time_math(
    expr: &str,
    now: AbsoluteInstant,
    local_tz: &str,
) -> Option<TimeMathResult> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(res) = try_eval_unix(trimmed, now, local_tz, true) {
        return Some(res);
    }
    if let Some(res) = try_eval_date_range(trimmed) {
        return Some(res);
    }
    if let Some(res) = try_eval_timezone_conversion(trimmed, now, local_tz, true) {
        return Some(res);
    }
    try_eval_time_arithmetic(trimmed, now, local_tz, true)
}

/// Evaluates an offline Time Math expression while honoring the user's 24-hour (`true`)
/// or 12-hour AM/PM (`false`) clock display preference.
#[must_use]
pub fn evaluate_time_math_with_clock(
    query: &str,
    now: AbsoluteInstant,
    local_tz: &str,
    use_24h: bool,
) -> Option<TimeMathResult> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(res) = try_eval_unix(trimmed, now, local_tz, use_24h) {
        return Some(res);
    }
    if let Some(res) = try_eval_date_range(trimmed) {
        return Some(res);
    }
    if let Some(res) = try_eval_timezone_conversion(trimmed, now, local_tz, use_24h) {
        return Some(res);
    }
    try_eval_time_arithmetic(trimmed, now, local_tz, use_24h)
}

fn format_civil_time_hm(t: CivilTime, use_24h: bool) -> String {
    if use_24h {
        t.format_hh_mm()
    } else {
        let period = if t.hour < 12 { "AM" } else { "PM" };
        let h12 = match t.hour % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}:{:02} {period}", t.minute)
    }
}

fn format_civil_time_hms(t: CivilTime, use_24h: bool) -> String {
    if use_24h {
        t.to_string()
    } else {
        let period = if t.hour < 12 { "AM" } else { "PM" };
        let h12 = match t.hour % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}:{:02}:{:02} {period}", t.minute, t.second)
    }
}

fn format_floating_local(fl: FloatingLocal, use_24h: bool) -> String {
    if use_24h {
        fl.to_string()
    } else {
        format!("{} {}", fl.date(), format_civil_time_hms(fl.time(), false))
    }
}

fn try_eval_unix(
    trimmed: &str,
    now: AbsoluteInstant,
    local_tz: &str,
    use_24h: bool,
) -> Option<TimeMathResult> {
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() != 2 {
        return None;
    }
    let prefix = parts[0].to_ascii_lowercase();
    let is_ms = match prefix.as_str() {
        "unix" | "epoch" => false,
        "unix_ms" | "epoch_ms" => true,
        _ => return None,
    };

    let instant = if parts[1].eq_ignore_ascii_case("now") {
        now
    } else {
        let raw = parts[1].parse::<i64>().ok()?;
        let ms = if is_ms || raw.abs() >= 1_000_000_000_000 {
            raw
        } else {
            raw.checked_mul(1_000)?
        };
        AbsoluteInstant::from_utc_ms(ms)
    };

    let utc = convert_instant(instant, "UTC").ok()?.local;
    let local = convert_instant(instant, local_tz).ok()?;
    let display = format!(
        "{} UTC | {} {}",
        format_floating_local(utc, use_24h),
        format_floating_local(local.local, use_24h),
        local.abbreviation
    );
    let detail = format!(
        "Unix {}s | {} ({})",
        instant.utc_ms().div_euclid(1_000),
        local.tz_id,
        format_utc_offset(local.utc_offset_seconds)
    );

    Some(TimeMathResult {
        kind: TimeMathKind::UnixTimestamp,
        display,
        detail,
        value: TimeMathValue::Timestamp {
            instant,
            utc,
            local,
        },
    })
}

fn try_eval_date_range(trimmed: &str) -> Option<TimeMathResult> {
    let (keyword, rest) = trimmed.split_once(char::is_whitespace)?;
    let kw = keyword.trim().to_ascii_lowercase();
    let is_workdays = match kw.as_str() {
        "workdays" | "workday" | "businessdays" => true,
        "days" | "dayspan" => false,
        _ => return None,
    };

    let (lhs, rhs) = rest
        .trim()
        .split_once("..")
        .or_else(|| rest.trim().split_once(" to "))?;
    let start: CivilDate = lhs.trim().parse().ok()?;
    let end: CivilDate = rhs.trim().parse().ok()?;
    if end < start {
        return None;
    }

    if is_workdays {
        let count = CivilDate::workdays_inclusive(start, end);
        let unit = if count == 1 { "workday" } else { "workdays" };
        Some(TimeMathResult {
            kind: TimeMathKind::WorkdayCount,
            display: format!("{count} {unit}"),
            detail: format!("Inclusive Mon-Fri business days from {start} to {end}"),
            value: TimeMathValue::DayCount(count),
        })
    } else {
        let span = u32::try_from(start.days_until(end)).ok()?;
        let unit = if span == 1 { "day" } else { "days" };
        Some(TimeMathResult {
            kind: TimeMathKind::CalendarDayCount,
            display: format!("{span} {unit}"),
            detail: format!("Calendar days between {start} and {end}"),
            value: TimeMathValue::DayCount(span),
        })
    }
}

fn try_eval_timezone_conversion(
    trimmed: &str,
    now: AbsoluteInstant,
    local_tz: &str,
    use_24h: bool,
) -> Option<TimeMathResult> {
    // Split on case-insensitive ` to ` or ` in `.
    let lower = trimmed.to_ascii_lowercase();
    let (split_pos, sep_len) = lower
        .rfind(" to ")
        .map(|p| (p, 4))
        .or_else(|| lower.rfind(" in ").map(|p| (p, 4)))?;

    let lhs = trimmed[..split_pos].trim();
    let rhs = trimmed[split_pos + sep_len..].trim();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }

    let target_tz = resolve_timezone_alias(rhs)?;
    let lhs_parts: Vec<&str> = lhs.split_whitespace().collect();

    let (source_tz, instant) = match lhs_parts.as_slice() {
        [tok] if tok.eq_ignore_ascii_case("now") => {
            let src = resolve_timezone_alias(local_tz)?;
            (src, now)
        }
        [time_tok] => {
            let time = parse_single_time_token(time_tok)?;
            let src = resolve_timezone_alias(local_tz)?;
            let src_date = convert_instant(now, &src).ok()?.local.date();
            let resolved = resolve_floating(src_date.at_time(time), &src).ok()?;
            (resolved.tz_id, resolved.instant)
        }
        [first, tz_tok] if first.eq_ignore_ascii_case("now") => {
            let src = resolve_timezone_alias(tz_tok)?;
            (src, now)
        }
        [time_tok, tz_tok] => {
            let time = parse_single_time_token(time_tok)?;
            let src = resolve_timezone_alias(tz_tok)?;
            let src_date = convert_instant(now, &src).ok()?.local.date();
            let resolved = resolve_floating(src_date.at_time(time), &src).ok()?;
            (resolved.tz_id, resolved.instant)
        }
        [date_tok, time_tok, tz_tok] => {
            let date: CivilDate = date_tok.parse().ok()?;
            let time = parse_single_time_token(time_tok)?;
            let src = resolve_timezone_alias(tz_tok)?;
            let resolved = resolve_floating(date.at_time(time), &src).ok()?;
            (resolved.tz_id, resolved.instant)
        }
        _ => return None,
    };

    let converted = convert_instant_with_reference(instant, &target_tz, &source_tz).ok()?;
    let hh_mm = format_civil_time_hm(converted.local.time(), use_24h);
    let day_suffix = match converted.day_delta {
        d if d > 0 => format!(" (+{d}d)"),
        d if d < 0 => format!(" ({d}d)"),
        _ => String::new(),
    };

    let display = format!("{hh_mm} {}{day_suffix}", converted.abbreviation);
    let detail = format!(
        "{} {} ({}) from {source_tz}",
        format_floating_local(converted.local, use_24h),
        converted.tz_id,
        format_utc_offset(converted.utc_offset_seconds)
    );

    Some(TimeMathResult {
        kind: TimeMathKind::TimezoneConversion,
        display,
        detail,
        value: TimeMathValue::ConvertedTime(converted),
    })
}

fn try_eval_time_arithmetic(
    trimmed: &str,
    now: AbsoluteInstant,
    local_tz: &str,
    use_24h: bool,
) -> Option<TimeMathResult> {
    let (lhs, op_sign, rhs) = split_binary_time_op(trimmed)?;

    let base_time = if lhs.eq_ignore_ascii_case("now") {
        convert_instant(now, local_tz).ok()?.local.time()
    } else {
        parse_single_time_token(lhs)?
    };

    // If RHS is itself a wall-clock time and operator is `-`, compute elapsed duration (`17:00 - 09:15`).
    if op_sign < 0
        && let Some(other_time) = parse_single_time_token(rhs)
    {
        let diff_secs = i64::from(base_time.seconds_since_midnight())
            - i64::from(other_time.seconds_since_midnight());
        let diff_mins = diff_secs / 60;
        let abs_mins = diff_mins.unsigned_abs();
        let hours = abs_mins / 60;
        let mins = abs_mins % 60;
        let sign_str = if diff_mins < 0 { "-" } else { "" };
        let display = match (hours, mins) {
            (0, m) => format!("{sign_str}{m}m"),
            (h, 0) => format!("{sign_str}{h}h"),
            (h, m) => format!("{sign_str}{h}h {m}m"),
        };
        return Some(TimeMathResult {
            kind: TimeMathKind::TimeDifference,
            display,
            detail: format!(
                "Duration from {} to {}",
                format_civil_time_hm(other_time, use_24h),
                format_civil_time_hm(base_time, use_24h)
            ),
            value: TimeMathValue::DurationMinutes(diff_mins),
        });
    }

    let delta_secs = parse_duration_expression_seconds(rhs)?;
    let total_secs = i64::from(base_time.seconds_since_midnight()) + op_sign * delta_secs;
    let day_secs = nominal_day_seconds();
    let day_delta = total_secs.div_euclid(day_secs) as i32;
    let rem_secs = total_secs.rem_euclid(day_secs) as u32;

    let result_time = CivilTime {
        hour: (rem_secs / 3_600) as u8,
        minute: ((rem_secs % 3_600) / 60) as u8,
        second: (rem_secs % 60) as u8,
    };

    let base_fmt = if result_time.second == 0 && base_time.second == 0 {
        format_civil_time_hm(result_time, use_24h)
    } else {
        format_civil_time_hms(result_time, use_24h)
    };
    let display = match day_delta {
        0 => base_fmt,
        d if d > 0 => format!("{base_fmt} (+{d}d)"),
        d => format!("{base_fmt} ({d}d)"),
    };
    let op_char = if op_sign > 0 { '+' } else { '-' };
    let detail = format!(
        "{} {op_char} {rhs}",
        format_civil_time_hm(base_time, use_24h)
    );

    Some(TimeMathResult {
        kind: TimeMathKind::TimeArithmetic,
        display,
        detail,
        value: TimeMathValue::TimeOfDay {
            time: result_time,
            day_delta,
        },
    })
}

fn split_binary_time_op(s: &str) -> Option<(&str, i64, &str)> {
    // Prefer spaced operators ` + ` / ` - ` first, then unspaced `+` / `-` after index 0.
    if let Some((lhs, rhs)) = s.split_once(" + ") {
        return Some((lhs.trim(), 1, rhs.trim()));
    }
    if let Some((lhs, rhs)) = s.split_once(" - ") {
        return Some((lhs.trim(), -1, rhs.trim()));
    }
    for (idx, b) in s.bytes().enumerate().skip(1) {
        if b == b'+' {
            return Some((s[..idx].trim(), 1, s[idx + 1..].trim()));
        }
        if b == b'-' {
            return Some((s[..idx].trim(), -1, s[idx + 1..].trim()));
        }
    }
    None
}

fn parse_duration_expression_seconds(expr: &str) -> Option<i64> {
    let tokens: Vec<&str> = expr.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let mut total_secs: i64 = 0;
    for tok in tokens {
        let lower = tok.to_ascii_lowercase();
        if let Some(secs_str) = lower
            .strip_suffix("sec")
            .or_else(|| lower.strip_suffix("secs"))
            .or_else(|| lower.strip_suffix('s'))
            && let Ok(secs) = secs_str.parse::<i64>()
        {
            total_secs = total_secs.checked_add(secs)?;
            continue;
        }
        let mins = parse_compact_duration_minutes(&lower)?;
        total_secs = total_secs.checked_add(i64::from(mins) * 60)?;
    }
    (total_secs > 0).then_some(total_secs)
}
