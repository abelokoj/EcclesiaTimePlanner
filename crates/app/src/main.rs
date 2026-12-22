//! Native desktop launcher for Ecclesia Time Planner (`cargo run -p ecclesia-time-app`).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    env_logger::init();
    let result = platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<ecclesia_time_app::App>()),
        platform::AppOptions {
            title: "Ecclesia Time Planner".to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "org.ecclesiasoftlabs.timeplanner".to_owned(),
            size: (1360, 860),
            notifications: true,
            ..Default::default()
        },
    );
    ecclesia_time_app::finish_staged_update_on_quit();
    result
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!(
    "Run this binary on Windows, macOS, or Linux; use `nsh run --target ios|android` for mobile."
);
