//! User-selectable in-app icon switcher across Windows, macOS, Linux, iOS, and Android.
//!
//! Signed desktop binaries cannot be patched in place (modifying a macOS `.app`
//! breaks notarization; modifying a Windows `.exe` breaks Authenticode), so each
//! platform updates both live running surfaces and OS-level launcher metadata:
//!
//! - **Windows**: updates every live top-level window belonging to the current
//!   process via `WM_SETICON` (`ICON_SMALL` + `ICON_BIG`), writes the selected
//!   multi-size `.ico` to `%LOCALAPPDATA%\EcclesiaTimePlanner\icons\<slug>.ico`,
//!   and updates Start Menu, Desktop, and pinned Taskbar `.lnk` shortcuts
//!   targeting our executable via `IShellLinkW` + `SHChangeNotify`.
//! - **macOS**: updates the live Dock and `Cmd+Tab` icon immediately via
//!   `NSApplication.setApplicationIconImage:`, and applies a Finder / Spotlight
//!   custom icon to the `.app` bundle via `NSWorkspace.setIcon:forFile:options:`
//!   (outside the sealed `Contents/` tree, keeping code signatures intact).
//! - **Linux**: writes the chosen PNG into
//!   `~/.local/share/icons/hicolor/256x256/apps/` and creates/updates a managed
//!   per-user `.desktop` override in `~/.local/share/applications/` (removed
//!   cleanly when restoring the default icon), then refreshes desktop & icon caches.
//! - **iOS / Android**: exposes deterministic alternate-icon and activity-alias
//!   identifiers consumed by `platforms/{ios,android}/`.
//!
//! Only a fixed allowlist of 21 bundled [`AppIconId`] presets is accepted; no
//! caller-supplied path or untrusted image bytes ever cross the icon-switching boundary.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Visual grouping used by the Settings UI icon picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppIconGroup {
    /// Featured numbered and classic Ecclesia Time Planner editions (6 variants).
    EcclesiaEditions,
    /// Scenic illustrated background editions (3 variants).
    BackgroundEditions,
    /// Swiss horological chronometer dials (5 variants).
    Chronometer,
    /// Horological hourglass + background clock-hand editions (2 variants).
    Hourglass,
    /// Classic Gloss desktop icon editions (5 variants).
    ClassicGloss,
}

impl AppIconGroup {
    /// Human-readable group heading shown in the Settings UI icon picker.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::EcclesiaEditions => "Ecclesia Editions",
            Self::BackgroundEditions => "Background Editions",
            Self::Chronometer => "Chronometer",
            Self::Hourglass => "Hourglass",
            Self::ClassicGloss => "Classic Gloss",
        }
    }
}

/// The 21 bundled official app icon presets for Ecclesia Time Planner.
///
/// Default is [`AppIconId::WorldClockNumbered`]: the numbered World Clock
/// metallic squircle edition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum AppIconId {
    /// Default: Numbered World Clock dial in brushed metallic steel with meridian orbit.
    #[default]
    WorldClockNumbered = 0,
    /// Numbered Day Planner calendar (14) and navy analog dial on teal stitched leather.
    DayPlannerNumbered = 1,
    /// Numbered precision stopwatch timer with knurled orange crown and cobalt hands.
    TimerNumbered = 2,
    /// Classic golden hourglass with glowing amber sand on deep brushed teal.
    ClassicHourglass = 3,
    /// Classic twin-bell alarm clock on dark teal stitched leather.
    ClassicAlarmClock = 4,
    /// Classic retro 10:08 mechanical flip clock on warm bronze and slate metal.
    ClassicFlipClock = 5,
    /// Golden hourglass set against a twilight constellation starfield.
    ConstellationsHourglass = 6,
    /// Twin-bell alarm clock over a warm coral mountain sunrise horizon.
    SunriseAlarmClock = 7,
    /// Mechanical 10:08 flip clock on a lime checkered speedway backdrop.
    SpeedwayFlipClock = 8,
    /// Swiss Horological Chronometer (Warm Paper, Cobalt & Vermilion).
    PaperChronometer = 9,
    /// Exact same Swiss Chronometer geometry recolored in Obsidian Ink Dark.
    ObsidianChronometer = 10,
    /// Warm Paper Chronometer with inlaid cobalt/emerald schedule focus arcs.
    FocusArcChronometer = 11,
    /// Brushed machined titanium bezel with midnight-navy dial and gold hands.
    TitaniumNavyChronometer = 12,
    /// Warm dawn-sandstone ceramic bezel with forest-emerald hands & brass sweep.
    SandstoneEmeraldChronometer = 13,
    /// Forged charcoal-slate & antique-brass 12-notch dial with brass hourglass & hands.
    BrassVaultHourglass = 14,
    /// Midnight navy meridian orbit with realistic blown-glass hourglass & silver hands.
    MeridianHourglass = 15,
    /// Classic Gloss sky-blue wall calendar paired with a brushed desk clock.
    ClassicClockCalendar = 16,
    /// Classic Gloss pocket stopwatch with a blue-green focus wedge & orange sweep.
    ClassicFocusChronometer = 17,
    /// Classic Gloss brass hourglass paired with a green completion badge.
    ClassicHourglassCheck = 18,
    /// Classic Gloss globe on a brass meridian arc with a precision dial.
    ClassicWorldClock = 19,
    /// Classic Gloss brass sundial arch with a sunlit daylight arc tracker.
    ClassicSolarArch = 20,
}

/// All 21 bundled presets in display order.
pub const ALL_APP_ICONS: [AppIconId; 21] = [
    AppIconId::WorldClockNumbered,
    AppIconId::DayPlannerNumbered,
    AppIconId::TimerNumbered,
    AppIconId::ClassicHourglass,
    AppIconId::ClassicAlarmClock,
    AppIconId::ClassicFlipClock,
    AppIconId::ConstellationsHourglass,
    AppIconId::SunriseAlarmClock,
    AppIconId::SpeedwayFlipClock,
    AppIconId::PaperChronometer,
    AppIconId::ObsidianChronometer,
    AppIconId::FocusArcChronometer,
    AppIconId::TitaniumNavyChronometer,
    AppIconId::SandstoneEmeraldChronometer,
    AppIconId::BrassVaultHourglass,
    AppIconId::MeridianHourglass,
    AppIconId::ClassicClockCalendar,
    AppIconId::ClassicFocusChronometer,
    AppIconId::ClassicHourglassCheck,
    AppIconId::ClassicWorldClock,
    AppIconId::ClassicSolarArch,
];

impl AppIconId {
    /// Returns all 21 bundled icon presets in display order.
    #[must_use]
    pub const fn all() -> [Self; 21] {
        ALL_APP_ICONS
    }

