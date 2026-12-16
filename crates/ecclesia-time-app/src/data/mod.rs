//! Bundled offline data assets for Ecclesia Time Planner v3.

pub(crate) mod scenes;
pub(crate) mod world_cities;
pub(crate) mod world_map;

pub(crate) use scenes::{
    FocusSceneId, SCENE_LOOP_INTERVALS, SceneCategory, SceneLoopScope, format_loop_interval,
    next_loop_interval,
};

#[cfg(test)]
mod tests {
    use super::FocusSceneId;

    #[test]
    fn focus_scene_webp_has_valid_header_and_data_uri() {
        let (bytes, mime) = FocusSceneId::MountainValley.raw_asset();
        assert_eq!(mime, "image/webp");
        assert!(bytes.len() > 250_000);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WEBP");

        let uri = FocusSceneId::MountainValley.data_uri();
        assert!(uri.starts_with("data:image/webp;base64,UklGR"));
        assert_eq!(uri, FocusSceneId::MountainValley.data_uri());
    }
}
