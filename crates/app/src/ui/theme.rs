//! Exact v3 10-theme tactile palette and 6-tone project color system.
//!
//! Matches the Ecclesia Time Planner v3 visual specification 1:1 across
//! light and dark surfaces, typography inks, project wash/deep accents,
//! and World Atlas map colors.

use nsh_core::element::{Hsla, Rgba, rgb, rgba};
use serde::{Deserialize, Serialize};

/// Ten built-in v3 themes in selector order (4 light, 6 dark).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum ThemeId {
    /// Warm paper light theme (default).
    #[default]
    Paper,
    /// Cool snow light theme.
    Snow,
    /// Soft rose dawn light theme.
    Dawn,
    /// Warm obsidian ink dark theme.
    Ink,
    /// Cool Nordic slate dark theme.
    Nord,
    /// Warm amber forge dark theme.
    Forge,
    /// Violet charcoal Dracula dark theme.
    Dracula,
    /// Deep teal Material dark theme.
    Material,
    /// Crisp pure-white Quiet Light theme.
    QuietLight,
    /// Deep charcoal Quiet Dark theme.
    QuietDark,
}

impl ThemeId {
    /// Returns all ten themes in v3 Settings grid order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 10] {
        [
            Self::Paper,
            Self::Snow,
            Self::Dawn,
            Self::Ink,
            Self::Nord,
            Self::Forge,
            Self::Dracula,
            Self::Material,
            Self::QuietLight,
            Self::QuietDark,
        ]
    }

    /// Returns the display label shown in Settings and accessibility labels.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Paper => "Paper",
            Self::Snow => "Snow",
            Self::Dawn => "Dawn",
            Self::Ink => "Ink",
            Self::Nord => "Nord",
            Self::Forge => "Forge",
            Self::Dracula => "Dracula",
            Self::Material => "Material",
            Self::QuietLight => "Quiet Light",
            Self::QuietDark => "Quiet Dark",
        }
    }

    /// Returns `true` for dark themes (`Ink`, `Nord`, `Forge`, `Dracula`, `Material`, `QuietDark`).
    #[must_use]
    pub(crate) const fn is_dark(self) -> bool {
        matches!(
            self,
            Self::Ink | Self::Nord | Self::Forge | Self::Dracula | Self::Material | Self::QuietDark
        )
    }

    /// Returns the symmetric opposite light/dark theme for the sidebar appearance toggle.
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

    /// Returns the `(background, accent)` dual-tone swatch colors for Settings theme chips.
    #[must_use]
    pub(crate) fn swatch(self) -> (Hsla, Hsla) {
        let (a, b) = match self {
            Self::Paper => (0xFFF9F1, 0xCB4E29),
            Self::Snow => (0xEDF3FF, 0x3465A4),
            Self::Dawn => (0xFFF2EE, 0x993E66),
            Self::Ink => (0x171916, 0xFF956D),
            Self::Nord => (0x242C39, 0x93E0EF),
            Self::Forge => (0x201E1B, 0xF0C157),
            Self::Dracula => (0x212132, 0xE6AFFF),
            Self::Material => (0x152123, 0x88E1CD),
            Self::QuietLight => (0xFFFFFF, 0x365BCE),
            Self::QuietDark => (0x101118, 0x97B5FF),
        };
        (rgb(a).to_hsla(), rgb(b).to_hsla())
    }

    /// Resolves the raw hex tokens for this theme.
    #[must_use]
    const fn spec(self) -> ThemeSpec {
        const LIGHT_BASE: ThemeSpec = ThemeSpec {
            is_dark: false,
            base: 0xFCFCFA,
            panel: 0xFFFFFF,
            rail: 0xF5F5F1,
            well: 0xF3F3EF,
            ink: 0x20241F,
            text: 0x434741,
            muted: 0x686C65,
            subtle: 0x757971,
            line: 0xE7E7E1,
            accent: 0xCC4928,
            on: 0xFFFFFF,
            tint: 0xFBE8DE,
            soft: 0xEDECE6,
            danger: 0xB03222,
            green: 0x247556,
            green_fill: 0x247556,
            on_green: 0xFFFFFF,
            ocean: 0xE6F1F2,
            land: 0xB4CDBF,
            coast: 0xF6F9F6,
            grid: 0x6C9E9B,
            night: 0x233E68,
        };
        const DARK_BASE: ThemeSpec = ThemeSpec {
            is_dark: true,
            base: 0x171916,
            panel: 0x232623,
            rail: 0x1E201E,
            well: 0x30332F,
            ink: 0xF6F4EB,
            text: 0xE8E6E0,
            muted: 0xB8BDB3,
            subtle: 0xAFAEA6,
            line: 0x393B37,
            accent: 0xFF956D,
            on: 0x21140E,
            tint: 0x493427,
            soft: 0x363832,
            danger: 0xFF9585,
            green: 0x93E6B2,
            green_fill: 0x26825C,
            on_green: 0xFFFFFF,
            ocean: 0x263642,
            land: 0x53766F,
            coast: 0x95AFA7,
            grid: 0x98C4BE,
            night: 0x060B1E,
        };

        match self {
            Self::Paper => LIGHT_BASE,
            Self::Snow => ThemeSpec {
                base: 0xF1F5FA,
                rail: 0xE6EDF6,
                line: 0xDBE3ED,
                ink: 0x172F45,
                text: 0x374E66,
                accent: 0x3465A4,
                tint: 0xD2E5FC,
                well: 0xE8EDF6,
                ..LIGHT_BASE
            },
            Self::Dawn => ThemeSpec {
                base: 0xFFF7F2,
                rail: 0xF9EEE7,
                panel: 0xFFFDFC,
                accent: 0x993E66,
                tint: 0xF5DCE6,
                well: 0xFAE8ED,
                ink: 0x473946,
                ..LIGHT_BASE
            },
            Self::QuietLight => ThemeSpec {
                base: 0xFFFFFF,
                rail: 0xF6F7FA,
                accent: 0x365BCE,
                tint: 0xE6EBFF,
                well: 0xF6F7FA,
                ..LIGHT_BASE
            },
            Self::Ink => DARK_BASE,
            Self::Nord => ThemeSpec {
                base: 0x242C39,
                panel: 0x303A4A,
                rail: 0x293140,
                well: 0x3A4657,
                accent: 0x93E0EF,
                line: 0x475567,
                tint: 0x304E60,
                ..DARK_BASE
            },
            Self::Forge => ThemeSpec {
                base: 0x201E1B,
                panel: 0x353029,
                rail: 0x292722,
                well: 0x464035,
                accent: 0xF0C157,
                line: 0x4C453B,
                tint: 0x483916,
                ..DARK_BASE
            },
            Self::Dracula => ThemeSpec {
                base: 0x212132,
                panel: 0x303044,
                rail: 0x282839,
                well: 0x3E3E53,
                accent: 0xE6AFFF,
                line: 0x474862,
                tint: 0x453352,
                ..DARK_BASE
            },
            Self::Material => ThemeSpec {
                base: 0x152123,
                panel: 0x213033,
                rail: 0x19292D,
                well: 0x2C4145,
                accent: 0x88E1CD,
                line: 0x354B51,
                tint: 0x264E47,
                ..DARK_BASE
            },
            Self::QuietDark => ThemeSpec {
                base: 0x101118,
                panel: 0x1B1C24,
                rail: 0x171820,
                well: 0x272933,
                accent: 0x97B5FF,
                line: 0x323545,
                tint: 0x233354,
                ..DARK_BASE
            },
        }
    }

    /// Resolves the full semantic [`ThemePalette`] for this theme.
    #[must_use]
    pub(crate) fn palette(self) -> ThemePalette {
        let s = self.spec();
        ThemePalette {
            is_dark: s.is_dark,
            panel_hex: s.panel,
            base: rgb(s.base).to_hsla(),
            panel: rgb(s.panel).to_hsla(),
            rail: rgb(s.rail).to_hsla(),
            well: rgb(s.well).to_hsla(),
            ink: rgb(s.ink).to_hsla(),
            text: rgb(s.text).to_hsla(),
            muted: rgb(s.muted).to_hsla(),
            subtle: rgb(s.subtle).to_hsla(),
            line: rgb(s.line).to_hsla(),
            accent: rgb(s.accent).to_hsla(),
            accent_hover: rgb(mix_hex(s.accent, 0x161212, 0.90)).to_hsla(),
            on: rgb(s.on).to_hsla(),
            tint: rgb(s.tint).to_hsla(),
            soft: rgb(s.soft).to_hsla(),
            danger: rgb(s.danger).to_hsla(),
            green: rgb(s.green).to_hsla(),
            green_fill: rgb(s.green_fill).to_hsla(),
            on_green: rgb(s.on_green).to_hsla(),
            box_border: rgb(mix_hex(s.muted, s.line, 0.55)).to_hsla(),
            green_soft: rgb(mix_hex(
                s.green_fill,
                s.panel,
                if s.is_dark { 0.28 } else { 0.18 },
            ))
            .to_hsla(),
            green_soft_border: rgb(mix_hex(
                s.green_fill,
                s.panel,
                if s.is_dark { 0.52 } else { 0.48 },
            ))
            .to_hsla(),
            ocean: rgb(s.ocean).to_hsla(),
            land: rgb(s.land).to_hsla(),
            coast: rgb(s.coast).to_hsla(),
            grid: rgb(s.grid).to_hsla(),
            night: rgb(s.night).to_hsla(),
            dark_btn_bg: rgb(0x192D24).to_hsla(),
            dark_btn_hover: rgb(0x0D201A).to_hsla(),
            dark_btn_on: rgb(0xFFFFFF).to_hsla(),
            scene_end_bg: rgb(0xFFF4DC).to_hsla(),
            scene_end_ink: rgb(0x33291E).to_hsla(),
        }
    }

    /// Returns the `nsh-ui` appearance polarity (`Light` or `Dark`) matching this theme.
    #[must_use]
    pub(crate) const fn nsh_ui_appearance(self) -> nsh_ui::ThemeAppearance {
        if self.is_dark() {
            nsh_ui::ThemeAppearance::Dark
        } else {
            nsh_ui::ThemeAppearance::Light
        }
    }

    /// Maps this Ecclesia v3 theme's semantic colors, spacing, radii, and motion
    /// into [`nsh_ui::ScopeTokens`] so all `nsh-ui` components follow the active theme.
    #[must_use]
    pub(crate) fn nsh_ui_scope_tokens(self) -> nsh_ui::ScopeTokens {
        let s = self.spec();
        let hex = |c: u32| format!("#{:06X}", c & 0x00FF_FFFF);
        let accent_hover = mix_hex(s.accent, 0x161212, 0.90);
        nsh_ui::ScopeTokens::new()
            .set("background", hex(s.base))
            .set("foreground", hex(s.ink))
            .set("card", hex(s.panel))
            .set("card-foreground", hex(s.ink))
            .set("popover", hex(s.panel))
            .set("popover-foreground", hex(s.ink))
            .set("primary", hex(s.accent))
            .set("primary-foreground", hex(s.on))
            .set("secondary", hex(s.well))
            .set("secondary-foreground", hex(s.text))
            .set("muted", hex(s.well))
            .set("muted-foreground", hex(s.muted))
            .set("accent", hex(s.soft))
            .set("accent-foreground", hex(s.ink))
            .set("destructive", hex(s.danger))
            .set("destructive-foreground", hex(s.on))
            .set("border", hex(s.line))
            .set("input", hex(s.line))
            .set("ring", hex(s.accent))
            .set("sidebar", hex(s.rail))
            .set("sidebar-foreground", hex(s.text))
            .set("sidebar-primary", hex(s.accent))
            .set("sidebar-primary-foreground", hex(s.on))
            .set("sidebar-accent", hex(s.tint))
            .set("sidebar-accent-foreground", hex(s.accent))
            .set("sidebar-border", hex(s.line))
            .set("sidebar-ring", hex(s.accent))
            .set("button-default-hover", hex(accent_hover))
            .set("radius", "10px")
            .set("spacing", "4px")
            .set("control-height", "36px")
            .set("text-control", "13.5px")
            .set("duration", 150)
    }
}

