//! Categorized Focus & Home scene gallery (11 illustrated scenes + 12 Wikimedia Commons
//! Featured Pictures across Landscapes and Wildlife photography) with lazy base64 URI caching.

use std::sync::OnceLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use serde::{Deserialize, Serialize};

/// Visual category grouping bundled Focus / Today background scenes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SceneCategory {
    #[default]
    Illustrated,
    Landscapes,
    Wildlife,
}

impl SceneCategory {
    /// All scene categories in display order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 3] {
        [Self::Illustrated, Self::Landscapes, Self::Wildlife]
    }

    /// Display title for category tabs and headers.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Illustrated => "Illustrated",
            Self::Landscapes => "Landscapes",
            Self::Wildlife => "Wildlife",
        }
    }

    /// Concise subtitle describing the scenes in this category.
    #[must_use]
    pub(crate) const fn subtitle(self) -> &'static str {
        match self {
            Self::Illustrated => "Fine-art nature and wildlife illustrations",
            Self::Landscapes => "Wikimedia Commons Featured landscape photography (CC BY-SA 4.0)",
            Self::Wildlife => "Wikimedia Commons Featured wildlife photography (CC BY-SA 4.0)",
        }
    }
}

/// Which category pool the automatic Today/Home slideshow loop rotates through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SceneLoopScope {
    #[default]
    All,
    Illustrated,
    Landscapes,
    Wildlife,
}

impl SceneLoopScope {
    /// All loop scope choices in display order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 4] {
        [
            Self::All,
            Self::Illustrated,
            Self::Landscapes,
            Self::Wildlife,
        ]
    }

    /// Human-readable label for Settings and Home controls.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "All scenes",
            Self::Illustrated => "Illustrated",
            Self::Landscapes => "Landscapes",
            Self::Wildlife => "Wildlife",
        }
    }

    /// Ordered slice of scenes included in this loop scope.
    #[must_use]
    pub(crate) const fn scenes(self) -> &'static [FocusSceneId] {
        match self {
            Self::All => FocusSceneId::all(),
            Self::Illustrated => FocusSceneId::for_category(SceneCategory::Illustrated),
            Self::Landscapes => FocusSceneId::for_category(SceneCategory::Landscapes),
            Self::Wildlife => FocusSceneId::for_category(SceneCategory::Wildlife),
        }
    }
}

/// All 23 bundled Focus / Home scenes across Illustrated, Landscapes, and Wildlife categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum FocusSceneId {
    // Illustrated Nature & Wildlife (11)
    #[default]
    MountainValley,
    SavannaGiraffes,
    ForestElk,
    AlpineEagles,
    CoastalWhale,
    AutumnFox,
    MarshCranes,
    CanyonBighorn,
    WinterWolf,
    MeadowDeer,
    LagoonMacaws,
    // Landscapes & Seascapes Photography (7)
    LakeLouise,
    MistyForest,
    VictoriaFalls,
    NorwayLighthouse,
    RiverSunrise,
    CoralDawn,
    SeychellesSunset,
    // Wildlife Photography (5)
    ChobeElephants,
    AlpineIbex,
    RedDeer,
    WhiteEgret,
    RedFoxSnow,
}

const ALL_SCENES: [FocusSceneId; 23] = [
    FocusSceneId::MountainValley,
    FocusSceneId::SavannaGiraffes,
    FocusSceneId::ForestElk,
    FocusSceneId::AlpineEagles,
    FocusSceneId::CoastalWhale,
    FocusSceneId::AutumnFox,
    FocusSceneId::MarshCranes,
    FocusSceneId::CanyonBighorn,
    FocusSceneId::WinterWolf,
    FocusSceneId::MeadowDeer,
    FocusSceneId::LagoonMacaws,
    FocusSceneId::LakeLouise,
    FocusSceneId::MistyForest,
    FocusSceneId::VictoriaFalls,
    FocusSceneId::NorwayLighthouse,
    FocusSceneId::RiverSunrise,
    FocusSceneId::CoralDawn,
    FocusSceneId::SeychellesSunset,
    FocusSceneId::ChobeElephants,
    FocusSceneId::AlpineIbex,
    FocusSceneId::RedDeer,
    FocusSceneId::WhiteEgret,
    FocusSceneId::RedFoxSnow,
];

const ILLUSTRATED_SCENES: [FocusSceneId; 11] = [
    FocusSceneId::MountainValley,
    FocusSceneId::SavannaGiraffes,
    FocusSceneId::ForestElk,
    FocusSceneId::AlpineEagles,
    FocusSceneId::CoastalWhale,
    FocusSceneId::AutumnFox,
    FocusSceneId::MarshCranes,
    FocusSceneId::CanyonBighorn,
    FocusSceneId::WinterWolf,
    FocusSceneId::MeadowDeer,
    FocusSceneId::LagoonMacaws,
];