    /// Parses an exact allowlisted icon slug, rejecting unknown strings and paths.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "world-clock-numbered" | "default" => Some(Self::WorldClockNumbered),
            "day-planner-numbered" => Some(Self::DayPlannerNumbered),
            "timer-numbered" => Some(Self::TimerNumbered),
            "classic-hourglass" => Some(Self::ClassicHourglass),
            "classic-alarm-clock" => Some(Self::ClassicAlarmClock),
            "classic-flip-clock" => Some(Self::ClassicFlipClock),
            "constellations-hourglass" => Some(Self::ConstellationsHourglass),
            "sunrise-alarm-clock" => Some(Self::SunriseAlarmClock),
            "speedway-flip-clock" => Some(Self::SpeedwayFlipClock),
            "paper-chronometer" => Some(Self::PaperChronometer),
            "obsidian-chronometer" => Some(Self::ObsidianChronometer),
            "focus-arc-chronometer" => Some(Self::FocusArcChronometer),
            "titanium-navy-chronometer" => Some(Self::TitaniumNavyChronometer),
            "sandstone-emerald-chronometer" => Some(Self::SandstoneEmeraldChronometer),
            "brass-vault-hourglass" => Some(Self::BrassVaultHourglass),
            "meridian-hourglass" => Some(Self::MeridianHourglass),
            "classic-clock-calendar" => Some(Self::ClassicClockCalendar),
            "classic-focus-chronometer" => Some(Self::ClassicFocusChronometer),
            "classic-hourglass-check" => Some(Self::ClassicHourglassCheck),
            "classic-world-clock" => Some(Self::ClassicWorldClock),
            "classic-solar-arch" => Some(Self::ClassicSolarArch),
            _ => None,
        }
    }

    /// Canonical filesystem-safe slug for persistence and icon filenames.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::WorldClockNumbered => "world-clock-numbered",
            Self::DayPlannerNumbered => "day-planner-numbered",
            Self::TimerNumbered => "timer-numbered",
            Self::ClassicHourglass => "classic-hourglass",
            Self::ClassicAlarmClock => "classic-alarm-clock",
            Self::ClassicFlipClock => "classic-flip-clock",
            Self::ConstellationsHourglass => "constellations-hourglass",
            Self::SunriseAlarmClock => "sunrise-alarm-clock",
            Self::SpeedwayFlipClock => "speedway-flip-clock",
            Self::PaperChronometer => "paper-chronometer",
            Self::ObsidianChronometer => "obsidian-chronometer",
            Self::FocusArcChronometer => "focus-arc-chronometer",
            Self::TitaniumNavyChronometer => "titanium-navy-chronometer",
            Self::SandstoneEmeraldChronometer => "sandstone-emerald-chronometer",
            Self::BrassVaultHourglass => "brass-vault-hourglass",
            Self::MeridianHourglass => "meridian-hourglass",
            Self::ClassicClockCalendar => "classic-clock-calendar",
            Self::ClassicFocusChronometer => "classic-focus-chronometer",
            Self::ClassicHourglassCheck => "classic-hourglass-check",
            Self::ClassicWorldClock => "classic-world-clock",
            Self::ClassicSolarArch => "classic-solar-arch",
        }
    }

    /// Concise display name shown in the Settings UI and Command Palette.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WorldClockNumbered => "World Clock (Numbered)",
            Self::DayPlannerNumbered => "Day Planner (Numbered)",
            Self::TimerNumbered => "Timer (Numbered)",
            Self::ClassicHourglass => "Classic Hourglass",
            Self::ClassicAlarmClock => "Classic Alarm Clock",
            Self::ClassicFlipClock => "Classic Flip Clock",
            Self::ConstellationsHourglass => "Constellations Hourglass",
            Self::SunriseAlarmClock => "Sunrise Alarm Clock",
            Self::SpeedwayFlipClock => "Speedway Flip Clock",
            Self::PaperChronometer => "Swiss Chronometer",
            Self::ObsidianChronometer => "Obsidian Dark",
            Self::FocusArcChronometer => "Planner Focus Arc",
            Self::TitaniumNavyChronometer => "Titanium & Navy",
            Self::SandstoneEmeraldChronometer => "Sandstone & Emerald",
            Self::BrassVaultHourglass => "Forged Brass Hourglass",
            Self::MeridianHourglass => "Meridian Hourglass",
            Self::ClassicClockCalendar => "Classic Clock & Calendar",
            Self::ClassicFocusChronometer => "Classic Focus Chronometer",
            Self::ClassicHourglassCheck => "Classic Hourglass & Check",
            Self::ClassicWorldClock => "Classic World Clock",
            Self::ClassicSolarArch => "Classic Solar Arch",
        }
    }

    /// Short material / palette subtitle displayed beneath the icon card.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::WorldClockNumbered => "Default | Steel Bezel & World Dial",
            Self::DayPlannerNumbered => "Teal Leather | Calendar & Dial",
            Self::TimerNumbered => "Brushed Steel | Orange Crown",
            Self::ClassicHourglass => "Brushed Teal | Golden Sand",
            Self::ClassicAlarmClock => "Stitched Teal | Twin Bells",
            Self::ClassicFlipClock => "Bronze & Slate | Retro Flip",
            Self::ConstellationsHourglass => "Night Sky | Starfield Edition",
            Self::SunriseAlarmClock => "Coral Dawn | Mountain Edition",
            Self::SpeedwayFlipClock => "Lime Grid | Track Edition",
            Self::PaperChronometer => "Warm Paper | Cobalt & Vermilion",
            Self::ObsidianChronometer => "Ink Dark | Cobalt & Coral",
            Self::FocusArcChronometer => "Paper | Schedule Arcs",
            Self::TitaniumNavyChronometer => "Brushed Steel | Gold Hands",
            Self::SandstoneEmeraldChronometer => "Dawn Ceramic | Forest Green",
            Self::BrassVaultHourglass => "Charcoal & Brass | Clock Hands",
            Self::MeridianHourglass => "Midnight Glass | Silver Hands",
            Self::ClassicClockCalendar => "Sky-blue calendar & brushed desk clock",
            Self::ClassicFocusChronometer => "Pocket stopwatch & green focus wedge",
            Self::ClassicHourglassCheck => "Brass hourglass & completion emblem",
            Self::ClassicWorldClock => "Desktop globe & precision dial",
            Self::ClassicSolarArch => "Brass sundial arch & daylight track",
        }
    }

    /// Category grouping for the Settings picker.
    #[must_use]
    pub const fn group(self) -> AppIconGroup {
        match self {
            Self::WorldClockNumbered
            | Self::DayPlannerNumbered
            | Self::TimerNumbered
            | Self::ClassicHourglass
            | Self::ClassicAlarmClock
            | Self::ClassicFlipClock => AppIconGroup::EcclesiaEditions,
            Self::ConstellationsHourglass | Self::SunriseAlarmClock | Self::SpeedwayFlipClock => {
                AppIconGroup::BackgroundEditions
            }
            Self::PaperChronometer
            | Self::ObsidianChronometer
            | Self::FocusArcChronometer
            | Self::TitaniumNavyChronometer
            | Self::SandstoneEmeraldChronometer => AppIconGroup::Chronometer,
            Self::BrassVaultHourglass | Self::MeridianHourglass => AppIconGroup::Hourglass,
            Self::ClassicClockCalendar
            | Self::ClassicFocusChronometer
            | Self::ClassicHourglassCheck
            | Self::ClassicWorldClock
            | Self::ClassicSolarArch => AppIconGroup::ClassicGloss,
        }
    }

    /// Returns whether this preset is the built-in default icon.
    #[must_use]
    pub const fn is_default(self) -> bool {
        matches!(self, Self::WorldClockNumbered)
    }

    /// iOS `UIApplication.shared.setAlternateIconName(...)` asset name (`None` restores primary).
    #[must_use]
    pub const fn ios_alternate_icon_name(self) -> Option<&'static str> {
        match self {
            Self::WorldClockNumbered => None,
            Self::DayPlannerNumbered => Some("AppIconDayPlannerNumbered"),
            Self::TimerNumbered => Some("AppIconTimerNumbered"),
            Self::ClassicHourglass => Some("AppIconClassicHourglass"),
            Self::ClassicAlarmClock => Some("AppIconClassicAlarmClock"),
            Self::ClassicFlipClock => Some("AppIconClassicFlipClock"),
            Self::ConstellationsHourglass => Some("AppIconConstellationsHourglass"),
            Self::SunriseAlarmClock => Some("AppIconSunriseAlarmClock"),
            Self::SpeedwayFlipClock => Some("AppIconSpeedwayFlipClock"),
            Self::PaperChronometer => Some("AppIconPaperChronometer"),
            Self::ObsidianChronometer => Some("AppIconObsidianChronometer"),
            Self::FocusArcChronometer => Some("AppIconFocusArcChronometer"),
            Self::TitaniumNavyChronometer => Some("AppIconTitaniumNavyChronometer"),
            Self::SandstoneEmeraldChronometer => Some("AppIconSandstoneEmeraldChronometer"),
            Self::BrassVaultHourglass => Some("AppIconBrassVaultHourglass"),
            Self::MeridianHourglass => Some("AppIconMeridianHourglass"),
            Self::ClassicClockCalendar => Some("AppIconClassicClockCalendar"),
            Self::ClassicFocusChronometer => Some("AppIconClassicFocusChronometer"),
            Self::ClassicHourglassCheck => Some("AppIconClassicHourglassCheck"),
            Self::ClassicWorldClock => Some("AppIconClassicWorldClock"),
            Self::ClassicSolarArch => Some("AppIconClassicSolarArch"),
        }
    }

    /// Android `<activity-alias>` component suffix for `PackageManager.setComponentEnabledSetting`.
    #[must_use]
    pub const fn android_activity_alias(self) -> &'static str {
        match self {
            Self::WorldClockNumbered => ".LauncherWorldClockNumbered",
            Self::DayPlannerNumbered => ".LauncherDayPlannerNumbered",
            Self::TimerNumbered => ".LauncherTimerNumbered",
            Self::ClassicHourglass => ".LauncherClassicHourglass",
            Self::ClassicAlarmClock => ".LauncherClassicAlarmClock",
            Self::ClassicFlipClock => ".LauncherClassicFlipClock",
            Self::ConstellationsHourglass => ".LauncherConstellationsHourglass",
            Self::SunriseAlarmClock => ".LauncherSunriseAlarmClock",
            Self::SpeedwayFlipClock => ".LauncherSpeedwayFlipClock",
            Self::PaperChronometer => ".LauncherPaperChronometer",
            Self::ObsidianChronometer => ".LauncherObsidianChronometer",
            Self::FocusArcChronometer => ".LauncherFocusArcChronometer",
            Self::TitaniumNavyChronometer => ".LauncherTitaniumNavyChronometer",
            Self::SandstoneEmeraldChronometer => ".LauncherSandstoneEmeraldChronometer",
            Self::BrassVaultHourglass => ".LauncherBrassVaultHourglass",
            Self::MeridianHourglass => ".LauncherMeridianHourglass",
            Self::ClassicClockCalendar => ".LauncherClassicClockCalendar",
            Self::ClassicFocusChronometer => ".LauncherClassicFocusChronometer",
            Self::ClassicHourglassCheck => ".LauncherClassicHourglassCheck",
            Self::ClassicWorldClock => ".LauncherClassicWorldClock",
            Self::ClassicSolarArch => ".LauncherClassicSolarArch",
        }
    }

    /// Bundled 192x192 RGBA PNG bytes (UI preview + Linux launcher).
    #[must_use]
    pub const fn tile_png(self) -> &'static [u8] {
        match self {
            Self::WorldClockNumbered => {
                include_bytes!("../assets/icons/tile/world-clock-numbered.png")
            }
            Self::DayPlannerNumbered => {
                include_bytes!("../assets/icons/tile/day-planner-numbered.png")
            }
            Self::TimerNumbered => include_bytes!("../assets/icons/tile/timer-numbered.png"),
            Self::ClassicHourglass => include_bytes!("../assets/icons/tile/classic-hourglass.png"),
            Self::ClassicAlarmClock => {
                include_bytes!("../assets/icons/tile/classic-alarm-clock.png")
            }
            Self::ClassicFlipClock => include_bytes!("../assets/icons/tile/classic-flip-clock.png"),
            Self::ConstellationsHourglass => {
                include_bytes!("../assets/icons/tile/constellations-hourglass.png")
            }
            Self::SunriseAlarmClock => {
                include_bytes!("../assets/icons/tile/sunrise-alarm-clock.png")
            }
            Self::SpeedwayFlipClock => {
                include_bytes!("../assets/icons/tile/speedway-flip-clock.png")
            }
            Self::PaperChronometer => {
                include_bytes!("../assets/icons/tile/paper-chronometer.png")
            }
            Self::ObsidianChronometer => {
                include_bytes!("../assets/icons/tile/obsidian-chronometer.png")
            }
            Self::FocusArcChronometer => {
                include_bytes!("../assets/icons/tile/focus-arc-chronometer.png")
            }
            Self::TitaniumNavyChronometer => {
                include_bytes!("../assets/icons/tile/titanium-navy-chronometer.png")
            }
            Self::SandstoneEmeraldChronometer => {
                include_bytes!("../assets/icons/tile/sandstone-emerald-chronometer.png")
            }
            Self::BrassVaultHourglass => {
                include_bytes!("../assets/icons/tile/brass-vault-hourglass.png")
            }
            Self::MeridianHourglass => {
                include_bytes!("../assets/icons/tile/meridian-hourglass.png")
            }
            Self::ClassicClockCalendar => {
                include_bytes!("../assets/icons/tile/classic-clock-calendar.png")
            }
            Self::ClassicFocusChronometer => {
                include_bytes!("../assets/icons/tile/classic-focus-chronometer.png")
            }
            Self::ClassicHourglassCheck => {
                include_bytes!("../assets/icons/tile/classic-hourglass-check.png")
            }
            Self::ClassicWorldClock => {
                include_bytes!("../assets/icons/tile/classic-world-clock.png")
            }
            Self::ClassicSolarArch => {
                include_bytes!("../assets/icons/tile/classic-solar-arch.png")
            }
        }
    }

    /// Cached `data:image/png;base64,...` URI for zero-network NSH `image(...)` previews.
    #[must_use]
    pub fn tile_data_uri(self) -> &'static str {
        static CACHE: [OnceLock<String>; ALL_APP_ICONS.len()] =
            [const { OnceLock::new() }; ALL_APP_ICONS.len()];
        CACHE[self as usize]
            .get_or_init(|| {
                let encoded = BASE64_STD.encode(self.tile_png());
                format!("data:image/png;base64,{encoded}")
            })
            .as_str()
    }

    /// Bundled multi-resolution Windows `.ico` (`16..=256` px frames).
    #[cfg(any(target_os = "windows", test))]
    #[must_use]
    pub const fn win_ico(self) -> &'static [u8] {
        match self {
            Self::WorldClockNumbered => {
                include_bytes!("../assets/icons/win/world-clock-numbered.ico")
            }
            Self::DayPlannerNumbered => {
                include_bytes!("../assets/icons/win/day-planner-numbered.ico")
            }
            Self::TimerNumbered => include_bytes!("../assets/icons/win/timer-numbered.ico"),
            Self::ClassicHourglass => include_bytes!("../assets/icons/win/classic-hourglass.ico"),
            Self::ClassicAlarmClock => {
                include_bytes!("../assets/icons/win/classic-alarm-clock.ico")
            }
            Self::ClassicFlipClock => include_bytes!("../assets/icons/win/classic-flip-clock.ico"),
            Self::ConstellationsHourglass => {
                include_bytes!("../assets/icons/win/constellations-hourglass.ico")
            }
            Self::SunriseAlarmClock => {
                include_bytes!("../assets/icons/win/sunrise-alarm-clock.ico")
            }
            Self::SpeedwayFlipClock => {
                include_bytes!("../assets/icons/win/speedway-flip-clock.ico")
            }
            Self::PaperChronometer => {
                include_bytes!("../assets/icons/win/paper-chronometer.ico")
            }
            Self::ObsidianChronometer => {
                include_bytes!("../assets/icons/win/obsidian-chronometer.ico")
            }
            Self::FocusArcChronometer => {
                include_bytes!("../assets/icons/win/focus-arc-chronometer.ico")
            }
            Self::TitaniumNavyChronometer => {
                include_bytes!("../assets/icons/win/titanium-navy-chronometer.ico")
            }
            Self::SandstoneEmeraldChronometer => {
                include_bytes!("../assets/icons/win/sandstone-emerald-chronometer.ico")
            }
            Self::BrassVaultHourglass => {
                include_bytes!("../assets/icons/win/brass-vault-hourglass.ico")
            }
            Self::MeridianHourglass => {
                include_bytes!("../assets/icons/win/meridian-hourglass.ico")
            }
            Self::ClassicClockCalendar => {
                include_bytes!("../assets/icons/win/classic-clock-calendar.ico")
            }
            Self::ClassicFocusChronometer => {
                include_bytes!("../assets/icons/win/classic-focus-chronometer.ico")
            }
            Self::ClassicHourglassCheck => {
                include_bytes!("../assets/icons/win/classic-hourglass-check.ico")
            }
            Self::ClassicWorldClock => {
                include_bytes!("../assets/icons/win/classic-world-clock.ico")
            }
            Self::ClassicSolarArch => {
                include_bytes!("../assets/icons/win/classic-solar-arch.ico")
            }
        }
    }

    /// Bundled 512x512 macOS PNG on Apple's 824/1024 grid with soft drop shadow.
    #[cfg(any(target_os = "macos", test))]
    #[must_use]
    pub const fn mac_png(self) -> &'static [u8] {
        match self {
            Self::WorldClockNumbered => {
                include_bytes!("../assets/icons/mac/world-clock-numbered.png")
            }
            Self::DayPlannerNumbered => {
                include_bytes!("../assets/icons/mac/day-planner-numbered.png")
            }
            Self::TimerNumbered => include_bytes!("../assets/icons/mac/timer-numbered.png"),
            Self::ClassicHourglass => include_bytes!("../assets/icons/mac/classic-hourglass.png"),
            Self::ClassicAlarmClock => {
                include_bytes!("../assets/icons/mac/classic-alarm-clock.png")
            }
            Self::ClassicFlipClock => include_bytes!("../assets/icons/mac/classic-flip-clock.png"),
            Self::ConstellationsHourglass => {
                include_bytes!("../assets/icons/mac/constellations-hourglass.png")
            }
            Self::SunriseAlarmClock => {
                include_bytes!("../assets/icons/mac/sunrise-alarm-clock.png")
            }
            Self::SpeedwayFlipClock => {
                include_bytes!("../assets/icons/mac/speedway-flip-clock.png")
            }
            Self::PaperChronometer => include_bytes!("../assets/icons/mac/paper-chronometer.png"),
            Self::ObsidianChronometer => {
                include_bytes!("../assets/icons/mac/obsidian-chronometer.png")
            }
            Self::FocusArcChronometer => {
                include_bytes!("../assets/icons/mac/focus-arc-chronometer.png")
            }
            Self::TitaniumNavyChronometer => {
                include_bytes!("../assets/icons/mac/titanium-navy-chronometer.png")
            }
            Self::SandstoneEmeraldChronometer => {
                include_bytes!("../assets/icons/mac/sandstone-emerald-chronometer.png")
            }
            Self::BrassVaultHourglass => {
                include_bytes!("../assets/icons/mac/brass-vault-hourglass.png")
            }
            Self::MeridianHourglass => {
                include_bytes!("../assets/icons/mac/meridian-hourglass.png")
            }
            Self::ClassicClockCalendar => {
                include_bytes!("../assets/icons/mac/classic-clock-calendar.png")
            }
            Self::ClassicFocusChronometer => {
                include_bytes!("../assets/icons/mac/classic-focus-chronometer.png")
            }
            Self::ClassicHourglassCheck => {
                include_bytes!("../assets/icons/mac/classic-hourglass-check.png")
            }
            Self::ClassicWorldClock => {
                include_bytes!("../assets/icons/mac/classic-world-clock.png")
            }
            Self::ClassicSolarArch => {
                include_bytes!("../assets/icons/mac/classic-solar-arch.png")
            }
        }
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DayPlannerNumbered,
            2 => Self::TimerNumbered,
            3 => Self::ClassicHourglass,
            4 => Self::ClassicAlarmClock,
            5 => Self::ClassicFlipClock,
            6 => Self::ConstellationsHourglass,
            7 => Self::SunriseAlarmClock,
            8 => Self::SpeedwayFlipClock,
            9 => Self::PaperChronometer,
            10 => Self::ObsidianChronometer,
            11 => Self::FocusArcChronometer,
            12 => Self::TitaniumNavyChronometer,
            13 => Self::SandstoneEmeraldChronometer,
            14 => Self::BrassVaultHourglass,
            15 => Self::MeridianHourglass,
            16 => Self::ClassicClockCalendar,
            17 => Self::ClassicFocusChronometer,
            18 => Self::ClassicHourglassCheck,
            19 => Self::ClassicWorldClock,
            20 => Self::ClassicSolarArch,
            _ => Self::WorldClockNumbered,
        }
    }
}

