//! Vector icon system for Ecclesia Time Planner v3:
//! Kubai Icons (`kubai-icons-nsh`, default with hover motion across Layered,
//! Duotone, and Line variants) plus the original Classic Line Lucide vector set
//! preserved as a selectable option in Settings, along with 6-style tickmarks
//! and solid project silhouettes.

use std::f32::consts::TAU;
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};

use kubai_icons_nsh::{
    DuotoneSource, LayeredSource, LayeredVariant, LineSource, LineVariant, duotone, duotone_icon,
    layered, layered_icon, line, line_icon,
};
use nsh_core::{
    canvas::{FillRule, LineCap, LineJoin, svg_path},
    element::Hsla,
    geometry::{Bounds, point, size},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use super::theme::ProjectTone;

/// Selectable UI icon pack style (persisted in workspace Settings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum IconPackStyle {
    /// Kubai Icons Layered dynamic vector icons with hover motion (default).
    #[default]
    KubaiLayered,
    /// Kubai Icons Duotone vector icons with hover motion.
    KubaiDuotone,
    /// Kubai Icons crisp Line vector icons with hover motion.
    KubaiLine,
    /// Original Ecclesia v3 Classic Line icons (legacy option).
    ClassicLine,
}

impl IconPackStyle {
    /// Returns all four selectable icon pack styles in Settings picker order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 4] {
        [
            Self::KubaiLayered,
            Self::KubaiDuotone,
            Self::KubaiLine,
            Self::ClassicLine,
        ]
    }

    /// Human-readable name shown in Settings and About diagnostics.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::KubaiLayered => "Kubai Layered",
            Self::KubaiDuotone => "Kubai Duotone",
            Self::KubaiLine => "Kubai Line",
            Self::ClassicLine => "Classic Line",
        }
    }

    /// Short description shown under each Settings picker card.
    #[must_use]
    pub(crate) const fn subtitle(self) -> &'static str {
        match self {
            Self::KubaiLayered => "Default | Layered vector & motion",
            Self::KubaiDuotone => "Two-tone Kubai vector & motion",
            Self::KubaiLine => "Minimal Kubai outline & motion",
            Self::ClassicLine => "Original v3 stroke icon style",
        }
    }

    const fn to_u8(self) -> u8 {
        match self {
            Self::KubaiLayered => 0,
            Self::KubaiDuotone => 1,
            Self::KubaiLine => 2,
            Self::ClassicLine => 3,
        }
    }

    const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::KubaiDuotone,
            2 => Self::KubaiLine,
            3 => Self::ClassicLine,
            _ => Self::KubaiLayered,
        }
    }
}

/// Reactive context provided by `Shell` so switching icon pack updates every icon live.
#[derive(Clone, Copy)]
pub(crate) struct IconPackContext(pub(crate) Signal<IconPackStyle>);

static CURRENT_ICON_PACK: AtomicU8 = AtomicU8::new(0);

/// Returns the active fallback [`IconPackStyle`] when no reactive context is mounted.
#[must_use]
pub(crate) fn current_icon_pack() -> IconPackStyle {
    IconPackStyle::from_u8(CURRENT_ICON_PACK.load(Ordering::Relaxed))
}

/// Updates the active global fallback [`IconPackStyle`].
pub(crate) fn set_current_icon_pack(style: IconPackStyle) {
    CURRENT_ICON_PACK.store(style.to_u8(), Ordering::Relaxed);
}

/// Six selectable vector checkmark styles (`0-original`..`5-chisel`).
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
    Copy,
    ExternalLink,
    GitBranch,
    Sparkles,
    ShieldCheck,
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

/// Renders a crisp `size_px x size_px` UI icon honoring the active [`IconPackStyle`]
/// (Kubai Layered by default, or Duotone / Line / Classic Line selected in Settings)
/// and the active [`TickmarkStyle`] for tick-bearing glyphs.
pub(crate) fn icon(kind: IconKind, size_px: f32, color: impl Fn() -> Hsla + 'static) -> AnyElement {
    icon_with_tick(kind, size_px, color, current_tickmark_style)
}

/// Renders an icon using an explicit reactive [`TickmarkStyle`] closure and the active [`IconPackStyle`].
pub(crate) fn icon_with_tick(
    kind: IconKind,
    size_px: f32,
    color: impl Fn() -> Hsla + 'static,
    tick_style: impl Fn() -> TickmarkStyle + 'static,
) -> AnyElement {
    let pack_ctx = use_context::<IconPackContext>();
    let color = Rc::new(color);
    let tick_style = Rc::new(tick_style);
    view()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .child(dynamic(move || {
            let pack = pack_ctx.map_or_else(current_icon_pack, |ctx| ctx.0.get());
            render_icon_in_pack(pack, kind, size_px, color.clone(), tick_style.clone())
        }))
        .into_element()
}

/// Renders a static preview of `kind` in a specific [`IconPackStyle`] (used by Settings picker cards).
pub(crate) fn icon_preview(
    pack: IconPackStyle,
    kind: IconKind,
    size_px: f32,
    color: impl Fn() -> Hsla + 'static,
) -> AnyElement {
    let color = Rc::new(color);
    let tick = Rc::new(current_tickmark_style);
    view()
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .child(render_icon_in_pack(pack, kind, size_px, color, tick))
        .into_element()
}

fn render_icon_in_pack(
    pack: IconPackStyle,
    kind: IconKind,
    size_px: f32,
    color: Rc<dyn Fn() -> Hsla>,
    tick_style: Rc<dyn Fn() -> TickmarkStyle>,
) -> AnyElement {
    // Keep custom tickmark styles authoritative for `Check` so the user's 6-style tickmark setting stays honored.
    if pack == IconPackStyle::ClassicLine || matches!(kind, IconKind::Check) {
        return canvas(move || {
            let col = color();
            let tick = tick_style();
            draw_icon(kind, size_px, col, tick, false)
        })
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .into_element();
    }

    match pack {
        IconPackStyle::KubaiLayered => {
            if let Some(src) = kubai_layered_source(kind) {
                let c = color.clone();
                layered_icon()
                    .icon(src)
                    .size(size_px)
                    .variant(LayeredVariant::Soft)
                    .color(move || Some(c()))
                    .into_element()
            } else {
                let c = color.clone();
                line_icon()
                    .icon(kubai_line_source(kind))
                    .size(size_px)
                    .stroke_width(1.9)
                    .color(move || Some(c()))
                    .into_element()
            }
        }
        IconPackStyle::KubaiDuotone => {
            if let Some(src) = kubai_duotone_source(kind) {
                let c = color.clone();
                duotone_icon()
                    .icon(src)
                    .size(size_px)
                    .color(move || Some(c()))
                    .into_element()
            } else {
                let c = color.clone();
                line_icon()
                    .icon(kubai_line_source(kind))
                    .size(size_px)
                    .stroke_width(1.9)
                    .variant(LineVariant::LineDuo)
                    .color(move || Some(c()))
                    .into_element()
            }
        }
        IconPackStyle::KubaiLine => {
            let c = color.clone();
            line_icon()
                .icon(kubai_line_source(kind))
                .size(size_px)
                .stroke_width(1.85)
                .color(move || Some(c()))
                .into_element()
        }
        IconPackStyle::ClassicLine => unreachable!(),
    }
}

