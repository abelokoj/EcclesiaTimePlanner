//! Per-OS bridge specifications, capability descriptors, and pure-Rust payload builders
//! for Windows, macOS, Linux, Android, and iOS.

pub mod android;
pub mod ios;
pub mod linux;
pub mod macos;
pub mod windows;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::scheduler::IOS_UN_NOTIFICATION_SLOT_CAP;
use crate::security::KeystoreProvider;

/// Errors returned when validating or building OS bridge payloads.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlatformError {
    /// An alert or unit identifier was empty or contained no usable characters.
    #[error("identifier must not be empty")]
    EmptyIdentifier,
    /// An executable path or unit field contained control characters or was empty.
    #[error("invalid executable path: {0}")]
    InvalidExecutablePath(String),
    /// A JSON payload failed serialization.
    #[error("failed to serialize platform payload: {0}")]
    SerializationFailed(String),
    /// A progress segment specification had zero total length or invalid values.
    #[error("invalid progress style specification: {0}")]
    InvalidProgressStyle(String),
}

/// Supported operating system targets for Ecclesia Time Planner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlatformTarget {
    /// Microsoft Windows 10/11 desktop.
    Windows,
    /// Apple macOS desktop.
    MacOs,
    /// Desktop Linux (Wayland/X11 with systemd user session and D-Bus).
    Linux,
    /// Android mobile/tablet.
    Android,
    /// Apple iOS / iPadOS.
    Ios,
}

impl PlatformTarget {
    /// Detects the compile-time target OS.
    #[must_use]
    pub const fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "android")]
        {
            Self::Android
        }
        #[cfg(target_os = "ios")]
        {
            Self::Ios
        }
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            target_os = "android",
            target_os = "ios"
        )))]
        {
            Self::Linux
        }
    }
}

/// Primary OS mechanism used to fire exact alarms when the app is closed or suspended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlarmMechanism {
    /// WinRT `ScheduledToastNotification` (`scenario="alarm"`) + Win32 Waitable Timer fallback.
    WinRtToastAndWaitableTimer,
    /// macOS `UNUserNotificationCenter` (`interruptionLevel = .timeSensitive`).
    MacOsUserNotifications,
    /// Linux `systemd --user` transient `.timer`/`.service` + D-Bus `org.freedesktop.Notifications`.
    LinuxSystemdUserAndDbus,
    /// Android `AlarmManager.setAlarmClock()` with `USE_EXACT_ALARM`.
    AndroidExactAlarmClock,
    /// iOS 26+ `AlarmKit` with automatic fallback to iOS 16–18 `UNUserNotificationCenter` (64 slots).
    IosAlarmKitOrUserNotifications,
}

/// Primary OS surface used to display live ticking countdowns without opening the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LiveSurfaceKind {
    /// Windows system tray icon/tooltip and taskbar progress overlay.
    WindowsTrayAndTaskbar,
    /// macOS menu bar `NSStatusItem`.
    MacOsStatusItem,
    /// Linux freedesktop/KDE `StatusNotifierItem` (SNI).
    LinuxStatusNotifierItem,
    /// Android 16 `Notification.ProgressStyle` Promoted Live Update.
    AndroidPromotedLiveUpdate,
    /// iOS `ActivityKit` Dynamic Island and Lock Screen Live Activity.
    IosDynamicIslandActivityKit,
}

/// OS window-level screenshot and screen-recording protection mechanism.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScreenCaptureProtection {
    /// Windows `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`.
    WindowsExcludeFromCapture,
    /// macOS `NSWindow.sharingType = .none`.
    MacOsWindowSharingNone,
    /// Android `WindowManager.LayoutParams.FLAG_SECURE`.
    AndroidFlagSecure,
    /// iOS snapshot-hiding blur / secure text-field layer shield.
    IosSecureSnapshotShield,
    /// Linux compositor-dependent (no universal cross-compositor screen-capture lock).
    LinuxBestEffortOverlay,
}

