//! Offline World Clock table and upcoming DST alert command (`ecclesia-time clocks`).

use std::io::Write;

use ecclesia_temporal::timezone::{
    DstDirection, DstTransitionInfo, WorkingBand, WorldClockReading, convert_instant,
    format_utc_offset, resolve_timezone_alias, upcoming_dst_transition,
};
use ecclesia_temporal::{AbsoluteInstant, TemporalError};

use crate::cli::ClocksArgs;
use crate::error::CliError;

/// Lookahead window (in days) for surfacing upcoming DST transitions.
const DST_LOOKAHEAD_DAYS: u16 = 365;

/// Threshold (in days) within which an upcoming DST change is flagged as an urgent alert.
const DST_URGENT_ALERT_DAYS: i64 = 14;

struct ClockRow {
    reading: WorldClockReading,
    offset_label: String,
    band_label: &'static str,
    dst_summary: String,
    dst_transition: Option<DstTransitionInfo>,
}

/// Executes `ecclesia-time clocks`.
pub(crate) fn run<W: Write>(
    args: &ClocksArgs,
    now: AbsoluteInstant,
    out: &mut W,
) -> Result<(), CliError> {
    if args.zones.is_empty() {
        return Err(CliError::InvalidArgument(
            "at least one timezone must be specified".to_owned(),
        ));
    }

    let mut rows = Vec::with_capacity(args.zones.len());
    for raw_zone in &args.zones {
        let trimmed = raw_zone.trim();
        if trimmed.is_empty() {
            return Err(CliError::InvalidArgument(
                "timezone list must not contain empty entries".to_owned(),
            ));
        }
        let canonical = resolve_timezone_alias(trimmed)
            .ok_or_else(|| TemporalError::UnknownTimezone(trimmed.to_owned()))?;
        let reading = convert_instant(now, &canonical)?;
        let dst_transition = upcoming_dst_transition(now, &canonical, DST_LOOKAHEAD_DAYS)?;
        let offset_label = format_utc_offset(reading.utc_offset_seconds);
        let band_label = format_working_band(reading.working_band);
        let dst_summary = format_dst_cell(dst_transition.as_ref());

        rows.push(ClockRow {
            reading,
            offset_label,
            band_label,
            dst_summary,
            dst_transition,
        });
    }

    let zone_width = rows
        .iter()
        .map(|row| row.reading.tz_id.len())
        .max()
        .unwrap_or(4)
        .max("Zone".len());

    let utc_reading = convert_instant(now, "UTC")?;
    writeln!(out, "World Clocks (UTC: {})", utc_reading.local)?;
    writeln!(
        out,
        "{:<zone_width$}  {:<19}  {:<5}  {:<9}  {:<8}  Next DST",
        "Zone", "Local Time", "Abbr", "Offset", "Band"
    )?;
    writeln!(
        out,
        "{:-<zone_width$}  {:-<19}  {:-<5}  {:-<9}  {:-<8}  {:-<28}",
        "", "", "", "", "", ""
    )?;

    for row in &rows {
        writeln!(
            out,
            "{:<zone_width$}  {:<19}  {:<5}  {:<9}  {:<8}  {}",
            row.reading.tz_id,
            row.reading.local,
            row.reading.abbreviation,
            row.offset_label,
            row.band_label,
            row.dst_summary
        )?;
    }

    let upcoming: Vec<&DstTransitionInfo> = rows
        .iter()
        .filter_map(|row| row.dst_transition.as_ref())
        .collect();

    if !upcoming.is_empty() {
        writeln!(out)?;
        writeln!(out, "Upcoming DST Alerts:")?;
        for info in upcoming {
            let days = info.seconds_until / 86_400;
            let severity = if days <= DST_URGENT_ALERT_DAYS {
                "ALERT"
            } else {
                "INFO"
            };
            writeln!(
                out,
                "  [{severity}] {}: {} ({:+}m -> {}) on {} (in {}d)",
                info.tz_id,
                format_dst_direction(info.direction),
                info.delta_minutes,
                info.abbreviation_after,
                info.local_after,
                days
            )?;
        }
    }

    Ok(())
}

fn format_working_band(band: WorkingBand) -> &'static str {
    match band {
        WorkingBand::Business => "Business",
        WorkingBand::Evening => "Evening",
        WorkingBand::Sleep => "Sleep",
    }
}

fn format_dst_direction(direction: DstDirection) -> &'static str {
    match direction {
        DstDirection::SpringForward => "Spring Forward",
        DstDirection::FallBack => "Fall Back",
        DstDirection::Unchanged => "Offset Unchanged",
    }
}

fn format_dst_cell(info: Option<&DstTransitionInfo>) -> String {
    let Some(info) = info else {
        return "None".to_owned();
    };
    let days = info.seconds_until / 86_400;
    let date = info.local_after.date();
    format!("{date} ({:+}m, in {days}d)", info.delta_minutes)
}
