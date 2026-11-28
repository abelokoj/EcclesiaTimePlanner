//! Windows OS bridge: WinRT `ScheduledToastNotification` XML generation, the 5-minute
//! sleep-window Waitable Timer fallback rule, `WDA_EXCLUDEFROMCAPTURE` privacy contract,
//! and clipboard history exclusion metadata.

use std::fmt::Write as _;
use std::time::Duration;

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

use crate::NotificationPrivacy;
use crate::scheduler::{AlertKind, LiveCountdownPayload, RedactedAlert, VaultLockState};
use crate::security::PrivacyScreenState;

/// Looping WinRT alarm sound event URI used for alarm and critical timer toasts.
pub const WINRT_ALARM_AUDIO_SRC: &str = "ms-winsoundevent:Notification.Looping.Alarm";

/// Standard WinRT reminder sound event URI.
pub const WINRT_REMINDER_AUDIO_SRC: &str = "ms-winsoundevent:Notification.Reminder";

/// Windows sleep-window threshold (5 minutes) within which WinRT scheduled toasts alone
/// may miss a Modern Standby wake and require a Win32 Waitable Timer fallback.
pub const WINDOWS_SLEEP_WINDOW_SECS: u64 = 5 * 60;

/// Win32 `SetWindowDisplayAffinity` flag excluding a window from screen capture and screenshots.
pub const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

/// Win32 `SetWindowDisplayAffinity` flag restoring normal window capture.
pub const WDA_NONE: u32 = 0x0000_0000;

/// Windows clipboard format name that prevents Clipboard History and Cloud Clipboard sync.
pub const CLIPBOARD_EXCLUDE_MONITOR_FORMAT: &str = "ExcludeClipboardContentFromMonitorProcessing";

/// Windows clipboard format name whose 0-byte `DWORD(0)` value blocks local Clipboard History.
pub const CLIPBOARD_CAN_INCLUDE_HISTORY_FORMAT: &str = "CanIncludeInClipboardHistory";

/// Maximum length of a WinRT Toast `Tag` identifier on Windows 10/11.
const MAX_WINRT_TAG_LEN: usize = 64;

/// Delivery strategy selected for a Windows scheduled alarm or notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowsDeliveryStrategy {
    /// Alert is outside the 5-minute sleep window; WinRT `ScheduledToastNotification` suffices.
    ScheduledToastOnly,
    /// Alert falls within the 5-minute sleep window; arm a Win32 Waitable Timer alongside the toast.
    NeedsWaitableTimerFallback,
}

/// Validated WinRT `ScheduledToastNotification` specification ready for native dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsToastNotification {
    /// WinRT Toast `Tag` (sanitized and capped at 64 ASCII characters).
    pub tag: String,
    /// WinRT Toast `Group` namespace (`"ecclesia-alerts"`).
    pub group: String,
    /// Physical UTC instant when the toast is scheduled to appear.
    pub fire_at: AbsoluteInstant,
    /// Well-formed, XML-escaped WinRT Toast XML payload.
    pub xml: String,
    /// Whether the caller must also arm a Win32 Waitable Timer for the 5-minute sleep window.
    pub delivery_strategy: WindowsDeliveryStrategy,
}

/// Windows Privacy Screen and ephemeral clipboard metadata contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowsPrivacyContract {
    /// Argument passed to `SetWindowDisplayAffinity(hwnd, display_affinity)`.
    pub display_affinity: u32,
    /// Clipboard format registered with `RegisterClipboardFormatW` to exclude monitor processing.
    pub exclude_monitor_format: &'static str,
    /// Clipboard format registered with `RegisterClipboardFormatW` to block Clipboard History.
    pub exclude_history_format: &'static str,
}

/// Computes the Windows Privacy Screen and clipboard-protection contract for `state`.
#[must_use]
pub const fn privacy_contract(state: PrivacyScreenState) -> WindowsPrivacyContract {
    let display_affinity = match state {
        PrivacyScreenState::Enabled => WDA_EXCLUDEFROMCAPTURE,
        PrivacyScreenState::Disabled => WDA_NONE,
    };
    WindowsPrivacyContract {
        display_affinity,
        exclude_monitor_format: CLIPBOARD_EXCLUDE_MONITOR_FORMAT,
        exclude_history_format: CLIPBOARD_CAN_INCLUDE_HISTORY_FORMAT,
    }
}

