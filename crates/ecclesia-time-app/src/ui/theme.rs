//! Runtime-swappable 10-theme tactile paper, Quiet.md & horological palette (`DESIGN.md`).
//!
//! All hairlines, inset wells, and muted inks derive systematically from each
//! theme's primary `ink` color so every light and dark theme maintains >= 4.5:1
//! contrast without per-widget overrides.

use nsh_core::element::{Hsla, Rgba, rgb, rgba};
use serde::{Deserialize, Serialize};

/// Ten built-in editorial, Quiet.md & horological themes (4 light, 6 dark).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum ThemeId {
    /// Warm editorial paper (default light).
    #[default]
    Paper,
    /// Cool architectural snow (light).
    Snow,
    /// Soft rose-warm dawn (light).
    Dawn,
    /// Quiet.md light palette (`#EFF0F1` sunken chrome / `#FFFFFF` sheet / `#1F2225` ink / `#3A85F7` accent).
    QuietLight,
    /// Warm obsidian ink (default dark).
    Ink,
    /// Cool Scandinavian slate (dark).
    Nord,
    /// Warm amber forge (dark).
    Forge,
    /// Classic Dracula violet-charcoal palette (`#282A36` / `#F8F8F2` / `#BD93F9`).
    Dracula,
    /// Material Darker palette matching ChatGPT Desktop (`#212121` / `#EEFFFF` / `#80CBC4`).
    Material,
    /// Quiet.md dark palette (`#18191B` sunken chrome / `#1F2022` dark sheet / `#2C2C2E` raised / `#5D99F8` accent).
    QuietDark,
}

impl ThemeId {
    /// Returns all ten themes in selector order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 10] {
        [
            Self::Paper,
            Self::Snow,
            Self::Dawn,
            Self::QuietLight,
            Self::Ink,
            Self::Nord,
            Self::Forge,
            Self::Dracula,
            Self::Material,
            Self::QuietDark,
        ]
    }

    /// Returns the display name for UI chips, dropdowns, and accessibility labels.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Paper => "Paper",
            Self::Snow => "Snow",
            Self::Dawn => "Dawn",
            Self::QuietLight => "Quiet Light",
            Self::Ink => "Ink",
            Self::Nord => "Nord",
            Self::Forge => "Forge",
            Self::Dracula => "Dracula",
            Self::Material => "Material",
            Self::QuietDark => "Quiet Dark",
        }
    }

    /// Returns `true` for dark themes so native OS window title bars & chrome sync automatically.
    #[must_use]
    pub(crate) const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::Ink | Self::Nord | Self::Forge | Self::Dracula | Self::Material | Self::QuietDark
        )
    }

    /// Resolves the complete semantic [`ThemePalette`] for this theme.
    #[must_use]
    pub(crate) fn palette(self) -> ThemePalette {
        match self {
            Self::Paper => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xF7F5F0,
                card: 0xFFFFFF,
                well: 0xEFECE5,
                ink: 0x17160F,
                accent: 0x3B5BDB,
                on_accent: 0xFFFFFF,
                danger: 0xC2451F,
                success: 0x0F7A5A,
            }),
            Self::Snow => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xE8ECF1,
                card: 0xFFFFFF,
                well: 0xF2F5F8,
                ink: 0x2E3440,
                accent: 0x4C7BA8,
                on_accent: 0xFFFFFF,
                danger: 0xBF3B3B,
                success: 0x0F7A5A,
            }),
            Self::Dawn => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xFAF4ED,
                card: 0xFFFAF3,
                well: 0xF4EDE4,
                ink: 0x575279,
                accent: 0xB4637A,
                on_accent: 0xFFFFFF,
                danger: 0xB4434A,
                success: 0x286983,
            }),
            Self::QuietLight => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xEFF0F1,
                card: 0xFFFFFF,
                well: 0xF1F2F3,
                ink: 0x1F2225,
                accent: 0x3A85F7,
                on_accent: 0xFFFFFF,
                danger: 0xE7000B,
                success: 0x2F7D4F,
            }),
            Self::Ink => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x141310,
                card: 0x1F1E19,
                well: 0x26251F,
                ink: 0xF2EFE8,
                accent: 0x7D93F5,
                on_accent: 0x101334,
                danger: 0xF06A4B,
                success: 0x3ECF9C,
            }),
            Self::Nord => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x2E3440,
                card: 0x3B4252,
                well: 0x434C5E,
                ink: 0xECEFF4,
                accent: 0x88C0D0,
                on_accent: 0x1F2733,
                danger: 0xE06C75,
                success: 0xA3BE8C,
            }),
            Self::Forge => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x282828,
                card: 0x32302F,
                well: 0x3C3836,
                ink: 0xEBDBB2,
                accent: 0xD79921,
                on_accent: 0x1D1B18,
                danger: 0xFB4934,
                success: 0xB8BB26,
            }),
            Self::Dracula => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x282A36,
                card: 0x32343F,
                well: 0x40424D,
                ink: 0xF8F8F2,
                accent: 0xBD93F9,
                on_accent: 0x1C1D26,
                danger: 0xFF5555,
                success: 0x50FA7B,
            }),
            Self::Material => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x212121,
                card: 0x272727,
                well: 0x303131,
                ink: 0xEEFFFF,
                accent: 0x80CBC4,
                on_accent: 0x162423,
                danger: 0xF07178,
                success: 0xC3E88D,
            }),
            Self::QuietDark => ThemePalette::from_spec(PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x18191B,
                card: 0x1F2022,
                well: 0x2C2C2E,
                ink: 0xE8EAEC,
                accent: 0x5D99F8,
                on_accent: 0x101624,
                danger: 0xFF6467,
                success: 0x4ADE80,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeTone {
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy)]
struct PaletteSpec {
    tone: ThemeTone,
    paper: u32,
    card: u32,
    well: u32,
    ink: u32,
    accent: u32,
    on_accent: u32,
    danger: u32,
    success: u32,
}

