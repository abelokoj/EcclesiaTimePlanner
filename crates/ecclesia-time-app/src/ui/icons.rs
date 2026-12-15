//! Consistent geometric line icons rendered via NSH `Painter` (`DESIGN.md` §3).
//!
//! Never uses raw emoji or Unicode characters as GUI icons.

use std::f32::consts::TAU;

use nsh_core::{
    canvas::{LineCap, LineJoin},
    element::Hsla,
    geometry::point,
    prelude::*,
};

use super::{TickmarkShape, current_tickmark_shape};

/// Renders the bold calligraphic app-wide tickmark SVG path vectorially at `size_px`
/// using NSH `Canvas` cubic Bézier curves so it renders crisply on every platform, DPI,
/// and UI scale (NSH's `image()` decodes raster formats, whereas `Canvas` renders true vectors).
///
/// Exact path coordinates from `assets/icons/tickmark.svg` (`viewBox="0 0 24 24"`).
pub(crate) fn tickmark_glyph(size_px: f32, tint: impl Fn() -> Hsla + Copy + 'static) -> CanvasView {
    canvas(move || {
        let color = tint();
        let s = size_px / 24.0;
        let pt = |x: f32, y: f32| point(px(x * s), px(y * s));
        Painter::new()
            .fill_color(color)
            .begin_path()
            .move_to(18.65 * s, 2.05 * s)
            .bezier_curve_to(pt(16.35, 4.65), pt(13.65, 8.85), pt(11.30, 13.60))
            .bezier_curve_to(pt(10.65, 14.92), pt(10.08, 16.20), pt(9.68, 17.10))
            .bezier_curve_to(pt(8.48, 15.62), pt(6.95, 14.08), pt(5.20, 13.02))
            .bezier_curve_to(pt(4.35, 12.50), pt(3.22, 12.78), pt(2.78, 13.65))
            .bezier_curve_to(pt(2.45, 14.30), pt(2.60, 15.08), pt(3.12, 15.58))
            .bezier_curve_to(pt(5.08, 17.46), pt(6.75, 19.55), pt(8.05, 21.72))
            .bezier_curve_to(pt(8.48, 22.42), pt(9.40, 22.58), pt(10.12, 22.42))
            .bezier_curve_to(pt(10.80, 22.28), pt(11.25, 21.82), pt(11.55, 21.08))
            .bezier_curve_to(pt(13.78, 15.65), pt(16.95, 9.15), pt(21.15, 3.35))
            .bezier_curve_to(pt(21.62, 2.70), pt(21.35, 1.78), pt(20.60, 1.55))
            .bezier_curve_to(pt(19.90, 1.34), pt(19.15, 1.50), pt(18.65, 2.05))
            .close_path()
            .fill()
    })
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink(0.0)
}

/// Renders a crisp, generously sized tickmark container (`RoundedBox` or `Circular`)
/// displaying the app-wide bold calligraphic tickmark when `checked()` is `true`.
pub(crate) fn tickmark_indicator(
    box_size: f32,
    shape: impl Fn() -> TickmarkShape + Copy + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    border_color: impl Fn() -> Hsla + Copy + 'static,
    fill_color: impl Fn() -> Hsla + Copy + 'static,
    glyph_color: impl Fn() -> Hsla + Copy + 'static,
) -> impl IntoElement {
    let glyph_px = (box_size * 0.70).max(13.0);
    view()
        .w(px(box_size))
        .h(px(box_size))
        .flex_shrink(0.0)
        .rounded(move || px(shape().corner_radius(box_size)))
        .items_center()
        .justify_center()
        .border_2()
        .border_color(border_color)
        .bg(fill_color)
        .child(when(checked, move || tickmark_glyph(glyph_px, glyph_color)))
}

