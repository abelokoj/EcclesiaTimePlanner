//! Target-gated OS bridges for exact alarms, live countdown surfaces, hardware keystores,
//! privacy screens, ephemeral clipboard guards, and sleep/wake clock reconciliation.
//!
//! All payload builders in this crate are pure Rust with zero external OS SDK build
//! dependencies, allowing every OS bridge (Windows, macOS, Linux, Android, and iOS) to be
//! compiled and unit-tested deterministically from any host platform.

pub mod activity;
pub mod app_icon;
mod day_icon;
pub mod os;
pub mod scheduler;
pub mod security;

use serde::{Deserialize, Serialize};

pub use activity::{
    ForegroundWindowSample, foreground_window_sample, is_excluded_window, os_idle_duration,
};
pub use app_icon::{
    ALL_APP_ICONS, AppIconApplyReport, AppIconError, AppIconGroup, AppIconId, AppIconNote,
    WorldClockDateStyle, apply_app_icon, apply_app_icon_for_date, apply_app_icon_for_day,
    current_app_icon, current_world_clock_date_style, load_saved_app_icon,
    load_saved_world_clock_date_style, local_app_data_dir, restore_saved_app_icon_on_startup,
    save_app_icon_choice, save_world_clock_date_style,
};
pub use day_icon::{current_local_day_of_month, current_local_month_day};

pub use os::{
    AlarmMechanism, LiveSurfaceKind, PlatformCapabilities, PlatformError, PlatformTarget,
    ScreenCaptureProtection, capabilities_for,
};
pub use scheduler::{
    AlertKind, AlertPriority, HorizonDiff, IOS_UN_NOTIFICATION_SLOT_CAP, LiveCountdownPayload,
    PlatformAlertBridge, RedactedAlert, RedactionOutcome, ScheduledAlert, VaultLockState,
    plan_os_horizon, redact_alert, should_redact,
};
pub use security::{
    BiometricPolicy, ClipboardWipeDecision, DEFAULT_CLIPBOARD_WIPE_SECS,
    DEFAULT_CLOCK_SKEW_WARN_SECS, EphemeralClipboardGuard, KeystoreProvider, PrivacyScreenState,
    ReconcileAction, SleepWakeReconciler, SystemClockEvent,
};

/// Notification lock-screen privacy level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NotificationPrivacy {
    /// Show full task and alarm titles in OS notifications.
    Full,
    /// Show generic non-sensitive alerts while the vault is locked.
    #[default]
    RedactedWhenLocked,
    /// Never write user task or alarm titles to any OS notification daemon.
    AlwaysPrivate,
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<NotificationPrivacy>();
};

/// Reads the opt-in automatic update check preference saved during Windows MSI installation
/// (`Software\EcclesiaTimePlanner\Installer\AutoCheckUpdates`, checking HKCU then HKLM).
///
/// Returns `Some(true)` if the user opted in during install, `Some(false)` if explicitly
/// disabled, or `None` when not installed via the Windows MSI (portable / macOS / Linux).
#[must_use]
pub fn installer_auto_check_updates_preference() -> Option<bool> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
        };
        use windows::core::PCWSTR;

        fn read_reg_str(root: HKEY, subkey: &str, name: &str) -> Option<String> {
            let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
            let name_w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            let mut size: u32 = 0;
            // SAFETY: Querying required buffer length with null output pointer.
            let status = unsafe {
                RegGetValueW(
                    root,
                    PCWSTR(subkey_w.as_ptr()),
                    PCWSTR(name_w.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    None,
                    Some(&mut size),
                )
            };
            if status.is_err() || !(2..=4096).contains(&size) {
                return None;
            }
            let mut buf = vec![0u16; (size as usize).div_ceil(2)];
            // SAFETY: Buffer is allocated with at least `size` bytes for REG_SZ output.
            let status = unsafe {
                RegGetValueW(
                    root,
                    PCWSTR(subkey_w.as_ptr()),
                    PCWSTR(name_w.as_ptr()),
                    RRF_RT_REG_SZ,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut size),
                )
            };
            if status.is_err() {
                return None;
            }
            let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            Some(String::from_utf16_lossy(&buf[..end]))
        }

        const SUBKEY: &str = "Software\\EcclesiaTimePlanner\\Installer";
        const VALUE_NAME: &str = "AutoCheckUpdates";
        let raw = read_reg_str(HKEY_CURRENT_USER, SUBKEY, VALUE_NAME)
            .or_else(|| read_reg_str(HKEY_LOCAL_MACHINE, SUBKEY, VALUE_NAME))?;
        match raw.trim() {
            "1" | "true" | "TRUE" => Some(true),
            "0" | "" | "false" | "FALSE" => Some(false),
            _ => None,
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Opens an `https://` URL in the system default web browser.
///
/// Rejects non-HTTPS schemes so only safe external release links can be opened.
pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://")
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err("Only clean https:// URLs can be opened".to_owned());
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open browser: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open browser: {e}"))
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not open browser: {e}"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        Err("Opening external links is not supported on this platform".to_owned())
    }
}
