//! Offline NOAA solar ephemeris command (`ecclesia-time solar`).

use std::io::Write;
use std::str::FromStr;

use ecclesia_temporal::civil::CivilDate;
use ecclesia_temporal::solar::compute_solar_times_in_tz;
use ecclesia_temporal::timezone::{convert_instant, resolve_floating, resolve_timezone_alias};
use ecclesia_temporal::{AbsoluteInstant, FloatingLocal, TemporalError};

use crate::cli::SolarArgs;
use crate::error::CliError;

/// Executes `ecclesia-time solar`.
pub(crate) fn run<W: Write>(
    args: &SolarArgs,
    now: AbsoluteInstant,
    out: &mut W,
) -> Result<(), CliError> {
    let canonical_tz = resolve_timezone_alias(&args.tz)
        .ok_or_else(|| TemporalError::UnknownTimezone(args.tz.clone()))?;

    let date = match &args.date {
        Some(raw) => CivilDate::from_str(raw)?,
        None => convert_instant(now, &canonical_tz)?.local.date(),
    };

    let solar = compute_solar_times_in_tz(
        args.lat,
        args.lon,
        date.year,
        date.month,
        date.day,
        &canonical_tz,
    )?;

    writeln!(out, "Solar Ephemeris ({:.4}, {:.4})", args.lat, args.lon)?;
    writeln!(out, "Date:       {date} ({})", date.weekday().short_name())?;
    writeln!(out, "Timezone:   {canonical_tz}")?;
    writeln!(out, "Civil Dawn: {}", format_opt_local(solar.civil_dawn))?;
    writeln!(out, "Sunrise:    {}", format_opt_local(solar.sunrise))?;
    writeln!(out, "Solar Noon: {}", solar.solar_noon)?;
    writeln!(out, "Sunset:     {}", format_opt_local(solar.sunset))?;
    writeln!(out, "Civil Dusk: {}", format_opt_local(solar.civil_dusk))?;

    if let (Some(sunrise), Some(sunset)) = (solar.sunrise, solar.sunset)
        && let (Ok(sr), Ok(ss)) = (
            resolve_floating(sunrise, &canonical_tz),
            resolve_floating(sunset, &canonical_tz),
        )
    {
        let daylight_secs = ss.instant.saturating_elapsed_since(sr.instant).as_secs();
        let hours = daylight_secs / 3_600;
        let minutes = (daylight_secs % 3_600) / 60;
        writeln!(out, "Daylight:   {hours}h {minutes:02}m")?;
    }

    Ok(())
}

fn format_opt_local(value: Option<FloatingLocal>) -> String {
    match value {
        Some(local) => local.to_string(),
        None => "N/A (polar day/night)".to_owned(),
    }
}
