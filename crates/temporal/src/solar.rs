//! Offline NOAA solar ephemeris for sunrise, sunset, solar noon, and civil twilight.
//!
//! Pure mathematical computation with zero network access. Handles Arctic and Antarctic
//! polar day (midnight sun) and polar night gracefully via `Option<FloatingLocal>`.

use serde::{Deserialize, Serialize};

use crate::civil::CivilDate;
use crate::timezone::convert_instant;
use crate::{AbsoluteInstant, FloatingLocal, TemporalError};

/// Standard solar zenith angle for sunrise and sunset (`90°50'` = `90.833°`),
/// accounting for atmospheric refraction and the apparent solar radius.
const SUNRISE_ZENITH_DEG: f64 = 90.833;

/// Civil twilight zenith angle (`96°`, sun `6°` below the geometric horizon).
const CIVIL_TWILIGHT_ZENITH_DEG: f64 = 96.0;

/// Julian Day at Unix epoch `1970-01-01T00:00:00Z`.
const UNIX_EPOCH_JD: f64 = 2_440_587.5;

/// Julian Day of J2000.0 epoch (`2000-01-01T12:00:00 TT`).
const J2000_JD: f64 = 2_451_545.0;

/// Days in one Julian century.
const DAYS_PER_JULIAN_CENTURY: f64 = 36_525.0;

/// Milliseconds in one UTC calendar day.
const MILLIS_PER_DAY: i64 = 86_400_000;

/// Named solar milestones that can anchor tasks, habits, or routines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SolarEvent {
    /// Morning civil twilight (sun `6°` below horizon before sunrise).
    CivilDawn,
    /// Upper limb of the sun crosses the horizon in the morning.
    Sunrise,
    /// Sun reaches its highest elevation for the day.
    SolarNoon,
    /// Upper limb of the sun disappears below the horizon in the evening.
    Sunset,
    /// Evening civil twilight (sun `6°` below horizon after sunset).
    CivilDusk,
}

/// Geographic coordinates in decimal degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeoCoordinates {
    /// Latitude in `-90.0..=90.0` (positive North, negative South).
    pub latitude_deg: f64,
    /// Longitude in `-180.0..=180.0` (positive East, negative West).
    pub longitude_deg: f64,
}

impl GeoCoordinates {
    /// Validates and constructs [`GeoCoordinates`].
    ///
    /// # Errors
    /// Returns [`TemporalError::InvalidCoordinates`] if latitude/longitude is non-finite or out of bounds.
    pub fn try_new(latitude_deg: f64, longitude_deg: f64) -> Result<Self, TemporalError> {
        if !latitude_deg.is_finite() || !(-90.0..=90.0).contains(&latitude_deg) {
            return Err(TemporalError::InvalidCoordinates(format!(
                "latitude {latitude_deg} out of range -90..=90"
            )));
        }
        if !longitude_deg.is_finite() || !(-180.0..=180.0).contains(&longitude_deg) {
            return Err(TemporalError::InvalidCoordinates(format!(
                "longitude {longitude_deg} out of range -180..=180"
            )));
        }
        Ok(Self {
            latitude_deg,
            longitude_deg,
        })
    }
}

/// Computed solar milestones for a single geographic location and civil date.
///
/// Fields that do not occur on that date (e.g., sunrise/sunset during Arctic polar day
/// or polar night) are `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SolarTimes {
    /// Civil dawn (sun `6°` below horizon, morning).
    pub civil_dawn: Option<FloatingLocal>,
    /// Sunrise (standard `90.833°` zenith).
    pub sunrise: Option<FloatingLocal>,
    /// Solar noon (always occurs once per solar day).
    pub solar_noon: FloatingLocal,
    /// Sunset (standard `90.833°` zenith).
    pub sunset: Option<FloatingLocal>,
    /// Civil dusk (sun `6°` below horizon, evening).
    pub civil_dusk: Option<FloatingLocal>,
}

impl SolarTimes {
    /// Returns the time of the requested [`SolarEvent`], if it occurs on this date.
    #[must_use]
    pub const fn event_time(&self, event: SolarEvent) -> Option<FloatingLocal> {
        match event {
            SolarEvent::CivilDawn => self.civil_dawn,
            SolarEvent::Sunrise => self.sunrise,
            SolarEvent::SolarNoon => Some(self.solar_noon),
            SolarEvent::Sunset => self.sunset,
            SolarEvent::CivilDusk => self.civil_dusk,
        }
    }
}