/// Honest platform status note surfaced in Settings after applying an icon change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AppIconNote {
    /// Icon updated live and persisted cleanly across launcher surfaces.
    Applied,
    /// Windows running windows + Start Menu / Desktop / Taskbar shortcuts updated.
    WindowsShortcutsUpdated,
    /// Windows live window updated; no `.lnk` shortcuts were found yet (e.g. portable/dev run).
    WindowsRunningWindowOnly,
    /// macOS live Dock updated, but `.app` bundle path is read-only.
    MacBundleReadonly,
    /// macOS live Dock updated; running outside a `.app` bundle (e.g. `cargo run`).
    MacUnbundledDev,
    /// Linux `.desktop` and hicolor icon updated; Wayland docks refresh on relaunch.
    LinuxWaylandRelaunch,
    /// Mobile or headless target; icon preference saved for native launcher bridge.
    MobileBridgeReady,
}

impl AppIconNote {
    /// Human-readable status explanation displayed cleanly in Settings.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Applied => "App icon applied to the running window and launcher.",
            Self::WindowsShortcutsUpdated => {
                "Applied to running windows and Start Menu / Desktop / Taskbar shortcuts."
            }
            Self::WindowsRunningWindowOnly => {
                "Applied to running windows (install via MSI or pin a shortcut to update launcher icons)."
            }
            Self::MacBundleReadonly => {
                "Applied to the live Dock icon; move Ecclesia Time Planner to a writable Applications folder to persist the Finder icon."
            }
            Self::MacUnbundledDev => {
                "Applied to the live Dock icon (running outside a packaged .app bundle)."
            }
            Self::LinuxWaylandRelaunch => {
                "Saved to hicolor & desktop entry; Wayland docks show the new icon after relaunch."
            }
            Self::MobileBridgeReady => {
                "Saved icon preference for native iOS / Android launcher bridge."
            }
        }
    }
}