/// Resolved semantic color roles for a single active theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ThemePalette {
    /// Primary page surface.
    pub(crate) paper: Hsla,
    /// Elevated card surface.
    pub(crate) card: Hsla,
    /// Inset well / recessed track surface.
    pub(crate) well: Hsla,
    /// Primary foreground ink.
    pub(crate) ink: Hsla,
    /// Secondary body ink (72% alpha).
    pub(crate) ink_70: Hsla,
    /// Muted metadata ink (58% alpha).
    pub(crate) ink_55: Hsla,
    /// Quiet hairline / tick ink (40% alpha).
    pub(crate) ink_40: Hsla,
    /// Crisp 1px border hairline.
    pub(crate) line: Hsla,
    /// Primary accent fill & focus ring.
    pub(crate) accent: Hsla,
    /// Soft translucent wash of `accent`.
    pub(crate) accent_soft: Hsla,
    /// High-contrast text placed on `accent`.
    pub(crate) on_accent: Hsla,
    /// Destructive / P1 urgent accent.
    pub(crate) danger: Hsla,
    /// Soft wash of `danger`.
    pub(crate) danger_soft: Hsla,
    /// Completed / on-track accent.
    pub(crate) success: Hsla,
    /// Soft wash of `success`.
    pub(crate) success_soft: Hsla,
    /// Narrow far-left icon rail surface (`v2` 3-tier shell).
    pub(crate) rail: Hsla,
    /// Deep contrast anchor surface for the Hero Live Tracker & Dark KPI strips.
    pub(crate) hero_bg: Hsla,
    /// Subtle elevated control surface inside dark Hero cards.
    pub(crate) hero_surface: Hsla,
    /// High-contrast primary foreground ink on `hero_bg`.
    pub(crate) hero_ink: Hsla,
    /// Muted metadata ink on `hero_bg`.
    pub(crate) hero_ink_70: Hsla,
    /// Crisp hairline divider on `hero_bg`.
    pub(crate) hero_line: Hsla,
    /// Secondary vibrant highlight (Weekly Goal arc, active matrix column, workflow pills).
    pub(crate) highlight: Hsla,
    /// Soft translucent wash of `highlight`.
    pub(crate) highlight_soft: Hsla,
    /// Braun/Rung international vermilion for 60-tick active sweep, step cues, and live "Now" indicator.
    pub(crate) rung_vermilion: Hsla,
    /// Soft translucent wash of `rung_vermilion`.
    pub(crate) rung_vermilion_soft: Hsla,
}

