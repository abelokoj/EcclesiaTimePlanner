//! Exact v3 Lucide vector icons, 6-style tickmark library, solid project
//! silhouettes, and the Ecclesia clock brand emblem rendered natively via NSH `Canvas`.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU8, Ordering};

use nsh_core::{
    canvas::{FillRule, LineCap, LineJoin, svg_path},
    element::Hsla,
    geometry::{Bounds, point, size},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use super::theme::ProjectTone;

/// Six selectable checkmark styles matching the v3 prototype (`0-original`..`5-chisel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum TickmarkStyle {
    /// Calligraphic tapered original checkmark (default).
    #[default]
    Original,
    /// Clean geometric rounded-stroke classic checkmark.
    Classic,
    /// Flowing curved checkmark.
    Curved,
    /// Painterly tapered brush checkmark.
    Brush,
    /// Dynamic sweeping checkmark.
    Sweep,
    /// Crisp chiseled angular checkmark.
    Chisel,
}

impl TickmarkStyle {
    /// Returns all six tickmark styles in Settings picker order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 6] {
        [
            Self::Original,
            Self::Classic,
            Self::Curved,
            Self::Brush,
            Self::Sweep,
            Self::Chisel,
        ]
    }

    /// Returns the human-readable display name shown in Settings.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Original => "Original",
            Self::Classic => "Classic",
            Self::Curved => "Curved",
            Self::Brush => "Brush",
            Self::Sweep => "Sweep",
            Self::Chisel => "Chisel",
        }
    }

    /// Exact `24x24` SVG path string for this tickmark style.
    #[must_use]
    pub(crate) const fn svg_path_data(self) -> &'static str {
        match self {
            Self::Original => {
                "M18.65 2.05C16.35 4.65 13.65 8.85 11.30 13.60C10.65 14.92 10.08 16.20 9.68 17.10C8.48 15.62 6.95 14.08 5.20 13.02C4.35 12.50 3.22 12.78 2.78 13.65C2.45 14.30 2.60 15.08 3.12 15.58C5.08 17.46 6.75 19.55 8.05 21.72C8.48 22.42 9.40 22.58 10.12 22.42C10.80 22.28 11.25 21.82 11.55 21.08C13.78 15.65 16.95 9.15 21.15 3.35C21.62 2.70 21.35 1.78 20.60 1.55C19.90 1.34 19.15 1.50 18.65 2.05Z"
            }
            Self::Classic => {
                "M2.26 11.32a1.65 1.65 0 0 1 2.34 0l4.31 4.31L19.4 5.14a1.65 1.65 0 1 1 2.34 2.34L10.08 19.14a1.65 1.65 0 0 1-2.34 0l-5.48-5.48a1.65 1.65 0 0 1 0-2.34Z"
            }
            Self::Curved => {
                "M2.48 12.66C1.71 12.01 1.67 10.94 2.36 10.25C2.96 9.65 3.92 9.6 4.65 10.09C6.26 11.18 7.83 12.8 9.03 14.57C11.57 10.48 15.14 6.28 19.63 3.36C20.35 2.89 21.2 2.98 21.69 3.64C22.18 4.3 22.03 5.11 21.43 5.66C16.66 10.03 13.29 14.5 10.87 19.66C10.53 20.39 9.91 20.83 9.1 20.83C8.24 20.83 7.64 20.39 7.27 19.59C6.11 17.04 4.36 14.25 2.48 12.66Z"
            }
            Self::Brush => {
                "M1.41 13.11Q1.08 12.83 1.41 12.46L3.46 10.28Q3.9 9.8 4.57 10.16C6.03 10.94 7.76 12.73 8.87 14.43C12.15 9.5 17.33 4.89 22.24 2.73C22.68 2.54 22.95 2.94 22.6 3.25C17.25 7.93 12.92 13.8 9.7 20.79C9.38 21.46 8.57 21.53 8.19 20.91C6.18 17.67 3.82 14.86 1.41 13.11Z"
            }
            Self::Sweep => {
                "M1.32 12.18C1.06 11.88 1.27 11.51 1.68 11.54C3.79 11.72 5.64 13.07 7.24 14.66C7.97 15.39 8.55 15.44 9.16 14.39C12.05 9.48 16.02 4.86 20.64 2.92C21.45 2.58 22.11 2.86 22.44 3.52C22.78 4.21 22.52 4.9 21.8 5.41C17.51 8.43 14.41 13.42 11.68 18.24C10.86 19.69 10.04 20.71 8.66 20.81C7.35 20.91 6.41 19.99 5.56 18.52C4.24 16.23 3.05 14.13 1.32 12.18Z"
            }
            Self::Chisel => {
                "M1.19 12.03L3.42 9.66Q3.8 9.26 4.21 9.62L8.74 13.62L18.23 3.53Q18.55 3.19 19.02 3.19H22.48Q23.23 3.19 22.79 3.83L9.55 20.75Q9.12 21.31 8.61 20.8L1.21 12.91Q.81 12.48 1.19 12.03Z"
            }
        }
    }

    const fn to_u8(self) -> u8 {
        match self {
            Self::Original => 0,
            Self::Classic => 1,
            Self::Curved => 2,
            Self::Brush => 3,
            Self::Sweep => 4,
            Self::Chisel => 5,
        }
    }

    const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Classic,
            2 => Self::Curved,
            3 => Self::Brush,
            4 => Self::Sweep,
            5 => Self::Chisel,
            _ => Self::Original,
        }
    }
}