/// Escapes `input` for safe embedding inside XML text nodes and double-quoted attributes,
/// stripping illegal XML 1.0 control characters.
#[must_use]
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Strip forbidden XML 1.0 C0 control characters while preserving tab, LF, CR.
            '\u{0000}'..='\u{0008}' | '\u{000B}' | '\u{000C}' | '\u{000E}'..='\u{001F}' => {}
            _ => out.push(ch),
        }
    }
    out
}

/// Builds a WinRT `ScheduledToastNotification` XML payload and evaluates the 5-minute
/// sleep-window rule (`WindowsDeliveryStrategy::NeedsWaitableTimerFallback`).
#[must_use]
pub fn build_scheduled_toast(
    alert: &RedactedAlert,
    now: AbsoluteInstant,
) -> WindowsToastNotification {
    let is_alarm_scenario = matches!(alert.kind, AlertKind::Alarm | AlertKind::Timer);
    let scenario = if is_alarm_scenario {
        "alarm"
    } else {
        "reminder"
    };

    let launch_attr = escape_xml(&format!(
        "action=open&kind={}&id={}",
        alert.kind.wire_name(),
        alert.id
    ));
    let escaped_title = escape_xml(&alert.title);
    let escaped_body = alert.body.as_deref().map(escape_xml);

    let mut xml = String::with_capacity(512);
    let _ = write!(
        xml,
        r#"<toast scenario="{scenario}" launch="{launch_attr}"><visual><binding template="ToastGeneric"><text>{escaped_title}</text>"#
    );
    if let Some(body) = escaped_body {
        let _ = write!(xml, "<text>{body}</text>");
    }
    xml.push_str("</binding></visual>");

    if is_alarm_scenario {
        let _ = write!(xml, r#"<audio src="{WINRT_ALARM_AUDIO_SRC}" loop="true"/>"#);
    } else {
        let _ = write!(
            xml,
            r#"<audio src="{WINRT_REMINDER_AUDIO_SRC}" loop="false"/>"#
        );
    }

    xml.push_str("<actions>");
    if let Some(snooze) = alert.snooze_minutes {
        let default_snooze = snooze.max(1);
        let _ = write!(
            xml,
            r#"<input id="snoozeTime" type="selection" defaultInput="{default_snooze}">"#
        );
        for option in snooze_choices(default_snooze) {
            let _ = write!(
                xml,
                r#"<selection id="{option}" content="{option} minutes"/>"#
            );
        }
        xml.push_str("</input>");
        xml.push_str(
            r#"<action activationType="system" arguments="snooze" hint-inputId="snoozeTime" content="Snooze"/>"#,
        );
    }
    xml.push_str(r#"<action activationType="system" arguments="dismiss" content="Dismiss"/>"#);
    xml.push_str("</actions></toast>");

    let delivery_strategy = select_delivery_strategy(alert, now);

    WindowsToastNotification {
        tag: sanitize_toast_tag(&alert.id),
        group: "ecclesia-alerts".to_owned(),
        fire_at: alert.fire_at,
        xml,
        delivery_strategy,
    }
}

/// Formats a compact Windows system tray tooltip string respecting notification privacy.
#[must_use]
pub fn format_tray_tooltip(
    payload: &LiveCountdownPayload,
    now: AbsoluteInstant,
    privacy: NotificationPrivacy,
    vault_lock_state: VaultLockState,
) -> String {
    let clock = payload.formatted_clock(now);
    let label = payload.display_title(privacy, vault_lock_state);
    format!("Ecclesia: {clock} ({label})")
}

fn select_delivery_strategy(
    alert: &RedactedAlert,
    now: AbsoluteInstant,
) -> WindowsDeliveryStrategy {
    let lead_time = alert.fire_at.saturating_elapsed_since(now);
    if lead_time <= Duration::from_secs(WINDOWS_SLEEP_WINDOW_SECS) {
        WindowsDeliveryStrategy::NeedsWaitableTimerFallback
    } else {
        WindowsDeliveryStrategy::ScheduledToastOnly
    }
}

fn snooze_choices(default_minutes: u16) -> Vec<u16> {
    let mut choices = vec![default_minutes, 5, 9, 15, 30];
    choices.sort_unstable();
    choices.dedup();
    choices
}

fn sanitize_toast_tag(raw_id: &str) -> String {
    let cleaned: String = raw_id
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        .take(MAX_WINRT_TAG_LEN)
        .collect();
    if cleaned.is_empty() {
        let digest = blake3::hash(raw_id.as_bytes());
        let hex = digest.to_hex();
        hex.as_str().chars().take(16).collect()
    } else {
        cleaned
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<WindowsDeliveryStrategy>();
    assert_send_sync::<WindowsToastNotification>();
    assert_send_sync::<WindowsPrivacyContract>();
};