#[derive(Debug, Clone, Copy)]
struct ThemeSpec {
    is_dark: bool,
    base: u32,
    panel: u32,
    rail: u32,
    well: u32,
    ink: u32,
    text: u32,
    muted: u32,
    subtle: u32,
    line: u32,
    accent: u32,
    on: u32,
    tint: u32,
    soft: u32,
    danger: u32,
    green: u32,
    green_fill: u32,
    on_green: u32,
    ocean: u32,
    land: u32,
    coast: u32,
    grid: u32,
    night: u32,
}

/// Complete resolved v3 color tokens for the active theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ThemePalette {
    /// Whether this theme is a dark palette.
    pub(crate) is_dark: bool,
    /// Raw RGB hex of `panel` (used for dark-mode project wash mixing).
    pub(crate) panel_hex: u32,
    /// Primary canvas background (`--base`).
    pub(crate) base: Hsla,
    /// Card and modal surface (`--panel`).
    pub(crate) panel: Hsla,
    /// Sidebar rail surface (`--rail`).
    pub(crate) rail: Hsla,
    /// Recessed control / segment well (`--well`).
    pub(crate) well: Hsla,
    /// Strongest foreground ink (`--ink`).
    pub(crate) ink: Hsla,
    /// Primary body text (`--text`).
    pub(crate) text: Hsla,
    /// Secondary metadata ink (`--muted`).
    pub(crate) muted: Hsla,
    /// Quiet tertiary label ink (`--subtle`).
    pub(crate) subtle: Hsla,
    /// Crisp 1px hairline border (`--line`).
    pub(crate) line: Hsla,
    /// Primary accent fill (`--accent`).
    pub(crate) accent: Hsla,
    /// Accent hover fill (`color-mix(accent 90%, #161212)`).
    pub(crate) accent_hover: Hsla,
    /// Foreground text rendered on `accent` (`--on`).
    pub(crate) on: Hsla,
    /// Soft accent wash (`--tint`).
    pub(crate) tint: Hsla,
    /// Quiet hover wash (`--soft`).
    pub(crate) soft: Hsla,
    /// Destructive / warning ink (`--danger`).
    pub(crate) danger: Hsla,
    /// Active tracker / completion green text & status indicator (`--green`).
    pub(crate) green: Hsla,
    /// High-contrast filled green badge / checkbox background (`--green-fill`).
    pub(crate) green_fill: Hsla,
    /// High-contrast checkmark ink rendered on `green_fill` (`--on-green`).
    pub(crate) on_green: Hsla,
    /// Crisp thick-edge border for empty habit boxes (`--box-border`).
    pub(crate) box_border: Hsla,
    /// Soft green tile background for unticked `SoftGreen` habit boxes.
    pub(crate) green_soft: Hsla,
    /// Soft green border for unticked `SoftGreen` habit boxes.
    pub(crate) green_soft_border: Hsla,
    /// World Atlas ocean fill (`--ocean`).
    pub(crate) ocean: Hsla,
    /// World Atlas landmass fill (`--land`).
    pub(crate) land: Hsla,
    /// World Atlas coastline stroke (`--coast`).
    pub(crate) coast: Hsla,
    /// World Atlas graticule line (`--grid`).
    pub(crate) grid: Hsla,
    /// World Atlas solar night terminator shadow (`--night`).
    pub(crate) night: Hsla,
    /// Focus Scene Card dark pill button background (`#192d24`).
    pub(crate) dark_btn_bg: Hsla,
    /// Focus Scene Card dark pill button hover background (`#0d201a`).
    pub(crate) dark_btn_hover: Hsla,
    /// Focus Scene Card dark pill button text (`#ffffff`).
    pub(crate) dark_btn_on: Hsla,
    /// Focus Scene Card circular end button background (`#fff4dc`).
    pub(crate) scene_end_bg: Hsla,
    /// Focus Scene Card circular end button ink (`#33291e`).
    pub(crate) scene_end_ink: Hsla,
}

