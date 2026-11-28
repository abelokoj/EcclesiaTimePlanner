//! Unified cross-platform alarm scheduling, 3-tier notification privacy redaction,
//! rolling OS slot horizon diffing, and live-countdown surface payloads.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use ecclesia_clocks::format_mm_ss;
use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};
use serde::{Deserialize, Serialize};

use crate::NotificationPrivacy;
use crate::os::{PlatformCapabilities, PlatformError, PlatformTarget};

/// Maximum pending local notifications allowed by iOS 16–18 `UNUserNotificationCenter`.
pub const IOS_UN_NOTIFICATION_SLOT_CAP: usize = 64;

/// Category of scheduled alert dispatched to an OS alarm or notification daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AlertKind {
    /// Wake-up or scheduled clock alarm (highest wake-reliability tier).
    Alarm,
    /// Active countdown, Pomodoro, or routine step completion timer.
    Timer,
    /// Scheduled task or calendar block reminder.
    Reminder,
    /// Persistent Due-style follow-up nag cascade alert.
    Nag,
}

impl AlertKind {
    /// Non-sensitive generic title emitted when notification privacy redaction is active.
    #[must_use]
    pub const fn generic_redacted_title(self) -> &'static str {
        match self {
            Self::Alarm => "Ecclesia Alarm",
            Self::Timer => "Ecclesia Timer",
            Self::Reminder => "Ecclesia Reminder",
            Self::Nag => "Ecclesia Follow-up",
        }
    }

    /// Non-sensitive generic body emitted when notification privacy redaction is active.
    #[must_use]
    pub const fn generic_redacted_body(self) -> &'static str {
        match self {
            Self::Alarm => "Open Ecclesia Time Planner to dismiss or snooze.",
            Self::Timer => "Your countdown has finished.",
            Self::Reminder | Self::Nag => "Unlock Ecclesia Time Planner to view details.",
        }
    }

    /// Machine-readable wire label shared with native mobile bridges.
    #[must_use]
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::Alarm => "alarm",
            Self::Timer => "timer",
            Self::Reminder => "reminder",
            Self::Nag => "nag",
        }
    }
}

/// Relative urgency tier used when OS notification slot caps force prioritization.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum AlertPriority {
    /// Informational reminder that can yield slots to higher-urgency alerts.
    Low = 0,
    /// Standard task or calendar reminder.
    #[default]
    Normal = 1,
    /// Time-sensitive timer or nag follow-up.
    High = 2,
    /// Wake-up alarm or critical deadline that must never be evicted by lower tiers.
    Critical = 3,
}

/// Current lock state of the local encrypted vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum VaultLockState {
    /// Vault master key is zeroized; sensitive titles must not leak to OS daemons under
    /// [`NotificationPrivacy::RedactedWhenLocked`].
    #[default]
    Locked,
    /// Vault is actively unlocked by the user.
    Unlocked,
}

/// Whether a [`RedactedAlert`] carries the original user text or generic placeholders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RedactionOutcome {
    /// Original user title and body were preserved.
    Visible,
    /// Original user title and body were replaced with non-sensitive placeholders.
    Redacted,
}

/// Canonical unredacted alert produced by the app domain before crossing any OS boundary.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScheduledAlert {
    /// Stable unique identifier (for example, `alarm:<uuid>:<occurrence>`).
    pub id: String,
    /// Alert category governing wake behavior and OS presentation.
    pub kind: AlertKind,
    /// Exact physical UTC instant when the OS should trigger the alert.
    pub fire_at: AbsoluteInstant,
    /// User-authored title (potentially sensitive; never send raw to OS daemons).
    pub title: String,
    /// Optional user-authored body/notes (potentially sensitive).
    pub body: Option<String>,
    /// Optional bundled or pack audio asset name (for example, `"dawn_chime.caf"`).
    pub sound_asset: Option<String>,
    /// Optional snooze interval in minutes (`None` disables snooze action).
    pub snooze_minutes: Option<u16>,
    /// Urgency tier for OS slot prioritization.
    pub priority: AlertPriority,
}

