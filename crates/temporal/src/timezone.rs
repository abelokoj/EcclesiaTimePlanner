//! Offline IANA timezone resolution, deterministic DST handling, and world-clock analytics.
//!
//! Powered by `jiff` with its bundled IANA tzdb (`tzdb-bundle-always`), guaranteeing
//! zero network access and identical behavior across Windows, macOS, Linux, Android, and iOS.

use std::fmt::Write;

use jiff::Timestamp;
use jiff::civil::DateTime as JiffDateTime;
use jiff::tz::{AmbiguousOffset, TimeZone};
use serde::{Deserialize, Serialize};

use crate::civil::CivilDate;
use crate::{AbsoluteInstant, FloatingLocal, TemporalError};

/// Seconds in one standard 24-hour calendar day.
const SECONDS_PER_DAY: i64 = 86_400;

/// Milliseconds in one standard 24-hour calendar day.
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Milliseconds in one hour.
const MILLIS_PER_HOUR: i64 = 3_600_000;

/// Outcome of resolving a [`FloatingLocal`] wall time against an IANA timezone's DST rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DstAdjustment {
    /// The local wall time existed once and mapped unambiguously to a single instant.
    Unambiguous,
    /// The local wall time fell inside a spring-forward gap and was shifted to the exact
    /// transition instant (e.g., `02:30` -> `03:00 EDT` in `America/New_York`).
    GapShifted,
    /// The local wall time occurred twice during a fall-back fold and resolved to the
    /// first occurrence using the pre-transition offset.
    FoldFirst,
}

/// Result of resolving a [`FloatingLocal`] into a physical [`AbsoluteInstant`] in an IANA zone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DstResolution {
    /// Resolved physical UTC instant.
    pub instant: AbsoluteInstant,
    /// Actual wall-clock date/time in `tz_id` at `instant` (differs from input on a gap).
    pub resolved_local: FloatingLocal,
    /// Canonical IANA timezone identifier (e.g., `"America/New_York"`).
    pub tz_id: String,
    /// Active UTC offset in seconds (e.g., `-14_400` for UTC-04:00).
    pub utc_offset_seconds: i32,
    /// Zone abbreviation active at `instant` (e.g., `"EDT"`, `"GMT"`, `"LHDT"`).
    pub abbreviation: String,
    /// Whether daylight saving time is active at `instant`.
    pub is_dst: bool,
    /// Whether DST gap shifting or fold disambiguation occurred.
    pub adjustment: DstAdjustment,
}

/// Broad time-of-day band used by world-clock rows and multi-timezone overlap strips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum WorkingBand {
    /// Overnight sleeping hours (typically `22:00..07:00`).
    Sleep,
    /// Early morning or evening shoulder hours (typically `07:00..09:00` and `18:00..22:00`).
    Evening,
    /// Core working / business hours (typically `09:00..18:00`).
    Business,
}

/// Customizable working-hour boundaries for classifying a city's [`WorkingBand`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkingHours {
    /// First business hour (inclusive, `0..=23`). Default: `9`.
    pub business_start_hour: u8,
    /// End of business hours (exclusive, `1..=24`). Default: `18`.
    pub business_end_hour: u8,
    /// First waking shoulder hour before work (inclusive, `0..=23`). Default: `7`.
    pub morning_start_hour: u8,
    /// End of evening shoulder hours before sleep (exclusive, `1..=24`). Default: `22`.
    pub evening_end_hour: u8,
}

impl Default for WorkingHours {
    fn default() -> Self {
        Self {
            business_start_hour: 9,
            business_end_hour: 18,
            morning_start_hour: 7,
            evening_end_hour: 22,
        }
    }
}

impl WorkingHours {
    /// Constructs custom working hours with validated hour boundaries.
    ///
    /// # Errors
    /// Returns [`TemporalError::OutOfRange`] if boundaries are out of range or inverted.
    pub fn try_new(
        morning_start_hour: u8,
        business_start_hour: u8,
        business_end_hour: u8,
        evening_end_hour: u8,
    ) -> Result<Self, TemporalError> {
        if morning_start_hour > 23 {
            return Err(TemporalError::OutOfRange {
                field: "morning_start_hour",
                value: i32::from(morning_start_hour),
            });
        }
        if business_start_hour > 23 || business_start_hour < morning_start_hour {
            return Err(TemporalError::OutOfRange {
                field: "business_start_hour",
                value: i32::from(business_start_hour),
            });
        }
        if business_end_hour > 24 || business_end_hour <= business_start_hour {
            return Err(TemporalError::OutOfRange {
                field: "business_end_hour",
                value: i32::from(business_end_hour),
            });
        }
        if evening_end_hour > 24 || evening_end_hour < business_end_hour {
            return Err(TemporalError::OutOfRange {
                field: "evening_end_hour",
                value: i32::from(evening_end_hour),
            });
        }
        Ok(Self {
            business_start_hour,
            business_end_hour,
            morning_start_hour,
            evening_end_hour,
        })
    }