fn kubai_layered_source(kind: IconKind) -> Option<LayeredSource> {
    Some(match kind {
        IconKind::Sun => layered::sun().into(),
        IconKind::ListChecks => layered::list_checks().into(),
        IconKind::CalendarDays => layered::calendar_days().into(),
        IconKind::Sprout => layered::sprout().into(),
        IconKind::Scan => layered::scan().into(),
        IconKind::ChartNoAxesGantt => layered::chart_gantt().into(),
        IconKind::Timer => layered::timer().into(),
        IconKind::Globe2 => layered::globe().into(),
        IconKind::BellRing => layered::bell_ring().into(),
        IconKind::ChartColumn => layered::chart_bar().into(),
        IconKind::Settings2 => layered::settings().into(),
        IconKind::Search => layered::search().into(),
        IconKind::PanelLeft => layered::sidebar().into(),
        IconKind::CircleCheck => layered::circle_check().into(),
        IconKind::SquareCheck => layered::checkbox().into(),
        IconKind::Circle => layered::circle().into(),
        IconKind::Play => layered::play().into(),
        IconKind::Pause => layered::pause().into(),
        IconKind::Square => layered::square().into(),
        IconKind::RotateCcw => layered::rotate_ccw().into(),
        IconKind::Maximize2 => layered::maximize().into(),
        IconKind::Minimize2 => layered::minimize().into(),
        IconKind::ArrowUpRight => layered::arrow_up_right().into(),
        IconKind::ChevronLeft => layered::chevron_left().into(),
        IconKind::ChevronRight => layered::chevron_right().into(),
        IconKind::ChevronDown => layered::chevron_down().into(),
        IconKind::ChevronUp => layered::chevron_up().into(),
        IconKind::Clock3 => layered::clock().into(),
        IconKind::Bell => layered::bell().into(),
        IconKind::AlarmClock => layered::alarm_clock().into(),
        IconKind::AlarmClockPlus => layered::alarm_clock_plus().into(),
        IconKind::Cake => layered::cake().into(),
        IconKind::Heart => layered::heart().into(),
        IconKind::ListTodo => layered::list_checks().into(),
        IconKind::Info => layered::info().into(),
        IconKind::Trash2 => layered::trash().into(),
        IconKind::Pencil => layered::pencil().into(),
        IconKind::Volume2 => layered::volume().into(),
        IconKind::VolumeX => layered::volume_off().into(),
        IconKind::SunMoon => layered::moon_star().into(),
        IconKind::MapPin => layered::map_pin().into(),
        IconKind::Download => layered::download().into(),
        IconKind::LockKeyhole => layered::lock_keyhole().into(),
        IconKind::FolderOpen => layered::folder_open().into(),
        IconKind::CalendarPlus => layered::calendar_plus().into(),
        IconKind::CalendarClock => layered::calendar_clock().into(),
        IconKind::CalendarCheck => layered::calendar_check().into(),
        IconKind::SkipForward => layered::skip_forward().into(),
        IconKind::Moon => layered::moon().into(),
        IconKind::FlaskConical => layered::flask().into(),
        IconKind::BriefcaseBusiness => layered::briefcase().into(),
        IconKind::PenLine => layered::pen().into(),
        IconKind::Leaf => layered::leaf().into(),
        IconKind::Folder => layered::folder().into(),
        IconKind::Coffee => layered::coffee().into(),
        IconKind::BookOpen => layered::book_open().into(),
        IconKind::Video => layered::video().into(),
        IconKind::Utensils => layered::utensils().into(),
        IconKind::ChartSpline => layered::chart_line().into(),
        IconKind::Footprints => layered::footprints().into(),
        IconKind::AudioLines => layered::audio_lines().into(),
        IconKind::CircleAlert => layered::circle_alert().into(),
        IconKind::Copy => layered::copy().into(),
        IconKind::ExternalLink => layered::external_link().into(),
        IconKind::GitBranch => layered::git_branch().into(),
        IconKind::Sparkles => layered::sparkles().into(),
        IconKind::ShieldCheck => layered::shield().into(),
        IconKind::Plus | IconKind::Minus | IconKind::Check | IconKind::X => return None,
    })
}

fn kubai_duotone_source(kind: IconKind) -> Option<DuotoneSource> {
    Some(match kind {
        IconKind::Sun => duotone::sun().into(),
        IconKind::ListChecks => duotone::list_checks().into(),
        IconKind::CalendarDays => duotone::calendar_days().into(),
        IconKind::Sprout => duotone::sprout().into(),
        IconKind::ChartNoAxesGantt => duotone::chart_gantt().into(),
        IconKind::Timer => duotone::timer().into(),
        IconKind::Globe2 => duotone::globe().into(),
        IconKind::BellRing => duotone::bell_ring().into(),
        IconKind::ChartColumn => duotone::chart_bar().into(),
        IconKind::Settings2 => duotone::settings().into(),
        IconKind::Search => duotone::search().into(),
        IconKind::PanelLeft => duotone::sidebar().into(),
        IconKind::CircleCheck => duotone::circle_check().into(),
        IconKind::SquareCheck => duotone::checkbox().into(),
        IconKind::Play => duotone::play().into(),
        IconKind::Pause => duotone::pause().into(),
        IconKind::RotateCcw => duotone::rotate_ccw().into(),
        IconKind::Maximize2 => duotone::maximize().into(),
        IconKind::Minimize2 => duotone::minimize().into(),
        IconKind::Clock3 => duotone::clock().into(),
        IconKind::Bell => duotone::bell().into(),
        IconKind::AlarmClock | IconKind::AlarmClockPlus => duotone::alarm_clock().into(),
        IconKind::Cake => duotone::cake().into(),
        IconKind::Heart => duotone::heart().into(),
        IconKind::ListTodo => duotone::list_checks().into(),
        IconKind::Info => duotone::info().into(),
        IconKind::Trash2 => duotone::trash().into(),
        IconKind::Pencil => duotone::pencil().into(),
        IconKind::Volume2 => duotone::volume().into(),
        IconKind::VolumeX => duotone::volume_x().into(),
        IconKind::SunMoon => duotone::moon_star().into(),
        IconKind::MapPin => duotone::map_pin().into(),
        IconKind::Download => duotone::download().into(),
        IconKind::LockKeyhole => duotone::lock_keyhole().into(),
        IconKind::FolderOpen => duotone::folder_open().into(),
        IconKind::CalendarPlus => duotone::calendar_plus().into(),
        IconKind::CalendarClock => duotone::calendar_clock().into(),
        IconKind::CalendarCheck => duotone::calendar_check().into(),
        IconKind::SkipForward => duotone::skip_forward().into(),
        IconKind::Moon => duotone::moon().into(),
        IconKind::FlaskConical => duotone::flask().into(),
        IconKind::BriefcaseBusiness => duotone::briefcase().into(),
        IconKind::PenLine => duotone::pen().into(),
        IconKind::Leaf => duotone::leaf().into(),
        IconKind::Folder => duotone::folder().into(),
        IconKind::Coffee => duotone::coffee().into(),
        IconKind::BookOpen => duotone::book_open().into(),
        IconKind::Video => duotone::video().into(),
        IconKind::Utensils => duotone::utensils().into(),
        IconKind::ChartSpline => duotone::chart_line().into(),
        IconKind::AudioLines => duotone::audio_lines().into(),
        IconKind::CircleAlert => duotone::circle_alert().into(),
        IconKind::Copy => duotone::copy().into(),
        IconKind::ExternalLink => duotone::external_link().into(),
        IconKind::GitBranch => duotone::git_branch().into(),
        IconKind::Sparkles => duotone::sparkles().into(),
        IconKind::ShieldCheck => duotone::shield().into(),
        _ => return None,
    })
}