static CURRENT_TICKMARK_STYLE: AtomicU8 = AtomicU8::new(0);

/// Returns the active global [`TickmarkStyle`].
#[must_use]
pub(crate) fn current_tickmark_style() -> TickmarkStyle {
    TickmarkStyle::from_u8(CURRENT_TICKMARK_STYLE.load(Ordering::Relaxed))
}

/// Updates the active global [`TickmarkStyle`] used by tick-bearing icons.
pub(crate) fn set_current_tickmark_style(style: TickmarkStyle) {
    CURRENT_TICKMARK_STYLE.store(style.to_u8(), Ordering::Relaxed);
}

/// Draws a standalone filled tickmark glyph in the requested [`TickmarkStyle`].
pub(crate) fn tickmark_glyph(
    style: impl Fn() -> TickmarkStyle + 'static,
    size_px: f32,
    color: impl Fn() -> Hsla + 'static,
) -> CanvasView {
    canvas(move || {
        let s = size_px / 24.0;
        let tick = style();
        Painter::new()
            .scale(s, s)
            .fill_color(color())
            .fill_svg(tick.svg_path_data())
    })
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink(0.0)
}

/// Draws a tickmark inside a `24x24` coordinate space centered at `(cx, cy)` with `sub_scale`.
fn draw_embedded_tick(
    painter: Painter,
    style: TickmarkStyle,
    cx: f32,
    cy: f32,
    sub_scale: f32,
    color: Hsla,
) -> Painter {
    let edge = 12.0 * sub_scale;
    let p = painter
        .save()
        .translate(cx - edge, cy - edge)
        .scale(sub_scale, sub_scale)
        .fill_color(color)
        .fill_svg(style.svg_path_data());
    if sub_scale < 0.5 {
        p.stroke_color(color)
            .line_width(0.95)
            .stroke_svg(style.svg_path_data())
            .restore()
    } else {
        p.restore()
    }
}

/// Complete Lucide-matched v3 icon set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum IconKind {
    Sun,
    ListChecks,
    CalendarDays,
    Sprout,
    Scan,
    ChartNoAxesGantt,
    Timer,
    Globe2,
    BellRing,
    ChartColumn,
    Settings2,
    Search,
    PanelLeft,
    Plus,
    Minus,
    Check,
    CircleCheck,
    SquareCheck,
    Circle,
    Play,
    Pause,
    Square,
    RotateCcw,
    Maximize2,
    Minimize2,
    ArrowUpRight,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    Clock3,
    Bell,
    AlarmClock,
    AlarmClockPlus,
    Cake,
    Heart,
    ListTodo,
    Info,
    X,
    Trash2,
    Pencil,
    Volume2,
    VolumeX,
    SunMoon,
    MapPin,
    Download,
    LockKeyhole,
    FolderOpen,
    CalendarPlus,
    CalendarClock,
    CalendarCheck,
    SkipForward,
    Moon,
    FlaskConical,
    BriefcaseBusiness,
    PenLine,
    Leaf,
    Folder,
    Coffee,
    BookOpen,
    Video,
    Utensils,
    ChartSpline,
    Footprints,
    AudioLines,
    CircleAlert,
}

