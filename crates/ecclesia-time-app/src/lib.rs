//! Pure Rust NSH v0.7.2 application root for Ecclesia Time Planner.

use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

mod audio_playback;
mod features;
mod persistence;
mod shell;
mod state;
mod ui;

/// Native module entry point referenced by `app/nsh.json`.
#[native_module("ecclesia-time-app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// Root component mounted across Windows, macOS, Linux, Android, and iOS.
#[component]
pub fn App() -> impl IntoElement {
    app_window()
        .id("main")
        .content(move || view().flex_1().p_safe_area().child(shell::shell()))
}
