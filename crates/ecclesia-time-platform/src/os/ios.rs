//! iOS OS bridge: dual-path scheduling supporting iOS 26+ `AlarmKit` (`AlarmAttributes` +
//! `AlarmPresentation` + App Intents) with automatic fallback to iOS 16–18
//! `UNUserNotificationCenter` (64-slot rolling horizon) and `ActivityKit` Dynamic Island
//! Live Activity JSON state.

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

use crate::NotificationPrivacy;
use crate::os::PlatformError;
use crate::os::macos::{
    MACOS_DEFAULT_ALARM_CAF, MACOS_DEFAULT_REMINDER_CAF, MacOsInterruptionLevel,
    normalize_caf_asset,
};
use crate::scheduler::{
    AlertKind, IOS_UN_NOTIFICATION_SLOT_CAP, LiveCountdownPayload, RedactedAlert, ScheduledAlert,
    VaultLockState, plan_os_horizon,
};

/// Minimum iOS major version that exposes Apple's native `AlarmKit` framework.
pub const IOS_ALARM_KIT_MIN_MAJOR: u16 = 26;

/// Default warm accent tint used in `AlarmKit` alert presentations.
pub const IOS_DEFAULT_ALARM_TINT_HEX: &str = "#C85A32";

/// Parsed iOS operating system version (`major.minor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IosOsVersion {
    /// Major iOS release number (for example, `18` or `26`).
    pub major: u16,
    /// Minor iOS release number.
    pub minor: u16,
}

impl IosOsVersion {
    /// Creates an [`IosOsVersion`] from major and minor components.
    #[must_use]
    pub const fn new(major: u16, minor: u16) -> Self {
        Self { major, minor }
    }

    /// Returns whether this iOS version supports native `AlarmKit` (`>= iOS 26`).
    #[must_use]
    pub const fn supports_alarm_kit(self) -> bool {
        self.major >= IOS_ALARM_KIT_MIN_MAJOR
    }
}

/// Active iOS alarm backend chosen dynamically from [`IosOsVersion`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IosAlarmBackendKind {
    /// iOS 26+ `AlarmKit` (`AlarmManager.shared.schedule`, no 64-slot UN cap).
    AlarmKit,
    /// iOS 16–18 `UNUserNotificationCenter` fallback (strict 64-slot rolling horizon).
    UserNotificationCenterFallback,
}

/// Payload mirrored by `EcclesiaAlarmKitBridge.swift` for iOS 26+ `AlarmKit` scheduling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IosAlarmKitPayload {
    /// Stable alert identifier.
    pub alarm_id: String,
    /// Trigger timestamp in UTC milliseconds since epoch.
    pub fire_at_utc_ms: i64,
    /// Privacy-checked presentation title for `AlarmPresentation.Alert`.
    pub title: String,
    /// Optional snooze duration in minutes (`Alarm.CountdownDuration.postAlert`).
    pub snooze_minutes: Option<u16>,
    /// Accent color in `#RRGGBB` format for `AlarmAttributes.tintColor`.
    pub tint_hex: String,
    /// App Intent identifier bound to the Stop button.
    pub stop_intent_identifier: String,
    /// Optional App Intent identifier bound to the secondary Snooze button.
    pub snooze_intent_identifier: Option<String>,
    /// `AlarmPresentation.Alert.SecondaryButtonBehavior` wire value (`"countdown"` or `"none"`).
    pub secondary_button_behavior: String,
}

/// Fallback payload for iOS 16–18 `UNUserNotificationCenter` scheduling.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IosUserNotificationPayload {
    /// Unique `UNNotificationRequest` identifier.
    pub identifier: String,
    /// Privacy-checked notification title.
    pub title: String,
    /// Optional privacy-checked notification body.
    pub body: Option<String>,
    /// Trigger timestamp in UTC milliseconds since epoch.
    pub fire_at_utc_ms: i64,
    /// `UNNotificationInterruptionLevel` wire identifier (`"timeSensitive"` or `"active"`).
    pub interruption_level: String,
    /// Normalized `.caf` sound asset name (`<= 30 s`).
    pub sound_caf_name: String,
}

/// Per-alert dispatch record produced by [`plan_ios_alerts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IosScheduledAlarmDispatch {
    /// Dispatch via iOS 26+ `AlarmKit`.
    AlarmKit(IosAlarmKitPayload),
    /// Dispatch via iOS 16–18 `UNUserNotificationCenter`.
    UserNotification(IosUserNotificationPayload),
}

impl IosScheduledAlarmDispatch {
    /// Returns the alert identifier for either dispatch path.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::AlarmKit(payload) => payload.alarm_id.as_str(),
            Self::UserNotification(payload) => payload.identifier.as_str(),
        }
    }
}

/// Complete incremental iOS scheduling plan emitted by [`plan_ios_alerts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IosHorizonPlan {
    /// Backend selected for the target iOS version.
    pub backend: IosAlarmBackendKind,
    /// Pre-redacted alerts to register on the selected iOS backend.
    pub to_schedule: Vec<IosScheduledAlarmDispatch>,
    /// Previously armed alert IDs to cancel.
    pub to_cancel: Vec<String>,
    /// Unchanged armed alert IDs retained with zero OS churn.
    pub retained_ids: Vec<String>,
    /// Number of future alerts deferred because the iOS 16–18 64-slot cap was reached.
    pub overflow_count: usize,
}