fn kubai_line_source(kind: IconKind) -> LineSource {
    match kind {
        IconKind::Sun => line::sun().into(),
        IconKind::ListChecks => line::list_checks().into(),
        IconKind::CalendarDays => line::calendar_days().into(),
        IconKind::Sprout => line::sprout().into(),
        IconKind::Scan => line::scan().into(),
        IconKind::ChartNoAxesGantt => line::chart_gantt().into(),
        IconKind::Timer => line::timer().into(),
        IconKind::Globe2 => line::globe().into(),
        IconKind::BellRing => line::bell_ring().into(),
        IconKind::ChartColumn => line::chart_bar().into(),
        IconKind::Settings2 => line::settings().into(),
        IconKind::Search => line::search().into(),
        IconKind::PanelLeft => line::panel_left_close().into(),
        IconKind::Plus => line::plus().into(),
        IconKind::Minus => line::minus().into(),
        IconKind::Check => line::check().into(),
        IconKind::CircleCheck => line::circle_check().into(),
        IconKind::SquareCheck => line::checkbox().into(),
        IconKind::Circle => line::circle().into(),
        IconKind::Play => line::play().into(),
        IconKind::Pause => line::pause().into(),
        IconKind::Square => line::square().into(),
        IconKind::RotateCcw => line::rotate_ccw().into(),
        IconKind::Maximize2 => line::maximize().into(),
        IconKind::Minimize2 => line::minimize().into(),
        IconKind::ArrowUpRight => line::arrow_up_right().into(),
        IconKind::ChevronLeft => line::chevron_left().into(),
        IconKind::ChevronRight => line::chevron_right().into(),
        IconKind::ChevronDown => line::chevron_down().into(),
        IconKind::ChevronUp => line::chevron_up().into(),
        IconKind::Clock3 => line::clock().into(),
        IconKind::Bell => line::bell().into(),
        IconKind::AlarmClock => line::alarm_clock().into(),
        IconKind::AlarmClockPlus => line::alarm_clock_plus().into(),
        IconKind::Cake => line::cake().into(),
        IconKind::Heart => line::heart().into(),
        IconKind::ListTodo => line::list_checks().into(),
        IconKind::Info => line::info().into(),
        IconKind::X => line::x().into(),
        IconKind::Trash2 => line::trash().into(),
        IconKind::Pencil => line::pencil().into(),
        IconKind::Volume2 => line::volume_2().into(),
        IconKind::VolumeX => line::volume_x().into(),
        IconKind::SunMoon => line::sun_moon().into(),
        IconKind::MapPin => line::map_pin().into(),
        IconKind::Download => line::download().into(),
        IconKind::LockKeyhole => line::lock_keyhole().into(),
        IconKind::FolderOpen => line::folder_open().into(),
        IconKind::CalendarPlus => line::calendar_plus().into(),
        IconKind::CalendarClock => line::calendar_clock().into(),
        IconKind::CalendarCheck => line::calendar_check().into(),
        IconKind::SkipForward => line::skip_forward().into(),
        IconKind::Moon => line::moon().into(),
        IconKind::FlaskConical => line::flask().into(),
        IconKind::BriefcaseBusiness => line::briefcase().into(),
        IconKind::PenLine => line::pen().into(),
        IconKind::Leaf => line::leaf().into(),
        IconKind::Folder => line::folder().into(),
        IconKind::Coffee => line::coffee().into(),
        IconKind::BookOpen => line::book_open().into(),
        IconKind::Video => line::video().into(),
        IconKind::Utensils => line::utensils().into(),
        IconKind::ChartSpline => line::chart_line().into(),
        IconKind::Footprints => line::footprints().into(),
        IconKind::AudioLines => line::audio_lines().into(),
        IconKind::CircleAlert => line::circle_alert().into(),
        IconKind::Copy => line::copy().into(),
        IconKind::ExternalLink => line::external_link().into(),
        IconKind::GitBranch => line::git_branch().into(),
        IconKind::Sparkles => line::sparkles().into(),
        IconKind::ShieldCheck => line::shield().into(),
    }
}

/// Renders a solid filled `Play` triangle icon.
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

/// Metadata for a selectable project icon shown in the emoji-style icon dropdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProjectIconChoice {
    /// Stable serialized icon identifier stored on `ProjectItem::icon`.
    pub(crate) id: &'static str,
    /// Human-readable icon name shown on hover, tooltip, and trigger label.
    pub(crate) label: &'static str,
    /// Category tab used to group icons in the dropdown picker.
    pub(crate) category: &'static str,
}

/// Category filter tabs for the project icon dropdown picker.
pub(crate) const PROJECT_ICON_CATEGORIES: [&str; 6] =
    ["All", "Work", "Study", "Creative", "Life", "Nature"];

