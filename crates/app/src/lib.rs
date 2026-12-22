//! Pure Rust NSH 0.9 application root for Ecclesia Time Planner v3.

use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

mod audio_playback;
mod data;
mod features;
mod persistence;
mod shell;
mod state;
mod ui;
mod updater;

/// Native module entry point referenced by `app/nsh.json`.
#[native_module("ecclesia-time-app/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// Completes any update staged for "Install on quit" before process exit.
pub fn finish_staged_update_on_quit() {
    updater::finish_staged_on_quit();
}

/// Root component mounted across Windows, macOS, Linux, Android, and iOS.
#[component]
pub fn App() -> impl IntoElement {
    let mut title_bar = TitleBarOptions::default();
    title_bar.style = TitleBarStyle::Hidden;
    title_bar.height = Some(px(40.0));
    let mut attrs = WindowAttributes::default();
    attrs.title_bar = Some(title_bar);

    app_window()
        .id("main")
        .title("Ecclesia Time Planner")
        .attributes(attrs)
        .content(move || view().flex_1().p_safe_area().child(shell::shell()))
}