/// Declarative summary of exact OS capabilities for a [`PlatformTarget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformCapabilities {
    /// Target OS described by this capability record.
    pub target: PlatformTarget,
    /// Primary exact-alarm mechanism.
    pub alarm_mechanism: AlarmMechanism,
    /// Hard OS cap on pending scheduled notifications, if applicable.
    pub os_notification_slot_cap: Option<usize>,
    /// Live-countdown surface mechanism.
    pub live_surface: LiveSurfaceKind,
    /// Whether the platform supports iOS 26+ `AlarmKit`.
    pub supports_alarm_kit: bool,
    /// Whether alarms can wake or fire reliably when the main app process is closed.
    pub supports_exact_wake_when_closed: bool,
    /// Whether the platform supports Android 16 `Notification.ProgressStyle` Promoted Live Updates.
    pub supports_promoted_live_updates: bool,
    /// Whether the OS exposes a native window capture-exclusion API for Privacy Screen.
    pub supports_privacy_screen: bool,
    /// Specific screen-capture protection contract for this OS.
    pub privacy_screen_mechanism: ScreenCaptureProtection,
    /// Preferred hardware/OS keystore provider on this platform.
    pub primary_keystore: KeystoreProvider,
    /// Whether the OS clipboard supports concealed/exclude-from-history metadata hints.
    pub supports_ephemeral_clipboard_hint: bool,
}

/// Returns the canonical [`PlatformCapabilities`] descriptor for `target`.
#[must_use]
pub const fn capabilities_for(target: PlatformTarget) -> PlatformCapabilities {
    match target {
        PlatformTarget::Windows => PlatformCapabilities {
            target,
            alarm_mechanism: AlarmMechanism::WinRtToastAndWaitableTimer,
            os_notification_slot_cap: None,
            live_surface: LiveSurfaceKind::WindowsTrayAndTaskbar,
            supports_alarm_kit: false,
            supports_exact_wake_when_closed: true,
            supports_promoted_live_updates: false,
            supports_privacy_screen: true,
            privacy_screen_mechanism: ScreenCaptureProtection::WindowsExcludeFromCapture,
            primary_keystore: KeystoreProvider::WindowsTpmHello,
            supports_ephemeral_clipboard_hint: true,
        },
        PlatformTarget::MacOs => PlatformCapabilities {
            target,
            alarm_mechanism: AlarmMechanism::MacOsUserNotifications,
            os_notification_slot_cap: None,
            live_surface: LiveSurfaceKind::MacOsStatusItem,
            supports_alarm_kit: false,
            supports_exact_wake_when_closed: true,
            supports_promoted_live_updates: false,
            supports_privacy_screen: true,
            privacy_screen_mechanism: ScreenCaptureProtection::MacOsWindowSharingNone,
            primary_keystore: KeystoreProvider::AppleSecureEnclave,
            supports_ephemeral_clipboard_hint: true,
        },
        PlatformTarget::Linux => PlatformCapabilities {
            target,
            alarm_mechanism: AlarmMechanism::LinuxSystemdUserAndDbus,
            os_notification_slot_cap: None,
            live_surface: LiveSurfaceKind::LinuxStatusNotifierItem,
            supports_alarm_kit: false,
            supports_exact_wake_when_closed: true,
            supports_promoted_live_updates: false,
            supports_privacy_screen: false,
            privacy_screen_mechanism: ScreenCaptureProtection::LinuxBestEffortOverlay,
            primary_keystore: KeystoreProvider::LinuxSecretService,
            supports_ephemeral_clipboard_hint: false,
        },
        PlatformTarget::Android => PlatformCapabilities {
            target,
            alarm_mechanism: AlarmMechanism::AndroidExactAlarmClock,
            os_notification_slot_cap: None,
            live_surface: LiveSurfaceKind::AndroidPromotedLiveUpdate,
            supports_alarm_kit: false,
            supports_exact_wake_when_closed: true,
            supports_promoted_live_updates: true,
            supports_privacy_screen: true,
            privacy_screen_mechanism: ScreenCaptureProtection::AndroidFlagSecure,
            primary_keystore: KeystoreProvider::AndroidStrongBox,
            supports_ephemeral_clipboard_hint: true,
        },
        PlatformTarget::Ios => PlatformCapabilities {
            target,
            alarm_mechanism: AlarmMechanism::IosAlarmKitOrUserNotifications,
            os_notification_slot_cap: Some(IOS_UN_NOTIFICATION_SLOT_CAP),
            live_surface: LiveSurfaceKind::IosDynamicIslandActivityKit,
            supports_alarm_kit: true,
            supports_exact_wake_when_closed: true,
            supports_promoted_live_updates: false,
            supports_privacy_screen: true,
            privacy_screen_mechanism: ScreenCaptureProtection::IosSecureSnapshotShield,
            primary_keystore: KeystoreProvider::AppleSecureEnclave,
            supports_ephemeral_clipboard_hint: true,
        },
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PlatformError>();
    assert_send_sync::<PlatformTarget>();
    assert_send_sync::<AlarmMechanism>();
    assert_send_sync::<LiveSurfaceKind>();
    assert_send_sync::<ScreenCaptureProtection>();
    assert_send_sync::<PlatformCapabilities>();
};