impl IconKind {
    /// Resolves a task or project icon name string from v3 seed data into an [`IconKind`].
    #[must_use]
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "Coffee" => Some(Self::Coffee),
            "BookOpen" => Some(Self::BookOpen),
            "Video" => Some(Self::Video),
            "Utensils" => Some(Self::Utensils),
            "PenLine" => Some(Self::PenLine),
            "ChartSpline" => Some(Self::ChartSpline),
            "Footprints" => Some(Self::Footprints),
            "FlaskConical" => Some(Self::FlaskConical),
            "BriefcaseBusiness" => Some(Self::BriefcaseBusiness),
            "Leaf" => Some(Self::Leaf),
            "Folder" => Some(Self::Folder),
            "Bell" => Some(Self::Bell),
            "AlarmClock" => Some(Self::AlarmClock),
            "CalendarDays" => Some(Self::CalendarDays),
            "Cake" => Some(Self::Cake),
            "ListTodo" => Some(Self::ListTodo),
            "Heart" => Some(Self::Heart),
            _ => None,
        }
    }
}

/// Renders a crisp `size_px x size_px` v3 Lucide icon (honoring the active [`TickmarkStyle`]
/// for `Check`, `CircleCheck`, `SquareCheck`, `CalendarCheck`, and `ListChecks`).
pub(crate) fn icon(kind: IconKind, size_px: f32, color: impl Fn() -> Hsla + 'static) -> CanvasView {
    icon_with_tick(kind, size_px, color, current_tickmark_style)
}

/// Renders a v3 icon using an explicit reactive [`TickmarkStyle`] closure so changes
/// to the tickmark setting re-render check-bearing icons reactively.
pub(crate) fn icon_with_tick(
    kind: IconKind,
    size_px: f32,
    color: impl Fn() -> Hsla + 'static,
    tick_style: impl Fn() -> TickmarkStyle + 'static,
) -> CanvasView {
    canvas(move || {
        let col = color();
        let tick = tick_style();
        draw_icon(kind, size_px, col, tick, false)
    })
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink(0.0)
}

/// Renders a solid filled `Play` triangle icon matching prototype `ic('Play', size, 'fill="currentColor"')`.
pub(crate) fn play_icon_filled(size_px: f32, color: impl Fn() -> Hsla + 'static) -> CanvasView {
    canvas(move || {
        draw_icon(
            IconKind::Play,
            size_px,
            color(),
            TickmarkStyle::Original,
            true,
        )
    })
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink(0.0)
}