/// Outcome returned by [`apply_app_icon`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppIconApplyReport {
    /// Selected icon preset.
    pub icon: AppIconId,
    /// Platform label (`"windows"`, `"macos"`, `"linux"`, or `"other"`).
    pub platform: &'static str,
    /// Whether OS-level persistent launcher metadata was updated.
    pub persisted_to_launcher: bool,
    /// Honest platform-specific status note.
    pub note: AppIconNote,
}

/// Errors produced when persisting or applying an app icon choice.
#[derive(Debug, Error)]
pub enum AppIconError {
    /// Failed to read or write local icon files or preference storage.
    #[error("app icon I/O failure: {0}")]
    Io(#[from] std::io::Error),
    /// Native OS API call failed while updating the icon.
    #[error("native OS icon update failed: {0}")]
    Native(String),
}

static CURRENT_ICON: AtomicU8 = AtomicU8::new(AppIconId::WorldClockNumbered as u8);

/// Returns the currently active in-process [`AppIconId`].
#[must_use]
pub fn current_app_icon() -> AppIconId {
    AppIconId::from_u8(CURRENT_ICON.load(Ordering::SeqCst))
}

/// Resolves the device-local directory storing non-sensitive icon preference & cached `.ico` files.
#[must_use]
pub fn local_app_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|base| base.join("EcclesiaTimePlanner"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| h.join("Library/Application Support/EcclesiaTimePlanner"))
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            Some(PathBuf::from(xdg).join("ecclesia-time-planner"))
        } else {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|h| h.join(".local/share/ecclesia-time-planner"))
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// Loads the device-local saved [`AppIconId`], defaulting to [`AppIconId::WorldClockNumbered`].
#[must_use]
pub fn load_saved_app_icon() -> AppIconId {
    let Some(dir) = local_app_data_dir() else {
        return AppIconId::WorldClockNumbered;
    };
    let path = dir.join("app_icon.txt");
    let loaded = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| AppIconId::parse(&raw))
        .unwrap_or_default();
    CURRENT_ICON.store(loaded as u8, Ordering::SeqCst);
    loaded
}

