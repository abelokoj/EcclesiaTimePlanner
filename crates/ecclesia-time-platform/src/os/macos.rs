//! macOS OS bridge: compact `NSStatusItem` Menu Bar formatting, `UNNotificationRequest`
//! payload descriptors (`interruptionLevel = timeSensitive`, `<= 30 s` `.caf` audio),
//! and `NSWindow.sharingType = .none` / `org.nspasteboard.ConcealedType` privacy contracts.

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

use crate::NotificationPrivacy;
use crate::scheduler::{AlertKind, LiveCountdownPayload, RedactedAlert, VaultLockState};
use crate::security::PrivacyScreenState;

/// Maximum custom `.caf` notification sound duration permitted by Apple's `UNNotificationSound`.
pub const MACOS_MAX_CAF_SOUND_SECS: u16 = 30;

/// Default bundled `.caf` alarm sound filename.
pub const MACOS_DEFAULT_ALARM_CAF: &str = "ecclesia_alarm.caf";

/// Default bundled `.caf` reminder sound filename.
pub const MACOS_DEFAULT_REMINDER_CAF: &str = "ecclesia_chime.caf";

/// `NSPasteboard` concealed type marker respected by macOS clipboard managers.
pub const MACOS_PASTEBOARD_CONCEALED_TYPE: &str = "org.nspasteboard.ConcealedType";

/// `NSPasteboard` transient type marker signalling ephemeral clipboard contents.
pub const MACOS_PASTEBOARD_TRANSIENT_TYPE: &str = "org.nspasteboard.TransientType";

/// Maximum title characters displayed inside the compact macOS menu bar status item.
pub const MACOS_STATUS_ITEM_MAX_TITLE_CHARS: usize = 24;

/// `UNNotificationInterruptionLevel` wire value for macOS and iOS user notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MacOsInterruptionLevel {
    /// Standard notification delivery (`"active"`).
    Active,
    /// Time-sensitive delivery capable of breaking through Focus modes (`"timeSensitive"`).
    TimeSensitive,
    /// Critical alert entitlement tier (`"critical"`).
    Critical,
}

impl MacOsInterruptionLevel {
    /// Returns the Apple `UNNotificationInterruptionLevel` identifier string.
    #[must_use]
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::TimeSensitive => "timeSensitive",
            Self::Critical => "critical",
        }
    }
}

/// `NSWindow.SharingType` setting for macOS Privacy Screen enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MacOsWindowSharingType {
    /// Normal OS screen sharing and screenshot capture (`NSWindow.SharingType.readOnly`).
    ReadOnly,
    /// Excludes window content from screenshots and screen recording (`NSWindow.SharingType.none`).
    None,
}

/// Pure-Rust descriptor mirroring an Apple `UNNotificationRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacOsNotificationRequest {
    /// Unique request identifier for `UNUserNotificationCenter`.
    pub identifier: String,
    /// Redacted or visible alert title.
    pub title: String,
    /// Optional redacted or visible alert body.
    pub body: Option<String>,
    /// Physical UTC instant when the notification should fire.
    pub fire_at: AbsoluteInstant,
    /// Notification interruption level (`timeSensitive` for alarms, timers, and nags).
    pub interruption_level: MacOsInterruptionLevel,
    /// Normalized `.caf` sound filename guaranteed to end with `.caf`.
    pub sound_caf_name: String,
    /// Clamped audio clip duration in seconds (`<= 30`).
    pub sound_duration_secs: u16,
    /// Notification action category (`ECCLESIA_ALARM_CATEGORY` or `ECCLESIA_REMINDER_CATEGORY`).
    pub category_identifier: String,
    /// Thread grouping identifier.
    pub thread_identifier: String,
}

/// macOS Privacy Screen and `NSPasteboard` ephemeral clipboard contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MacOsPrivacyContract {
    /// Desired `NSWindow.sharingType` value.
    pub window_sharing_type: MacOsWindowSharingType,
    /// `NSPasteboard.PasteboardType` marking secrets as concealed.
    pub pasteboard_concealed_type: &'static str,
    /// `NSPasteboard.PasteboardType` marking secrets as transient.
    pub pasteboard_transient_type: &'static str,
}

