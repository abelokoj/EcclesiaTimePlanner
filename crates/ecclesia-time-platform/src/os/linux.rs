//! Linux OS bridge: `systemd --user` transient `.timer` + `.service` unit generation for
//! wake-when-closed alarms, D-Bus `org.freedesktop.Notifications` payloads (`urgency = 2`,
//! `snooze`/`dismiss` action pairs), and `org.freedesktop.login1` `PrepareForSleep` resync hooks.

use std::fmt::Write as _;
use std::time::Duration;

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

use crate::NotificationPrivacy;
use crate::os::PlatformError;
use crate::scheduler::{AlertKind, LiveCountdownPayload, RedactedAlert, VaultLockState};
use crate::security::{ReconcileAction, SleepWakeReconciler, SystemClockEvent};

/// Well-known D-Bus name for freedesktop desktop notifications.
pub const FREEDESKTOP_NOTIFICATIONS_BUS: &str = "org.freedesktop.Notifications";

/// Well-known D-Bus object path for freedesktop desktop notifications.
pub const FREEDESKTOP_NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";

/// Well-known D-Bus name for `systemd-logind`.
pub const LOGIN1_BUS: &str = "org.freedesktop.login1";

/// D-Bus interface emitting `PrepareForSleep(bool)` signals.
pub const LOGIN1_MANAGER_INTERFACE: &str = "org.freedesktop.login1.Manager";

/// Signal name emitted by `systemd-logind` before suspend and after resume.
pub const LOGIN1_PREPARE_FOR_SLEEP_SIGNAL: &str = "PrepareForSleep";

/// Well-known D-Bus watcher for KDE/AppIndicator `StatusNotifierItem` (SNI) tray widgets.
pub const SNI_WATCHER_BUS: &str = "org.kde.StatusNotifierWatcher";

/// Freedesktop notification urgency hint byte (`0 = low`, `1 = normal`, `2 = critical`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DesktopUrgency {
    /// Low urgency (`0`).
    Low = 0,
    /// Normal urgency (`1`).
    Normal = 1,
    /// Critical urgency (`2`, bypasses standard auto-expire timeouts).
    Critical = 2,
}

impl DesktopUrgency {
    /// Returns the freedesktop D-Bus `urgency` hint byte.
    #[must_use]
    pub const fn as_byte(self) -> u8 {
        self as u8
    }
}

/// Generated `systemd --user` `.timer` and `.service` unit files for one scheduled alert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemdUserUnitPair {
    /// Sanitized base unit name (without `.timer` / `.service` suffix).
    pub unit_base_name: String,
    /// Filename of the `.timer` unit.
    pub timer_unit_name: String,
    /// Filename of the `.service` unit.
    pub service_unit_name: String,
    /// Exact UTC `OnCalendar=` expression written into the `.timer` unit.
    pub on_calendar_utc: String,
    /// Complete `.timer` unit file contents.
    pub timer_unit_content: String,
    /// Complete `.service` unit file contents.
    pub service_unit_content: String,
}

/// Pure-Rust representation of a D-Bus `org.freedesktop.Notifications.Notify` invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbusNotificationPayload {
    /// Application display name.
    pub app_name: String,
    /// Optional notification ID to replace (`0` creates a new notification).
    pub replaces_id: u32,
    /// Freedesktop icon theme name.
    pub app_icon: String,
    /// Notification summary line (already privacy-redacted).
    pub summary: String,
    /// Notification body text (already privacy-redacted).
    pub body: String,
    /// Ordered `(action_key, localized_label)` pairs (for example, `("snooze", "Snooze")`).
    pub actions: Vec<(String, String)>,
    /// Freedesktop `urgency` hint (`2` for alarms and critical timers).
    pub urgency: DesktopUrgency,
    /// Freedesktop `category` hint (for example, `"alarm.triggered"`).
    pub category: String,
    /// Hint asking the daemon to keep the notification until explicitly dismissed.
    pub resident: bool,
    /// Expire timeout in milliseconds (`0` means never auto-expire for alarms).
    pub expire_timeout_ms: i32,
}