/// Persists the chosen [`AppIconId`] to device-local storage (never synced across devices).
///
/// # Errors
/// Returns [`AppIconError::Io`] if creating the local app-data folder or writing fails.
pub fn save_app_icon_choice(id: AppIconId) -> Result<(), AppIconError> {
    CURRENT_ICON.store(id as u8, Ordering::SeqCst);
    let Some(dir) = local_app_data_dir() else {
        return Ok(());
    };
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("app_icon.txt"), format!("{}\n", id.slug()))?;
    Ok(())
}

/// Persists `id` locally and applies it to the running OS window/dock and launcher metadata.
///
/// # Errors
/// Returns [`AppIconError`] if writing the cached icon or invoking native OS APIs fails.
pub fn apply_app_icon(id: AppIconId) -> Result<AppIconApplyReport, AppIconError> {
    let _ = save_app_icon_choice(id);
    CURRENT_ICON.store(id as u8, Ordering::SeqCst);

    #[cfg(target_os = "windows")]
    {
        windows_icon::apply(id)
    }
    #[cfg(target_os = "macos")]
    {
        macos_icon::apply(id)
    }
    #[cfg(target_os = "linux")]
    {
        linux_icon::apply(id)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Ok(AppIconApplyReport {
            icon: id,
            platform: "other",
            persisted_to_launcher: false,
            note: AppIconNote::MobileBridgeReady,
        })
    }
}

/// Re-applies a saved non-default icon on desktop startup so self-updates preserve user choice.
#[must_use]
pub fn restore_saved_app_icon_on_startup() -> AppIconId {
    let saved = load_saved_app_icon();
    if !saved.is_default() {
        let _ = apply_app_icon(saved);
    }
    saved
}

// ============================================================================
// Pure cross-platform helper functions (tested on every OS)
// ============================================================================

/// Marker line placed at the top of managed Linux `.desktop` overrides so
/// restoring the default icon knows it is safe to remove our override.
pub const DESKTOP_ICON_MARKER: &str = "# Managed by Ecclesia Time Planner app icon";

/// Returns whether a `.desktop` file contains [`DESKTOP_ICON_MARKER`].
#[must_use]
pub fn has_desktop_icon_marker(text: &str) -> bool {
    text.lines().any(|line| line.trim() == DESKTOP_ICON_MARKER)
}

/// Replaces `Icon=` inside `[Desktop Entry]` (leaving `[Desktop Action ...]` untouched)
/// and prepends [`DESKTOP_ICON_MARKER`] if not already present.
#[must_use]
pub fn desktop_entry_with_icon(source: &str, icon_value: &str) -> String {
    let mut out = Vec::new();
    let mut seen_marker = false;
    let mut in_entry = false;
    let mut replaced = false;

    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed == DESKTOP_ICON_MARKER {
            seen_marker = true;
            out.push(line.to_owned());
            continue;
        }
        if trimmed.starts_with('[') {
            if in_entry && !replaced {
                out.push(format!("Icon={icon_value}"));
                replaced = true;
            }
            in_entry = trimmed == "[Desktop Entry]";
            out.push(line.to_owned());
            continue;
        }
        if in_entry && trimmed.starts_with("Icon=") {
            out.push(format!("Icon={icon_value}"));
            replaced = true;
            continue;
        }
        out.push(line.to_owned());
    }
    if in_entry && !replaced {
        out.push(format!("Icon={icon_value}"));
    }
    if !seen_marker {
        out.insert(0, DESKTOP_ICON_MARKER.to_owned());
    }
    let mut body = out.join("\n");
    body.push('\n');
    body
}

