//! 90-minute Sleep Cycle Advisor command (`ecclesia-time sleep`).

use std::io::Write;

use ecclesia_clocks::alarm::{
    DEFAULT_FALL_ASLEEP_LATENCY_MINUTES, SLEEP_CYCLE_MINUTES, SleepSuggestion, TimeOfDay,
    suggest_bedtimes, suggest_wake_times,
};

use crate::cli::SleepArgs;
use crate::error::CliError;

/// Mode of sleep cycle recommendation selected by the user.
enum SleepMode {
    WakeAt(TimeOfDay),
    BedAt(TimeOfDay),
}

/// Executes `ecclesia-time sleep`.
pub(crate) fn run<W: Write>(args: &SleepArgs, out: &mut W) -> Result<(), CliError> {
    let mode = match (&args.wake, &args.bed) {
        (Some(wake_raw), None) => SleepMode::WakeAt(parse_hh_mm(wake_raw)?),
        (None, Some(bed_raw)) => SleepMode::BedAt(parse_hh_mm(bed_raw)?),
        _ => {
            return Err(CliError::InvalidArgument(
                "specify exactly one of --wake HH:MM or --bed HH:MM".to_owned(),
            ));
        }
    };

    writeln!(
        out,
        "Sleep Cycle Advisor ({SLEEP_CYCLE_MINUTES}m cycles, {DEFAULT_FALL_ASLEEP_LATENCY_MINUTES}m fall-asleep latency)"
    )?;

    match mode {
        SleepMode::WakeAt(wake) => {
            let suggestions = suggest_bedtimes(wake, DEFAULT_FALL_ASLEEP_LATENCY_MINUTES);
            writeln!(out, "Target wake-up: {wake}")?;
            writeln!(out, "Recommended bedtimes:")?;
            write_suggestions(&suggestions, out)?;
        }
        SleepMode::BedAt(bed) => {
            let suggestions = suggest_wake_times(bed, DEFAULT_FALL_ASLEEP_LATENCY_MINUTES);
            writeln!(out, "Target bedtime: {bed}")?;
            writeln!(out, "Recommended wake-up times:")?;
            write_suggestions(&suggestions, out)?;
        }
    }

    Ok(())
}

fn parse_hh_mm(raw: &str) -> Result<TimeOfDay, CliError> {
    let trimmed = raw.trim();
    let (h_str, m_str) = trimmed.split_once(':').ok_or_else(|| {
        CliError::InvalidArgument(format!("expected HH:MM time, got '{trimmed}'"))
    })?;
    if h_str.is_empty() || m_str.len() != 2 {
        return Err(CliError::InvalidArgument(format!(
            "expected HH:MM time, got '{trimmed}'"
        )));
    }
    let hour = h_str
        .parse::<u8>()
        .map_err(|_| CliError::InvalidArgument(format!("invalid hour in time '{trimmed}'")))?;
    let minute = m_str
        .parse::<u8>()
        .map_err(|_| CliError::InvalidArgument(format!("invalid minute in time '{trimmed}'")))?;
    Ok(TimeOfDay::try_new(hour, minute)?)
}

fn write_suggestions<W: Write>(
    suggestions: &[SleepSuggestion],
    out: &mut W,
) -> Result<(), CliError> {
    for suggestion in suggestions {
        let total_mins = suggestion.sleep_duration.as_secs() / 60;
        let hours = total_mins / 60;
        let mins = total_mins % 60;
        let day_label = match suggestion.day_offset {
            d if d < 0 => "previous day",
            0 => "same day",
            _ => "next day",
        };
        let tier = if suggestion.cycles >= 5 {
            "optimal"
        } else {
            "minimum"
        };
        writeln!(
            out,
            "  {}  ({} cycles, {}h {:02}m sleep, {}, {})",
            suggestion.time, suggestion.cycles, hours, mins, day_label, tier
        )?;
    }
    Ok(())
}