/// 48 curated solid-silhouette project icons grouped across 5 categories.
pub(crate) const PROJECT_ICON_CHOICES: [ProjectIconChoice; 48] = [
    // Work & Productivity (10)
    ProjectIconChoice {
        id: "Folder",
        label: "Folder",
        category: "Work",
    },
    ProjectIconChoice {
        id: "BriefcaseBusiness",
        label: "Work",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Target",
        label: "Goals",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Calendar",
        label: "Schedule",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Clock",
        label: "Time",
        category: "Work",
    },
    ProjectIconChoice {
        id: "CheckCircle",
        label: "Tasks",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Clipboard",
        label: "Checklist",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Inbox",
        label: "Inbox",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Rocket",
        label: "Launch",
        category: "Work",
    },
    ProjectIconChoice {
        id: "Flag",
        label: "Milestone",
        category: "Work",
    },
    // Study & Tech (10)
    ProjectIconChoice {
        id: "FlaskConical",
        label: "Research",
        category: "Study",
    },
    ProjectIconChoice {
        id: "BookOpen",
        label: "Study",
        category: "Study",
    },
    ProjectIconChoice {
        id: "GraduationCap",
        label: "Academic",
        category: "Study",
    },
    ProjectIconChoice {
        id: "Code2",
        label: "Code",
        category: "Study",
    },
    ProjectIconChoice {
        id: "Terminal",
        label: "Terminal",
        category: "Study",
    },
    ProjectIconChoice {
        id: "Cpu",
        label: "Hardware",
        category: "Study",
    },
    ProjectIconChoice {
        id: "Database",
        label: "Data",
        category: "Study",
    },
    ProjectIconChoice {
        id: "Globe",
        label: "World",
        category: "Study",
    },
    ProjectIconChoice {
        id: "Calculator",
        label: "Math",
        category: "Study",
    },
    ProjectIconChoice {
        id: "ChartBar",
        label: "Analytics",
        category: "Study",
    },
    // Creative & Media (8)
    ProjectIconChoice {
        id: "PenLine",
        label: "Writing",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Palette",
        label: "Design",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Music",
        label: "Music",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Camera",
        label: "Photo",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Film",
        label: "Video",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Mic",
        label: "Podcast",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Sparkles",
        label: "Creative",
        category: "Creative",
    },
    ProjectIconChoice {
        id: "Lightbulb",
        label: "Ideas",
        category: "Creative",
    },
    // Life & Health (10)
    ProjectIconChoice {
        id: "Heart",
        label: "Health",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Home",
        label: "Home",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Wallet",
        label: "Finance",
        category: "Life",
    },
    ProjectIconChoice {
        id: "ShoppingBag",
        label: "Shopping",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Coffee",
        label: "Coffee",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Utensils",
        label: "Food",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Dumbbell",
        label: "Fitness",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Users",
        label: "Family",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Shield",
        label: "Security",
        category: "Life",
    },
    ProjectIconChoice {
        id: "Gift",
        label: "Events",
        category: "Life",
    },
    // Nature & Travel (10)
    ProjectIconChoice {
        id: "Leaf",
        label: "Personal",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Sun",
        label: "Morning",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Moon",
        label: "Evening",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Mountain",
        label: "Outdoors",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Compass",
        label: "Explore",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Plane",
        label: "Travel",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Car",
        label: "Commute",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Flame",
        label: "Streak",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Star",
        label: "Featured",
        category: "Nature",
    },
    ProjectIconChoice {
        id: "Bookmark",
        label: "Reading",
        category: "Nature",
    },
];