/// Semantic project, habit & reminder color families plus arbitrary custom RGB hex colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum ProjectTone {
    /// Iris violet (`#795bc0`).
    #[default]
    Iris,
    /// Sea green (`#409776`).
    Sea,
    /// Sky blue (`#448aca`).
    Sky,
    /// Terracotta clay (`#d87845`).
    Clay,
    /// Warm gold (`#c29528`).
    Gold,
    /// Dusty rose (`#c05879`).
    Rose,
    /// User-defined 24-bit RGB hex color (`0xRRGGBB`).
    Custom(u32),
}

/// Parses a `#RRGGBB`, `RRGGBB`, `#RGB`, or `RGB` hex color string into `0xRRGGBB`.
#[must_use]
pub(crate) fn parse_hex_color(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok().map(|v| v & 0x00FF_FFFF),
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            let r = (v >> 8) & 0xF;
            let g = (v >> 4) & 0xF;
            let b = v & 0xF;
            Some(((r * 17) << 16) | ((g * 17) << 8) | (b * 17))
        }
        _ => None,
    }
}

/// Formats a `0xRRGGBB` value as uppercase `#RRGGBB`.
#[must_use]
pub(crate) fn format_hex_color(hex: u32) -> String {
    format!("#{:06X}", hex & 0x00FF_FFFF)
}