    /// Classifies a local `hour` (`0..=23`) into [`WorkingBand`].
    #[must_use]
    pub const fn classify_hour(self, hour: u8) -> WorkingBand {
        if hour >= self.business_start_hour && hour < self.business_end_hour {
            WorkingBand::Business
        } else if (hour >= self.morning_start_hour && hour < self.business_start_hour)
            || (hour >= self.business_end_hour && hour < self.evening_end_hour)
        {
            WorkingBand::Evening
        } else {
            WorkingBand::Sleep
        }
    }
}

/// Snapshot of a physical instant rendered in a target IANA timezone.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorldClockReading {
    /// Canonical IANA timezone identifier.
    pub tz_id: String,
    /// Local wall-clock date and time in `tz_id`.
    pub local: FloatingLocal,
    /// UTC offset in seconds at this instant.
    pub utc_offset_seconds: i32,
    /// Zone abbreviation (e.g., `"EST"`, `"JST"`, `"BST"`).
    pub abbreviation: String,
    /// Whether daylight saving time is active.
    pub is_dst: bool,
    /// Whole calendar-day difference relative to the reference zone (`-1`, `0`, or `+1`).
    pub day_delta: i8,
    /// Activity band for this local hour.
    pub working_band: WorkingBand,
}

/// Direction of an upcoming daylight saving time offset change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DstDirection {
    /// Clocks jump forward (offset increases, e.g., EST -> EDT).
    SpringForward,
    /// Clocks fall back (offset decreases, e.g., EDT -> EST).
    FallBack,
    /// Offset remained unchanged (e.g., zone abbreviation change only).
    Unchanged,
}

/// Details about an upcoming timezone offset transition.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DstTransitionInfo {
    /// Canonical IANA timezone identifier.
    pub tz_id: String,
    /// Exact physical instant when the new offset takes effect.
    pub transition_instant: AbsoluteInstant,
    /// Local wall-clock date/time immediately after the transition.
    pub local_after: FloatingLocal,
    /// UTC offset in seconds immediately before the transition.
    pub offset_before_seconds: i32,
    /// UTC offset in seconds immediately after the transition.
    pub offset_after_seconds: i32,
    /// Signed offset shift in minutes (`+60`, `-60`, `+30`, `-30`, etc.).
    pub delta_minutes: i32,
    /// Direction of the transition.
    pub direction: DstDirection,
    /// Abbreviation active immediately after the transition.
    pub abbreviation_after: String,
    /// Seconds remaining from the query instant until the transition.
    pub seconds_until: i64,
}

/// A user-pinned city used in the World Time Buddy overlap analyzer.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PinnedCity {
    /// Display name for the city (e.g., `"New York"`).
    pub label: String,
    /// IANA timezone identifier (e.g., `"America/New_York"`).
    pub tz_id: String,
    /// Working-hour boundaries used to grade each hourly slice.
    pub working_hours: WorkingHours,
}

impl PinnedCity {
    /// Creates a [`PinnedCity`] with default working hours (`09:00..18:00`).
    #[must_use]
    pub fn new(label: impl Into<String>, tz_id: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            tz_id: tz_id.into(),
            working_hours: WorkingHours::default(),
        }
    }

    /// Returns a copy of this city with custom [`WorkingHours`].
    #[must_use]
    pub const fn with_working_hours(mut self, working_hours: WorkingHours) -> Self {
        self.working_hours = working_hours;
        self
    }
}

/// Collective meeting quality for one hourly slice across all pinned cities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OverlapQuality {
    /// At least one city is in overnight [`WorkingBand::Sleep`].
    OffHours,
    /// Every city is awake, with at least one in [`WorkingBand::Evening`].
    Stretch,
    /// Every city is simultaneously inside [`WorkingBand::Business`].
    Ideal,
}