/// Computes offline NOAA [`SolarTimes`] in **UTC** for `(latitude_deg, longitude_deg, year, month, day)`.
///
/// Use [`compute_solar_times_in_tz`] to render the same events directly in an IANA local timezone.
///
/// # Errors
/// Returns [`TemporalError::InvalidCoordinates`] or [`TemporalError::OutOfRange`] on invalid inputs.
pub fn compute_solar_times(
    latitude_deg: f64,
    longitude_deg: f64,
    year: i32,
    month: u8,
    day: u8,
) -> Result<SolarTimes, TemporalError> {
    let coords = GeoCoordinates::try_new(latitude_deg, longitude_deg)?;
    let date = CivilDate::try_new(year, month, day)?;
    let instants = compute_solar_instants(coords, date);

    Ok(SolarTimes {
        civil_dawn: instants.civil_dawn.map(instant_to_utc_floating),
        sunrise: instants.sunrise.map(instant_to_utc_floating),
        solar_noon: instant_to_utc_floating(instants.solar_noon),
        sunset: instants.sunset.map(instant_to_utc_floating),
        civil_dusk: instants.civil_dusk.map(instant_to_utc_floating),
    })
}

/// Computes offline NOAA [`SolarTimes`] converted into the target IANA timezone `tz_id`.
///
/// # Errors
/// Returns [`TemporalError`] if coordinates, date, or timezone identifier are invalid.
pub fn compute_solar_times_in_tz(
    latitude_deg: f64,
    longitude_deg: f64,
    year: i32,
    month: u8,
    day: u8,
    tz_id: &str,
) -> Result<SolarTimes, TemporalError> {
    let coords = GeoCoordinates::try_new(latitude_deg, longitude_deg)?;
    let date = CivilDate::try_new(year, month, day)?;
    let instants = compute_solar_instants(coords, date);

    let to_local = |opt: Option<AbsoluteInstant>| -> Result<Option<FloatingLocal>, TemporalError> {
        match opt {
            Some(inst) => Ok(Some(convert_instant(inst, tz_id)?.local)),
            None => Ok(None),
        }
    };

    Ok(SolarTimes {
        civil_dawn: to_local(instants.civil_dawn)?,
        sunrise: to_local(instants.sunrise)?,
        solar_noon: convert_instant(instants.solar_noon, tz_id)?.local,
        sunset: to_local(instants.sunset)?,
        civil_dusk: to_local(instants.civil_dusk)?,
    })
}

/// Physical UTC instants for all five solar milestones.
#[derive(Debug, Clone, Copy)]
struct SolarInstants {
    civil_dawn: Option<AbsoluteInstant>,
    sunrise: Option<AbsoluteInstant>,
    solar_noon: AbsoluteInstant,
    sunset: Option<AbsoluteInstant>,
    civil_dusk: Option<AbsoluteInstant>,
}

/// Ephemeris quantities at a specific Julian Day.
#[derive(Debug, Clone, Copy)]
struct SolarPosition {
    /// Sun declination in radians.
    declination_rad: f64,
    /// Equation of time in minutes.
    equation_of_time_min: f64,
}

fn solar_position_at_jd(jd: f64) -> SolarPosition {
    let t = (jd - J2000_JD) / DAYS_PER_JULIAN_CENTURY;

    let l0 = (280.466_46 + t * (36_000.769_83 + t * 0.000_303_2)).rem_euclid(360.0);
    let m = 357.529_11 + t * (35_999.050_29 - 0.000_153_7 * t);
    let e = 0.016_708_634 - t * (0.000_042_037 + 0.000_000_126_7 * t);

    let m_rad = m.to_radians();
    let eq_center = m_rad.sin() * (1.914_602 - t * (0.004_817 + 0.000_014 * t))
        + (2.0 * m_rad).sin() * (0.019_993 - 0.000_101 * t)
        + (3.0 * m_rad).sin() * 0.000_289;

    let sun_true_long = l0 + eq_center;
    let omega = 125.04 - 1_934.136 * t;
    let sun_apparent_long = sun_true_long - 0.005_69 - 0.004_78 * omega.to_radians().sin();

    let mean_obliq =
        23.0 + (26.0 + (21.448 - t * (46.815 + t * (0.000_59 - t * 0.001_813))) / 60.0) / 60.0;
    let obliq_corr = mean_obliq + 0.002_56 * omega.to_radians().cos();

    let declination_rad =
        (obliq_corr.to_radians().sin() * sun_apparent_long.to_radians().sin()).asin();

    let y = (obliq_corr.to_radians() / 2.0).tan().powi(2);
    let l0_rad = l0.to_radians();
    let eq_time = 4.0
        * (y * (2.0 * l0_rad).sin() - 2.0 * e * m_rad.sin()
            + 4.0 * e * y * m_rad.sin() * (2.0 * l0_rad).cos()
            - 0.5 * y * y * (4.0 * l0_rad).sin()
            - 1.25 * e * e * (2.0 * m_rad).sin())
        .to_degrees();

    SolarPosition {
        declination_rad,
        equation_of_time_min: eq_time,
    }
}