fn project_icon_path(icon_name: &str) -> &'static str {
    match icon_name {
        "FlaskConical" => {
            "M8.2 1.8h7.6a1.15 1.15 0 0 1 0 2.3H15v5.1l6.3 9.6c1 1.55-.13 3.4-2 3.4H4.7c-1.87 0-3-1.85-2-3.4L9 9.2V4.1h-.8a1.15 1.15 0 0 1 0-2.3ZM11.1 4.1v5.55L8.7 13.4c2.4-1.2 4.4 1.4 6.9.35l-2.7-4.1V4.1Z"
        }
        "BriefcaseBusiness" => {
            "M8 5V4.1C8 2.9 9 2 10.1 2h3.8C15 2 16 2.9 16 4.1V5h3.8A2.7 2.7 0 0 1 22.5 7.7v3.5c-2.9 1-5.8 1.5-9.2 1.6V12a.8.8 0 0 0-.8-.8h-1a.8.8 0 0 0-.8.8v.8c-3.4-.1-6.3-.6-9.2-1.6V7.7A2.7 2.7 0 0 1 4.2 5ZM10 5h4V4h-4ZM1.5 13c2.9.9 6.1 1.4 9.2 1.5v.6c0 .5.3.9.8.9h1c.5 0 .8-.4.8-.9v-.6c3.1-.1 6.3-.6 9.2-1.5v5.5a2.7 2.7 0 0 1-2.7 2.7H4.2a2.7 2.7 0 0 1-2.7-2.7Z"
        }
        "PenLine" => {
            "M14.3 4.7l2.1-2.1a2.8 2.8 0 0 1 4 0l1 1a2.8 2.8 0 0 1 0 4l-2.1 2.1ZM13 6l5 5L8.4 20.6l-5.6 1.6a.8.8 0 0 1-1-1l1.6-5.6ZM5 16.4 4 20l3.6-1Z"
        }
        "Leaf" => {
            "M20.7 1.9c.48-.32 1.08-.08 1.2.55.97 5.9.7 12-3.18 15.67-2.82 2.66-6.94 3.25-10.67 1.32 1.63-3.1 5.95-6.34 8.63-10.29.38-.55-.22-.97-.67-.56C10.3 13.38 6.98 15.3 4.34 21.4a1.2 1.2 0 0 1-2.24-.88c.55-1.5 1.38-2.98 2.53-4.59C1.73 10.12 5.94 5.54 12.56 4.8c3.04-.34 5.52-1.08 8.14-2.9Z"
        }
        _ => {
            "M1.5 6a2.8 2.8 0 0 1 2.8-2.8h4.4c.8 0 1.5.3 2 .9l2 2.1h7A2.8 2.8 0 0 1 22.5 9v9.2a2.8 2.8 0 0 1-2.8 2.8H4.3a2.8 2.8 0 0 1-2.8-2.8Z"
        }
    }
}

/// Compact solid project silhouette icon tinted dynamically via `color` (viewBox `0 0 24 24`, `evenodd`).
pub(crate) fn project_icon_tinted(
    icon_name: &str,
    color: impl Fn() -> Hsla + 'static,
    size_px: f32,
) -> CanvasView {
    let path_data = project_icon_path(icon_name);
    canvas(move || {
        let s = size_px / 24.0;
        let path = svg_path(path_data);
        Painter::new()
            .scale(s, s)
            .fill_color(color())
            .fill_path(&path, FillRule::EvenOdd)
    })
    .w(px(size_px))
    .h(px(size_px))
    .flex_shrink(0.0)
}

/// Compact solid project silhouette icon matching prototype `projectIcon()` (viewBox `0 0 24 24`, `evenodd`).
pub(crate) fn project_icon(icon_name: &str, tone: ProjectTone, size_px: f32) -> CanvasView {
    let fill = tone.tone();
    project_icon_tinted(icon_name, move || fill, size_px)
}

fn stroke_circle(p: Painter, cx: f32, cy: f32, r: f32) -> Painter {
    p.begin_path().arc(cx, cy, r, 0.0, TAU).stroke()
}

fn stroke_rect(p: Painter, x: f32, y: f32, w: f32, h: f32, r: f32) -> Painter {
    p.begin_path()
        .round_rect(Bounds::new(point(px(x), px(y)), size(px(w), px(h))), px(r))
        .stroke()
}

fn stroke_line(p: Painter, x1: f32, y1: f32, x2: f32, y2: f32) -> Painter {
    p.begin_path().move_to(x1, y1).line_to(x2, y2).stroke()
}

fn stroke_paths(mut p: Painter, paths: &[&str]) -> Painter {
    for d in paths {
        p = p.stroke_svg(d);
    }
    p
}