/// Single city's reading inside one hourly slice of a [`WorldOverlapStrip`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CityHourSlice {
    /// City display label.
    pub label: String,
    /// Canonical IANA timezone identifier.
    pub tz_id: String,
    /// Local wall-clock date/time at this slice.
    pub local: FloatingLocal,
    /// Active zone abbreviation.
    pub abbreviation: String,
    /// Whole calendar-day delta relative to the strip's `base_utc_date`.
    pub day_delta: i8,
    /// Working band according to this city's [`WorkingHours`].
    pub working_band: WorkingBand,
}

/// One UTC hour across all pinned cities in a [`WorldOverlapStrip`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OverlapHourSlice {
    /// UTC hour (`0..=23`) on the strip's base UTC date.
    pub utc_hour: u8,
    /// Physical UTC instant for this slice (`base_utc_date` at `utc_hour:00:00Z`).
    pub instant: AbsoluteInstant,
    /// Aggregate overlap quality across all pinned cities.
    pub quality: OverlapQuality,
    /// Number of pinned cities currently in [`WorkingBand::Business`].
    pub business_count: usize,
    /// Per-city local times in the same order as the input slice.
    pub cities: Vec<CityHourSlice>,
}

/// Full 24-hour World Time Buddy overlap strip for a base UTC calendar date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldOverlapStrip {
    /// Base UTC date (`00:00Z..23:00Z`) represented by this strip.
    pub base_utc_date: CivilDate,
    /// Exactly 24 hourly slices ordered by `utc_hour` (`0..=23`).
    pub slices: Vec<OverlapHourSlice>,
}

impl WorldOverlapStrip {
    /// Returns the slices matching the highest achieved [`OverlapQuality`] and `business_count`.
    #[must_use]
    pub fn best_slices(&self) -> Vec<&OverlapHourSlice> {
        let Some(best_key) = self
            .slices
            .iter()
            .map(|slice| (slice.quality, slice.business_count))
            .max()
        else {
            return Vec::new();
        };
        self.slices
            .iter()
            .filter(|slice| (slice.quality, slice.business_count) == best_key)
            .collect()
    }

    /// Formats a clean multi-timezone meeting string starting at `utc_hour` for `duration_minutes`.
    ///
    /// Returns `None` if `utc_hour >= 24` or the strip has no cities.
    #[must_use]
    pub fn format_meeting_summary(&self, utc_hour: u8, duration_minutes: u16) -> Option<String> {
        let slice = self.slices.get(usize::from(utc_hour))?;
        if slice.cities.is_empty() {
            return None;
        }
        let end_instant = AbsoluteInstant::from_utc_ms(
            slice
                .instant
                .utc_ms()
                .saturating_add(i64::from(duration_minutes) * 60_000),
        );
        let mut out = format!("{}", self.base_utc_date);
        for city in &slice.cities {
            let end_local = convert_instant(end_instant, &city.tz_id)
                .map(|r| r.local)
                .unwrap_or(city.local);
            let _ = write!(
                out,
                " | {} {:02}:{:02}-{:02}:{:02} {}",
                city.label,
                city.local.hour,
                city.local.minute,
                end_local.hour,
                end_local.minute,
                city.abbreviation,
            );
            if city.day_delta > 0 {
                let _ = write!(out, " (+{}d)", city.day_delta);
            } else if city.day_delta < 0 {
                let _ = write!(out, " ({}d)", city.day_delta);
            }
        }
        Some(out)
    }
}

