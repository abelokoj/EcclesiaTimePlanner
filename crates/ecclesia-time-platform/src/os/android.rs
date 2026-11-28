//! Android OS bridge: `AlarmManager.setAlarmClock()` intent extras, manifest capability
//! checks (`USE_EXACT_ALARM`, `POST_PROMOTED_NOTIFICATIONS`, `USE_FULL_SCREEN_INTENT`),
//! Android 16 `Notification.ProgressStyle` Promoted Live Update segment builder, and
//! `BOOT_COMPLETED` / `TIME_SET` / `TIMEZONE_CHANGED` / `wasForceStopped()` recovery planning.

use std::collections::BTreeMap;

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

use crate::NotificationPrivacy;
use crate::os::PlatformError;
use crate::scheduler::{LiveCountdownPayload, RedactedAlert, RedactionOutcome, VaultLockState};
use crate::security::ReconcileAction;

/// Android manifest permission for alarm-clock apps exempt from exact-alarm battery restrictions.
pub const PERM_USE_EXACT_ALARM: &str = "android.permission.USE_EXACT_ALARM";

/// Android 16 (API 36) permission required to promote Live Updates to the status bar chip.
pub const PERM_POST_PROMOTED_NOTIFICATIONS: &str = "android.permission.POST_PROMOTED_NOTIFICATIONS";

/// Android 14+ special permission for full-screen wake-up alarm lock-screen intents.
pub const PERM_USE_FULL_SCREEN_INTENT: &str = "android.permission.USE_FULL_SCREEN_INTENT";

/// Android broadcast action used to fire a scheduled Ecclesia alarm.
pub const ANDROID_ACTION_FIRE_ALARM: &str = "dev.ecclesia.timeplanner.ACTION_FIRE_ALARM";

/// Android API level introducing `ApplicationStartInfo.wasForceStopped()` (Android 15).
pub const ANDROID_API_FORCE_STOP_DETECTION: u32 = 35;

/// Android API level introducing `Notification.ProgressStyle` Promoted Live Updates (Android 16).
pub const ANDROID_API_PROMOTED_LIVE_UPDATES: u32 = 36;

/// Neutral track color used for the remaining portion of a two-segment countdown bar.
const REMAINING_TRACK_HEX: &str = "#D8D3C8";

/// Runtime or manifest grant state of a single Android permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AndroidPermissionState {
    /// Permission is declared and granted by the OS.
    Granted,
    /// Permission is missing or revoked by the user.
    Denied,
    /// Permission is not required on this Android API level.
    NotRequiredOnApiLevel,
}

impl AndroidPermissionState {
    /// Returns whether the capability gated by this permission is available.
    #[must_use]
    pub const fn is_satisfied(self) -> bool {
        matches!(self, Self::Granted | Self::NotRequiredOnApiLevel)
    }
}

/// Snapshot of Android API level and alarm/live-update manifest permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AndroidManifestCapabilities {
    /// Device `Build.VERSION.SDK_INT` value (for example, `36` for Android 16).
    pub api_level: u32,
    /// Status of `android.permission.USE_EXACT_ALARM`.
    pub use_exact_alarm: AndroidPermissionState,
    /// Status of `android.permission.POST_PROMOTED_NOTIFICATIONS` (Android 16+).
    pub post_promoted_notifications: AndroidPermissionState,
    /// Status of `android.permission.USE_FULL_SCREEN_INTENT`.
    pub use_full_screen_intent: AndroidPermissionState,
}

impl AndroidManifestCapabilities {
    /// Returns whether `AlarmManager.setAlarmClock()` can schedule exact wake-up alarms.
    #[must_use]
    pub const fn can_schedule_alarm_clock(self) -> bool {
        self.use_exact_alarm.is_satisfied()
    }

    /// Returns whether Android 16 `Notification.ProgressStyle` Promoted Live Updates are available.
    #[must_use]
    pub const fn can_post_promoted_live_update(self) -> bool {
        self.api_level >= ANDROID_API_PROMOTED_LIVE_UPDATES
            && self.post_promoted_notifications.is_satisfied()
    }

    /// Returns whether full-screen lock-screen alarm intents can be displayed.
    #[must_use]
    pub const fn can_show_full_screen_alarm(self) -> bool {
        self.use_full_screen_intent.is_satisfied()
    }