/// Looks up the metadata entry for a project icon identifier, defaulting to `Folder`.
#[must_use]
pub(crate) fn project_icon_choice(icon_id: &str) -> ProjectIconChoice {
    PROJECT_ICON_CHOICES
        .iter()
        .copied()
        .find(|c| c.id == icon_id)
        .unwrap_or(PROJECT_ICON_CHOICES[0])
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
        "BookOpen" => {
            "M2.2 4.8A1.8 1.8 0 0 1 4 3h5c1.3 0 2.4.65 3 1.7.6-1.05 1.7-1.7 3-1.7h5a1.8 1.8 0 0 1 1.8 1.8v13.4A1.8 1.8 0 0 1 20 20h-5.6c-1.1 0-1.9.45-2.4 1.2-.5-.75-1.3-1.2-2.4-1.2H4a1.8 1.8 0 0 1-1.8-1.8ZM11.2 6.4A1.8 1.8 0 0 0 9.4 4.8H4.2v13.2h5.2c.68 0 1.3.22 1.8.6Zm1.6 12.2c.5-.38 1.12-.6 1.8-.6h5.2V4.8h-5.2a1.8 1.8 0 0 0-1.8 1.6Z"
        }
        "Code2" => {
            "M9.1 6.3a1.3 1.3 0 0 1 0 1.84L5.24 12l3.86 3.86a1.3 1.3 0 1 1-1.84 1.84l-4.78-4.78a1.3 1.3 0 0 1 0-1.84l4.78-4.78a1.3 1.3 0 0 1 1.84 0Zm5.8 0a1.3 1.3 0 0 1 1.84 0l4.78 4.78a1.3 1.3 0 0 1 0 1.84l-4.78 4.78a1.3 1.3 0 1 1-1.84-1.84L18.76 12l-3.86-3.86a1.3 1.3 0 0 1 0-1.84Zm-1.2-2.2a1.2 1.2 0 0 1 .9 1.44l-2.8 13.4a1.2 1.2 0 1 1-2.34-.5l2.8-13.4a1.2 1.2 0 0 1 1.44-.94Z"
        }
        "GraduationCap" => {
            "M12 3.2 1.6 8.4a.8.8 0 0 0 0 1.44L12 15l8.4-4.2v5.4a1.1 1.1 0 1 0 2.2 0V9.1a.8.8 0 0 0-.45-.72L12 3.2ZM5.6 13.6v3.7c0 1.6 2.85 3.1 6.4 3.1s6.4-1.5 6.4-3.1v-3.7l-5.65 2.82a1.7 1.7 0 0 1-1.5 0Z"
        }
        "Heart" => {
            "M12 21.2c-.4 0-.8-.15-1.12-.44C5.7 16.05 2 12.82 2 8.72 2 5.45 4.55 3 7.7 3c1.82 0 3.5.88 4.3 2.26C12.8 3.88 14.48 3 16.3 3 19.45 3 22 5.45 22 8.72c0 4.1-3.7 7.33-8.88 12.04-.32.29-.72.44-1.12.44Z"
        }
        "Home" => {
            "M11.15 2.45a1.3 1.3 0 0 1 1.7 0l8.6 7.55a1.2 1.2 0 0 1-.8 2.1H19.4v7.4a2 2 0 0 1-2 2h-3.6v-5.7a1.8 1.8 0 0 0-3.6 0v5.7H6.6a2 2 0 0 1-2-2v-7.4H3.35a1.2 1.2 0 0 1-.8-2.1Z"
        }
        "Star" => {
            "M12 2.1c.48 0 .92.28 1.12.72l2.48 5.36 5.88.72c.98.12 1.38 1.33.66 2l-4.32 4.02 1.12 5.82c.19.97-.84 1.72-1.71 1.24L12 19.12l-5.23 2.86c-.87.48-1.9-.27-1.71-1.24l1.12-5.82-4.32-4.02c-.72-.67-.32-1.88.66-2l5.88-.72 2.48-5.36c.2-.44.64-.72 1.12-.72Z"
        }
        "Target" => {
            "M12 2a10 10 0 1 1 0 20 10 10 0 0 1 0-20Zm0 2.8a7.2 7.2 0 1 0 0 14.4 7.2 7.2 0 0 0 0-14.4Zm0 2.6a4.6 4.6 0 1 1 0 9.2 4.6 4.6 0 0 1 0-9.2Zm0 2.5a2.1 2.1 0 1 0 0 4.2 2.1 2.1 0 0 0 0-4.2Z"
        }
        "Lightbulb" => {
            "M12 2a7 7 0 0 0-4.4 12.44c.72.58 1.15 1.44 1.2 2.36h6.4c.05-.92.48-1.78 1.2-2.36A7 7 0 0 0 12 2Zm-3 16.4a1.1 1.1 0 0 0 1.1 1.1h3.8a1.1 1.1 0 1 0 0-2.2h-3.8A1.1 1.1 0 0 0 9 18.4Zm1.2 2.5a1 1 0 0 0 1 1h1.6a1 1 0 1 0 0-2h-1.6a1 1 0 0 0-1 1Z"
        }
        "Palette" => {
            "M12 2.2C6.4 2.2 2 6.5 2 11.9c0 5.3 4.3 9.9 9.7 9.9h1.4c1.65 0 2.8-1.45 2.45-3.05-.16-.72-.22-1.25.1-1.68.3-.4.82-.57 1.55-.57h1.4c2.15 0 3.4-1.65 3.4-4.15C22 6.65 17.6 2.2 12 2.2ZM7.4 12.2a1.45 1.45 0 1 1 0-2.9 1.45 1.45 0 0 1 0 2.9Zm2.5-4.3a1.45 1.45 0 1 1 0-2.9 1.45 1.45 0 0 1 0 2.9Zm4.7 0a1.45 1.45 0 1 1 0-2.9 1.45 1.45 0 0 1 0 2.9Zm3.1 4.1a1.45 1.45 0 1 1 0-2.9 1.45 1.45 0 0 1 0 2.9Z"
        }
        "Wallet" => {
            "M4.5 4.2A2.7 2.7 0 0 0 1.8 6.9v10.6a2.7 2.7 0 0 0 2.7 2.7h14.6a2.7 2.7 0 0 0 2.7-2.7v-1.7h-4.4a3.4 3.4 0 0 1 0-6.8h4.4V7.3a2.7 2.7 0 0 0-2.7-2.7H6.2v-.4Zm12.9 6.6a1.6 1.6 0 1 0 0 3.2h4.8v-3.2Z"
        }
        "Music" => {
            "M19.8 2.4a1.1 1.1 0 0 1 .4.86v12.2a3.7 3.7 0 1 1-2.2-3.38V7.1l-8 1.75v8.85a3.7 3.7 0 1 1-2.2-3.38V5.65a1.3 1.3 0 0 1 1.02-1.27l9.8-2.15a1.1 1.1 0 0 1 1.18.17Z"
        }
        "Calendar" => {
            "M7 2a1.1 1.1 0 0 1 1.1 1.1V4.5h7.8V3.1a1.1 1.1 0 1 1 2.2 0V4.5h1.2A2.7 2.7 0 0 1 22 7.2v12.1A2.7 2.7 0 0 1 19.3 22H4.7A2.7 2.7 0 0 1 2 19.3V7.2a2.7 2.7 0 0 1 2.7-2.7h1.2V3.1A1.1 1.1 0 0 1 7 2ZM4.4 9.5v9.6c0 .4.3.7.7.7h13.8c.4 0 .7-.3.7-.7V9.5ZM7.4 12.2h2.4v2.4H7.4Zm3.8 0h2.4v2.4h-2.4Zm3.8 0h2.4v2.4H15Z"
        }
        "Clock" => {
            "M12 2a10 10 0 1 1 0 20 10 10 0 0 1 0-20Zm-.9 4.5v5.95c0 .38.18.74.48.96l3.9 2.75a1.1 1.1 0 1 0 1.28-1.78L13.3 11.9V6.5a1.1 1.1 0 1 0-2.2 0Z"
        }
        "CheckCircle" => {
            "M12 2a10 10 0 1 1 0 20 10 10 0 0 1 0-20Zm4.65 6.85a1.2 1.2 0 0 0-1.7 0l-4.2 4.2-1.7-1.7a1.2 1.2 0 1 0-1.7 1.7l2.55 2.55a1.2 1.2 0 0 0 1.7 0l5.05-5.05a1.2 1.2 0 0 0 0-1.7Z"
        }
        "Clipboard" => {
            "M9 2.2h6a1.8 1.8 0 0 1 1.8 1.8v.6h2A2.4 2.4 0 0 1 21.2 7v12.6a2.4 2.4 0 0 1-2.4 2.4H5.2a2.4 2.4 0 0 1-2.4-2.4V7a2.4 2.4 0 0 1 2.4-2.4h2V4A1.8 1.8 0 0 1 9 2.2Zm0 2.1v1.4h6V4.3ZM7.2 10.2a1.1 1.1 0 1 0 0 2.2h9.6a1.1 1.1 0 1 0 0-2.2Zm0 4.5a1.1 1.1 0 1 0 0 2.2h6.8a1.1 1.1 0 1 0 0-2.2Z"
        }
        "Inbox" => {
            "M4.6 3.2h14.8a2.3 2.3 0 0 1 2.25 1.82l1.1 5.48v8.1a2.4 2.4 0 0 1-2.4 2.4H3.65a2.4 2.4 0 0 1-2.4-2.4v-8.1l1.1-5.48A2.3 2.3 0 0 1 4.6 3.2Zm.2 2.4-1 5.1h4.6l1.3 2.2h4.6l1.3-2.2h4.6l-1-5.1Z"
        }
        "Rocket" => {
            "M14.9 2.5c3.2-.6 5.9-.3 6.5.3.6.6.9 3.3.3 6.5-.6 3.1-2.4 5.9-5 8.1l-2.6 2.1a1.2 1.2 0 0 1-1.9-.6l-.7-2.5-3.9-3.9-2.5-.7a1.2 1.2 0 0 1-.6-1.9l2.1-2.6c2.2-2.6 5-4.4 8.2-5Zm1 5.6a2 2 0 1 0 0 4 2 2 0 0 0 0-4ZM4.4 15.8c1.1-.4 2.3-.1 3.1.7.8.8 1.1 2 .7 3.1-.5 1.5-2.6 2.2-4.6 2.3a.8.8 0 0 1-.8-.8c.1-2 .8-4.1 2.3-4.6Z"
        }
        "Flag" => {
            "M5 2.4a1.2 1.2 0 0 1 1.2 1.2v.6h12.6a1.1 1.1 0 0 1 .95 1.65L17.4 9.8l2.35 3.95a1.1 1.1 0 0 1-.95 1.65H6.2v5.4a1.2 1.2 0 1 1-2.4 0V3.6A1.2 1.2 0 0 1 5 2.4Z"
        }
        "Terminal" => {
            "M4.2 3.2h15.6a2.4 2.4 0 0 1 2.4 2.4v12.8a2.4 2.4 0 0 1-2.4 2.4H4.2a2.4 2.4 0 0 1-2.4-2.4V5.6a2.4 2.4 0 0 1 2.4-2.4Zm2.4 5.1a1.1 1.1 0 0 0 0 1.56L8.9 12l-2.3 2.14a1.1 1.1 0 1 0 1.5 1.6l3.15-2.94a1.1 1.1 0 0 0 0-1.6L8.1 8.26a1.1 1.1 0 0 0-1.5.04Zm5.6 5.9a1.1 1.1 0 1 0 0 2.2h5.2a1.1 1.1 0 1 0 0-2.2Z"
        }
        "Cpu" => {
            "M9 2.2a1 1 0 0 1 1 1V5h4V3.2a1 1 0 1 1 2 0V5h1a2 2 0 0 1 2 2v1h1.8a1 1 0 1 1 0 2H19v4h1.8a1 1 0 1 1 0 2H19v1a2 2 0 0 1-2 2h-1v1.8a1 1 0 1 1-2 0V19h-4v1.8a1 1 0 1 1-2 0V19H7a2 2 0 0 1-2-2v-1H3.2a1 1 0 1 1 0-2H5v-4H3.2a1 1 0 1 1 0-2H5V7a2 2 0 0 1 2-2h1V3.2a1 1 0 0 1 1-1Zm0 6.8v6h6V9Z"
        }
        "Database" => {
            "M12 2.4c4.7 0 8.4 1.5 8.4 3.4S16.7 9.2 12 9.2 3.6 7.7 3.6 5.8 7.3 2.4 12 2.4Zm-8.4 6c1.8 1.5 4.9 2.3 8.4 2.3s6.6-.8 8.4-2.3v4c0 1.9-3.7 3.4-8.4 3.4s-8.4-1.5-8.4-3.4Zm0 6.2c1.8 1.5 4.9 2.3 8.4 2.3s6.6-.8 8.4-2.3v3.6c0 1.9-3.7 3.4-8.4 3.4s-8.4-1.5-8.4-3.4Z"
        }
        "Globe" => {
            "M12 2a10 10 0 1 1 0 20 10 10 0 0 1 0-20Zm-1.8 2.3c-1.1 1.4-1.9 3.6-2.1 6.2h7.8c-.2-2.6-1-4.8-2.1-6.2a8 8 0 0 0-3.6 0Zm-2.1 8.4c.2 2.6 1 4.8 2.1 6.2a8 8 0 0 0 3.6 0c1.1-1.4 1.9-3.6 2.1-6.2Zm-3.9 0a8 8 0 0 0 3.6 5.6c-.8-1.6-1.3-3.5-1.4-5.6Zm11.7 5.6a8 8 0 0 0 3.6-5.6h-2.2c-.1 2.1-.6 4-1.4 5.6ZM7.8 5.7A8 8 0 0 0 4.2 10.5h2.2c.1-1.8.6-3.4 1.4-4.8Zm8.4 0c.8 1.4 1.3 3 1.4 4.8h2.2a8 8 0 0 0-3.6-4.8Z"
        }
        "Calculator" => {
            "M5.5 2.2h13a2.3 2.3 0 0 1 2.3 2.3v15a2.3 2.3 0 0 1-2.3 2.3h-13a2.3 2.3 0 0 1-2.3-2.3v-15a2.3 2.3 0 0 1 2.3-2.3Zm1 2.6v3.6h11V4.8Zm.8 6.2a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Zm4.7 0a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Zm4.7 0a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Zm-9.4 4.6a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Zm4.7 0a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Zm4.7 0a1.2 1.2 0 1 0 0 2.4 1.2 1.2 0 0 0 0-2.4Z"
        }
        "ChartBar" => {
            "M4 19.6h16a1.1 1.1 0 1 1 0 2.2H4a1.1 1.1 0 1 1 0-2.2Zm1.5-8.4h3a1.3 1.3 0 0 1 1.3 1.3v5.7H4.2v-5.7a1.3 1.3 0 0 1 1.3-1.3Zm5-5h3a1.3 1.3 0 0 1 1.3 1.3v10.7h-5.6V7.5a1.3 1.3 0 0 1 1.3-1.3Zm5-3.4h3a1.3 1.3 0 0 1 1.3 1.3v14.1h-5.6V4.1a1.3 1.3 0 0 1 1.3-1.3Z"
        }
        "Camera" => {
            "M8.4 3.4h7.2l1.5 2.2h2.4a2.5 2.5 0 0 1 2.5 2.5v10.2a2.5 2.5 0 0 1-2.5 2.5h-15A2.5 2.5 0 0 1 2 18.3V8.1a2.5 2.5 0 0 1 2.5-2.5h2.4ZM12 8.6a4.4 4.4 0 1 0 0 8.8 4.4 4.4 0 0 0 0-8.8Zm0 2.2a2.2 2.2 0 1 1 0 4.4 2.2 2.2 0 0 1 0-4.4Z"
        }
        "Film" => {
            "M4.2 3h15.6A2.2 2.2 0 0 1 22 5.2v13.6a2.2 2.2 0 0 1-2.2 2.2H4.2A2.2 2.2 0 0 1 2 18.8V5.2A2.2 2.2 0 0 1 4.2 3Zm.3 2.5V8h2.2V5.5Zm12.8 0V8h2.2V5.5Zm-12.8 5v3h2.2v-3Zm12.8 0v3h2.2v-3Zm-12.8 5.5v2.5h2.2V16Zm12.8 0v2.5h2.2V16ZM9.2 5.5v5.3h5.6V5.5Zm0 7.7v5.3h5.6v-5.3Z"
        }
        "Mic" => {
            "M12 2.2a3.7 3.7 0 0 1 3.7 3.7v5.6a3.7 3.7 0 1 1-7.4 0V5.9A3.7 3.7 0 0 1 12 2.2ZM5.6 11a1.1 1.1 0 0 1 2.2 0 4.2 4.2 0 0 0 8.4 0 1.1 1.1 0 1 1 2.2 0 6.4 6.4 0 0 1-5.3 6.3v2.3h2.6a1.1 1.1 0 1 1 0 2.2H8.3a1.1 1.1 0 1 1 0-2.2h2.6v-2.3A6.4 6.4 0 0 1 5.6 11Z"
        }
        "Sparkles" => {
            "M10.5 2.3c.3-.9 1.5-.9 1.8 0l1.45 4.4 4.4 1.45c.9.3.9 1.5 0 1.8l-4.4 1.45-1.45 4.4c-.3.9-1.5.9-1.8 0l-1.45-4.4-4.4-1.45c-.9-.3-.9-1.5 0-1.8l4.4-1.45ZM18 14.4c.2-.6 1-.6 1.2 0l.7 2.1 2.1.7c.6.2.6 1 0 1.2l-2.1.7-.7 2.1c-.2.6-1 .6-1.2 0l-.7-2.1-2.1-.7c-.6-.2-.6-1 0-1.2l2.1-.7ZM5.2 15.8c.16-.5.84-.5 1 0l.5 1.5 1.5.5c.5.16.5.84 0 1l-1.5.5-.5 1.5c-.16.5-.84.5-1 0l-.5-1.5-1.5-.5c-.5-.16-.5-.84 0-1l1.5-.5Z"
        }
        "ShoppingBag" => {
            "M7.6 7V6.2a4.4 4.4 0 0 1 8.8 0V7h2.5a2 2 0 0 1 2 1.85l.9 10.6A2.3 2.3 0 0 1 19.5 22h-15a2.3 2.3 0 0 1-2.3-2.55l.9-10.6A2 2 0 0 1 5.1 7Zm2.2 0h4.4V6.2a2.2 2.2 0 0 0-4.4 0Zm-.6 3.5a1.1 1.1 0 1 0 0 2.2 1.1 1.1 0 0 0 0-2.2Zm5.6 0a1.1 1.1 0 1 0 0 2.2 1.1 1.1 0 0 0 0-2.2Z"
        }
        "Coffee" => {
            "M3 7.5h13.4a4.6 4.6 0 1 1 0 9.2h-.9A5.4 5.4 0 0 1 10.4 20H8.2A5.2 5.2 0 0 1 3 14.8Zm13.4 2.2v4.8h.2a2.4 2.4 0 1 0 0-4.8ZM6.5 2.4a1 1 0 0 1 1 1v2a1 1 0 1 1-2 0v-2a1 1 0 0 1 1-1Zm4.5 0a1 1 0 0 1 1 1v2a1 1 0 1 1-2 0v-2a1 1 0 0 1 1-1Z"
        }
        "Utensils" => {
            "M5 2.4a1 1 0 0 1 1 1v4.4h1.3V3.4a1 1 0 1 1 2 0v4.4h1.3V3.4a1 1 0 1 1 2 0v5.1a3.4 3.4 0 0 1-2.6 3.3v8.8a1.2 1.2 0 1 1-2.4 0v-8.8A3.4 3.4 0 0 1 5 8.5V3.4a1 1 0 0 1 1-1Zm11.4 0c2 0 3.4 2.1 3.4 5.4v5.7a1.2 1.2 0 0 1-1.2 1.2h-.6v5.9a1.2 1.2 0 1 1-2.4 0V3.6a1.2 1.2 0 0 1 .8-1.2Z"
        }
        "Dumbbell" => {
            "M4.2 7.2a1.4 1.4 0 0 1 1.4 1.4v6.8a1.4 1.4 0 1 1-2.8 0v-2H2a1 1 0 1 1 0-2h.8v-2.8a1.4 1.4 0 0 1 1.4-1.4Zm3.2-2.2a1.6 1.6 0 0 1 1.6 1.6v4.1h6V6.6a1.6 1.6 0 1 1 3.2 0v10.8a1.6 1.6 0 1 1-3.2 0v-4.1H9v4.1a1.6 1.6 0 1 1-3.2 0V6.6A1.6 1.6 0 0 1 7.4 5Zm12.4 2.2a1.4 1.4 0 0 1 1.4 1.4v2.8h.8a1 1 0 1 1 0 2h-.8v2a1.4 1.4 0 1 1-2.8 0V8.6a1.4 1.4 0 0 1 1.4-1.4Z"
        }
        "Users" => {
            "M9 4.2a3.7 3.7 0 1 1 0 7.4 3.7 3.7 0 0 1 0-7.4Zm7.2 1.4a3 3 0 1 1 0 6 3 3 0 0 1 0-6ZM2.4 18.8c0-3 3-5.2 6.6-5.2s6.6 2.2 6.6 5.2v.9a1.3 1.3 0 0 1-1.3 1.3H3.7a1.3 1.3 0 0 1-1.3-1.3Zm13.8-4.5c2.9.2 5.4 2 5.4 4.6v.8a1.3 1.3 0 0 1-1.3 1.3h-3.3v-1.9c0-1.8-.4-3.4-1.2-4.8Z"
        }
        "Shield" => {
            "M12 2.2 4 5.4v6c0 5.1 3.4 9.2 8 10.6 4.6-1.4 8-5.5 8-10.6v-6Zm3.6 7.4-4.2 4.3a1.1 1.1 0 0 1-1.56 0l-1.9-1.9a1.1 1.1 0 1 1 1.56-1.56l1.12 1.12 3.42-3.52a1.1 1.1 0 1 1 1.56 1.56Z"
        }
        "Gift" => {
            "M8.5 2.4c1.6 0 2.9 1.1 3.5 2.5.6-1.4 1.9-2.5 3.5-2.5A2.7 2.7 0 0 1 18.2 5c0 1.2-.8 2.2-2 2.5H20a1.5 1.5 0 0 1 1.5 1.5v2.4a1.2 1.2 0 0 1-1.2 1.2h-.8v7.1a2.1 2.1 0 0 1-2.1 2.1H6.6a2.1 2.1 0 0 1-2.1-2.1v-7.1h-.8a1.2 1.2 0 0 1-1.2-1.2V9A1.5 1.5 0 0 1 4 7.5h3.8c-1.2-.3-2-1.3-2-2.5a2.7 2.7 0 0 1 2.7-2.6Zm0 2.1a.6.6 0 0 0 0 1.2h2.2c-.3-.7-.9-1.2-2.2-1.2Zm7 0c-1.3 0-1.9.5-2.2 1.2h2.2a.6.6 0 0 0 0-1.2ZM11 12.6H6.7v7h4.3Zm2 0v7h4.3v-7Z"
        }
        "Sun" => {
            "M12 7a5 5 0 1 1 0 10 5 5 0 0 1 0-10Zm0-5a1.1 1.1 0 0 1 1.1 1.1v1.8a1.1 1.1 0 1 1-2.2 0V3.1A1.1 1.1 0 0 1 12 2Zm0 16a1.1 1.1 0 0 1 1.1 1.1v1.8a1.1 1.1 0 1 1-2.2 0v-1.8A1.1 1.1 0 0 1 12 18ZM2 12a1.1 1.1 0 0 1 1.1-1.1h1.8a1.1 1.1 0 1 1 0 2.2H3.1A1.1 1.1 0 0 1 2 12Zm16 0a1.1 1.1 0 0 1 1.1-1.1h1.8a1.1 1.1 0 1 1 0 2.2h-1.8A1.1 1.1 0 0 1 18 12ZM4.9 4.9a1.1 1.1 0 0 1 1.56 0l1.28 1.28a1.1 1.1 0 1 1-1.56 1.56L4.9 6.46a1.1 1.1 0 0 1 0-1.56Zm11.36 11.36a1.1 1.1 0 0 1 1.56 0l1.28 1.28a1.1 1.1 0 1 1-1.56 1.56l-1.28-1.28a1.1 1.1 0 0 1 0-1.56Zm2.84-11.36a1.1 1.1 0 0 1 0 1.56l-1.28 1.28a1.1 1.1 0 1 1-1.56-1.56l1.28-1.28a1.1 1.1 0 0 1 1.56 0ZM7.74 16.26a1.1 1.1 0 0 1 0 1.56L6.46 19.1a1.1 1.1 0 1 1-1.56-1.56l1.28-1.28a1.1 1.1 0 0 1 1.56 0Z"
        }
        "Moon" => {
            "M13.6 2.3a1 1 0 0 1 .4 1.65A7.3 7.3 0 0 0 20.05 16a1 1 0 0 1 .95 1.38A9.7 9.7 0 1 1 12.22 2.2a1 1 0 0 1 1.38.1Z"
        }
        "Mountain" => {
            "M9.4 5.2a1.2 1.2 0 0 1 2.1 0l4.1 7.2 1.6-2.4a1.2 1.2 0 0 1 2 .08l3.5 6.4a1.4 1.4 0 0 1-1.22 2.08H2.52A1.4 1.4 0 0 1 1.3 16.5Z"
        }
        "Compass" => {
            "M12 2a10 10 0 1 1 0 20 10 10 0 0 1 0-20Zm4.5 5.5-6.2 2.4-2.8 6.6 6.2-2.4ZM12 10.7a1.3 1.3 0 1 0 0 2.6 1.3 1.3 0 0 0 0-2.6Z"
        }
        "Plane" => {
            "M21.4 2.6a1.8 1.8 0 0 1 .1 2.5L16.3 10.3l2.6 8.3a1 1 0 0 1-.25 1l-1.4 1.4a1 1 0 0 1-1.55-.25L12.1 14.5l-3.4 3.4.5 2.7a.9.9 0 0 1-.25.8l-1 1a.9.9 0 0 1-1.45-.2l-1.9-3.4-3.4-1.9a.9.9 0 0 1-.2-1.45l1-1a.9.9 0 0 1 .8-.25l2.7.5 3.4-3.4-6.25-3.6a1 1 0 0 1-.25-1.55l1.4-1.4a1 1 0 0 1 1-.25l8.3 2.6 5.2-5.2a1.8 1.8 0 0 1 2.5.1Z"
        }
        "Car" => {
            "M6.5 5.2h11a2.6 2.6 0 0 1 2.45 1.72l1.25 3.58h.3a1.5 1.5 0 0 1 1.5 1.5v5.2a1.5 1.5 0 0 1-1.5 1.5h-.9v1.1a1.4 1.4 0 1 1-2.8 0v-1.1H6.2v1.1a1.4 1.4 0 1 1-2.8 0v-1.1h-.9A1.5 1.5 0 0 1 1 17.2V12a1.5 1.5 0 0 1 1.5-1.5h.3l1.25-3.58A2.6 2.6 0 0 1 6.5 5.2Zm.2 2.3-1 3h12.6l-1-3Zm.1 5.6a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8Zm10.4 0a1.4 1.4 0 1 0 0 2.8 1.4 1.4 0 0 0 0-2.8Z"
        }
        "Flame" => {
            "M12.6 2.1c.6-.3 1.3.2 1.2.9-.3 2.1.6 3.7 2.2 5.3 2 2 3.3 4.1 3.3 6.6A7.3 7.3 0 1 1 5.7 11.4c.5-1.5 1.4-2.8 2.6-3.9.5-.5 1.4-.1 1.3.6-.1 1 .2 1.8.8 2.4-.5-3.1.2-6.8 2.2-8.4Zm-.6 10.6c-1.5 1.3-2.2 2.5-2.2 3.8a2.4 2.4 0 0 0 4.8 0c0-1.3-.8-2.5-2.6-3.8Z"
        }
        "Bookmark" => {
            "M6.5 2.4h11a2.2 2.2 0 0 1 2.2 2.2v16.1a1 1 0 0 1-1.58.82L12 17.2l-6.12 4.32a1 1 0 0 1-1.58-.82V4.6a2.2 2.2 0 0 1 2.2-2.2Z"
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

/// Compact solid project silhouette icon (viewBox `0 0 24 24`, `evenodd`).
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
        IconKind::Copy => {
            let p = stroke_rect(p, 8.0, 8.0, 14.0, 14.0, 2.0);
            p.stroke_svg("M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2")
        }
        IconKind::ExternalLink => stroke_paths(
            p,
            &[
                "M15 3h6v6",
                "M10 14 21 3",
                "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6",
            ],
        ),
        IconKind::GitBranch => {
            let p = stroke_line(p, 6.0, 3.0, 6.0, 15.0);
            let p = stroke_circle(p, 18.0, 6.0, 3.0);
            let p = stroke_circle(p, 6.0, 18.0, 3.0);
            p.stroke_svg("M18 9a9 9 0 0 1-9 9")
        }
        IconKind::Sparkles => stroke_paths(
            p,
            &[
                "M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z",
                "M20 3v4",
                "M22 5h-4",
            ],
        ),
        IconKind::ShieldCheck => stroke_paths(
            p,
            &[
                "M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z",
                "m9 12 2 2 4-4",
            ],
        ),
    }
}
