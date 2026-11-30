//! Ecclesia Time Planner styled component & token library (`DESIGN.md`).

use std::sync::atomic::{AtomicU16, Ordering};

use nsh_core::geometry::Points;
use nsh_core::prelude::px;

pub(crate) mod clock_faces;
pub(crate) mod controls;
pub(crate) mod dial;
pub(crate) mod icons;
pub(crate) mod theme;

/// Default base body font size in logical points.
pub(crate) const DEFAULT_FONT_PX: u16 = 14;
/// Minimum user-selectable base font size in logical points.
pub(crate) const MIN_FONT_PX: u16 = 11;
/// Maximum user-selectable base font size in logical points.
pub(crate) const MAX_FONT_PX: u16 = 22;

/// Default overall UI zoom percentage (`100%`).
pub(crate) const DEFAULT_UI_SCALE_PCT: u16 = 100;
/// Minimum overall UI zoom percentage (`80%`).
pub(crate) const MIN_UI_SCALE_PCT: u16 = 80;
/// Maximum overall UI zoom percentage (`140%`).
pub(crate) const MAX_UI_SCALE_PCT: u16 = 140;

static CURRENT_FONT_PX: AtomicU16 = AtomicU16::new(DEFAULT_FONT_PX);

/// Returns the active base app font size (`11..=22` pt).
#[must_use]
pub(crate) fn current_font_px() -> u16 {
    CURRENT_FONT_PX
        .load(Ordering::Relaxed)
        .clamp(MIN_FONT_PX, MAX_FONT_PX)
}

/// Updates the process-wide base app font size used by [`fpx`].
pub(crate) fn set_current_font_px(pt: u16) {
    CURRENT_FONT_PX.store(pt.clamp(MIN_FONT_PX, MAX_FONT_PX), Ordering::Relaxed);
}

/// Scales a design-spec font size `base` proportionally to the user's chosen
/// app font size (`14 pt` = `1.0x`), independent of overall UI zoom.
#[must_use]
pub(crate) fn fpx(base: f32) -> Points {
    let ratio = f32::from(current_font_px()) / f32::from(DEFAULT_FONT_PX);
    px((base * ratio).clamp(9.0, 96.0))
}

/// Formats `(hour, minute)` in either 24-hour (`14:30`) or 12-hour (`2:30 PM`) notation.
#[must_use]
pub(crate) fn format_clock_hm(hour: u8, minute: u8, use_24h: bool) -> String {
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
}

/// Formats `(hour, minute, second)` in either 24-hour (`14:30:05`) or 12-hour (`2:30:05 PM`) notation.
#[must_use]
pub(crate) fn format_clock_hms(hour: u8, minute: u8, second: u8, use_24h: bool) -> String {
    let h = hour % 24;
    let m = minute % 60;
    let s = second % 60;
    if use_24h {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        let period = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}:{m:02}:{s:02} {period}")
    }
}

/// Formats a minute-of-day (`0..1440`) using the active 24h / 12h clock preference.
#[must_use]
pub(crate) fn format_minute_clock(minute_of_day: u16, use_24h: bool) -> String {
    let wrapped = minute_of_day % 1440;
    let h = (wrapped / 60) as u8;
    let m = (wrapped % 60) as u8;
    format_clock_hm(h, m, use_24h)
}