    /// Lists manifest permission strings that must be requested or explained in Settings.
    #[must_use]
    pub fn missing_permissions(self) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if !self.use_exact_alarm.is_satisfied() {
            missing.push(PERM_USE_EXACT_ALARM);
        }
        if self.api_level >= ANDROID_API_PROMOTED_LIVE_UPDATES
            && !self.post_promoted_notifications.is_satisfied()
        {
            missing.push(PERM_POST_PROMOTED_NOTIFICATIONS);
        }
        if !self.use_full_screen_intent.is_satisfied() {
            missing.push(PERM_USE_FULL_SCREEN_INTENT);
        }
        missing
    }
}

/// Pure-Rust specification for scheduling an Android `AlarmManager.setAlarmClock()` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidAlarmClockSpec {
    /// Deterministic `PendingIntent` request code derived from `alert.id`.
    pub request_code: i32,
    /// Trigger timestamp in UTC milliseconds (`AlarmManager.RTC_WAKEUP` epoch).
    pub trigger_at_utc_ms: i64,
    /// Broadcast intent action (`dev.ecclesia.timeplanner.ACTION_FIRE_ALARM`).
    pub action: String,
    /// Deterministic ordered map of Intent extras passed to `EcclesiaAlarmReceiver`.
    pub extras: BTreeMap<String, String>,
    /// Deep-link URI attached to `AlarmClockInfo.showIntent`.
    pub show_intent_deep_link: String,
}

/// Builds an [`AndroidAlarmClockSpec`] from a pre-redacted [`RedactedAlert`].
#[must_use]
pub fn build_alarm_clock_spec(alert: &RedactedAlert) -> AndroidAlarmClockSpec {
    let mut extras = BTreeMap::new();
    extras.insert("alert_id".to_owned(), alert.id.clone());
    extras.insert("kind".to_owned(), alert.kind.wire_name().to_owned());
    extras.insert("title".to_owned(), alert.title.clone());
    if let Some(body) = &alert.body {
        extras.insert("body".to_owned(), body.clone());
    }
    if let Some(sound) = &alert.sound_asset {
        extras.insert("sound_asset".to_owned(), sound.clone());
    }
    if let Some(snooze) = alert.snooze_minutes {
        extras.insert("snooze_minutes".to_owned(), snooze.to_string());
    }
    let redacted_flag = match alert.redaction {
        RedactionOutcome::Redacted => "true",
        RedactionOutcome::Visible => "false",
    };
    extras.insert("redacted".to_owned(), redacted_flag.to_owned());

    AndroidAlarmClockSpec {
        request_code: deterministic_request_code(&alert.id),
        trigger_at_utc_ms: alert.fire_at.utc_ms(),
        action: ANDROID_ACTION_FIRE_ALARM.to_owned(),
        extras,
        show_intent_deep_link: format!("ecclesia://alarm/{}", encode_uri_segment(&alert.id)),
    }
}

/// One colored segment inside an Android 16 `Notification.ProgressStyle` progress bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidProgressSegment {
    /// Human-readable phase label (for example, `"Focus"` or `"Remaining"`).
    pub label: String,
    /// Positive segment weight/length in ProgressStyle units.
    pub length: u32,
    /// Segment color in `#RRGGBB` format.
    pub color_hex: String,
}

/// Optional milestone marker rendered along an Android 16 `Notification.ProgressStyle` bar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidProgressPoint {
    /// Position along `0..=max_progress`.
    pub position: u32,
    /// Marker color in `#RRGGBB` format.
    pub color_hex: String,
}

/// Pure-Rust specification for an Android 16 `Notification.ProgressStyle` Promoted Live Update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidProgressStyleUpdate {
    /// Notification channel ID (`"ecclesia_live_focus"`).
    pub channel_id: String,
    /// Ultra-compact status-bar chip text (for example, `"24:15"`, `<= 7` chars).
    pub short_critical_text: String,
    /// Privacy-checked notification title.
    pub title: String,
    /// Secondary subtitle text.
    pub sub_text: String,
    /// Current progress value within `0..=max_progress`.
    pub progress: u32,
    /// Total sum of all segment lengths.
    pub max_progress: u32,
    /// Whether segments should style dynamically based on current progress.
    pub styled_by_progress: bool,
    /// Ordered progress segments passed to `ProgressStyle.setProgressSegments(...)`.
    pub segments: Vec<AndroidProgressSegment>,
    /// Optional milestone points passed to `ProgressStyle.setProgressPoints(...)`.
    pub points: Vec<AndroidProgressPoint>,
}