fn draw_icon(
    kind: IconKind,
    size_px: f32,
    color: Hsla,
    tick: TickmarkStyle,
    filled_play: bool,
) -> Painter {
    let s = size_px / 24.0;
    let p = Painter::new()
        .scale(s, s)
        .stroke_color(color)
        .fill_color(color)
        .line_width(1.85)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round);

    match kind {
        IconKind::Check => p.fill_svg(tick.svg_path_data()),
        IconKind::CircleCheck => {
            let p = stroke_circle(p, 12.0, 12.0, 10.0);
            draw_embedded_tick(p, tick, 12.0, 12.0, 0.61, color)
        }
        IconKind::SquareCheck => {
            let p = stroke_rect(p, 3.0, 3.0, 18.0, 18.0, 3.0);
            draw_embedded_tick(p, tick, 12.0, 12.0, 0.61, color)
        }
        IconKind::CalendarCheck => {
            let p = stroke_paths(p, &["M8 2v4M16 2v4M3 10h18"]);
            let p = stroke_rect(p, 3.0, 4.0, 18.0, 18.0, 2.0);
            draw_embedded_tick(p, tick, 12.0, 16.0, 0.41, color)
        }
        IconKind::ListChecks => {
            let p = stroke_paths(p, &["M13 5h8M13 12h8M13 19h8"]);
            let p = draw_embedded_tick(p, tick, 6.0, 7.0, 0.40, color);
            draw_embedded_tick(p, tick, 6.0, 17.0, 0.40, color)
        }
        IconKind::Sun => {
            let p = stroke_circle(p, 12.0, 12.0, 4.0);
            stroke_paths(
                p,
                &[
                    "M12 2v2",
                    "M12 20v2",
                    "m4.93 4.93 1.41 1.41",
                    "m17.66 17.66 1.41 1.41",
                    "M2 12h2",
                    "M20 12h2",
                    "m6.34 17.66-1.41 1.41",
                    "m19.07 4.93-1.41 1.41",
                ],
            )
        }
        IconKind::CalendarDays => {
            let p = stroke_rect(p, 3.0, 4.0, 18.0, 18.0, 2.0);
            stroke_paths(
                p,
                &[
                    "M8 2v4",
                    "M16 2v4",
                    "M3 10h18",
                    "M8 14h.01",
                    "M12 14h.01",
                    "M16 14h.01",
                    "M8 18h.01",
                    "M12 18h.01",
                    "M16 18h.01",
                ],
            )
        }
        IconKind::Sprout => stroke_paths(
            p,
            &[
                "M14 9.536V7a4 4 0 0 1 4-4h1.5a.5.5 0 0 1 .5.5V5a4 4 0 0 1-4 4 4 4 0 0 0-4 4c0 2 1 3 1 5a5 5 0 0 1-1 3",
                "M4 9a5 5 0 0 1 8 4 5 5 0 0 1-8-4",
                "M5 21h14",
            ],
        ),
        IconKind::Scan => stroke_paths(
            p,
            &[
                "M3 7V5a2 2 0 0 1 2-2h2",
                "M17 3h2a2 2 0 0 1 2 2v2",
                "M21 17v2a2 2 0 0 1-2 2h-2",
                "M7 21H5a2 2 0 0 1-2-2v-2",
            ],
        ),
        IconKind::ChartNoAxesGantt => stroke_paths(p, &["M6 5h12", "M4 12h10", "M12 19h8"]),
        IconKind::Timer => {
            let p = stroke_line(p, 10.0, 2.0, 14.0, 2.0);
            let p = stroke_line(p, 12.0, 14.0, 15.0, 11.0);
            stroke_circle(p, 12.0, 14.0, 8.0)
        }
        IconKind::Globe2 => {
            let p = stroke_circle(p, 12.0, 12.0, 10.0);
            stroke_paths(
                p,
                &[
                    "M21.54 15H17a2 2 0 0 0-2 2v4.54",
                    "M7 3.34V5a3 3 0 0 0 3 3a2 2 0 0 1 2 2c0 1.1.9 2 2 2a2 2 0 0 0 2-2c0-1.1.9-2 2-2h3.17",
                    "M11 21.95V18a2 2 0 0 0-2-2a2 2 0 0 1-2-2v-1a2 2 0 0 0-2-2H2.05",
                ],
            )
        }
        IconKind::BellRing => stroke_paths(
            p,
            &[
                "M10.268 21a2 2 0 0 0 3.464 0",
                "M22 8c0-2.3-.8-4.3-2-6",
                "M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326",
                "M4 2C2.8 3.7 2 5.7 2 8",
            ],
        ),
        IconKind::ChartColumn => stroke_paths(
            p,
            &[
                "M3 3v16a2 2 0 0 0 2 2h16",
                "M18 17V9",
                "M13 17V5",
                "M8 17v-3",
            ],
        ),
        IconKind::Settings2 => {
            let p = stroke_paths(p, &["M14 17H5", "M19 7h-9"]);
            let p = stroke_circle(p, 17.0, 17.0, 3.0);
            stroke_circle(p, 7.0, 7.0, 3.0)
        }
        IconKind::Search => {
            let p = stroke_circle(p, 11.0, 11.0, 8.0);
            p.stroke_svg("m21 21-4.34-4.34")
        }
        IconKind::PanelLeft => {
            let p = stroke_rect(p, 3.0, 3.0, 18.0, 18.0, 2.0);
            p.stroke_svg("M9 3v18")
        }
        IconKind::Plus => stroke_paths(p, &["M5 12h14", "M12 5v14"]),
        IconKind::Minus => p.stroke_svg("M5 12h14"),
        IconKind::Circle => stroke_circle(p, 12.0, 12.0, 10.0),
        IconKind::Play => {
            const D: &str = "M5 5a2 2 0 0 1 3.008-1.728l11.997 6.998a2 2 0 0 1 .003 3.458l-12 7A2 2 0 0 1 5 19z";
            if filled_play {
                p.fill_svg(D)
            } else {
                p.stroke_svg(D)
            }
        }
        IconKind::Pause => {
            let p = stroke_rect(p, 14.0, 3.0, 5.0, 18.0, 1.0);
            stroke_rect(p, 5.0, 3.0, 5.0, 18.0, 1.0)
        }
        IconKind::Square => stroke_rect(p, 3.0, 3.0, 18.0, 18.0, 2.0),
        IconKind::RotateCcw => stroke_paths(
            p,
            &[
                "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8",
                "M3 3v5h5",
            ],
        ),
        IconKind::Maximize2 => stroke_paths(
            p,
            &[
                "M15 3h6v6",
                "m21 3-7 7",
                "m3 21 7-7",
                "M9 21H3v-6",
            ],
        ),
        IconKind::Minimize2 => stroke_paths(
            p,
            &[
                "m14 10 7-7",
                "M20 10h-6V4",
                "m3 21 7-7",
                "M4 14h6v6",
            ],
        ),
        IconKind::ArrowUpRight => stroke_paths(p, &["M7 7h10v10", "M7 17 17 7"]),
        IconKind::ChevronLeft => p.stroke_svg("m15 18-6-6 6-6"),
        IconKind::ChevronRight => p.stroke_svg("m9 18 6-6-6-6"),
        IconKind::ChevronDown => p.stroke_svg("m6 9 6 6 6-6"),
        IconKind::ChevronUp => p.stroke_svg("m18 15-6-6-6 6"),
        IconKind::Clock3 => {
            let p = stroke_circle(p, 12.0, 12.0, 10.0);
            p.stroke_svg("M12 6v6h4")
        }
        IconKind::Bell => stroke_paths(
            p,
            &[
                "M10.268 21a2 2 0 0 0 3.464 0",
                "M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326",
            ],
        ),
        IconKind::AlarmClock => {
            let p = stroke_circle(p, 12.0, 13.0, 8.0);
            stroke_paths(
                p,
                &[
                    "M12 9v4l2 2",
                    "M5 3 2 6",
                    "m22 6-3-3",
                    "M6.38 18.7 4 21",
                    "M17.64 18.67 20 21",
                ],
            )
        }
        IconKind::AlarmClockPlus => {
            let p = stroke_circle(p, 12.0, 13.0, 8.0);
            stroke_paths(
                p,
                &[
                    "M5 3 2 6",
                    "m22 6-3-3",
                    "M6.38 18.7 4 21",
                    "M17.64 18.67 20 21",
                    "M12 10v6",
                    "M9 13h6",
                ],
            )
        }
        IconKind::Cake => stroke_paths(
            p,
            &[
                "M20 21v-8a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8",
                "M4 16s.5-1 2-1 2.5 2 4 2 2.5-2 4-2 2.5 2 4 2 2-1 2-1",
                "M2 21h20",
                "M7 8v3",
                "M12 8v3",
                "M17 8v3",
                "M7 4h.01",
                "M12 4h.01",
                "M17 4h.01",
            ],
        ),
        IconKind::Heart => p.stroke_svg(
            "M2 9.5a5.5 5.5 0 0 1 9.591-3.676.56.56 0 0 0 .818 0A5.49 5.49 0 0 1 22 9.5c0 2.29-1.5 4-3 5.5l-5.492 5.313a2 2 0 0 1-3 .019L5 15c-1.5-1.5-3-3.2-3-5.5",
        ),
        IconKind::ListTodo => {
            let p = stroke_rect(p, 3.0, 4.0, 6.0, 6.0, 1.0);
            stroke_paths(p, &["M13 5h8", "M13 12h8", "M13 19h8", "m3 17 2 2 4-4"])
        }
        IconKind::Info => {
            let p = stroke_circle(p, 12.0, 12.0, 10.0);
            stroke_paths(p, &["M12 16v-4", "M12 8h.01"])
        }
        IconKind::X => stroke_paths(p, &["M18 6 6 18", "m6 6 12 12"]),
        IconKind::Trash2 => stroke_paths(
            p,
            &[
                "M10 11v6",
                "M14 11v6",
                "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6",
                "M3 6h18",
                "M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2",
            ],
        ),
        IconKind::Pencil => stroke_paths(
            p,
            &[
                "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z",
                "m15 5 4 4",
            ],
        ),
        IconKind::Volume2 => stroke_paths(
            p,
            &[
                "M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z",
                "M16 9a5 5 0 0 1 0 6",
                "M19.364 18.364a9 9 0 0 0 0-12.728",
            ],
        ),
        IconKind::VolumeX => {
            let p = p.stroke_svg(
                "M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298z",
            );
            let p = stroke_line(p, 22.0, 9.0, 16.0, 15.0);
            stroke_line(p, 16.0, 9.0, 22.0, 15.0)
        }
        IconKind::SunMoon => stroke_paths(
            p,
            &[
                "M12 2v2",
                "M14.837 16.385a6 6 0 1 1-7.223-7.222c.624-.147.97.66.715 1.248a4 4 0 0 0 5.26 5.259c.589-.255 1.396.09 1.248.715",
                "M16 12a4 4 0 0 0-4-4",
                "m19 5-1.256 1.256",
                "M20 12h2",
            ],
        ),
        IconKind::MapPin => {
            let p = p.stroke_svg(
                "M20 10c0 4.993-5.539 10.193-7.399 11.799a1 1 0 0 1-1.202 0C9.539 20.193 4 14.993 4 10a8 8 0 0 1 16 0",
            );
            stroke_circle(p, 12.0, 10.0, 3.0)
        }
        IconKind::Download => stroke_paths(
            p,
            &[
                "M12 15V3",
                "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4",
                "m7 10 5 5 5-5",
            ],
        ),
        IconKind::LockKeyhole => {
            let p = stroke_circle(p, 12.0, 16.0, 1.0);
            let p = stroke_rect(p, 3.0, 10.0, 18.0, 12.0, 2.0);
            p.stroke_svg("M7 10V7a5 5 0 0 1 10 0v3")
        }
        IconKind::FolderOpen => p.stroke_svg(
            "m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2",
        ),
        IconKind::CalendarPlus => stroke_paths(
            p,
            &[
                "M16 19h6",
                "M16 2v4",
                "M19 16v6",
                "M21 12.598V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h8.5",
                "M3 10h18",
                "M8 2v4",
            ],
        ),
        IconKind::CalendarClock => {
            let p = stroke_paths(
                p,
                &[
                    "M16 14v2.2l1.6 1",
                    "M16 2v4",
                    "M21 7.5V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h3.5",
                    "M3 10h5",
                    "M8 2v4",
                ],
            );
            stroke_circle(p, 16.0, 16.0, 6.0)
        }
        IconKind::SkipForward => stroke_paths(
            p,
            &[
                "M21 4v16",
                "M6.029 4.285A2 2 0 0 0 3 6v12a2 2 0 0 0 3.029 1.715l9.997-5.998a2 2 0 0 0 .003-3.432z",
            ],
        ),
        IconKind::Moon => p.stroke_svg(
            "M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401",
        ),
        IconKind::FlaskConical => stroke_paths(
            p,
            &[
                "M14 2v6a2 2 0 0 0 .245.96l5.51 10.08A2 2 0 0 1 18 22H6a2 2 0 0 1-1.755-2.96l5.51-10.08A2 2 0 0 0 10 8V2",
                "M6.453 15h11.094",
                "M8.5 2h7",
            ],
        ),
        IconKind::BriefcaseBusiness => {
            let p = stroke_rect(p, 2.0, 6.0, 20.0, 14.0, 2.0);
            stroke_paths(
                p,
                &[
                    "M12 12h.01",
                    "M16 6V4a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v2",
                    "M22 13a18.15 18.15 0 0 1-20 0",
                ],
            )
        }
        IconKind::PenLine => stroke_paths(
            p,
            &[
                "M13 21h8",
                "M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z",
            ],
        ),
        IconKind::Leaf => stroke_paths(
            p,
            &[
                "M11 20A7 7 0 0 1 9.8 6.1C15.5 5 17 4.48 19 2c1 2 2 4.18 2 8 0 5.5-4.78 10-10 10Z",
                "M2 21c0-3 1.85-5.36 5.08-6C9.5 14.52 12 13 13 12",
            ],
        ),
        IconKind::Folder => p.stroke_svg(
            "M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z",
        ),
        IconKind::Coffee => stroke_paths(
            p,
            &[
                "M10 2v2",
                "M14 2v2",
                "M16 8a1 1 0 0 1 1 1v8a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1h14a4 4 0 1 1 0 8h-1",
                "M6 2v2",
            ],
        ),
        IconKind::BookOpen => stroke_paths(
            p,
            &[
                "M12 7v14",
                "M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z",
            ],
        ),
        IconKind::Video => {
            let p = stroke_rect(p, 2.0, 6.0, 14.0, 12.0, 2.0);
            p.stroke_svg(
                "m16 13 5.223 3.482a.5.5 0 0 0 .777-.416V7.87a.5.5 0 0 0-.752-.432L16 10.5",
            )
        }
        IconKind::Utensils => stroke_paths(
            p,
            &[
                "M3 2v7c0 1.1.9 2 2 2h4a2 2 0 0 0 2-2V2",
                "M7 2v20",
                "M21 15V2a5 5 0 0 0-5 5v6c0 1.1.9 2 2 2h3Zm0 0v7",
            ],
        ),
        IconKind::ChartSpline => stroke_paths(
            p,
            &[
                "M3 3v16a2 2 0 0 0 2 2h16",
                "M7 16c.5-2 1.5-7 4-7 2 0 2 3 4 3 2.5 0 4.5-5 5-7",
            ],
        ),
        IconKind::Footprints => stroke_paths(
            p,
            &[
                "M4 16v-2.38C4 11.5 2.97 10.5 3 8c.03-2.72 1.49-6 4.5-6C9.37 2 10 3.8 10 5.5c0 3.11-2 5.66-2 8.68V16a2 2 0 1 1-4 0Z",
                "M20 20v-2.38c0-2.12 1.03-3.12 1-5.62-.03-2.72-1.49-6-4.5-6C14.63 6 14 7.8 14 9.5c0 3.11 2 5.66 2 8.68V20a2 2 0 1 0 4 0Z",
                "M16 17h4",
                "M4 13h4",
            ],
        ),
        IconKind::AudioLines => stroke_paths(
            p,
            &[
                "M2 10v3",
                "M6 6v11",
                "M10 3v18",
                "M14 8v7",
                "M18 5v13",
                "M22 10v3",
            ],
        ),
        IconKind::CircleAlert => {
            let p = stroke_circle(p, 12.0, 12.0, 10.0);
            let p = stroke_line(p, 12.0, 8.0, 12.0, 12.0);
            stroke_line(p, 12.0, 16.0, 12.01, 16.0)
        }
    }
}