/// Returns the macOS Privacy Screen and pasteboard concealment contract for `state`.
#[must_use]
pub const fn privacy_contract(state: PrivacyScreenState) -> MacOsPrivacyContract {
    let window_sharing_type = match state {
        PrivacyScreenState::Enabled => MacOsWindowSharingType::None,
        PrivacyScreenState::Disabled => MacOsWindowSharingType::ReadOnly,
    };
    MacOsPrivacyContract {
        window_sharing_type,
        pasteboard_concealed_type: MACOS_PASTEBOARD_CONCEALED_TYPE,
        pasteboard_transient_type: MACOS_PASTEBOARD_TRANSIENT_TYPE,
    }
}

/// Formats a compact `NSStatusItem` live Menu Bar string such as `"24:15 · Deep Work"`,
/// redacting the task title to the non-sensitive mode label when locked or private.
#[must_use]
pub fn format_status_item(
    payload: &LiveCountdownPayload,
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> String {
    let clock = payload.formatted_clock(now);
    let raw_label = payload.display_title(privacy, vault_lock_state);
    let label = truncate_menu_bar_label(raw_label, MACOS_STATUS_ITEM_MAX_TITLE_CHARS);
    format!("{clock} · {label}")
}

/// Builds a validated `UNNotificationRequest` descriptor from a [`RedactedAlert`].
///
/// Alarms, timers, and nags receive [`MacOsInterruptionLevel::TimeSensitive`]. Sound assets are
/// normalized to `.caf` and capped at [`MACOS_MAX_CAF_SOUND_SECS`] (30 seconds).
#[must_use]
pub fn build_un_notification_request(
    alert: &RedactedAlert,
    requested_sound_duration_secs: Option<u16>,
) -> MacOsNotificationRequest {
    let is_urgent = matches!(
        alert.kind,
        AlertKind::Alarm | AlertKind::Timer | AlertKind::Nag
    );
    let interruption_level = if is_urgent {
        MacOsInterruptionLevel::TimeSensitive
    } else {
        MacOsInterruptionLevel::Active
    };

    let default_sound = if is_urgent {
        MACOS_DEFAULT_ALARM_CAF
    } else {
        MACOS_DEFAULT_REMINDER_CAF
    };
    let sound_caf_name = normalize_caf_asset(alert.sound_asset.as_deref(), default_sound);
    let sound_duration_secs = requested_sound_duration_secs
        .unwrap_or(MACOS_MAX_CAF_SOUND_SECS)
        .min(MACOS_MAX_CAF_SOUND_SECS);

    let category_identifier = if alert.snooze_minutes.is_some() || is_urgent {
        "ECCLESIA_ALARM_CATEGORY".to_owned()
    } else {
        "ECCLESIA_REMINDER_CATEGORY".to_owned()
    };

    MacOsNotificationRequest {
        identifier: alert.id.clone(),
        title: alert.title.clone(),
        body: alert.body.clone(),
        fire_at: alert.fire_at,
        interruption_level,
        sound_caf_name,
        sound_duration_secs,
        category_identifier,
        thread_identifier: format!("ecclesia.{}", alert.kind.wire_name()),
    }
}

pub(crate) fn normalize_caf_asset(asset: Option<&str>, fallback: &str) -> String {
    let Some(raw) = asset.map(str::trim).filter(|s| !s.is_empty()) else {
        return fallback.to_owned();
    };
    // Keep only safe basename characters so path traversal cannot enter bundle lookups.
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let sanitized: String = base
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        .collect();
    if sanitized.is_empty() {
        return fallback.to_owned();
    }
    if sanitized.ends_with(".caf") {
        sanitized
    } else if let Some((stem, _ext)) = sanitized.rsplit_once('.') {
        if stem.is_empty() {
            fallback.to_owned()
        } else {
            format!("{stem}.caf")
        }
    } else {
        format!("{sanitized}.caf")
    }
}

fn truncate_menu_bar_label(input: &str, max_chars: usize) -> String {
    let trimmed = input.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        return trimmed.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = trimmed.chars().take(keep).collect();
    out.push('…');
    out
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<MacOsInterruptionLevel>();
    assert_send_sync::<MacOsWindowSharingType>();
    assert_send_sync::<MacOsNotificationRequest>();
    assert_send_sync::<MacOsPrivacyContract>();
};