/// Builds a two-segment (completed + remaining) Android 16 `Notification.ProgressStyle`
/// Promoted Live Update from a [`LiveCountdownPayload`].
#[must_use]
pub fn build_progress_style_live_update(
    payload: &LiveCountdownPayload,
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> AndroidProgressStyleUpdate {
    let progress = u32::from(payload.progress_per_mille(now));
    let max_progress = 1_000u32;
    let remaining = max_progress.saturating_sub(progress);

    let mut segments = Vec::with_capacity(2);
    if progress > 0 {
        segments.push(AndroidProgressSegment {
            label: "Elapsed".to_owned(),
            length: progress,
            color_hex: payload.accent_hex.clone(),
        });
    }
    if remaining > 0 {
        segments.push(AndroidProgressSegment {
            label: "Remaining".to_owned(),
            length: remaining,
            color_hex: REMAINING_TRACK_HEX.to_owned(),
        });
    }
    if segments.is_empty() {
        segments.push(AndroidProgressSegment {
            label: "Complete".to_owned(),
            length: max_progress,
            color_hex: payload.accent_hex.clone(),
        });
    }

    let clock = payload.formatted_clock(now);
    let title = payload.display_title(privacy, vault_lock_state).to_owned();
    let sub_text = format!("{} · {}", payload.mode_label, clock);

    AndroidProgressStyleUpdate {
        channel_id: "ecclesia_live_focus".to_owned(),
        short_critical_text: compact_chip_text(&clock),
        title,
        sub_text,
        progress,
        max_progress,
        styled_by_progress: true,
        segments,
        points: Vec::new(),
    }
}

/// Builds a multi-phase Android 16 `Notification.ProgressStyle` update (for example,
/// a multi-step routine or Pomodoro + Break timeline) with explicit segments and milestone points.
///
/// # Errors
/// Returns [`PlatformError::InvalidProgressStyle`] if `segments` is empty or any segment has
/// zero length.
pub fn build_segmented_progress_update(
    payload: &LiveCountdownPayload,
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
    segments: Vec<AndroidProgressSegment>,
) -> Result<AndroidProgressStyleUpdate, PlatformError> {
    if segments.is_empty() {
        return Err(PlatformError::InvalidProgressStyle(
            "segments must not be empty".to_owned(),
        ));
    }
    let mut max_progress = 0u32;
    let mut points = Vec::new();
    for (idx, seg) in segments.iter().enumerate() {
        if seg.length == 0 {
            return Err(PlatformError::InvalidProgressStyle(format!(
                "segment '{}' has zero length",
                seg.label
            )));
        }
        max_progress = max_progress.saturating_add(seg.length);
        if idx + 1 < segments.len() {
            points.push(AndroidProgressPoint {
                position: max_progress,
                color_hex: seg.color_hex.clone(),
            });
        }
    }

    let per_mille = u64::from(payload.progress_per_mille(now));
    let progress = ((u64::from(max_progress) * per_mille) / 1_000) as u32;
    let clock = payload.formatted_clock(now);
    let title = payload.display_title(privacy, vault_lock_state).to_owned();
    let sub_text = format!("{} · {}", payload.mode_label, clock);

    Ok(AndroidProgressStyleUpdate {
        channel_id: "ecclesia_live_focus".to_owned(),
        short_critical_text: compact_chip_text(&clock),
        title,
        sub_text,
        progress: progress.min(max_progress),
        max_progress,
        styled_by_progress: true,
        segments,
        points,
    })
}

/// Android system broadcast or process-start condition requiring alarm recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AndroidRecoveryTrigger {
    /// `android.intent.action.BOOT_COMPLETED`.
    BootCompleted,
    /// `android.intent.action.TIME_SET`.
    TimeSet,
    /// `android.intent.action.TIMEZONE_CHANGED`.
    TimezoneChanged,
    /// Android 15+ `ApplicationStartInfo.wasForceStopped() == true`.
    ForceStoppedRestart,
}