/// Resolves a [`FloatingLocal`] wall-clock date/time in an IANA timezone with deterministic DST rules.
///
/// - **Unambiguous**: returns the exact [`AbsoluteInstant`] with [`DstAdjustment::Unambiguous`].
/// - **Spring-forward gap** (e.g., `2026-03-08 02:30` in `America/New_York`): shifts to the exact
///   transition instant (`03:00 EDT`) with [`DstAdjustment::GapShifted`].
/// - **Fall-back fold** (e.g., `2026-11-01 01:30` in `America/New_York`): selects the first
///   occurrence (pre-transition offset, `01:30 EDT`) with [`DstAdjustment::FoldFirst`].
///
/// # Errors
/// Returns [`TemporalError::EmptyTimezone`], [`TemporalError::UnknownTimezone`],
/// [`TemporalError::OutOfRange`], or [`TemporalError::TimestampOutOfRange`].
pub fn resolve_floating(local: FloatingLocal, tz_id: &str) -> Result<DstResolution, TemporalError> {
    let validated = FloatingLocal::try_new(
        local.year,
        local.month,
        local.day,
        local.hour,
        local.minute,
        local.second,
    )?;
    let tz = lookup_tz(tz_id)?;
    let jiff_dt = to_jiff_datetime(validated)?;
    let ambiguous = tz.to_ambiguous_timestamp(jiff_dt);

    let (ts, adjustment) = match ambiguous.offset() {
        AmbiguousOffset::Unambiguous { offset } => (
            offset
                .to_timestamp(jiff_dt)
                .map_err(|_| TemporalError::TimestampOutOfRange(0))?,
            DstAdjustment::Unambiguous,
        ),
        AmbiguousOffset::Gap { before, after } => {
            // For any forward jump (before < after), `dt - after < transition <= dt - before`.
            // Therefore the first transition strictly after `after.to_timestamp(dt)` is the
            // exact spring-forward transition instant regardless of gap length (60m, 30m, etc.).
            let before_transition = after
                .to_timestamp(jiff_dt)
                .map_err(|_| TemporalError::TimestampOutOfRange(0))?;
            let transition_ts = match tz.following(before_transition).next() {
                Some(transition) => transition.timestamp(),
                None => before
                    .to_timestamp(jiff_dt)
                    .map_err(|_| TemporalError::TimestampOutOfRange(0))?,
            };
            (transition_ts, DstAdjustment::GapShifted)
        }
        AmbiguousOffset::Fold { before, .. } => (
            before
                .to_timestamp(jiff_dt)
                .map_err(|_| TemporalError::TimestampOutOfRange(0))?,
            DstAdjustment::FoldFirst,
        ),
    };

    let info = tz.to_offset_info(ts);
    let resolved_dt = tz.to_datetime(ts);
    let canonical = canonical_tz_name(&tz, tz_id);

    Ok(DstResolution {
        instant: from_jiff_timestamp(ts),
        resolved_local: from_jiff_datetime(resolved_dt),
        tz_id: canonical,
        utc_offset_seconds: info.offset().seconds(),
        abbreviation: info.abbreviation().to_owned(),
        is_dst: info.dst().is_dst(),
        adjustment,
    })
}

/// Converts a physical [`AbsoluteInstant`] into a [`WorldClockReading`] in `tz_id`.
///
/// Day delta is computed relative to UTC (`"UTC"`). Use [`convert_instant_with_reference`]
/// when comparing against a user's home timezone.
///
/// # Errors
/// Returns [`TemporalError::EmptyTimezone`], [`TemporalError::UnknownTimezone`],
/// or [`TemporalError::TimestampOutOfRange`].
pub fn convert_instant(
    instant: AbsoluteInstant,
    tz_id: &str,
) -> Result<WorldClockReading, TemporalError> {
    convert_instant_with_reference(instant, tz_id, "UTC")
}

/// Converts a physical [`AbsoluteInstant`] into a [`WorldClockReading`] in `tz_id`,
/// computing `day_delta` relative to `reference_tz_id`.
///
/// # Errors
/// Returns [`TemporalError::EmptyTimezone`], [`TemporalError::UnknownTimezone`],
/// or [`TemporalError::TimestampOutOfRange`].
pub fn convert_instant_with_reference(
    instant: AbsoluteInstant,
    tz_id: &str,
    reference_tz_id: &str,
) -> Result<WorldClockReading, TemporalError> {
    let tz = lookup_tz(tz_id)?;
    let ref_tz = lookup_tz(reference_tz_id)?;
    let ts = to_jiff_timestamp(instant)?;
    let local = from_jiff_datetime(tz.to_datetime(ts));
    let ref_local = from_jiff_datetime(ref_tz.to_datetime(ts));
    let info = tz.to_offset_info(ts);
    let delta_days = CivilDate::from_floating(ref_local)
        .days_until(CivilDate::from_floating(local))
        .clamp(i64::from(i8::MIN), i64::from(i8::MAX)) as i8;

    Ok(WorldClockReading {
        tz_id: canonical_tz_name(&tz, tz_id),
        local,
        utc_offset_seconds: info.offset().seconds(),
        abbreviation: info.abbreviation().to_owned(),
        is_dst: info.dst().is_dst(),
        day_delta: delta_days,
        working_band: WorkingHours::default().classify_hour(local.hour),
    })
}