/// WCAG 2.1 relative luminance (`0.0..=1.0`) for a `0xRRGGBB` sRGB color.
#[must_use]
fn relative_luminance(hex: u32) -> f64 {
    let chan = |shift: u32| {
        let s = f64::from((hex >> shift) & 0xFF) / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * chan(16) + 0.7152 * chan(8) + 0.0722 * chan(0)
}

impl ProjectTone {
    /// Returns all six preset tones in display order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 6] {
        [
            Self::Iris,
            Self::Sea,
            Self::Clay,
            Self::Sky,
            Self::Gold,
            Self::Rose,
        ]
    }

    /// Returns `true` when this tone is a user-defined [`Self::Custom`] color.
    #[must_use]
    pub(crate) const fn is_custom(self) -> bool {
        matches!(self, Self::Custom(_))
    }

    /// Returns the display label for selectors.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Iris => "Iris",
            Self::Sea => "Sea",
            Self::Sky => "Sky",
            Self::Clay => "Clay",
            Self::Gold => "Gold",
            Self::Rose => "Rose",
            Self::Custom(_) => "Custom",
        }
    }

    /// Raw RGB hex of `--tone`.
    #[must_use]
    pub(crate) const fn tone_hex(self) -> u32 {
        match self {
            Self::Iris => 0x795BC0,
            Self::Sea => 0x409776,
            Self::Sky => 0x448ACA,
            Self::Clay => 0xD87845,
            Self::Gold => 0xC29528,
            Self::Rose => 0xC05879,
            Self::Custom(hex) => hex & 0x00FF_FFFF,
        }
    }

    /// Raw RGB hex of light-mode `--wash`.
    #[must_use]
    const fn wash_light_hex(self) -> u32 {
        match self {
            Self::Iris => 0xF0EBFC,
            Self::Sea => 0xE5F3EA,
            Self::Sky => 0xE7F2FC,
            Self::Clay => 0xFFECDF,
            Self::Gold => 0xFFF4CF,
            Self::Rose => 0xFFECF3,
            Self::Custom(hex) => mix_hex(hex & 0x00FF_FFFF, 0xFFFFFF, 0.14),
        }
    }

    /// Raw RGB hex of light-mode `--deep`.
    #[must_use]
    const fn deep_light_hex(self) -> u32 {
        match self {
            Self::Iris => 0x6447A2,
            Self::Sea => 0x216D55,
            Self::Sky => 0x2E6A9E,
            Self::Clay => 0xA74924,
            Self::Gold => 0x875F11,
            Self::Rose => 0x943454,
            Self::Custom(hex) => mix_hex(hex & 0x00FF_FFFF, 0x000000, 0.72),
        }
    }

    /// Primary dot / icon / border tone (`--tone`).
    #[must_use]
    pub(crate) fn tone(self) -> Hsla {
        rgb(self.tone_hex()).to_hsla()
    }

    /// Soft card / pill wash mixed against the active theme's exact `panel` surface.
    #[must_use]
    pub(crate) fn wash_for(self, palette: &ThemePalette) -> Hsla {
        if palette.is_dark {
            rgb(mix_hex(self.tone_hex(), palette.panel_hex, 0.21)).to_hsla()
        } else {
            rgb(self.wash_light_hex()).to_hsla()
        }
    }

    /// High-contrast accent ink rendered on `wash` (`--deep`), adapting for dark themes.
    #[must_use]
    pub(crate) fn deep(self, dark: bool) -> Hsla {
        if dark {
            rgb(mix_hex(self.tone_hex(), 0xFFFFFF, 0.48)).to_hsla()
        } else {
            rgb(self.deep_light_hex()).to_hsla()
        }
    }

    /// High-contrast accent ink for the active [`ThemePalette`].
    #[must_use]
    pub(crate) fn deep_for(self, palette: &ThemePalette) -> Hsla {
        self.deep(palette.is_dark)
    }

    /// High-contrast solid badge fill for ticked habit boxes (`>= 4.5:1` with `#FFFFFF` for presets).
    #[must_use]
    const fn habit_fill_hex(self, is_dark: bool) -> u32 {
        match self {
            Self::Iris => 0x6B4EB5,
            Self::Sea => {
                if is_dark {
                    0x26825C
                } else {
                    0x247556
                }
            }
            Self::Sky => 0x2A6FA8,
            Self::Clay => 0xB85124,
            Self::Gold => 0x966C0E,
            Self::Rose => 0xA63B60,
            Self::Custom(hex) => hex & 0x00FF_FFFF,
        }
    }

    /// High-contrast filled habit badge background.
    #[must_use]
    pub(crate) fn habit_fill(self, is_dark: bool) -> Hsla {
        rgb(self.habit_fill_hex(is_dark)).to_hsla()
    }

    /// Automatically chooses crisp white or dark ink over [`Self::habit_fill`] so custom light
    /// colors (like bright yellow or cyan) keep high-contrast tickmarks and counters.
    #[must_use]
    pub(crate) fn habit_on_fill(self, is_dark: bool) -> Hsla {
        let luma = relative_luminance(self.habit_fill_hex(is_dark));
        if luma > 0.36 {
            rgb(0x171916).to_hsla()
        } else {
            rgb(0xFFFFFF).to_hsla()
        }
    }

    /// Soft tinted unticked tile fill for a habit using its own [`ProjectTone`].
    #[must_use]
    pub(crate) fn habit_soft(self, palette: &ThemePalette) -> Hsla {
        let weight = if palette.is_dark { 0.28 } else { 0.17 };
        rgb(mix_hex(
            self.habit_fill_hex(palette.is_dark),
            palette.panel_hex,
            weight,
        ))
        .to_hsla()
    }

    /// Crisp `2 px` tinted border for an unticked `SoftColor` habit tile.
    #[must_use]
    pub(crate) fn habit_soft_border(self, palette: &ThemePalette) -> Hsla {
        let weight = if palette.is_dark { 0.56 } else { 0.48 };
        rgb(mix_hex(
            self.habit_fill_hex(palette.is_dark),
            palette.panel_hex,
            weight,
        ))
        .to_hsla()
    }

    /// Subtle icon-box fill inside scheduled time blocks (`color-mix(tone 13%, wash)`).
    #[must_use]
    pub(crate) fn icon_box_for(self, palette: &ThemePalette) -> Hsla {
        let base_wash = if palette.is_dark {
            mix_hex(self.tone_hex(), palette.panel_hex, 0.21)
        } else {
            self.wash_light_hex()
        };
        rgb(mix_hex(self.tone_hex(), base_wash, 0.13)).to_hsla()
    }
}