/// Deterministic recovery plan executed by Android's broadcast/startup bridge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidRecoveryPlan {
    /// Trigger that initiated recovery.
    pub trigger: AndroidRecoveryTrigger,
    /// Whether every upcoming `AlarmManager.setAlarmClock()` entry must be re-registered.
    pub re_register_all_alarm_clocks: bool,
    /// Whether floating wall-clock alarms must be re-resolved against the device timezone.
    pub re_resolve_floating_locals: bool,
    /// Whether active Promoted Live Updates must be republished.
    pub refresh_promoted_live_updates: bool,
    /// Whether the UI should show an informational banner noting alarms were restored after force-stop.
    pub show_force_stop_banner: bool,
    /// Equivalent platform-agnostic [`ReconcileAction`] steps.
    pub actions: Vec<ReconcileAction>,
}

/// Maps an [`AndroidRecoveryTrigger`] to its exact recovery plan.
#[must_use]
pub fn plan_android_recovery(trigger: AndroidRecoveryTrigger) -> AndroidRecoveryPlan {
    match trigger {
        AndroidRecoveryTrigger::BootCompleted => AndroidRecoveryPlan {
            trigger,
            re_register_all_alarm_clocks: true,
            re_resolve_floating_locals: true,
            refresh_promoted_live_updates: true,
            show_force_stop_banner: false,
            actions: vec![
                ReconcileAction::ReArmAllOsAlarms,
                ReconcileAction::ReArmFloatingAlarms,
                ReconcileAction::ReconcileRunningAnchors,
                ReconcileAction::RefreshLiveCountdowns,
            ],
        },
        AndroidRecoveryTrigger::TimeSet => AndroidRecoveryPlan {
            trigger,
            re_register_all_alarm_clocks: true,
            re_resolve_floating_locals: true,
            refresh_promoted_live_updates: true,
            show_force_stop_banner: false,
            actions: vec![
                ReconcileAction::ReconcileRunningAnchors,
                ReconcileAction::ReArmFloatingAlarms,
                ReconcileAction::ReArmAllOsAlarms,
                ReconcileAction::RefreshLiveCountdowns,
            ],
        },
        AndroidRecoveryTrigger::TimezoneChanged => AndroidRecoveryPlan {
            trigger,
            re_register_all_alarm_clocks: false,
            re_resolve_floating_locals: true,
            refresh_promoted_live_updates: true,
            show_force_stop_banner: false,
            actions: vec![
                ReconcileAction::ReArmFloatingAlarms,
                ReconcileAction::RefreshLiveCountdowns,
            ],
        },
        AndroidRecoveryTrigger::ForceStoppedRestart => AndroidRecoveryPlan {
            trigger,
            re_register_all_alarm_clocks: true,
            re_resolve_floating_locals: true,
            refresh_promoted_live_updates: true,
            show_force_stop_banner: true,
            actions: vec![
                ReconcileAction::ReArmAllOsAlarms,
                ReconcileAction::ReArmFloatingAlarms,
                ReconcileAction::ReconcileRunningAnchors,
                ReconcileAction::RefreshLiveCountdowns,
            ],
        },
    }
}

fn deterministic_request_code(alert_id: &str) -> i32 {
    let hash = blake3::hash(alert_id.as_bytes());
    let bytes = hash.as_bytes();
    let raw = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    // Keep non-negative request codes for Android PendingIntent convention.
    raw & 0x7FFF_FFFF
}

fn encode_uri_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            let hi = (byte >> 4) & 0x0F;
            let lo = byte & 0x0F;
            out.push(hex_digit(hi));
            out.push(hex_digit(lo));
        }
    }
    out
}

const fn hex_digit(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        _ => (b'A' + (nibble - 10)) as char,
    }
}

fn compact_chip_text(clock: &str) -> String {
    clock.chars().take(7).collect()
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AndroidPermissionState>();
    assert_send_sync::<AndroidManifestCapabilities>();
    assert_send_sync::<AndroidAlarmClockSpec>();
    assert_send_sync::<AndroidProgressSegment>();
    assert_send_sync::<AndroidProgressPoint>();
    assert_send_sync::<AndroidProgressStyleUpdate>();
    assert_send_sync::<AndroidRecoveryTrigger>();
    assert_send_sync::<AndroidRecoveryPlan>();
};