const LANDSCAPE_SCENES: [FocusSceneId; 7] = [
    FocusSceneId::LakeLouise,
    FocusSceneId::MistyForest,
    FocusSceneId::VictoriaFalls,
    FocusSceneId::NorwayLighthouse,
    FocusSceneId::RiverSunrise,
    FocusSceneId::CoralDawn,
    FocusSceneId::SeychellesSunset,
];

const WILDLIFE_SCENES: [FocusSceneId; 5] = [
    FocusSceneId::ChobeElephants,
    FocusSceneId::AlpineIbex,
    FocusSceneId::RedDeer,
    FocusSceneId::WhiteEgret,
    FocusSceneId::RedFoxSnow,
];

/// Available auto-swap loop interval presets (in seconds; `0` disables automatic looping).
pub(crate) const SCENE_LOOP_INTERVALS: &[u16] = &[0, 5, 10, 15, 30, 60, 300];

/// Formats any loop interval in seconds (`0` = Off, arbitrary custom values like `45s`, `1m 30s`, `2m`, `1h`).
#[must_use]
pub(crate) fn format_loop_interval(secs: u16) -> String {
    if secs == 0 {
        return "Off".to_owned();
    }
    if secs < 60 {
        return format!("{secs}s");
    }
    if secs.is_multiple_of(3_600) {
        return format!("{}h", secs / 3_600);
    }
    if secs.is_multiple_of(60) {
        return format!("{}m", secs / 60);
    }
    format!("{}m {}s", secs / 60, secs % 60)
}

/// Cycles to the next loop interval preset when toggled from the Home/Today card.
#[must_use]
pub(crate) const fn next_loop_interval(cur: u16) -> u16 {
    match cur {
        0 => 5,
        5 => 10,
        10 => 15,
        15 => 30,
        30 => 60,
        60 => 300,
        _ => 0,
    }
}