/// Dynamic Island / Lock Screen `ActivityKit` Live Activity JSON state mirrored by Swift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IosActivityKitState {
    /// Non-sensitive mode label (for example, `"Focus"`, `"Break"`, `"Routine"`).
    pub mode_label: String,
    /// Privacy-checked title shown in the Dynamic Island / Lock Screen banner.
    pub display_title: String,
    /// Target countdown Unix epoch in seconds for native SwiftUI `Text(date, style: .timer)`.
    pub target_epoch_seconds: Option<i64>,
    /// Whether the timer anchor is currently paused.
    pub is_paused: bool,
    /// Normalized progress in `0..=1000`.
    pub progress_per_mille: u16,
    /// Theme accent hex color (`#RRGGBB`).
    pub accent_hex: String,
}

impl IosActivityKitState {
    /// Serializes this `ActivityKit` state to compact JSON for crossing the Rust-to-Swift FFI.
    ///
    /// # Errors
    /// Returns [`PlatformError::SerializationFailed`] if JSON serialization fails.
    pub fn to_json(&self) -> Result<String, PlatformError> {
        serde_json::to_string(self)
            .map_err(|err| PlatformError::SerializationFailed(err.to_string()))
    }
}

/// Plans incremental iOS alarm registration using `AlarmKit` on iOS 26+ and automatically
/// falling back to the 64-slot `UNUserNotificationCenter` horizon on iOS 16–18.
#[must_use]
pub fn plan_ios_alerts(
    os_version: IosOsVersion,
    upcoming: &[ScheduledAlert],
    currently_armed: &[RedactedAlert],
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> IosHorizonPlan {
    let (backend, max_slots) = if os_version.supports_alarm_kit() {
        (IosAlarmBackendKind::AlarmKit, usize::MAX)
    } else {
        (
            IosAlarmBackendKind::UserNotificationCenterFallback,
            IOS_UN_NOTIFICATION_SLOT_CAP,
        )
    };

    let diff = plan_os_horizon(
        upcoming,
        currently_armed,
        now,
        max_slots,
        privacy,
        vault_lock_state,
    );

    let to_schedule = diff
        .to_schedule
        .into_iter()
        .map(|alert| match backend {
            IosAlarmBackendKind::AlarmKit => {
                IosScheduledAlarmDispatch::AlarmKit(build_alarm_kit_payload(&alert))
            }
            IosAlarmBackendKind::UserNotificationCenterFallback => {
                IosScheduledAlarmDispatch::UserNotification(build_user_notification_payload(&alert))
            }
        })
        .collect();

    IosHorizonPlan {
        backend,
        to_schedule,
        to_cancel: diff.to_cancel,
        retained_ids: diff.retained_ids,
        overflow_count: diff.overflow_count,
    }
}

/// Builds a privacy-checked [`IosActivityKitState`] payload for the iOS Dynamic Island.
#[must_use]
pub fn build_activity_kit_state(
    payload: &LiveCountdownPayload,
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> IosActivityKitState {
    IosActivityKitState {
        mode_label: payload.mode_label.clone(),
        display_title: payload.display_title(privacy, vault_lock_state).to_owned(),
        target_epoch_seconds: payload.target_epoch_seconds(now),
        is_paused: !payload.anchor.is_running(),
        progress_per_mille: payload.progress_per_mille(now),
        accent_hex: payload.accent_hex.clone(),
    }
}

fn build_alarm_kit_payload(alert: &RedactedAlert) -> IosAlarmKitPayload {
    let has_snooze = alert.snooze_minutes.is_some();
    IosAlarmKitPayload {
        alarm_id: alert.id.clone(),
        fire_at_utc_ms: alert.fire_at.utc_ms(),
        title: alert.title.clone(),
        snooze_minutes: alert.snooze_minutes,
        tint_hex: IOS_DEFAULT_ALARM_TINT_HEX.to_owned(),
        stop_intent_identifier: "StopEcclesiaAlarmIntent".to_owned(),
        snooze_intent_identifier: has_snooze.then(|| "SnoozeEcclesiaAlarmIntent".to_owned()),
        secondary_button_behavior: if has_snooze {
            "countdown".to_owned()
        } else {
            "none".to_owned()
        },
    }
}

fn build_user_notification_payload(alert: &RedactedAlert) -> IosUserNotificationPayload {
    let is_urgent = matches!(
        alert.kind,
        AlertKind::Alarm | AlertKind::Timer | AlertKind::Nag
    );
    let interruption = if is_urgent {
        MacOsInterruptionLevel::TimeSensitive
    } else {
        MacOsInterruptionLevel::Active
    };
    let fallback_sound = if is_urgent {
        MACOS_DEFAULT_ALARM_CAF
    } else {
        MACOS_DEFAULT_REMINDER_CAF
    };

    IosUserNotificationPayload {
        identifier: alert.id.clone(),
        title: alert.title.clone(),
        body: alert.body.clone(),
        fire_at_utc_ms: alert.fire_at.utc_ms(),
        interruption_level: interruption.wire_name().to_owned(),
        sound_caf_name: normalize_caf_asset(alert.sound_asset.as_deref(), fallback_sound),
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<IosOsVersion>();
    assert_send_sync::<IosAlarmBackendKind>();
    assert_send_sync::<IosAlarmKitPayload>();
    assert_send_sync::<IosUserNotificationPayload>();
    assert_send_sync::<IosScheduledAlarmDispatch>();
    assert_send_sync::<IosHorizonPlan>();
    assert_send_sync::<IosActivityKitState>();
};