/// OS-safe alert payload whose title and body have passed through [`redact_alert`].
///
/// Every per-OS payload builder accepts [`RedactedAlert`] rather than [`ScheduledAlert`] so
/// forgetting notification privacy redaction is a compile-time error.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RedactedAlert {
    /// Stable unique identifier.
    pub id: String,
    /// Alert category.
    pub kind: AlertKind,
    /// Exact physical UTC instant when the OS should trigger the alert.
    pub fire_at: AbsoluteInstant,
    /// Safe display title (either original or generic placeholder).
    pub title: String,
    /// Safe optional display body (either original or generic placeholder).
    pub body: Option<String>,
    /// Optional sound asset name.
    pub sound_asset: Option<String>,
    /// Optional snooze duration in minutes.
    pub snooze_minutes: Option<u16>,
    /// Urgency tier.
    pub priority: AlertPriority,
    /// Records whether user text was redacted before leaving the app boundary.
    pub redaction: RedactionOutcome,
}

/// Returns whether user-authored titles must be redacted for the given privacy and lock state.
#[must_use]
pub const fn should_redact(privacy: NotificationPrivacy, vault_lock_state: VaultLockState) -> bool {
    match privacy {
        NotificationPrivacy::Full => false,
        NotificationPrivacy::RedactedWhenLocked => {
            matches!(vault_lock_state, VaultLockState::Locked)
        }
        NotificationPrivacy::AlwaysPrivate => true,
    }
}

/// Applies the 3-tier [`NotificationPrivacy`] policy to `alert` before passing it to an OS bridge.
///
/// Guarantees that neither `alert.title` nor `alert.body` ever appears in the returned
/// [`RedactedAlert`] when [`NotificationPrivacy::AlwaysPrivate`] is active or when
/// [`NotificationPrivacy::RedactedWhenLocked`] is paired with [`VaultLockState::Locked`].
#[must_use]
pub fn redact_alert(
    alert: &ScheduledAlert,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> RedactedAlert {
    if should_redact(privacy, vault_lock_state) {
        RedactedAlert {
            id: alert.id.clone(),
            kind: alert.kind,
            fire_at: alert.fire_at,
            title: alert.kind.generic_redacted_title().to_owned(),
            body: Some(alert.kind.generic_redacted_body().to_owned()),
            sound_asset: alert.sound_asset.clone(),
            snooze_minutes: alert.snooze_minutes,
            priority: alert.priority,
            redaction: RedactionOutcome::Redacted,
        }
    } else {
        RedactedAlert {
            id: alert.id.clone(),
            kind: alert.kind,
            fire_at: alert.fire_at,
            title: alert.title.clone(),
            body: alert.body.clone(),
            sound_asset: alert.sound_asset.clone(),
            snooze_minutes: alert.snooze_minutes,
            priority: alert.priority,
            redaction: RedactionOutcome::Visible,
        }
    }
}

/// Minimal, deterministic diff between the OS's currently armed alerts and the desired horizon.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HorizonDiff {
    /// Previously armed alert IDs whose payloads are unchanged and require no OS call.
    pub retained_ids: Vec<String>,
    /// New or modified alerts to register with the OS, sorted chronologically.
    pub to_schedule: Vec<RedactedAlert>,
    /// Previously armed alert IDs to cancel (dropped from horizon or replaced with updated payload).
    pub to_cancel: Vec<String>,
    /// Count of future alerts excluded solely because `max_slots` was reached.
    pub overflow_count: usize,
}

impl HorizonDiff {
    /// Returns `true` when no OS cancel or schedule operations are needed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.to_schedule.is_empty() && self.to_cancel.is_empty()
    }

    /// Applies this diff to `currently_armed` and returns the resulting armed OS alert set.
    #[must_use]
    pub fn apply(&self, currently_armed: &[RedactedAlert]) -> Vec<RedactedAlert> {
        let cancel_set: BTreeSet<&str> = self.to_cancel.iter().map(String::as_str).collect();
        let mut by_id: BTreeMap<&str, RedactedAlert> = BTreeMap::new();

        for armed in currently_armed {
            if !cancel_set.contains(armed.id.as_str()) {
                by_id.insert(armed.id.as_str(), armed.clone());
            }
        }
        for scheduled in &self.to_schedule {
            by_id.insert(scheduled.id.as_str(), scheduled.clone());
        }

        let mut next: Vec<RedactedAlert> = by_id.into_values().collect();
        next.sort_by(|a, b| {
            (a.fire_at, Reverse(a.priority), a.id.as_str()).cmp(&(
                b.fire_at,
                Reverse(b.priority),
                b.id.as_str(),
            ))
        });
        next
    }
}