impl FocusSceneId {
    /// Returns all 23 bundled scenes.
    #[must_use]
    pub(crate) const fn all() -> &'static [Self] {
        &ALL_SCENES
    }

    /// Returns all bundled scenes belonging to `category`.
    #[must_use]
    pub(crate) const fn for_category(category: SceneCategory) -> &'static [Self] {
        match category {
            SceneCategory::Illustrated => &ILLUSTRATED_SCENES,
            SceneCategory::Landscapes => &LANDSCAPE_SCENES,
            SceneCategory::Wildlife => &WILDLIFE_SCENES,
        }
    }

    /// Zero-based index into `ALL_SCENES`.
    #[must_use]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::MountainValley => 0,
            Self::SavannaGiraffes => 1,
            Self::ForestElk => 2,
            Self::AlpineEagles => 3,
            Self::CoastalWhale => 4,
            Self::AutumnFox => 5,
            Self::MarshCranes => 6,
            Self::CanyonBighorn => 7,
            Self::WinterWolf => 8,
            Self::MeadowDeer => 9,
            Self::LagoonMacaws => 10,
            Self::LakeLouise => 11,
            Self::MistyForest => 12,
            Self::VictoriaFalls => 13,
            Self::NorwayLighthouse => 14,
            Self::RiverSunrise => 15,
            Self::CoralDawn => 16,
            Self::SeychellesSunset => 17,
            Self::ChobeElephants => 18,
            Self::AlpineIbex => 19,
            Self::RedDeer => 20,
            Self::WhiteEgret => 21,
            Self::RedFoxSnow => 22,
        }
    }

    /// Category this scene belongs to.
    #[must_use]
    pub(crate) const fn category(self) -> SceneCategory {
        match self {
            Self::MountainValley
            | Self::SavannaGiraffes
            | Self::ForestElk
            | Self::AlpineEagles
            | Self::CoastalWhale
            | Self::AutumnFox
            | Self::MarshCranes
            | Self::CanyonBighorn
            | Self::WinterWolf
            | Self::MeadowDeer
            | Self::LagoonMacaws => SceneCategory::Illustrated,
            Self::LakeLouise
            | Self::MistyForest
            | Self::VictoriaFalls
            | Self::NorwayLighthouse
            | Self::RiverSunrise
            | Self::CoralDawn
            | Self::SeychellesSunset => SceneCategory::Landscapes,
            Self::ChobeElephants
            | Self::AlpineIbex
            | Self::RedDeer
            | Self::WhiteEgret
            | Self::RedFoxSnow => SceneCategory::Wildlife,
        }
    }

    /// Returns `true` for real-world photographs (which receive a stronger readability scrim).
    #[must_use]
    pub(crate) const fn is_photo(self) -> bool {
        !matches!(self.category(), SceneCategory::Illustrated)
    }

    /// Display name for Settings, Home card caption, and accessibility labels.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::MountainValley => "Mountain Valley",
            Self::SavannaGiraffes => "Savanna Giraffes",
            Self::ForestElk => "Misty Cedar Elk",
            Self::AlpineEagles => "Alpine Lake Eagles",
            Self::CoastalWhale => "Coastal Whale",
            Self::AutumnFox => "Autumn Valley Fox",
            Self::MarshCranes => "Misty Marsh Cranes",
            Self::CanyonBighorn => "Red Rock Bighorn",
            Self::WinterWolf => "Winter Ridge Wolf",
            Self::MeadowDeer => "Wildflower Meadow Deer",
            Self::LagoonMacaws => "Rainforest Macaws",
            Self::LakeLouise => "Lake Louise, Banff",
            Self::MistyForest => "Misty Forest Sunbeams",
            Self::VictoriaFalls => "Victoria Falls",
            Self::NorwayLighthouse => "Kjeungskjaer Lighthouse",
            Self::RiverSunrise => "Mekong River Sunrise",
            Self::CoralDawn => "Foggy Coral Dawn",
            Self::SeychellesSunset => "Seychelles Sunset",
            Self::ChobeElephants => "Chobe Elephants",
            Self::AlpineIbex => "Swiss Alpine Ibex",
            Self::RedDeer => "Wild Red Deer",
            Self::WhiteEgret => "Great White Egret",
            Self::RedFoxSnow => "Red Fox in Snow",
        }
    }

    /// Attribution line for Wikimedia Commons Featured Pictures (`CC BY-SA 4.0`).
    #[must_use]
    pub(crate) const fn credit(self) -> Option<&'static str> {
        match self {
            Self::LakeLouise => Some("Chensiyuan | CC BY-SA 4.0"),
            Self::MistyForest => Some("Kuhnmi | CC BY-SA 4.0"),
            Self::VictoriaFalls => Some("Diego Delso | CC BY-SA 4.0"),
            Self::NorwayLighthouse => Some("Gordon Leggett | CC BY-SA 4.0"),
            Self::RiverSunrise => Some("Basile Morin | CC BY-SA 4.0"),
            Self::CoralDawn => Some("Abdul Momin | CC BY-SA 4.0"),
            Self::SeychellesSunset => Some("Giles Laurent | CC BY-SA 4.0"),
            Self::ChobeElephants => Some("Diego Delso | CC BY-SA 4.0"),
            Self::AlpineIbex => Some("Giles Laurent | CC BY-SA 4.0"),
            Self::RedDeer => Some("Giles Laurent | CC BY-SA 4.0"),
            Self::WhiteEgret => Some("Tomascastelazo | CC BY-SA 4.0"),
            Self::RedFoxSnow => Some("ClaudiaTen | CC BY-SA 4.0"),
            _ => None,
        }
    }

    /// Raw embedded image bytes and MIME type.
    #[must_use]
    pub(crate) const fn raw_asset(self) -> (&'static [u8], &'static str) {
        match self {
            Self::MountainValley => (
                include_bytes!("../../assets/focus_scene.webp"),
                "image/webp",
            ),
            Self::SavannaGiraffes => (
                include_bytes!("../../assets/scenes/illus_01_savanna_giraffes.jpg"),
                "image/jpeg",
            ),
            Self::ForestElk => (
                include_bytes!("../../assets/scenes/illus_02_forest_elk.jpg"),
                "image/jpeg",
            ),
            Self::AlpineEagles => (
                include_bytes!("../../assets/scenes/illus_03_alpine_eagles.jpg"),
                "image/jpeg",
            ),
            Self::CoastalWhale => (
                include_bytes!("../../assets/scenes/illus_04_coastal_whale.jpg"),
                "image/jpeg",
            ),
            Self::AutumnFox => (
                include_bytes!("../../assets/scenes/illus_05_autumn_fox.jpg"),
                "image/jpeg",
            ),
            Self::MarshCranes => (
                include_bytes!("../../assets/scenes/illus_06_marsh_cranes.jpg"),
                "image/jpeg",
            ),
            Self::CanyonBighorn => (
                include_bytes!("../../assets/scenes/illus_07_canyon_bighorn.jpg"),
                "image/jpeg",
            ),
            Self::WinterWolf => (
                include_bytes!("../../assets/scenes/illus_08_winter_wolf.jpg"),
                "image/jpeg",
            ),
            Self::MeadowDeer => (
                include_bytes!("../../assets/scenes/illus_09_meadow_deer.jpg"),
                "image/jpeg",
            ),
            Self::LagoonMacaws => (
                include_bytes!("../../assets/scenes/illus_10_lagoon_macaws.jpg"),
                "image/jpeg",
            ),
            Self::LakeLouise => (
                include_bytes!("../../assets/scenes/photo_01_lake_louise.jpg"),
                "image/jpeg",
            ),
            Self::MistyForest => (
                include_bytes!("../../assets/scenes/photo_05_misty_forest.jpg"),
                "image/jpeg",
            ),
            Self::VictoriaFalls => (
                include_bytes!("../../assets/scenes/photo_06_victoria_falls.jpg"),
                "image/jpeg",
            ),
            Self::NorwayLighthouse => (
                include_bytes!("../../assets/scenes/photo_07_norway_lighthouse.jpg"),
                "image/jpeg",
            ),
            Self::RiverSunrise => (
                include_bytes!("../../assets/scenes/photo_09_river_sunrise.jpg"),
                "image/jpeg",
            ),
            Self::CoralDawn => (
                include_bytes!("../../assets/scenes/photo_11_coral_dawn.jpg"),
                "image/jpeg",
            ),
            Self::SeychellesSunset => (
                include_bytes!("../../assets/scenes/photo_12_seychelles_sunset.jpg"),
                "image/jpeg",
            ),
            Self::ChobeElephants => (
                include_bytes!("../../assets/scenes/photo_02_chobe_elephants.jpg"),
                "image/jpeg",
            ),
            Self::AlpineIbex => (
                include_bytes!("../../assets/scenes/photo_03_alpine_ibex.jpg"),
                "image/jpeg",
            ),
            Self::RedDeer => (
                include_bytes!("../../assets/scenes/photo_04_red_deer.jpg"),
                "image/jpeg",
            ),
            Self::WhiteEgret => (
                include_bytes!("../../assets/scenes/photo_08_white_egret.jpg"),
                "image/jpeg",
            ),
            Self::RedFoxSnow => (
                include_bytes!("../../assets/scenes/photo_10_red_fox.jpg"),
                "image/jpeg",
            ),
        }
    }

    /// Lazily encodes and caches this scene's `data:image/...;base64,...` URI.
    #[must_use]
    pub(crate) fn data_uri(self) -> &'static str {
        static CACHE: [OnceLock<String>; 23] = [const { OnceLock::new() }; 23];
        CACHE[self.index()]
            .get_or_init(|| {
                let (bytes, mime) = self.raw_asset();
                let encoded = BASE64_STD.encode(bytes);
                format!("data:{mime};base64,{encoded}")
            })
            .as_str()
    }

    /// Advances forward or backward within `scope`, wrapping around cleanly.
    #[must_use]
    pub(crate) fn step_in_scope(self, scope: SceneLoopScope, forward: bool) -> Self {
        let pool = scope.scenes();
        let len = pool.len();
        if len == 0 {
            return Self::MountainValley;
        }
        match pool.iter().position(|&s| s == self) {
            Some(pos) => {
                let next_idx = if forward {
                    (pos + 1) % len
                } else {
                    (pos + len - 1) % len
                };
                pool[next_idx]
            }
            None => pool[0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_23_scenes_have_valid_headers_and_partition_cleanly_by_category() {
        assert_eq!(FocusSceneId::all().len(), 23);
        let cat_total = FocusSceneId::for_category(SceneCategory::Illustrated).len()
            + FocusSceneId::for_category(SceneCategory::Landscapes).len()
            + FocusSceneId::for_category(SceneCategory::Wildlife).len();
        assert_eq!(cat_total, 23);

        for &scene in FocusSceneId::all() {
            let (bytes, mime) = scene.raw_asset();
            assert!(bytes.len() > 20_000, "{} unexpectedly tiny", scene.label());
            if mime == "image/webp" {
                assert_eq!(&bytes[..4], b"RIFF");
                assert_eq!(&bytes[8..12], b"WEBP");
            } else {
                assert_eq!(mime, "image/jpeg");
                assert_eq!(&bytes[..2], &[0xFF, 0xD8], "{} not JPEG", scene.label());
            }
            if scene.is_photo() {
                assert!(
                    scene.credit().is_some(),
                    "{} missing CC credit",
                    scene.label()
                );
            }
        }

        // Verify wrap-around stepping in both All and single-category scopes.
        assert_eq!(
            FocusSceneId::RedFoxSnow.step_in_scope(SceneLoopScope::All, true),
            FocusSceneId::MountainValley
        );
        assert_eq!(
            FocusSceneId::MountainValley.step_in_scope(SceneLoopScope::All, false),
            FocusSceneId::RedFoxSnow
        );
        assert_eq!(
            FocusSceneId::RedFoxSnow.step_in_scope(SceneLoopScope::Wildlife, true),
            FocusSceneId::ChobeElephants
        );
    }
}