/// Computes the solar hour angle in degrees for a given latitude, declination, and zenith.
/// Returns `None` under polar day (`cos_ha < -1.0`) or polar night (`cos_ha > 1.0`).
fn hour_angle_deg(latitude_deg: f64, declination_rad: f64, zenith_deg: f64) -> Option<f64> {
    // Clamp slightly inside +-90 deg so cos(lat) never divides by exact zero at the poles.
    let lat_rad = latitude_deg.clamp(-89.9999, 89.9999).to_radians();
    let cos_ha = (zenith_deg.to_radians().cos() / (lat_rad.cos() * declination_rad.cos()))
        - lat_rad.tan() * declination_rad.tan();
    if !cos_ha.is_finite() || !(-1.0..=1.0).contains(&cos_ha) {
        None
    } else {
        Some(cos_ha.acos().to_degrees())
    }
}

/// Direction of a solar crossing relative to solar noon.
#[derive(Debug, Clone, Copy)]
enum SolarHalf {
    Morning,
    Evening,
}

fn compute_solar_instants(coords: GeoCoordinates, date: CivilDate) -> SolarInstants {
    let epoch_days = date.to_epoch_days();
    let base_midnight_jd = UNIX_EPOCH_JD + epoch_days as f64;
    let base_midnight_ms = epoch_days.saturating_mul(MILLIS_PER_DAY);

    // First estimate solar noon near the local longitude meridian, then refine once.
    let initial_noon_min = 720.0 - 4.0 * coords.longitude_deg;
    let pos0 = solar_position_at_jd(base_midnight_jd + initial_noon_min / 1_440.0);
    let noon_min_1 = 720.0 - 4.0 * coords.longitude_deg - pos0.equation_of_time_min;
    let pos_noon = solar_position_at_jd(base_midnight_jd + noon_min_1 / 1_440.0);
    let solar_noon_min = 720.0 - 4.0 * coords.longitude_deg - pos_noon.equation_of_time_min;

    let refine_event = |zenith_deg: f64, half: SolarHalf| -> Option<AbsoluteInstant> {
        let ha1 = hour_angle_deg(coords.latitude_deg, pos_noon.declination_rad, zenith_deg)?;
        let est_min = match half {
            SolarHalf::Morning => solar_noon_min - 4.0 * ha1,
            SolarHalf::Evening => solar_noon_min + 4.0 * ha1,
        };
        let pos2 = solar_position_at_jd(base_midnight_jd + est_min / 1_440.0);
        let ha2 = hour_angle_deg(coords.latitude_deg, pos2.declination_rad, zenith_deg)?;
        let refined_noon = 720.0 - 4.0 * coords.longitude_deg - pos2.equation_of_time_min;
        let final_min = match half {
            SolarHalf::Morning => refined_noon - 4.0 * ha2,
            SolarHalf::Evening => refined_noon + 4.0 * ha2,
        };
        Some(minutes_from_midnight_to_instant(
            base_midnight_ms,
            final_min,
        ))
    };

    SolarInstants {
        civil_dawn: refine_event(CIVIL_TWILIGHT_ZENITH_DEG, SolarHalf::Morning),
        sunrise: refine_event(SUNRISE_ZENITH_DEG, SolarHalf::Morning),
        solar_noon: minutes_from_midnight_to_instant(base_midnight_ms, solar_noon_min),
        sunset: refine_event(SUNRISE_ZENITH_DEG, SolarHalf::Evening),
        civil_dusk: refine_event(CIVIL_TWILIGHT_ZENITH_DEG, SolarHalf::Evening),
    }
}

fn minutes_from_midnight_to_instant(base_midnight_ms: i64, minutes: f64) -> AbsoluteInstant {
    let delta_ms = (minutes * 60_000.0).round() as i64;
    AbsoluteInstant::from_utc_ms(base_midnight_ms.saturating_add(delta_ms))
}

fn instant_to_utc_floating(instant: AbsoluteInstant) -> FloatingLocal {
    let total_secs = instant.utc_ms().div_euclid(1_000);
    let epoch_days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400) as u32;
    let date = CivilDate::from_epoch_days(epoch_days);
    FloatingLocal {
        year: date.year,
        month: date.month,
        day: date.day,
        hour: (secs_of_day / 3_600) as u8,
        minute: ((secs_of_day % 3_600) / 60) as u8,
        second: (secs_of_day % 60) as u8,
    }
}