/// Phase reported by `org.freedesktop.login1.Manager.PrepareForSleep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Login1SleepPhase {
    /// System is about to enter suspend/hibernate (`PrepareForSleep(true)`).
    GoingToSleep,
    /// System has just resumed from suspend/hibernate (`PrepareForSleep(false)`).
    ResumedFromSleep,
}

/// Parsed `org.freedesktop.login1` `PrepareForSleep` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrepareForSleepEvent {
    /// Whether the machine is suspending or resuming.
    pub phase: Login1SleepPhase,
    /// Estimated duration spent asleep (zero when entering sleep).
    pub elapsed_sleep: Duration,
    /// Wall-clock instant observed when the signal arrived.
    pub observed_at: AbsoluteInstant,
}

/// Builds a `systemd --user` `.timer` and `.service` unit pair for waking or firing an alert
/// even when the main Ecclesia GUI process is closed.
///
/// All alert identifiers and paths are sanitized to prevent unit-directive or argument injection.
///
/// # Errors
/// Returns [`PlatformError::EmptyIdentifier`] if `alert.id` is empty or
/// [`PlatformError::InvalidExecutablePath`] if `executable_path` is empty or contains newlines/NUL.
pub fn build_systemd_user_units(
    alert: &RedactedAlert,
    executable_path: &str,
) -> Result<SystemdUserUnitPair, PlatformError> {
    if alert.id.trim().is_empty() {
        return Err(PlatformError::EmptyIdentifier);
    }
    let trimmed_exec = executable_path.trim();
    if trimmed_exec.is_empty()
        || trimmed_exec
            .chars()
            .any(|ch| matches!(ch, '\n' | '\r' | '\0'))
    {
        return Err(PlatformError::InvalidExecutablePath(
            executable_path.to_owned(),
        ));
    }

    let safe_id = sanitize_systemd_identifier(&alert.id);
    let unit_base_name = format!("ecclesia-alert-{safe_id}");
    let timer_unit_name = format!("{unit_base_name}.timer");
    let service_unit_name = format!("{unit_base_name}.service");
    let on_calendar_utc = format_systemd_utc_calendar(alert.fire_at);
    let safe_description = sanitize_unit_line(&alert.title);
    let quoted_exec = quote_systemd_exec_arg(trimmed_exec);
    let quoted_id = quote_systemd_exec_arg(&safe_id);

    let mut timer_unit_content = String::with_capacity(256);
    let _ = writeln!(timer_unit_content, "[Unit]");
    let _ = writeln!(
        timer_unit_content,
        "Description=Ecclesia Scheduled Alert ({safe_description})"
    );
    let _ = writeln!(timer_unit_content);
    let _ = writeln!(timer_unit_content, "[Timer]");
    let _ = writeln!(timer_unit_content, "OnCalendar={on_calendar_utc}");
    let _ = writeln!(timer_unit_content, "AccuracySec=1s");
    let _ = writeln!(timer_unit_content, "Persistent=true");
    let _ = writeln!(timer_unit_content, "Unit={service_unit_name}");
    let _ = writeln!(timer_unit_content);
    let _ = writeln!(timer_unit_content, "[Install]");
    let _ = writeln!(timer_unit_content, "WantedBy=timers.target");

    let mut service_unit_content = String::with_capacity(256);
    let _ = writeln!(service_unit_content, "[Unit]");
    let _ = writeln!(
        service_unit_content,
        "Description=Ecclesia Alert Trigger ({safe_description})"
    );
    let _ = writeln!(service_unit_content);
    let _ = writeln!(service_unit_content, "[Service]");
    let _ = writeln!(service_unit_content, "Type=oneshot");
    let _ = writeln!(
        service_unit_content,
        "ExecStart={quoted_exec} --fire-alert {quoted_id}"
    );

    Ok(SystemdUserUnitPair {
        unit_base_name,
        timer_unit_name,
        service_unit_name,
        on_calendar_utc,
        timer_unit_content,
        service_unit_content,
    })
}