/// Returns the next DST/offset transition in `tz_id` occurring within `within_days` after `instant`.
///
/// Returns `Ok(None)` when the zone has no transition within the requested lookahead window.
///
/// # Errors
/// Returns [`TemporalError::EmptyTimezone`], [`TemporalError::UnknownTimezone`],
/// or [`TemporalError::TimestampOutOfRange`].
pub fn upcoming_dst_transition(
    instant: AbsoluteInstant,
    tz_id: &str,
    within_days: u16,
) -> Result<Option<DstTransitionInfo>, TemporalError> {
    let tz = lookup_tz(tz_id)?;
    let ts = to_jiff_timestamp(instant)?;
    let Some(transition) = tz.following(ts).next() else {
        return Ok(None);
    };

    let trans_ts = transition.timestamp();
    let trans_instant = from_jiff_timestamp(trans_ts);
    let diff_ms = trans_instant.utc_ms().saturating_sub(instant.utc_ms());
    let horizon_ms = i64::from(within_days).saturating_mul(MILLIS_PER_DAY);
    if diff_ms < 0 || diff_ms > horizon_ms {
        return Ok(None);
    }

    let before_ts =
        Timestamp::from_second(trans_ts.as_second().saturating_sub(1)).unwrap_or(trans_ts);
    let offset_before = tz.to_offset(before_ts).seconds();
    let offset_after = transition.offset().seconds();
    let delta_seconds = offset_after - offset_before;
    let direction = if delta_seconds > 0 {
        DstDirection::SpringForward
    } else if delta_seconds < 0 {
        DstDirection::FallBack
    } else {
        DstDirection::Unchanged
    };

    Ok(Some(DstTransitionInfo {
        tz_id: canonical_tz_name(&tz, tz_id),
        transition_instant: trans_instant,
        local_after: from_jiff_datetime(tz.to_datetime(trans_ts)),
        offset_before_seconds: offset_before,
        offset_after_seconds: offset_after,
        delta_minutes: delta_seconds / 60,
        direction,
        abbreviation_after: transition.abbreviation().to_owned(),
        seconds_until: diff_ms / 1_000,
    }))
}

/// Builds a 24-hour World Time Buddy overlap strip for `cities` across `base_utc_date`.
///
/// # Errors
/// Returns [`TemporalError::EmptyTimezone`], [`TemporalError::UnknownTimezone`],
/// or [`TemporalError::TimestampOutOfRange`] if any pinned city's timezone is invalid.
pub fn world_overlap_strip(
    cities: &[PinnedCity],
    base_utc_date: CivilDate,
) -> Result<WorldOverlapStrip, TemporalError> {
    let resolved_zones: Vec<(&PinnedCity, TimeZone, String)> = cities
        .iter()
        .map(|city| {
            let tz = lookup_tz(&city.tz_id)?;
            let canonical = canonical_tz_name(&tz, &city.tz_id);
            Ok((city, tz, canonical))
        })
        .collect::<Result<Vec<_>, TemporalError>>()?;

    let base_midnight_ms = base_utc_date.to_epoch_days().saturating_mul(MILLIS_PER_DAY);
    let mut slices = Vec::with_capacity(24);

    for utc_hour in 0_u8..24_u8 {
        let instant = AbsoluteInstant::from_utc_ms(
            base_midnight_ms.saturating_add(i64::from(utc_hour) * MILLIS_PER_HOUR),
        );
        let ts = to_jiff_timestamp(instant)?;
        let mut city_slices = Vec::with_capacity(resolved_zones.len());
        let mut business_count = 0_usize;
        let mut any_sleep = false;
        let mut any_evening = false;

        for (city, tz, canonical) in &resolved_zones {
            let local = from_jiff_datetime(tz.to_datetime(ts));
            let info = tz.to_offset_info(ts);
            let band = city.working_hours.classify_hour(local.hour);
            match band {
                WorkingBand::Business => business_count += 1,
                WorkingBand::Evening => any_evening = true,
                WorkingBand::Sleep => any_sleep = true,
            }
            let day_delta = base_utc_date
                .days_until(CivilDate::from_floating(local))
                .clamp(i64::from(i8::MIN), i64::from(i8::MAX)) as i8;

            city_slices.push(CityHourSlice {
                label: city.label.clone(),
                tz_id: canonical.clone(),
                local,
                abbreviation: info.abbreviation().to_owned(),
                day_delta,
                working_band: band,
            });
        }

        let quality = if resolved_zones.is_empty() || any_sleep {
            OverlapQuality::OffHours
        } else if any_evening {
            OverlapQuality::Stretch
        } else {
            OverlapQuality::Ideal
        };

        slices.push(OverlapHourSlice {
            utc_hour,
            instant,
            quality,
            business_count,
            cities: city_slices,
        });
    }

    Ok(WorldOverlapStrip {
        base_utc_date,
        slices,
    })
}