/// Linear sRGB channel mix of `a` (weight `weight_a`) and `b` (`1 - weight_a`).
#[must_use]
pub(crate) const fn mix_hex(a: u32, b: u32, weight_a: f32) -> u32 {
    let wa = weight_a.clamp(0.0, 1.0);
    let wb = 1.0 - wa;
    let r = ((((a >> 16) & 0xFF) as f32) * wa + (((b >> 16) & 0xFF) as f32) * wb + 0.5) as u32;
    let g = ((((a >> 8) & 0xFF) as f32) * wa + (((b >> 8) & 0xFF) as f32) * wb + 0.5) as u32;
    let bl = (((a & 0xFF) as f32) * wa + ((b & 0xFF) as f32) * wb + 0.5) as u32;
    let r = if r > 255 { 255 } else { r };
    let g = if g > 255 { 255 } else { g };
    let bl = if bl > 255 { 255 } else { bl };
    (r << 16) | (g << 8) | bl
}

/// Converts a `0xRRGGBB` hex literal plus `0.0..=1.0` alpha into [`Rgba`].
#[must_use]
pub(crate) const fn rgb_alpha(hex: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    rgba((hex << 8) | a)
}

/// Standardized corner radii tokens.
pub(crate) mod radius {
    /// Panels and cards (`--round: 18px`).
    pub(crate) const PANEL: f32 = 18.0;
    /// Dialog modals (`20px`).
    pub(crate) const DIALOG: f32 = 20.0;
    /// Time blocks and inner cards (`13px`).
    pub(crate) const BLOCK: f32 = 13.0;
    /// Segment wells and bars (`11px`).
    pub(crate) const WELL: f32 = 11.0;
    /// Buttons and inputs (`10px`).
    pub(crate) const CONTROL: f32 = 10.0;
    /// Sidebar nav items (`9px`).
    pub(crate) const NAV: f32 = 9.0;
    /// Compact icon buttons and chips (`8px`).
    pub(crate) const CHIP: f32 = 8.0;
    /// Full pill / circle (`999px`).
    pub(crate) const PILL: f32 = 999.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_ten_themes_invert_light_dark_cleanly() {
        assert_eq!(ThemeId::default(), ThemeId::Paper);
        assert_eq!(ThemeId::all().len(), 10);
        for theme in ThemeId::all() {
            assert_ne!(
                theme.is_dark(),
                theme.toggled_counterpart().is_dark(),
                "{} toggled counterpart must invert light/dark",
                theme.label()
            );
            let p = theme.palette();
            assert_eq!(p.is_dark, theme.is_dark());
        }
    }