/// Builds a D-Bus `org.freedesktop.Notifications` payload with `urgency = 2` and
/// `snooze`/`dismiss` action pairs for alarms and timers.
#[must_use]
pub fn build_dbus_notification(alert: &RedactedAlert) -> DbusNotificationPayload {
    let is_alarm = matches!(alert.kind, AlertKind::Alarm | AlertKind::Timer);
    let urgency = if is_alarm {
        DesktopUrgency::Critical
    } else {
        DesktopUrgency::Normal
    };

    let mut actions = Vec::new();
    if alert.snooze_minutes.is_some() || is_alarm {
        actions.push(("snooze".to_owned(), "Snooze".to_owned()));
    }
    actions.push(("dismiss".to_owned(), "Dismiss".to_owned()));

    let category = match alert.kind {
        AlertKind::Alarm => "alarm.triggered",
        AlertKind::Timer => "timer.completed",
        AlertKind::Reminder | AlertKind::Nag => "reminder",
    };

    DbusNotificationPayload {
        app_name: "Ecclesia Time Planner".to_owned(),
        replaces_id: 0,
        app_icon: "alarm-symbolic".to_owned(),
        summary: alert.title.clone(),
        body: alert.body.clone().unwrap_or_default(),
        actions,
        urgency,
        category: category.to_owned(),
        resident: is_alarm,
        expire_timeout_ms: if is_alarm { 0 } else { 10_000 },
    }
}

/// Formats a compact Linux `StatusNotifierItem` (SNI) label respecting notification privacy.
#[must_use]
pub fn format_sni_label(
    payload: &LiveCountdownPayload,
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> String {
    let clock = payload.formatted_clock(now);
    let label = payload.display_title(privacy, vault_lock_state);
    format!("{clock} · {label}")
}

/// Handles a `systemd-logind` `PrepareForSleep` D-Bus signal and produces deterministic
/// reconciliation actions upon resume.
#[must_use]
pub fn handle_prepare_for_sleep(
    event: PrepareForSleepEvent,
    reconciler: &SleepWakeReconciler,
) -> Vec<ReconcileAction> {
    match event.phase {
        Login1SleepPhase::GoingToSleep => Vec::new(),
        Login1SleepPhase::ResumedFromSleep => {
            reconciler.reconcile(&SystemClockEvent::ResumedFromSleep {
                sleep_duration: event.elapsed_sleep,
                resumed_at: event.observed_at,
            })
        }
    }
}

fn format_systemd_utc_calendar(instant: AbsoluteInstant) -> String {
    let total_secs = instant.utc_ms().div_euclid(1_000);
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_unix_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Howard Hinnant's proleptic Gregorian `civil_from_days` algorithm.
fn civil_from_unix_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

fn sanitize_systemd_identifier(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(48));
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            out.push(ch);
        } else {
            out.push('_');
        }
        if out.len() >= 48 {
            break;
        }
    }
    if out.is_empty() || out.chars().all(|c| c == '_') {
        let digest = blake3::hash(raw.as_bytes());
        digest.to_hex().as_str().chars().take(16).collect()
    } else {
        out
    }
}

fn sanitize_unit_line(raw: &str) -> String {
    raw.chars()
        .map(|ch| match ch {
            '\n' | '\r' | '\0' => ' ',
            _ => ch,
        })
        .collect()
}

fn quote_systemd_exec_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for ch in arg.chars() {
        if matches!(ch, '"' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<DesktopUrgency>();
    assert_send_sync::<SystemdUserUnitPair>();
    assert_send_sync::<DbusNotificationPayload>();
    assert_send_sync::<Login1SleepPhase>();
    assert_send_sync::<PrepareForSleepEvent>();
};