/// Formats a clean multi-timezone meeting summary for an arbitrary `instant` and `duration_minutes`
/// in 24-hour notation.
///
/// # Errors
/// Returns [`TemporalError`] if any pinned city has an invalid timezone identifier.
pub fn format_multi_tz_meeting(
    instant: AbsoluteInstant,
    duration_minutes: u16,
    cities: &[PinnedCity],
) -> Result<String, TemporalError> {
    format_multi_tz_meeting_with_clock(instant, duration_minutes, cities, true)
}

/// Formats a clean multi-timezone meeting summary for an arbitrary `instant` and `duration_minutes`,
/// honoring either 24-hour (`14:00-15:00`) or 12-hour (`2:00 PM-3:00 PM`) clock display.
///
/// # Errors
/// Returns [`TemporalError`] if any pinned city has an invalid timezone identifier.
pub fn format_multi_tz_meeting_with_clock(
    instant: AbsoluteInstant,
    duration_minutes: u16,
    cities: &[PinnedCity],
    use_24h: bool,
) -> Result<String, TemporalError> {
    let fmt_hm = |hour: u8, minute: u8| -> String {
        let h = hour % 24;
        let m = minute % 60;
        if use_24h {
            format!("{h:02}:{m:02}")
        } else {
            let period = if h < 12 { "AM" } else { "PM" };
            let h12 = match h % 12 {
                0 => 12,
                v => v,
            };
            format!("{h12}:{m:02} {period}")
        }
    };
    let end_instant = AbsoluteInstant::from_utc_ms(
        instant
            .utc_ms()
            .saturating_add(i64::from(duration_minutes) * 60_000),
    );
    let utc_date = convert_instant(instant, "UTC")?.local.date();
    let mut out = format!("{utc_date}");
    for city in cities {
        let start = convert_instant(instant, &city.tz_id)?;
        let end = convert_instant(end_instant, &city.tz_id)?;
        let _ = write!(
            out,
            " | {} {}-{} {}",
            city.label,
            fmt_hm(start.local.hour, start.local.minute),
            fmt_hm(end.local.hour, end.local.minute),
            start.abbreviation,
        );
        if start.day_delta > 0 {
            let _ = write!(out, " (+{}d)", start.day_delta);
        } else if start.day_delta < 0 {
            let _ = write!(out, " ({}d)", start.day_delta);
        }
    }
    Ok(out)
}

/// Returns whether `tz_id` exists in the bundled offline IANA timezone database.
#[must_use]
pub fn is_valid_timezone(tz_id: &str) -> bool {
    !tz_id.trim().is_empty() && TimeZone::get(tz_id.trim()).is_ok()
}

/// Resolves a common city/zone alias or IANA identifier to a canonical IANA zone name.
#[must_use]
pub fn resolve_timezone_alias(token: &str) -> Option<String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(tz) = TimeZone::get(trimmed) {
        return Some(canonical_tz_name(&tz, trimmed));
    }
    let mapped = match trimmed.to_ascii_lowercase().as_str() {
        "utc" | "gmt" | "z" => "UTC",
        "nyc" | "new_york" | "newyork" | "est" | "edt" | "et" => "America/New_York",
        "la" | "los_angeles" | "sf" | "pst" | "pdt" | "pt" => "America/Los_Angeles",
        "chicago" | "cst" | "cdt" | "ct" => "America/Chicago",
        "denver" | "mst" | "mdt" | "mt" => "America/Denver",
        "london" | "bst" | "uk" => "Europe/London",
        "paris" | "cet" | "cest" => "Europe/Paris",
        "berlin" => "Europe/Berlin",
        "lagos" | "wat" => "Africa/Lagos",
        "dubai" | "gst" => "Asia/Dubai",
        "mumbai" | "kolkata" | "ist" => "Asia/Kolkata",
        "singapore" | "sgt" => "Asia/Singapore",
        "tokyo" | "jst" => "Asia/Tokyo",
        "seoul" | "kst" => "Asia/Seoul",
        "sydney" | "aest" | "aedt" => "Australia/Sydney",
        "auckland" | "nzst" | "nzdt" => "Pacific/Auckland",
        _ => return None,
    };
    Some(mapped.to_owned())
}