    #[test]
    fn project_tones_resolve_in_light_and_dark() {
        let light = ThemeId::Paper.palette();
        let dark = ThemeId::Ink.palette();
        for tone in ProjectTone::all() {
            assert_ne!(tone.wash_for(&light), tone.wash_for(&dark));
            assert_ne!(tone.deep_for(&light), tone.deep_for(&dark));
        }
    }

    #[test]
    fn custom_hex_color_parses_formats_and_auto_contrasts_ink() {
        assert_eq!(parse_hex_color("#00897B"), Some(0x00897B));
        assert_eq!(parse_hex_color("00897b"), Some(0x00897B));
        assert_eq!(parse_hex_color("#3af"), Some(0x33AAFF));
        assert_eq!(parse_hex_color("nope"), None);
        assert_eq!(format_hex_color(0x00897B), "#00897B");

        let dark_custom = ProjectTone::Custom(0x00897B);
        let light_custom = ProjectTone::Custom(0xF7DC6F);
        assert_eq!(dark_custom.habit_on_fill(false), rgb(0xFFFFFF).to_hsla());
        assert_eq!(light_custom.habit_on_fill(false), rgb(0x171916).to_hsla());
    }

    #[test]
    fn tickmark_green_fill_maintains_high_wcag_contrast_in_all_themes() {
        fn rel_luma(hex: u32) -> f64 {
            let chan = |shift: u32| {
                let s = f64::from((hex >> shift) & 0xFF) / 255.0;
                if s <= 0.03928 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * chan(16) + 0.7152 * chan(8) + 0.0722 * chan(0)
        }
        for theme in ThemeId::all() {
            let spec = theme.spec();
            let l1 = rel_luma(spec.on_green);
            let l2 = rel_luma(spec.green_fill);
            let ratio = (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05);
            assert!(
                ratio >= 4.5,
                "{} green_fill/on_green contrast ratio {ratio:.2} must be >= 4.5",
                theme.label()
            );
            for tone in ProjectTone::all() {
                let lf = rel_luma(tone.habit_fill_hex(spec.is_dark));
                let tr = (l1.max(lf) + 0.05) / (l1.min(lf) + 0.05);
                assert!(
                    tr >= 4.5,
                    "{} {:?} habit_fill contrast ratio {tr:.2} must be >= 4.5",
                    theme.label(),
                    tone
                );
            }
        }
    }
}
