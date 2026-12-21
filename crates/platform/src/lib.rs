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