pub(crate) fn lookup_tz(tz_id: &str) -> Result<TimeZone, TemporalError> {
    let trimmed = tz_id.trim();
    if trimmed.is_empty() {
        return Err(TemporalError::EmptyTimezone);
    }
    TimeZone::get(trimmed).map_err(|_| TemporalError::UnknownTimezone(trimmed.to_owned()))
}

pub(crate) fn canonical_tz_name(tz: &TimeZone, fallback: &str) -> String {
    tz.iana_name().unwrap_or(fallback.trim()).to_owned()
}

pub(crate) fn to_jiff_timestamp(instant: AbsoluteInstant) -> Result<Timestamp, TemporalError> {
    Timestamp::from_millisecond(instant.utc_ms())
        .map_err(|_| TemporalError::TimestampOutOfRange(instant.utc_ms()))
}

pub(crate) fn from_jiff_timestamp(ts: Timestamp) -> AbsoluteInstant {
    AbsoluteInstant::from_utc_ms(ts.as_millisecond())
}

pub(crate) fn to_jiff_datetime(local: FloatingLocal) -> Result<JiffDateTime, TemporalError> {
    let year = i16::try_from(local.year).map_err(|_| TemporalError::OutOfRange {
        field: "year",
        value: local.year,
    })?;
    JiffDateTime::new(
        year,
        local.month as i8,
        local.day as i8,
        local.hour as i8,
        local.minute as i8,
        local.second as i8,
        0,
    )
    .map_err(|_| TemporalError::OutOfRange {
        field: "datetime",
        value: local.year,
    })
}

pub(crate) fn from_jiff_datetime(dt: JiffDateTime) -> FloatingLocal {
    FloatingLocal {
        year: i32::from(dt.year()),
        month: dt.month() as u8,
        day: dt.day() as u8,
        hour: dt.hour() as u8,
        minute: dt.minute() as u8,
        second: dt.second() as u8,
    }
}

/// Returns the host operating system's IANA timezone identifier (e.g., `"America/New_York"`),
/// falling back cleanly to `"UTC"` if the host timezone cannot be identified.
#[must_use]
pub fn system_timezone_id() -> String {
    TimeZone::system().iana_name().unwrap_or("UTC").to_owned()
}

/// Converts a physical [`AbsoluteInstant`] into the host operating system's local
/// wall-clock [`FloatingLocal`], falling back to UTC if timestamp conversion is out of range.
#[must_use]
pub fn instant_to_local(instant: AbsoluteInstant) -> FloatingLocal {
    let tz = TimeZone::system();
    if let Ok(ts) = Timestamp::from_millisecond(instant.utc_ms()) {
        return from_jiff_datetime(tz.to_datetime(ts));
    }
    let secs_of_day = instant.utc_ms().div_euclid(1_000).rem_euclid(86_400);
    let epoch_days = instant.utc_ms().div_euclid(MILLIS_PER_DAY);
    let civil = CivilDate::from_epoch_days(epoch_days);
    FloatingLocal {
        year: civil.year,
        month: civil.month,
        day: civil.day,
        hour: (secs_of_day / 3_600) as u8,
        minute: ((secs_of_day % 3_600) / 60) as u8,
        second: (secs_of_day % 60) as u8,
    }
}

/// Formats a UTC offset in seconds as `UTC+HH:MM` or `UTC-HH:MM`.
#[must_use]
pub fn format_utc_offset(offset_seconds: i32) -> String {
    let sign = if offset_seconds < 0 { '-' } else { '+' };
    let abs = offset_seconds.unsigned_abs();
    let hours = abs / 3_600;
    let minutes = (abs % 3_600) / 60;
    format!("UTC{sign}{hours:02}:{minutes:02}")
}

/// Returns the number of seconds in one nominal day (`86_400`).
pub(crate) const fn nominal_day_seconds() -> i64 {
    SECONDS_PER_DAY
}