/// Plans a deterministic, minimal OS scheduling diff subject to `max_slots`.
///
/// Eligible alerts (`fire_at >= now`) are deduplicated by `id` (keeping the highest-priority
/// earliest instance if duplicates appear), prioritized by `(Reverse(priority), fire_at, id)`
/// so high-priority alarms are never starved by low-priority reminders under slot caps such as
/// iOS 16–18's 64-slot `UNUserNotificationCenter` limit, truncated to `max_slots`, redacted via
/// [`redact_alert`], and sorted chronologically by `(fire_at, Reverse(priority), id)`.
///
/// Re-running `plan_os_horizon` with the output of [`HorizonDiff::apply`] is guaranteed to be
/// idempotent (`is_empty() == true`).
#[must_use]
pub fn plan_os_horizon(
    upcoming: &[ScheduledAlert],
    currently_armed: &[RedactedAlert],
    now: AbsoluteInstant,
    max_slots: usize,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> HorizonDiff {
    // Deduplicate eligible upcoming alerts deterministically by ID.
    let mut eligible_by_id: BTreeMap<&str, &ScheduledAlert> = BTreeMap::new();
    for alert in upcoming {
        if alert.fire_at < now {
            continue;
        }
        eligible_by_id
            .entry(alert.id.as_str())
            .and_modify(|existing| {
                let new_key = (Reverse(alert.priority), alert.fire_at);
                let old_key = (Reverse(existing.priority), existing.fire_at);
                if new_key < old_key {
                    *existing = alert;
                }
            })
            .or_insert(alert);
    }

    let mut prioritized: Vec<&ScheduledAlert> = eligible_by_id.into_values().collect();
    prioritized.sort_by(|a, b| {
        (Reverse(a.priority), a.fire_at, a.id.as_str()).cmp(&(
            Reverse(b.priority),
            b.fire_at,
            b.id.as_str(),
        ))
    });

    let overflow_count = prioritized.len().saturating_sub(max_slots);
    prioritized.truncate(max_slots);

    // Order the chosen horizon chronologically for clean OS registration order.
    prioritized.sort_by(|a, b| {
        (a.fire_at, Reverse(a.priority), a.id.as_str()).cmp(&(
            b.fire_at,
            Reverse(b.priority),
            b.id.as_str(),
        ))
    });

    let desired: Vec<RedactedAlert> = prioritized
        .into_iter()
        .map(|alert| redact_alert(alert, privacy, vault_lock_state))
        .collect();

    let armed_by_id: BTreeMap<&str, &RedactedAlert> = currently_armed
        .iter()
        .map(|alert| (alert.id.as_str(), alert))
        .collect();
    let desired_by_id: BTreeMap<&str, &RedactedAlert> = desired
        .iter()
        .map(|alert| (alert.id.as_str(), alert))
        .collect();

    let mut retained_ids = Vec::new();
    let mut to_cancel = Vec::new();

    for (id, armed) in &armed_by_id {
        match desired_by_id.get(id) {
            Some(wanted) if *armed == *wanted => retained_ids.push((*id).to_owned()),
            Some(_) | None => to_cancel.push((*id).to_owned()),
        }
    }

    let mut to_schedule = Vec::new();
    for wanted in desired {
        match armed_by_id.get(wanted.id.as_str()) {
            Some(armed) if *armed == &wanted => {}
            Some(_) | None => to_schedule.push(wanted),
        }
    }

    HorizonDiff {
        retained_ids,
        to_schedule,
        to_cancel,
        overflow_count,
    }
}

/// Live countdown state rendered on macOS `NSStatusItem`, Windows Tray/Taskbar, Linux SNI,
/// iOS Dynamic Island (`ActivityKit`), and Android 16 Promoted Live Updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveCountdownPayload {
    /// Active task or focus session title (redacted automatically when locked/private).
    pub title: String,
    /// Non-sensitive mode label (for example, `"Focus"`, `"Break"`, `"Routine"`, `"Stopwatch"`).
    pub mode_label: String,
    /// Drift-free anchor describing running/paused countdown or stopwatch state.
    pub anchor: RunningAnchor,
    /// Theme accent color in `#RRGGBB` format for Dynamic Island / Android ProgressStyle tinting.
    pub accent_hex: String,
}

