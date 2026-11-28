//! Consistent geometric line icons rendered via NSH `Painter` (`DESIGN.md` §3).
//!
//! Never uses raw emoji or Unicode characters as GUI icons.

use std::f32::consts::TAU;

use nsh_core::{
    canvas::{LineCap, LineJoin},
    element::Hsla,
    prelude::*,
};

/// Icon glyphs used across Ecclesia Time Planner's chrome and controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum IconKind {
    /// Minimal clock face (Today / Clocks).
    Clock,
    /// Checkmark inside a box (Tasks).
    CheckSquare,
    /// Concentric focus dial (Pomodoro / Focus).
    Target,
    /// Multi-timer stopwatch emblem (Timers).
    Timer,
    /// Repeating flame/grid streak mark (Habits).
    Flame,
    /// Bar-chart emblem (Analytics).
    BarChart,
    /// Crisp checkmark tick.
    Check,
    /// Shield emblem (Zero-Knowledge Security / Vault & Sync).
    Shield,
    /// Search / Command Palette magnifier.
    Search,
    /// Lock padlock.
    Lock,
    /// Alarm bell (Alarms & Wake-Up Missions).
    Bell,
    /// Precision stopwatch (Stopwatch).
    Stopwatch,
    /// Meridian globe (World Clock).
    Globe,
    /// Settings sliders / gear (Settings).
    Settings,
}

/// Draws a crisp `size × size` vector line icon tinted with `stroke`.
pub(crate) fn icon(
    kind: IconKind,
    size_px: f32,
    stroke: impl Fn() -> Hsla + 'static,
) -> CanvasView {
    canvas(move || {
        let color = stroke();
        let s = size_px / 20.0;
        let p = Painter::new()
            .stroke_color(color)
            .fill_color(color)
            .line_width((1.7 * s).max(1.2))
            .line_cap(LineCap::Round)
            .line_join(LineJoin::Round);

        match kind {
            IconKind::Clock => p
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 7.5 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(10.0 * s, 5.5 * s)
                .line_to(10.0 * s, 10.0 * s)
                .line_to(13.2 * s, 12.0 * s)
                .stroke(),
            IconKind::CheckSquare => p
                .begin_path()
                .move_to(4.0 * s, 4.0 * s)
                .line_to(16.0 * s, 4.0 * s)
                .line_to(16.0 * s, 16.0 * s)
                .line_to(4.0 * s, 16.0 * s)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(7.0 * s, 10.2 * s)
                .line_to(9.2 * s, 12.5 * s)
                .line_to(13.4 * s, 7.8 * s)
                .stroke(),
            IconKind::Target => p
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 7.5 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 4.2 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 1.4 * s, 0.0, TAU)
                .fill(),
            IconKind::Timer => p
                .begin_path()
                .move_to(7.5 * s, 2.5 * s)
                .line_to(12.5 * s, 2.5 * s)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 11.2 * s, 6.2 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(10.0 * s, 11.2 * s)
                .line_to(13.0 * s, 8.2 * s)
                .stroke(),
            IconKind::Flame => p
                .begin_path()
                .move_to(10.0 * s, 2.8 * s)
                .line_to(14.8 * s, 9.8 * s)
                .arc(
                    10.0 * s,
                    11.8 * s,
                    5.0 * s,
                    -0.35,
                    std::f32::consts::PI + 0.35,
                )
                .close_path()
                .stroke(),
            IconKind::BarChart => p
                .begin_path()
                .move_to(5.0 * s, 16.0 * s)
                .line_to(5.0 * s, 10.5 * s)
                .move_to(10.0 * s, 16.0 * s)
                .line_to(10.0 * s, 5.0 * s)
                .move_to(15.0 * s, 16.0 * s)
                .line_to(15.0 * s, 8.0 * s)
                .stroke(),
            IconKind::Check => p
                .begin_path()
                .move_to(4.8 * s, 10.4 * s)
                .line_to(8.4 * s, 14.0 * s)
                .line_to(15.4 * s, 6.4 * s)
                .stroke(),
            IconKind::Shield => p
                .begin_path()
                .move_to(10.0 * s, 2.8 * s)
                .line_to(16.0 * s, 5.4 * s)
                .line_to(15.2 * s, 11.6 * s)
                .line_to(10.0 * s, 17.2 * s)
                .line_to(4.8 * s, 11.6 * s)
                .line_to(4.0 * s, 5.4 * s)
                .close_path()
                .stroke(),
            IconKind::Search => p
                .begin_path()
                .arc(8.8 * s, 8.8 * s, 5.4 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(12.8 * s, 12.8 * s)
                .line_to(16.6 * s, 16.6 * s)
                .stroke(),
            IconKind::Lock => p
                .begin_path()
                .move_to(5.0 * s, 9.5 * s)
                .line_to(15.0 * s, 9.5 * s)
                .line_to(15.0 * s, 16.5 * s)
                .line_to(5.0 * s, 16.5 * s)
                .close_path()
                .stroke()
                .begin_path()
                .arc(10.0 * s, 8.0 * s, 3.0 * s, std::f32::consts::PI, TAU)
                .stroke(),
            IconKind::Bell => p
                .begin_path()
                .arc(10.0 * s, 8.8 * s, 4.6 * s, std::f32::consts::PI, TAU)
                .line_to(15.6 * s, 14.5 * s)
                .line_to(4.4 * s, 14.5 * s)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(8.2 * s, 16.8 * s)
                .line_to(11.8 * s, 16.8 * s)
                .stroke(),
            IconKind::Stopwatch => p
                .begin_path()
                .move_to(8.0 * s, 2.4 * s)
                .line_to(12.0 * s, 2.4 * s)
                .move_to(10.0 * s, 2.4 * s)
                .line_to(10.0 * s, 4.6 * s)
                .move_to(14.8 * s, 5.4 * s)
                .line_to(16.2 * s, 4.0 * s)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 11.4 * s, 6.2 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(10.0 * s, 11.4 * s)
                .line_to(10.0 * s, 7.6 * s)
                .stroke(),
            IconKind::Globe => p
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 7.2 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(2.8 * s, 10.0 * s)
                .line_to(17.2 * s, 10.0 * s)
                .move_to(10.0 * s, 2.8 * s)
                .line_to(10.0 * s, 17.2 * s)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 3.8 * s, -1.2, 1.2)
                .stroke()
                .begin_path()
                .arc(
                    10.0 * s,
                    10.0 * s,
                    3.8 * s,
                    std::f32::consts::PI - 1.2,
                    std::f32::consts::PI + 1.2,
                )
                .stroke(),
            IconKind::Settings => p
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 3.0 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 6.6 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(10.0 * s, 1.8 * s)
                .line_to(10.0 * s, 3.4 * s)
                .move_to(10.0 * s, 16.6 * s)
                .line_to(10.0 * s, 18.2 * s)
                .move_to(1.8 * s, 10.0 * s)
                .line_to(3.4 * s, 10.0 * s)
                .move_to(16.6 * s, 10.0 * s)
                .line_to(18.2 * s, 10.0 * s)
                .stroke(),
        }
    })
    .w(px(size_px))
    .h(px(size_px))
}