/// Case-insensitive executable filename matcher so Windows `.lnk` updates only
/// touch shortcuts pointing directly at Ecclesia Time Planner.
#[must_use]
pub fn same_exe_name(target_path: &str, expected_exe_name: &str) -> bool {
    let target_name = target_path.rsplit(['\\', '/']).next().unwrap_or("");
    !target_name.is_empty() && target_name.eq_ignore_ascii_case(expected_exe_name)
}

// ============================================================================
// Windows implementation: WM_SETICON (live windows) + IShellLinkW (.lnk files)
// ============================================================================

#[cfg(target_os = "windows")]
mod windows_icon {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile, STGM_READWRITE,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Shell::{
        IShellLinkW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellLink,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DestroyIcon, EnumWindows, GetWindowThreadProcessId, HICON,
        ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR, SendMessageW, WM_SETICON,
    };
    use windows::core::{BOOL, Interface, PCWSTR};

    use super::{
        AppIconApplyReport, AppIconError, AppIconId, AppIconNote, local_app_data_dir, same_exe_name,
    };

    /// Holds live `HICON` handles currently assigned via `WM_SETICON` so old handles
    /// can be destroyed cleanly when switching icons again.
    static LIVE_HICONS: Mutex<(isize, isize)> = Mutex::new((0, 0));

    fn wide_nul(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Selects the ICO image frame closest to `desired_px` and creates an `HICON`.
    fn create_hicon_from_ico(ico: &[u8], desired_px: u16) -> Option<HICON> {
        if ico.len() < 6 {
            return None;
        }
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        if count == 0 || ico.len() < 6 + count * 16 {
            return None;
        }

        let mut best: Option<(u32, usize, usize)> = None;
        for i in 0..count {
            let off = 6 + i * 16;
            let w = if ico[off] == 0 {
                256u16
            } else {
                u16::from(ico[off])
            };
            let size =
                u32::from_le_bytes([ico[off + 8], ico[off + 9], ico[off + 10], ico[off + 11]])
                    as usize;
            let data_off =
                u32::from_le_bytes([ico[off + 12], ico[off + 13], ico[off + 14], ico[off + 15]])
                    as usize;
            if data_off.saturating_add(size) > ico.len() {
                continue;
            }
            let diff = u32::from(w.abs_diff(desired_px));
            if best.is_none_or(|(b_diff, _, _)| diff < b_diff) {
                best = Some((diff, data_off, size));
            }
        }

        let (_, data_off, size) = best?;
        let slice = &ico[data_off..data_off + size];
        // SAFETY: `slice` is a valid PNG/DIB icon frame from our bundled `.ico`;
        // `CreateIconFromResourceEx` decodes both DIB and PNG frames since Windows Vista.
        unsafe {
            CreateIconFromResourceEx(
                slice,
                true,
                0x0003_0000,
                i32::from(desired_px),
                i32::from(desired_px),
                LR_DEFAULTCOLOR,
            )
            .ok()
        }
    }

    struct EnumPayload {
        pid: u32,
        small: HICON,
        big: HICON,
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to the live stack `EnumPayload` for the duration of `EnumWindows`.
        let payload = unsafe { &*(lparam.0 as *const EnumPayload) };
        let mut win_pid = 0u32;
        // SAFETY: `hwnd` is supplied by Windows during `EnumWindows`; `win_pid` is a valid out pointer.
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        }
        if win_pid == payload.pid {
            // SAFETY: `WM_SETICON` accepts valid `HICON` handles owned by this process.
            unsafe {
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(payload.small.0 as isize)),
                );
                let _ = SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(payload.big.0 as isize)),
                );
            }
        }
        BOOL(1)
    }

    fn update_running_windows(ico_bytes: &[u8]) {
        let Some(small) = create_hicon_from_ico(ico_bytes, 32) else {
            return;
        };
        let Some(big) = create_hicon_from_ico(ico_bytes, 256) else {
            // SAFETY: `small` was created by `CreateIconFromResourceEx`.
            let _ = unsafe { DestroyIcon(small) };
            return;
        };

        // SAFETY: `GetCurrentProcessId` is always safe to call.
        let pid = unsafe { GetCurrentProcessId() };
        let payload = EnumPayload { pid, small, big };
        // SAFETY: `payload` stays alive for the synchronous `EnumWindows` traversal.
        let _ = unsafe {
            EnumWindows(
                Some(enum_windows_proc),
                LPARAM(std::ptr::from_ref(&payload) as isize),
            )
        };

        if let Ok(mut guard) = LIVE_HICONS.lock() {
            let (old_small, old_big) = *guard;
            *guard = (small.0 as isize, big.0 as isize);
            if old_small != 0 {
                // SAFETY: `old_small` was previously created by `CreateIconFromResourceEx`
                // and has now been replaced on every window.
                let _ = unsafe { DestroyIcon(HICON(old_small as *mut _)) };
            }
            if old_big != 0 {
                // SAFETY: `old_big` was previously created by `CreateIconFromResourceEx`
                // and has now been replaced on every window.
                let _ = unsafe { DestroyIcon(HICON(old_big as *mut _)) };
            }
        }
    }

    fn collect_lnk_files(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
                {
                    out.push(path);
                }
            } else if depth > 0 && path.is_dir() {
                collect_lnk_files(&path, depth - 1, out);
            }
        }
    }

    fn shortcut_candidates() -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let base = PathBuf::from(appdata);
            collect_lnk_files(
                &base.join(r"Microsoft\Windows\Start Menu\Programs"),
                2,
                &mut out,
            );
            collect_lnk_files(
                &base.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"),
                0,
                &mut out,
            );
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            collect_lnk_files(&PathBuf::from(profile).join("Desktop"), 0, &mut out);
        }
        out
    }

    fn update_shortcut(lnk: &Path, exe_name: &str, icon_path: &Path) -> bool {
        // SAFETY: COM is initialized on this thread by the caller; all wide string
        // buffers stay alive across each Win32 COM call.
        unsafe {
            let Ok(link): Result<IShellLinkW, _> =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            else {
                return false;
            };
            let Ok(persist) = link.cast::<IPersistFile>() else {
                return false;
            };
            let lnk_w = wide_nul(lnk.as_os_str());
            if persist
                .Load(PCWSTR(lnk_w.as_ptr()), STGM_READWRITE)
                .is_err()
            {
                return false;
            }
            let mut target_buf = vec![0u16; 1024];
            if link
                .GetPath(&mut target_buf, std::ptr::null_mut(), 0)
                .is_err()
            {
                return false;
            }
            let end = target_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(target_buf.len());
            let target = String::from_utf16_lossy(&target_buf[..end]);
            if !same_exe_name(&target, exe_name) {
                return false;
            }
            let icon_w = wide_nul(icon_path.as_os_str());
            if link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0).is_err() {
                return false;
            }
            persist.Save(PCWSTR::null(), true).is_ok()
        }
    }

    pub(super) fn apply(id: AppIconId) -> Result<AppIconApplyReport, AppIconError> {
        let ico_bytes = id.win_ico();
        update_running_windows(ico_bytes);

        let exe = std::env::current_exe()?;
        let exe_name = exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("ecclesia-time-planner.exe")
            .to_owned();

        let icon_path = if id.is_default() {
            exe
        } else {
            let dir = local_app_data_dir()
                .ok_or_else(|| AppIconError::Native("LOCALAPPDATA unavailable".to_owned()))?
                .join("icons");
            std::fs::create_dir_all(&dir)?;
            let file = dir.join(format!("{}.ico", id.slug()));
            std::fs::write(&file, ico_bytes)?;
            file
        };

        let mut updated = 0usize;
        // SAFETY: STA COM initialization paired with `CoUninitialize` when `CoInitializeEx` succeeds.
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let should_uninit = hr.is_ok();
            for lnk in shortcut_candidates() {
                if update_shortcut(&lnk, &exe_name, &icon_path) {
                    updated += 1;
                }
            }
            if updated > 0 {
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
            if should_uninit {
                CoUninitialize();
            }
        }

        Ok(AppIconApplyReport {
            icon: id,
            platform: "windows",
            persisted_to_launcher: updated > 0,
            note: if updated > 0 {
                AppIconNote::WindowsShortcutsUpdated
            } else {
                AppIconNote::WindowsRunningWindowOnly
            },
        })
    }
}