impl LiveCountdownPayload {
    /// Returns the display title respecting [`NotificationPrivacy`] and [`VaultLockState`].
    ///
    /// Never returns `self.title` when redaction is required; falls back to `self.mode_label`
    /// (or `"Focus"` if `mode_label` is empty).
    #[must_use]
    pub fn display_title(
        &self,
        privacy: NotificationPrivacy,
        vault_lock_state: VaultLockState,
    ) -> &str {
        if should_redact(privacy, vault_lock_state) || self.title.trim().is_empty() {
            if self.mode_label.trim().is_empty() {
                "Focus"
            } else {
                self.mode_label.as_str()
            }
        } else {
            self.title.as_str()
        }
    }

    /// Formats the active countdown, overtime (`+MM:SS`), or stopwatch readout at `now`.
    #[must_use]
    pub fn formatted_clock(&self, now: AbsoluteInstant) -> String {
        if self.anchor.target_duration().is_none() {
            return format_duration_clock(self.anchor.elapsed(now));
        }

        let overtime = self.anchor.overtime(now);
        if !overtime.is_zero() {
            return format!("+{}", format_countdown_clock(overtime));
        }

        let remaining = self.anchor.remaining(now).unwrap_or(Duration::ZERO);
        format_countdown_clock(remaining)
    }

    /// Returns normalized completion progress in `0..=1000` (per-mille) for OS progress bars.
    #[must_use]
    pub fn progress_per_mille(&self, now: AbsoluteInstant) -> u16 {
        let clamped = self.anchor.progress(now).clamp(0.0, 1.0);
        let scaled = (f64::from(clamped) * 1000.0).round();
        let bounded = scaled.clamp(0.0, 1000.0);
        // `bounded` is finite and within `0.0..=1000.0`, so conversion to `u16` is exact.
        bounded as u16
    }

    /// Computes the target Unix epoch timestamp in seconds when actively counting down,
    /// enabling native OS timer views (`Text(date, style: .timer)` / Android chronometer) to tick
    /// smoothly without waking the app process every second.
    #[must_use]
    pub fn target_epoch_seconds(&self, now: AbsoluteInstant) -> Option<i64> {
        if !self.anchor.is_running() {
            return None;
        }
        let remaining = self.anchor.remaining(now)?;
        let target_instant = now.saturating_add(remaining);
        Some(target_instant.utc_ms().div_euclid(1_000))
    }
}

fn format_countdown_clock(duration: Duration) -> String {
    let whole_secs = duration.as_secs() + u64::from(duration.subsec_millis() > 0);
    if whole_secs >= 3600 {
        let hours = whole_secs / 3600;
        let minutes = (whole_secs % 3600) / 60;
        let seconds = whole_secs % 60;
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format_mm_ss(duration)
    }
}

fn format_duration_clock(duration: Duration) -> String {
    let whole_secs = duration.as_secs();
    if whole_secs >= 3600 {
        let hours = whole_secs / 3600;
        let minutes = (whole_secs % 3600) / 60;
        let seconds = whole_secs % 60;
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        let minutes = whole_secs / 60;
        let seconds = whole_secs % 60;
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Cross-platform bridge interface implemented by target-specific OS adapters and test fakes.
pub trait PlatformAlertBridge {
    /// Returns the OS target handled by this bridge.
    fn target(&self) -> PlatformTarget;

    /// Returns static and runtime capabilities for this OS bridge.
    fn capabilities(&self) -> PlatformCapabilities;

    /// Applies an incremental [`HorizonDiff`] to the OS alarm/notification daemon.
    ///
    /// # Errors
    /// Returns [`PlatformError`] if the underlying OS scheduler rejects a registration or cancellation.
    fn apply_horizon(&mut self, diff: &HorizonDiff) -> Result<(), PlatformError>;

    /// Updates or clears the OS live-countdown surface (Menu Bar, Tray, SNI, Dynamic Island, or
    /// Android 16 Promoted Live Update).
    ///
    /// # Errors
    /// Returns [`PlatformError`] if the OS live surface rejects the update payload.
    fn update_live_countdown(
        &mut self,
        payload: Option<&LiveCountdownPayload>,
        now: AbsoluteInstant,
        privacy: NotificationPrivacy,
        vault_lock_state: VaultLockState,
    ) -> Result<(), PlatformError>;
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AlertKind>();
    assert_send_sync::<AlertPriority>();
    assert_send_sync::<VaultLockState>();
    assert_send_sync::<RedactionOutcome>();
    assert_send_sync::<ScheduledAlert>();
    assert_send_sync::<RedactedAlert>();
    assert_send_sync::<HorizonDiff>();
    assert_send_sync::<LiveCountdownPayload>();
};
