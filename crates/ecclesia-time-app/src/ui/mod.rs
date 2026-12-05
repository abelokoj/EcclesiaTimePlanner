//! Ecclesia Time Planner styled component & token library (`DESIGN.md`).

use std::sync::atomic::{AtomicU8, AtomicU16, Ordering};

use nsh_core::geometry::Points;
use nsh_core::prelude::px;
use serde::{Deserialize, Serialize};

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

/// Default sidebar & chrome icon size in logical points (matching EcclesiaPDF's `24 px` default).
pub(crate) const DEFAULT_SIDEBAR_ICON_SIZE_PX: u16 = 24;
/// Minimum user-selectable sidebar icon size in logical points.
pub(crate) const MIN_SIDEBAR_ICON_SIZE_PX: u16 = 14;
/// Maximum user-selectable sidebar icon size in logical points.
pub(crate) const MAX_SIDEBAR_ICON_SIZE_PX: u16 = 36;

static CURRENT_FONT_PX: AtomicU16 = AtomicU16::new(DEFAULT_FONT_PX);

/// Container shape for checkmarks and completion checkboxes across the entire app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum TickmarkShape {
    /// Rounded-edge square box (`border-radius ~ 27%`).
    #[default]
    RoundedBox,
    /// Full circular badge (`border-radius = 50%`).
    Circular,
}

impl TickmarkShape {
    /// Returns all available tickmark container shapes in selector order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 2] {
        [Self::RoundedBox, Self::Circular]
    }

    /// Returns the display label used in Settings dropdowns and accessibility labels.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::RoundedBox => "Rounded Box",
            Self::Circular => "Circular",
        }
    }

    /// Computes the corner radius in logical points for a tickmark container of `box_size`.
    #[must_use]
    pub(crate) const fn corner_radius(self, box_size: f32) -> f32 {
        match self {
            Self::RoundedBox => {
                let r = box_size * 0.27;
                if r < 5.0 {
                    5.0
                } else if r > 8.0 {
                    8.0
                } else {
                    r
                }
            }
            Self::Circular => box_size * 0.5,
        }
    }

    const fn to_u8(self) -> u8 {
        match self {
            Self::RoundedBox => 0,
            Self::Circular => 1,
        }
    }

    const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Circular,
            _ => Self::RoundedBox,
        }
    }
}

static CURRENT_TICKMARK_SHAPE: AtomicU8 = AtomicU8::new(0);

/// Returns the active process-wide [`TickmarkShape`].
#[must_use]
pub(crate) fn current_tickmark_shape() -> TickmarkShape {
    TickmarkShape::from_u8(CURRENT_TICKMARK_SHAPE.load(Ordering::Relaxed))
}

/// Updates the active process-wide [`TickmarkShape`].
pub(crate) fn set_current_tickmark_shape(shape: TickmarkShape) {
    CURRENT_TICKMARK_SHAPE.store(shape.to_u8(), Ordering::Relaxed);
}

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

/// Formats a compact hour-axis tick label (`00`..`23` in 24h mode, or `12a`, `3a`, `12p`, `9p` in 12h mode).
#[must_use]
pub(crate) fn format_hour_short(hour: u8, use_24h: bool) -> String {
    let h = hour % 24;
    if use_24h {
        format!("{h:02}")
    } else {
        let period = if h < 12 { "a" } else { "p" };
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        format!("{h12}{period}")
    }
}
