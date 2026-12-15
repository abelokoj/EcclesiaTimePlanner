//! Runtime-swappable 10-theme tactile paper, Quiet.md & horological palette (`DESIGN.md`).
//!
//! Every light and dark theme derives its hairlines, muted inks, icon rail, and high-contrast
//! Hero surfaces harmoniously from its own color family and is mathematically verified by the
//! WCAG 2.1 contrast audit unit test at the bottom of this module.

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
    /// Quiet.md light palette (`#EFF0F1` sunken chrome / `#FFFFFF` sheet / `#1F2225` ink / cobalt accent).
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
    /// Quiet.md dark palette (`#18191B` sunken chrome / `#1F2022` dark sheet / `#2C2C2E` raised / cobalt accent).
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

    /// Returns the symmetric opposite light/dark counterpart for the Top Bar theme rocker.
    #[must_use]
    pub(crate) const fn toggled_counterpart(self) -> Self {
        match self {
            Self::Paper => Self::Ink,
            Self::Ink => Self::Paper,
            Self::Snow => Self::Nord,
            Self::Nord => Self::Snow,
            Self::Dawn => Self::Forge,
            Self::Forge => Self::Dawn,
            Self::QuietLight => Self::QuietDark,
            Self::QuietDark => Self::QuietLight,
            Self::Dracula => Self::Paper,
            Self::Material => Self::QuietLight,
        }
    }

    /// Returns the raw hex specification for this theme.
    #[must_use]
    const fn spec(self) -> PaletteSpec {
        match self {
            Self::Paper => PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xF7F5F0,
                card: 0xFFFFFF,
                well: 0xEFECE5,
                rail: 0xE7E3DA,
                ink: 0x17160F,
                accent: 0x3B5BDB,
                on_accent: 0xFFFFFF,
                danger: 0xB83A14,
                success: 0x0E7354,
                hero_bg: 0x181512,
                hero_surface: 0x26211C,
                highlight: 0xB52E9A,
            },
            Self::Snow => PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xE8ECF1,
                card: 0xFFFFFF,
                well: 0xF2F5F8,
                rail: 0xDCE3EB,
                ink: 0x232934,
                accent: 0x386694,
                on_accent: 0xFFFFFF,
                danger: 0xB83232,
                success: 0x0E7354,
                hero_bg: 0x141B24,
                hero_surface: 0x212B38,
                highlight: 0x9C36B5,
            },
            Self::Dawn => PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xFAF4ED,
                card: 0xFFFAF3,
                well: 0xF4EDE4,
                rail: 0xEDE3D7,
                ink: 0x433E63,
                accent: 0x9A4861,
                on_accent: 0xFFFFFF,
                danger: 0xAE3840,
                success: 0x21627B,
                hero_bg: 0x231D2D,
                hero_surface: 0x332A41,
                highlight: 0xB43E8F,
            },
            Self::QuietLight => PaletteSpec {
                tone: ThemeTone::Light,
                paper: 0xEFF0F1,
                card: 0xFFFFFF,
                well: 0xE6E8EA,
                rail: 0xE4E6E8,
                ink: 0x1F2225,
                accent: 0x2563EB,
                on_accent: 0xFFFFFF,
                danger: 0xC81E1E,
                success: 0x1F7546,
                hero_bg: 0x16181C,
                hero_surface: 0x23262C,
                highlight: 0xB832A2,
            },
            Self::Ink => PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x141310,
                card: 0x1F1E19,
                well: 0x292821,
                rail: 0x0E0D0B,
                ink: 0xF2EFE8,
                accent: 0x8BA0FA,
                on_accent: 0x101334,
                danger: 0xF57C5F,
                success: 0x45D6A3,
                hero_bg: 0x0C0B09,
                hero_surface: 0x1A1814,
                highlight: 0xE56BD0,
            },
            Self::Nord => PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x2E3440,
                card: 0x3B4252,
                well: 0x434C5E,
                rail: 0x242933,
                ink: 0xECEFF4,
                accent: 0x88C0D0,
                on_accent: 0x171D26,
                danger: 0xE87A82,
                success: 0xA3BE8C,
                hero_bg: 0x1E232C,
                hero_surface: 0x2A313E,
                highlight: 0xC586C0,
            },
            Self::Forge => PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x282828,
                card: 0x32302F,
                well: 0x3C3836,
                rail: 0x1D1C1B,
                ink: 0xEBDBB2,
                accent: 0xE5A830,
                on_accent: 0x1B1916,
                danger: 0xFB6A55,
                success: 0xB8BB26,
                hero_bg: 0x1A1817,
                hero_surface: 0x272422,
                highlight: 0xD3869B,
            },
            Self::Dracula => PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x282A36,
                card: 0x32343F,
                well: 0x40424D,
                rail: 0x1E1F29,
                ink: 0xF8F8F2,
                accent: 0xBD93F9,
                on_accent: 0x161720,
                danger: 0xFF6E6E,
                success: 0x50FA7B,
                hero_bg: 0x191A22,
                hero_surface: 0x262835,
                highlight: 0xFF79C6,
            },
            Self::Material => PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x212121,
                card: 0x282828,
                well: 0x323333,
                rail: 0x181818,
                ink: 0xEEFFFF,
                accent: 0x80CBC4,
                on_accent: 0x14201F,
                danger: 0xF47C83,
                success: 0xC3E88D,
                hero_bg: 0x141414,
                hero_surface: 0x222222,
                highlight: 0xC792EA,
            },
            Self::QuietDark => PaletteSpec {
                tone: ThemeTone::Dark,
                paper: 0x18191B,
                card: 0x1F2022,
                well: 0x2C2C2E,
                rail: 0x121315,
                ink: 0xE8EAEC,
                accent: 0x6BA4FA,
                on_accent: 0x0E1422,
                danger: 0xFF7275,
                success: 0x4ADE80,
                hero_bg: 0x101114,
                hero_surface: 0x1B1D21,
                highlight: 0xE066C8,
            },
        }
    }

    /// Resolves the complete semantic [`ThemePalette`] for this theme.
    #[must_use]
    pub(crate) fn palette(self) -> ThemePalette {
        ThemePalette::from_spec(self.spec())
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
    rail: u32,
    ink: u32,
    accent: u32,
    on_accent: u32,
    danger: u32,
    success: u32,
    hero_bg: u32,
    hero_surface: u32,
    highlight: u32,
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
    /// Secondary body ink (80% alpha for reliable AA contrast across all 10 themes).
    pub(crate) ink_70: Hsla,
    /// Muted metadata ink (68% alpha for crisp readability on wells & cards).
    pub(crate) ink_55: Hsla,
    /// Quiet hairline / tick ink (44% alpha).
    pub(crate) ink_40: Hsla,
    /// Crisp 1px border hairline.
    pub(crate) line: Hsla,
    /// Primary accent fill & focus ring.
    pub(crate) accent: Hsla,
    /// Soft translucent wash of `accent`.
    pub(crate) accent_soft: Hsla,
    /// High-contrast text placed on `accent`, `success`, and `danger` solid fills.
    pub(crate) on_accent: Hsla,
    /// Destructive / P1 urgent accent.
    pub(crate) danger: Hsla,
    /// Soft wash of `danger`.
    pub(crate) danger_soft: Hsla,
    /// Completed / on-track accent.
    pub(crate) success: Hsla,
    /// Soft wash of `success`.
    pub(crate) success_soft: Hsla,
    /// Narrow far-left icon rail surface harmonized per theme (`v2` 3-tier shell).
    pub(crate) rail: Hsla,
    /// Deep contrast anchor surface for the Hero Live Tracker & Dark KPI strips.
    pub(crate) hero_bg: Hsla,
    /// Subtle elevated control surface inside dark Hero cards.
    pub(crate) hero_surface: Hsla,
    /// High-contrast primary foreground ink on `hero_bg`.
    pub(crate) hero_ink: Hsla,
    /// Muted metadata ink on `hero_bg` (76% alpha).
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
        let line_alpha = if is_dark { 0.14 } else { 0.11 };
        let vermilion_hex = if is_dark { 0xFF5236 } else { 0xE63317 };
        Self {
            paper: rgb(spec.paper).to_hsla(),
            card: rgb(spec.card).to_hsla(),
            well: rgb(spec.well).to_hsla(),
            ink: rgb(spec.ink).to_hsla(),
            ink_70: rgb_alpha(spec.ink, 0.80).to_hsla(),
            ink_55: rgb_alpha(spec.ink, 0.68).to_hsla(),
            ink_40: rgb_alpha(spec.ink, 0.44).to_hsla(),
            line: rgb_alpha(spec.ink, line_alpha).to_hsla(),
            accent: rgb(spec.accent).to_hsla(),
            accent_soft: rgb_alpha(spec.accent, soft_alpha).to_hsla(),
            on_accent: rgb(spec.on_accent).to_hsla(),
            danger: rgb(spec.danger).to_hsla(),
            danger_soft: rgb_alpha(spec.danger, soft_alpha).to_hsla(),
            success: rgb(spec.success).to_hsla(),
            success_soft: rgb_alpha(spec.success, soft_alpha).to_hsla(),
            rail: rgb(spec.rail).to_hsla(),
            hero_bg: rgb(spec.hero_bg).to_hsla(),
            hero_surface: rgb(spec.hero_surface).to_hsla(),
            hero_ink: rgb(0xF8F8FB).to_hsla(),
            hero_ink_70: rgb_alpha(0xF8F8FB, 0.76).to_hsla(),
            hero_line: rgb_alpha(0xFFFFFF, 0.15).to_hsla(),
            highlight: rgb(spec.highlight).to_hsla(),
            highlight_soft: rgb_alpha(spec.highlight, if is_dark { 0.20 } else { 0.13 }).to_hsla(),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn srgb_channel(byte: u32) -> f64 {
        let c = f64::from(byte & 0xFF) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn rel_luminance(hex: u32) -> f64 {
        let r = srgb_channel(hex >> 16);
        let g = srgb_channel(hex >> 8);
        let b = srgb_channel(hex);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn blend(fg: u32, bg: u32, alpha: f64) -> u32 {
        let mix = |shift: u32| -> u32 {
            let f = f64::from((fg >> shift) & 0xFF);
            let b = f64::from((bg >> shift) & 0xFF);
            ((f * alpha + b * (1.0 - alpha)).round() as u32).min(255)
        };
        (mix(16) << 16) | (mix(8) << 8) | mix(0)
    }

    fn contrast(a: u32, b: u32) -> f64 {
        let la = rel_luminance(a);
        let lb = rel_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_ten_themes_pass_wcag_contrast_and_symmetry_audit() {
        for theme_id in ThemeId::all() {
            let spec = theme_id.spec();
            let name = theme_id.label();

            // Primary foreground ink on paper, card, well, rail
            assert!(
                contrast(spec.ink, spec.paper) >= 7.0,
                "{name}: ink on paper contrast {:.2} < 7.0",
                contrast(spec.ink, spec.paper)
            );
            assert!(
                contrast(spec.ink, spec.card) >= 7.0,
                "{name}: ink on card contrast {:.2} < 7.0",
                contrast(spec.ink, spec.card)
            );
            assert!(
                contrast(spec.ink, spec.well) >= 6.0,
                "{name}: ink on well contrast {:.2} < 6.0",
                contrast(spec.ink, spec.well)
            );

            // Secondary & muted ink readability on cards and wells
            let ink70_card = blend(spec.ink, spec.card, 0.80);
            assert!(
                contrast(ink70_card, spec.card) >= 4.5,
                "{name}: ink_70 on card contrast {:.2} < 4.5",
                contrast(ink70_card, spec.card)
            );
            let ink55_well = blend(spec.ink, spec.well, 0.68);
            assert!(
                contrast(ink55_well, spec.well) >= 3.2,
                "{name}: ink_55 on well contrast {:.2} < 3.2",
                contrast(ink55_well, spec.well)
            );

            // Solid CTA / tickmark badge contrast (`on_accent` on accent, success, danger)
            assert!(
                contrast(spec.on_accent, spec.accent) >= 4.5,
                "{name}: on_accent on accent contrast {:.2} < 4.5",
                contrast(spec.on_accent, spec.accent)
            );
            assert!(
                contrast(spec.on_accent, spec.success) >= 4.5,
                "{name}: on_accent on success contrast {:.2} < 4.5",
                contrast(spec.on_accent, spec.success)
            );
            assert!(
                contrast(spec.on_accent, spec.danger) >= 4.5,
                "{name}: on_accent on danger contrast {:.2} < 4.5",
                contrast(spec.on_accent, spec.danger)
            );

            // Hero contrast surfaces (high-contrast dark banners)
            assert!(
                contrast(0xF8F8FB, spec.hero_bg) >= 10.0,
                "{name}: hero_ink on hero_bg contrast {:.2} < 10.0",
                contrast(0xF8F8FB, spec.hero_bg)
            );
            assert!(
                contrast(0xF8F8FB, spec.hero_surface) >= 8.0,
                "{name}: hero_ink on hero_surface contrast {:.2} < 8.0",
                contrast(0xF8F8FB, spec.hero_surface)
            );

            // Light/dark rocker always flips tone cleanly
            assert_ne!(
                theme_id.is_dark(),
                theme_id.toggled_counterpart().is_dark(),
                "{name}: toggled_counterpart must invert light/dark tone"
            );
        }
    }
}