/// Renders a filled active tickmark badge (`20×20 px`) honoring the user's current
/// [`TickmarkShape`] (`RoundedBox` or `Circular`) for dropdowns and completed rows.
pub(crate) fn tickmark_badge(
    box_size: f32,
    fill: impl Fn() -> Hsla + Copy + 'static,
    glyph: impl Fn() -> Hsla + Copy + 'static,
) -> impl IntoElement {
    tickmark_indicator(box_size, current_tickmark_shape, || true, fill, fill, glyph)
}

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
    /// Work briefcase (Work Time & Timesheets).
    Briefcase,
    /// Compact downward chevron for EcclesiaPDF-style dropdown triggers.
    ChevronDown,
    /// Four-quadrant dashboard grid (Overview).
    LayoutGrid,
    /// Solar disc icon (Light mode toggle).
    Sun,
    /// Crescent moon icon (Dark mode toggle).
    Moon,
    /// Collapsible folder icon (Tasks folders/areas).
    Folder,
    /// Bulleted list icon (Tasks lists/projects).
    List,
    /// Left sidebar panel collapse/expand toggle icon (EcclesiaFileManager style).
    SidebarLeft,
    /// Calendar event countdown icon (Reminders).
    Calendar,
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
            IconKind::Briefcase => p
                .begin_path()
                .move_to(3.0 * s, 7.2 * s)
                .line_to(17.0 * s, 7.2 * s)
                .line_to(17.0 * s, 16.4 * s)
                .line_to(3.0 * s, 16.4 * s)
                .close_path()
                .stroke()
                .begin_path()
                .move_to(7.4 * s, 7.2 * s)
                .line_to(7.4 * s, 4.6 * s)
                .line_to(12.6 * s, 4.6 * s)
                .line_to(12.6 * s, 7.2 * s)
                .stroke()
                .begin_path()
                .move_to(3.0 * s, 11.4 * s)
                .line_to(17.0 * s, 11.4 * s)
                .stroke(),
            IconKind::ChevronDown => p
                .begin_path()
                .move_to(5.4 * s, 7.6 * s)
                .line_to(10.0 * s, 12.6 * s)
                .line_to(14.6 * s, 7.6 * s)
                .stroke(),
            IconKind::LayoutGrid => p
                .begin_path()
                .move_to(3.4 * s, 3.4 * s)
                .line_to(8.8 * s, 3.4 * s)
                .line_to(8.8 * s, 8.8 * s)
                .line_to(3.4 * s, 8.8 * s)
                .close_path()
                .move_to(11.2 * s, 3.4 * s)
                .line_to(16.6 * s, 3.4 * s)
                .line_to(16.6 * s, 8.8 * s)
                .line_to(11.2 * s, 8.8 * s)
                .close_path()
                .move_to(3.4 * s, 11.2 * s)
                .line_to(8.8 * s, 11.2 * s)
                .line_to(8.8 * s, 16.6 * s)
                .line_to(3.4 * s, 16.6 * s)
                .close_path()
                .move_to(11.2 * s, 11.2 * s)
                .line_to(16.6 * s, 11.2 * s)
                .line_to(16.6 * s, 16.6 * s)
                .line_to(11.2 * s, 16.6 * s)
                .close_path()
                .stroke(),
            IconKind::Sun => p
                .begin_path()
                .arc(10.0 * s, 10.0 * s, 3.8 * s, 0.0, TAU)
                .stroke()
                .begin_path()
                .move_to(10.0 * s, 2.4 * s)
                .line_to(10.0 * s, 4.4 * s)
                .move_to(10.0 * s, 15.6 * s)
                .line_to(10.0 * s, 17.6 * s)
                .move_to(2.4 * s, 10.0 * s)
                .line_to(4.4 * s, 10.0 * s)
                .move_to(15.6 * s, 10.0 * s)
                .line_to(17.6 * s, 10.0 * s)
                .move_to(4.6 * s, 4.6 * s)
                .line_to(6.0 * s, 6.0 * s)
                .move_to(14.0 * s, 14.0 * s)
                .line_to(15.4 * s, 15.4 * s)
                .move_to(15.4 * s, 4.6 * s)
                .line_to(14.0 * s, 6.0 * s)
                .move_to(6.0 * s, 14.0 * s)
                .line_to(4.6 * s, 15.4 * s)
                .stroke(),
            IconKind::Moon => p
                .begin_path()
                .arc(10.6 * s, 10.0 * s, 6.4 * s, 0.45, TAU - 0.85)
                .close_path()
                .stroke(),
            IconKind::Folder => p
                .begin_path()
                .move_to(2.8 * s, 5.2 * s)
                .line_to(8.2 * s, 5.2 * s)
                .line_to(9.8 * s, 7.0 * s)
                .line_to(17.2 * s, 7.0 * s)
                .line_to(17.2 * s, 15.6 * s)
                .line_to(2.8 * s, 15.6 * s)
                .close_path()
                .stroke(),
            IconKind::List => p
                .begin_path()
                .move_to(6.8 * s, 6.0 * s)
                .line_to(16.8 * s, 6.0 * s)
                .move_to(6.8 * s, 10.0 * s)
                .line_to(16.8 * s, 10.0 * s)
                .move_to(6.8 * s, 14.0 * s)
                .line_to(16.8 * s, 14.0 * s)
                .stroke()
                .begin_path()
                .arc(3.8 * s, 6.0 * s, 1.1 * s, 0.0, TAU)
                .arc(3.8 * s, 10.0 * s, 1.1 * s, 0.0, TAU)
                .arc(3.8 * s, 14.0 * s, 1.1 * s, 0.0, TAU)
                .fill(),
            IconKind::SidebarLeft => p
                .begin_path()
                .move_to(3.0 * s, 4.2 * s)
                .line_to(17.0 * s, 4.2 * s)
                .line_to(17.0 * s, 15.8 * s)
                .line_to(3.0 * s, 15.8 * s)
                .close_path()
                .move_to(7.8 * s, 4.2 * s)
                .line_to(7.8 * s, 15.8 * s)
                .stroke(),
            IconKind::Calendar => p
                .begin_path()
                .move_to(3.2 * s, 5.2 * s)
                .line_to(16.8 * s, 5.2 * s)
                .line_to(16.8 * s, 16.4 * s)
                .line_to(3.2 * s, 16.4 * s)
                .close_path()
                .move_to(3.2 * s, 9.0 * s)
                .line_to(16.8 * s, 9.0 * s)
                .move_to(6.8 * s, 3.2 * s)
                .line_to(6.8 * s, 6.2 * s)
                .move_to(13.2 * s, 3.2 * s)
                .line_to(13.2 * s, 6.2 * s)
                .stroke()
                .begin_path()
                .arc(10.0 * s, 12.8 * s, 1.4 * s, 0.0, TAU)
                .fill(),
        }
    })
    .w(px(size_px))
    .h(px(size_px))
}