// ============================================================================
// macOS implementation: NSApplication Dock + NSWorkspace Finder custom icon
// ============================================================================

#[cfg(target_os = "macos")]
mod macos_icon {
    use std::ffi::c_void;
    use std::ptr;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSString;

    use super::{AppIconApplyReport, AppIconError, AppIconId, AppIconNote};

    fn ns_image_from_png(bytes: &[u8]) -> Option<Retained<AnyObject>> {
        let data_cls = AnyClass::get(c"NSData")?;
        let img_cls = AnyClass::get(c"NSImage")?;
        // SAFETY: `bytes` is valid for `bytes.len()` bytes; `dataWithBytes:length:`
        // copies into a new `NSData` and `initWithData:` decodes our bundled PNG.
        unsafe {
            let data: Option<Retained<AnyObject>> = msg_send![
                data_cls,
                dataWithBytes: bytes.as_ptr().cast::<c_void>(),
                length: bytes.len()
            ];
            let data = data?;
            let alloc: *mut AnyObject = msg_send![img_cls, alloc];
            if alloc.is_null() {
                return None;
            }
            let raw: *mut AnyObject = msg_send![alloc, initWithData: &*data];
            Retained::from_raw(raw)
        }
    }

    pub(super) fn apply(id: AppIconId) -> Result<AppIconApplyReport, AppIconError> {
        let app_cls = AnyClass::get(c"NSApplication")
            .ok_or_else(|| AppIconError::Native("NSApplication unavailable".to_owned()))?;
        // SAFETY: `sharedApplication` returns the process singleton `NSApplication`.
        let ns_app: Retained<AnyObject> = unsafe { msg_send![app_cls, sharedApplication] };

        let image = if id.is_default() {
            None
        } else {
            Some(ns_image_from_png(id.mac_png()).ok_or_else(|| {
                AppIconError::Native("Could not decode macOS icon PNG".to_owned())
            })?)
        };
        let img_ptr: *const AnyObject = image.as_deref().map_or(ptr::null(), std::ptr::from_ref);

        // SAFETY: `setApplicationIconImage:` accepts a valid `NSImage` pointer or null to restore default.
        unsafe {
            let _: () = msg_send![&*ns_app, setApplicationIconImage: img_ptr];
        }

        // SAFETY: `mainBundle.bundlePath` returns the active bundle's path string if present.
        let bundle_path = AnyClass::get(c"NSBundle").and_then(|cls| unsafe {
            let main: Option<Retained<AnyObject>> = msg_send![cls, mainBundle];
            let path: Option<Retained<NSString>> = msg_send![&*main?, bundlePath];
            path
        });

        let Some(bundle_path) = bundle_path else {
            return Ok(AppIconApplyReport {
                icon: id,
                platform: "macos",
                persisted_to_launcher: false,
                note: AppIconNote::MacUnbundledDev,
            });
        };
        if !bundle_path.to_string().ends_with(".app") {
            return Ok(AppIconApplyReport {
                icon: id,
                platform: "macos",
                persisted_to_launcher: false,
                note: AppIconNote::MacUnbundledDev,
            });
        }

        // SAFETY: `setIcon:forFile:options:` applies Finder custom-icon metadata outside `Contents/`.
        let persisted = AnyClass::get(c"NSWorkspace").is_some_and(|cls| unsafe {
            let ws: Retained<AnyObject> = msg_send![cls, sharedWorkspace];
            let ok: Bool =
                msg_send![&*ws, setIcon: img_ptr, forFile: &*bundle_path, options: 0usize];
            ok.as_bool()
        });

        Ok(AppIconApplyReport {
            icon: id,
            platform: "macos",
            persisted_to_launcher: persisted,
            note: if persisted {
                AppIconNote::Applied
            } else {
                AppIconNote::MacBundleReadonly
            },
        })
    }
}

// ============================================================================
// Linux implementation: hicolor PNG + managed per-user `.desktop` override
// ============================================================================

#[cfg(target_os = "linux")]
mod linux_icon {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{
        AppIconApplyReport, AppIconError, AppIconId, AppIconNote, DESKTOP_ICON_MARKER,
        desktop_entry_with_icon, has_desktop_icon_marker,
    };

    const SYSTEM_DESKTOP: &str = "/usr/share/applications/ecclesia-time-planner.desktop";
    const DESKTOP_ID: &str = "ecclesia-time-planner.desktop";
    const DEFAULT_ICON_NAME: &str = "ecclesia-time-planner";