impl ThemePalette {
    fn from_spec(spec: PaletteSpec) -> Self {
        let is_dark = spec.tone == ThemeTone::Dark;
        let soft_alpha = if is_dark { 0.18 } else { 0.12 };
        let line_alpha = if is_dark { 0.13 } else { 0.10 };
        let hero_bg_hex = if is_dark { 0x0F0D14 } else { 0x161120 };
        let hero_surface_hex = if is_dark { 0x1E1929 } else { 0x261B38 };
        let highlight_hex = if is_dark { 0xE056C4 } else { 0xC837AB };
        let vermilion_hex = if is_dark { 0xFF4D30 } else { 0xFF3B1D };
        Self {
            paper: rgb(spec.paper).to_hsla(),
            card: rgb(spec.card).to_hsla(),
            well: rgb(spec.well).to_hsla(),
            ink: rgb(spec.ink).to_hsla(),
            ink_70: rgb_alpha(spec.ink, 0.72).to_hsla(),
            ink_55: rgb_alpha(spec.ink, 0.58).to_hsla(),
            ink_40: rgb_alpha(spec.ink, 0.40).to_hsla(),
            line: rgb_alpha(spec.ink, line_alpha).to_hsla(),
            accent: rgb(spec.accent).to_hsla(),
            accent_soft: rgb_alpha(spec.accent, soft_alpha).to_hsla(),
            on_accent: rgb(spec.on_accent).to_hsla(),
            danger: rgb(spec.danger).to_hsla(),
            danger_soft: rgb_alpha(spec.danger, soft_alpha).to_hsla(),
            success: rgb(spec.success).to_hsla(),
            success_soft: rgb_alpha(spec.success, soft_alpha).to_hsla(),
            rail: if is_dark {
                rgb(0x101113).to_hsla()
            } else {
                rgb(spec.well).to_hsla()
            },
            hero_bg: rgb(hero_bg_hex).to_hsla(),
            hero_surface: rgb(hero_surface_hex).to_hsla(),
            hero_ink: rgb(0xF8F8FB).to_hsla(),
            hero_ink_70: rgb_alpha(0xF8F8FB, 0.72).to_hsla(),
            hero_line: rgb_alpha(0xFFFFFF, 0.14).to_hsla(),
            highlight: rgb(highlight_hex).to_hsla(),
            highlight_soft: rgb_alpha(highlight_hex, if is_dark { 0.20 } else { 0.13 }).to_hsla(),
            rung_vermilion: rgb(vermilion_hex).to_hsla(),
            rung_vermilion_soft: rgb_alpha(vermilion_hex, if is_dark { 0.18 } else { 0.12 })
                .to_hsla(),
        }
    }
}

/// Converts a `0xRRGGBB` hex literal plus `0.0..=1.0` alpha into [`Rgba`].
#[must_use]
pub(crate) const fn rgb_alpha(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    rgba((hex << 8) | a)
}

/// Standardized corner radii (`DESIGN.md` §3).
pub(crate) mod radius {
    /// Cards and primary panels (`16 px`).
    pub(crate) const CARD: f32 = 16.0;
    /// Inset wells and tracks (`12 px`).
    pub(crate) const WELL: f32 = 12.0;
    /// Controls, buttons, and chips (`10 px`).
    pub(crate) const CONTROL: f32 = 10.0;
    /// Pill badges (`999 px`).
    pub(crate) const PILL: f32 = 999.0;
}