    fn xdg_data_dir() -> Result<PathBuf, AppIconError> {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg));
        }
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".local/share"))
            .ok_or_else(|| AppIconError::Native("No HOME or XDG_DATA_HOME available".to_owned()))
    }

    pub(super) fn apply(id: AppIconId) -> Result<AppIconApplyReport, AppIconError> {
        let data_dir = xdg_data_dir()?;
        let apps_dir = data_dir.join("applications");
        std::fs::create_dir_all(&apps_dir)?;
        let user_desktop = apps_dir.join(DESKTOP_ID);
        let system_exists = Path::new(SYSTEM_DESKTOP).exists();

        if id.is_default() {
            if let Ok(existing) = std::fs::read_to_string(&user_desktop) {
                if system_exists && has_desktop_icon_marker(&existing) {
                    let _ = std::fs::remove_file(&user_desktop);
                } else {
                    let _ = std::fs::write(
                        &user_desktop,
                        desktop_entry_with_icon(&existing, DEFAULT_ICON_NAME),
                    );
                }
            }
        } else {
            let icon_dir = data_dir.join("icons/hicolor/256x256/apps");
            std::fs::create_dir_all(&icon_dir)?;
            let icon_path = icon_dir.join(format!("ecclesia-time-planner-alt-{}.png", id.slug()));
            std::fs::write(&icon_path, id.tile_png())?;
            let icon_value = icon_path.to_string_lossy().into_owned();
            if icon_value.contains(['\n', '\r']) {
                return Err(AppIconError::Native(
                    "Icon path contains invalid newline characters".to_owned(),
                ));
            }

            let base = if system_exists {
                std::fs::read_to_string(SYSTEM_DESKTOP).ok()
            } else {
                std::fs::read_to_string(&user_desktop).ok()
            };

            let next = match base {
                Some(existing) => desktop_entry_with_icon(&existing, &icon_value),
                None => {
                    let exe = std::env::current_exe()?;
                    let exec_str = exe.to_string_lossy();
                    format!(
                        "{DESKTOP_ICON_MARKER}\n\
                         [Desktop Entry]\n\
                         Type=Application\n\
                         Name=Ecclesia Time Planner\n\
                         Exec=\"{exec_str}\" %U\n\
                         StartupWMClass=org.ecclesiasoftlabs.timeplanner\n\
                         Icon={icon_value}\n\
                         Terminal=false\n\
                         Categories=Office;Calendar;Clock;\n"
                    )
                }
            };
            std::fs::write(&user_desktop, next)?;
        }

        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .status();
        let _ = Command::new("gtk-update-icon-cache")
            .args(["-f", "-t"])
            .arg(data_dir.join("icons/hicolor"))
            .status();

        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        Ok(AppIconApplyReport {
            icon: id,
            platform: "linux",
            persisted_to_launcher: true,
            note: if wayland {
                AppIconNote::LinuxWaylandRelaunch
            } else {
                AppIconNote::Applied
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AppIconGroup, AppIconId, DESKTOP_ICON_MARKER, desktop_entry_with_icon,
        has_desktop_icon_marker, same_exe_name,
    };

    #[test]
    fn allowlist_parses_all_twenty_one_presets_and_rejects_untrusted_inputs() {
        assert_eq!(AppIconId::all().len(), 21);
        assert_eq!(AppIconId::default(), AppIconId::WorldClockNumbered);
        assert_eq!(AppIconId::all()[0], AppIconId::WorldClockNumbered);
        assert!(AppIconId::WorldClockNumbered.is_default());
        assert!(!AppIconId::PaperChronometer.is_default());
        assert_eq!(
            AppIconId::parse("default"),
            Some(AppIconId::WorldClockNumbered)
        );
        assert_eq!(
            AppIconId::parse("world-clock-numbered"),
            Some(AppIconId::WorldClockNumbered)
        );

        let mut seen_slugs = std::collections::HashSet::new();
        for id in AppIconId::all() {
            assert!(
                seen_slugs.insert(id.slug()),
                "duplicate icon slug {}",
                id.slug()
            );
            assert_eq!(AppIconId::parse(id.slug()), Some(id));
            assert_eq!(AppIconId::from_u8(id as u8), id);
            assert!(!id.label().is_empty());
            assert!(!id.subtitle().is_empty());
            assert!(!id.group().label().is_empty());
            assert!(
                !id.label().contains('\u{00B7}') && !id.label().contains('\u{2014}'),
                "forbidden punctuation in label: {}",
                id.label()
            );
            assert!(
                !id.subtitle().contains('\u{00B7}') && !id.subtitle().contains('\u{2014}'),
                "forbidden punctuation in subtitle: {}",
                id.subtitle()
            );
            assert!(id.tile_data_uri().starts_with("data:image/png;base64,"));
            assert!(id.android_activity_alias().starts_with(".Launcher"));
            if id.is_default() {
                assert!(id.ios_alternate_icon_name().is_none());
            } else {
                assert!(
                    id.ios_alternate_icon_name()
                        .is_some_and(|n| n.starts_with("AppIcon")),
                    "missing iOS alternate icon name for {}",
                    id.slug()
                );
            }
        }

        let ecclesia_count = AppIconId::all()
            .into_iter()
            .filter(|id| id.group() == AppIconGroup::EcclesiaEditions)
            .count();
        let bg_count = AppIconId::all()
            .into_iter()
            .filter(|id| id.group() == AppIconGroup::BackgroundEditions)
            .count();
        let chrono_count = AppIconId::all()
            .into_iter()
            .filter(|id| id.group() == AppIconGroup::Chronometer)
            .count();
        let hourglass_count = AppIconId::all()
            .into_iter()
            .filter(|id| id.group() == AppIconGroup::Hourglass)
            .count();
        let classic_gloss_count = AppIconId::all()
            .into_iter()
            .filter(|id| id.group() == AppIconGroup::ClassicGloss)
            .count();
        assert_eq!(ecclesia_count, 6);
        assert_eq!(bg_count, 3);
        assert_eq!(chrono_count, 5);
        assert_eq!(hourglass_count, 2);
        assert_eq!(classic_gloss_count, 5);

        for bad in [
            "",
            "../evil",
            "/etc/passwd",
            "world-clock",
            "day-planner",
            "timer",
            "v1-world-clock",
            "world-clock-numbered.png",
            "WORLD-CLOCK-NUMBERED",
            "paper-chronometer.png",
            "PAPER-CHRONOMETER",
            "classic-clock-calendar.png",
            "CLASSIC-SOLAR-ARCH",
            "custom",
        ] {
            assert!(AppIconId::parse(bad).is_none(), "{bad} must be rejected");
        }
    }

    #[test]
    fn every_bundled_png_and_ico_has_valid_header_and_dimensions() {
        for id in AppIconId::all() {
            let png = id.tile_png();
            assert!(png.len() > 1_000, "{} tile png too small", id.slug());
            assert_eq!(
                &png[..8],
                b"\x89PNG\r\n\x1a\n",
                "{} invalid PNG magic",
                id.slug()
            );

            let ico = id.win_ico();
            assert!(ico.len() > 2_000, "{} win ico too small", id.slug());
            assert_eq!(u16::from_le_bytes([ico[0], ico[1]]), 0);
            assert_eq!(u16::from_le_bytes([ico[2], ico[3]]), 1);
            assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);

            let mac = id.mac_png();
            assert!(mac.len() > 2_000, "{} mac png too small", id.slug());
            assert_eq!(
                &mac[..8],
                b"\x89PNG\r\n\x1a\n",
                "{} invalid mac PNG magic",
                id.slug()
            );
        }
    }

    #[test]
    fn linux_desktop_entry_rewriter_preserves_other_sections() {
        let src = "[Desktop Entry]\nType=Application\nName=Ecclesia Time Planner\nIcon=ecclesia-time-planner\n\n[Desktop Action Focus]\nIcon=other\n";
        let updated = desktop_entry_with_icon(src, "/home/u/.local/share/icons/meridian.png");
        assert!(has_desktop_icon_marker(&updated));
        assert!(updated.contains("Icon=/home/u/.local/share/icons/meridian.png\n"));
        assert!(updated.contains("[Desktop Action Focus]\nIcon=other\n"));
        assert_eq!(updated.matches(DESKTOP_ICON_MARKER).count(), 1);
    }

    #[test]
    fn windows_shortcut_matcher_only_matches_our_executable() {
        assert!(same_exe_name(
            r"C:\Program Files\EcclesiaTimePlanner\ecclesia-time-planner.exe",
            "ecclesia-time-planner.exe",
        ));
        assert!(same_exe_name(
            r"C:\Program Files\EcclesiaTimePlanner\ECCLESIA-TIME-PLANNER.EXE",
            "ecclesia-time-planner.exe",
        ));
        assert!(!same_exe_name(
            r"C:\Windows\System32\calc.exe",
            "ecclesia-time-planner.exe",
        ));
        assert!(!same_exe_name("", "ecclesia-time-planner.exe"));
    }
}
