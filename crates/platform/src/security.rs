//! Hardware keystore classification, biometric policy, privacy screen state,
//! ephemeral clipboard wiping, and system clock/sleep-wake reconciliation.

use std::fmt;
use std::time::Duration;

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

/// Default automatic wipe delay for secrets copied to the OS clipboard (30 seconds).
pub const DEFAULT_CLIPBOARD_WIPE_SECS: u64 = 30;

/// Default wall-clock jump threshold that triggers a user-visible clock skew warning (2 minutes).
pub const DEFAULT_CLOCK_SKEW_WARN_SECS: u64 = 120;

/// Hardware or OS credential store used to wrap the local vault master key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeystoreProvider {
    /// Apple Secure Enclave (iOS / Apple Silicon macOS).
    AppleSecureEnclave,
    /// Android StrongBox dedicated hardware security module.
    AndroidStrongBox,
    /// Android Trusted Execution Environment (TEE).
    AndroidTee,
    /// Windows TPM 2.0 backed by Windows Hello.
    WindowsTpmHello,
    /// Windows DPAPI user-profile protection without dedicated TPM attestation.
    WindowsDpapiFallback,
    /// Linux freedesktop Secret Service (`gnome-keyring` / KWallet).
    LinuxSecretService,
    /// Pure software Argon2id key derivation with no OS keystore binding.
    SoftwareArgon2Only,
}

impl KeystoreProvider {
    /// Returns whether key wrapping is enforced by dedicated security hardware.
    #[must_use]
    pub const fn is_hardware_backed(self) -> bool {
        matches!(
            self,
            Self::AppleSecureEnclave
                | Self::AndroidStrongBox
                | Self::AndroidTee
                | Self::WindowsTpmHello
        )
    }

    /// Returns whether the UI must display an honest disclosure explaining that
    /// hardware-isolated biometric key wrapping is unavailable on this device.
    #[must_use]
    pub const fn requires_user_disclosure(self) -> bool {
        !self.is_hardware_backed()
    }

    /// Human-readable short provider label for Settings and diagnostics.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AppleSecureEnclave => "Apple Secure Enclave",
            Self::AndroidStrongBox => "Android StrongBox HSM",
            Self::AndroidTee => "Android Trusted Execution Environment",
            Self::WindowsTpmHello => "Windows TPM 2.0 / Windows Hello",
            Self::WindowsDpapiFallback => "Windows DPAPI (Software Fallback)",
            Self::LinuxSecretService => "Linux Secret Service",
            Self::SoftwareArgon2Only => "Passcode Only (Argon2id)",
        }
    }

    /// Honest security disclosure describing how the local unlock secret is protected.
    #[must_use]
    pub const fn disclosure_message(self) -> &'static str {
        match self {
            Self::AppleSecureEnclave => {
                "Vault unlock key is wrapped inside the Apple Secure Enclave hardware module."
            }
            Self::AndroidStrongBox => {
                "Vault unlock key is wrapped inside the dedicated Android StrongBox hardware chip."
            }
            Self::AndroidTee => {
                "Vault unlock key is wrapped inside the device Trusted Execution Environment."
            }
            Self::WindowsTpmHello => {
                "Vault unlock key is bound to this device's TPM 2.0 via Windows Hello."
            }
            Self::WindowsDpapiFallback => {
                "No TPM/Windows Hello hardware key was detected. Unlock caching uses Windows DPAPI \
                 tied to your OS account; use a strong vault passcode for full protection."
            }
            Self::LinuxSecretService => {
                "Unlock caching uses your desktop Secret Service keyring without dedicated hardware \
                 isolation. Lock your OS session or use passcode-only mode for maximum security."
            }
            Self::SoftwareArgon2Only => {
                "No OS keystore is enabled. Your vault key is derived exclusively in RAM from your \
                 passcode using Argon2id and is never cached on disk."
            }
        }
    }
}

/// Biometric authentication requirement for unlocking an already-initialized vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BiometricPolicy {
    /// Allow hardware biometrics and fall back to the device passcode or vault passcode.
    #[default]
    BiometricWithDevicePasscodeFallback,
    /// Require hardware biometric verification without OS passcode fallback.
    BiometricOnly,
    /// Never invoke OS biometrics; always prompt for the vault passcode.
    PasscodeOnly,
}

/// Desired OS screen-capture and app-switcher privacy mask state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PrivacyScreenState {
    /// Normal OS window capture and switcher previews allowed.
    #[default]
    Disabled,
    /// Block screen capture (`WDA_EXCLUDEFROMCAPTURE`, `NSWindow.sharingType = .none`, `FLAG_SECURE`).
    Enabled,
}

/// Outcome of evaluating an [`EphemeralClipboardGuard`] wipe check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipboardWipeDecision {
    /// No secret copy is currently tracked.
    NotArmed,
    /// Wipe deadline has not yet arrived; caller should re-check after the returned duration.
    WaitRemaining(Duration),
    /// Deadline passed and the clipboard still holds the tracked secret; wipe the clipboard now.
    WipeClipboard,
    /// Clipboard content changed to something else; do not clobber the user's new copy.
    SkipUserReplacedContent,
}

/// Hash-guarded ephemeral clipboard tracker that auto-wipes copied secrets after a TTL
/// without ever retaining the plaintext secret or clobbering unrelated user copies.
#[derive(Clone, PartialEq, Eq)]
pub struct EphemeralClipboardGuard {
    fingerprint: Option<[u8; 32]>,
    copied_at: Option<AbsoluteInstant>,
    ttl: Duration,
}

impl fmt::Debug for EphemeralClipboardGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EphemeralClipboardGuard")
            .field("armed", &self.is_armed())
            .field("copied_at", &self.copied_at)
            .field("ttl", &self.ttl)
            .finish()
    }
}

impl Default for EphemeralClipboardGuard {
    fn default() -> Self {
        Self::with_default_ttl()
    }
}

impl EphemeralClipboardGuard {
    /// Creates an unarmed guard with a custom wipe delay `ttl`.
    #[must_use]
    pub const fn new(ttl: Duration) -> Self {
        Self {
            fingerprint: None,
            copied_at: None,
            ttl,
        }
    }

    /// Creates an unarmed guard using [`DEFAULT_CLIPBOARD_WIPE_SECS`] (30 seconds).
    #[must_use]
    pub const fn with_default_ttl() -> Self {
        Self::new(Duration::from_secs(DEFAULT_CLIPBOARD_WIPE_SECS))
    }

    /// Returns the configured auto-wipe time-to-live.
    #[must_use]
    pub const fn ttl(&self) -> Duration {
        self.ttl
    }

    /// Returns whether a copied secret fingerprint is currently armed for wiping.
    #[must_use]
    pub const fn is_armed(&self) -> bool {
        self.fingerprint.is_some() && self.copied_at.is_some()
    }

    /// Records the BLAKE3 fingerprint of `secret` copied at `now`.
    ///
    /// The plaintext bytes of `secret` are never stored by the guard.
    pub fn record_copy(&mut self, secret: &[u8], now: AbsoluteInstant) {
        let digest = blake3::hash(secret);
        self.fingerprint = Some(*digest.as_bytes());
        self.copied_at = Some(now);
    }

    /// Evaluates whether the OS clipboard should be wiped at `now`, comparing the BLAKE3
    /// fingerprint of `current_clipboard` against the tracked secret in constant time.
    #[must_use]
    pub fn evaluate_wipe(
        &self,
        current_clipboard: &[u8],
        now: AbsoluteInstant,
    ) -> ClipboardWipeDecision {
        let (Some(expected), Some(copied_at)) = (self.fingerprint, self.copied_at) else {
            return ClipboardWipeDecision::NotArmed;
        };

        let elapsed = now.saturating_elapsed_since(copied_at);
        if elapsed < self.ttl {
            return ClipboardWipeDecision::WaitRemaining(self.ttl.saturating_sub(elapsed));
        }

        let observed = blake3::hash(current_clipboard);
        if constant_time_eq_32(&expected, observed.as_bytes()) {
            ClipboardWipeDecision::WipeClipboard
        } else {
            ClipboardWipeDecision::SkipUserReplacedContent
        }
    }

    /// Evaluates the wipe decision and automatically disarms the guard once the deadline
    /// has passed (whether the clipboard was wiped or replaced by the user).
    pub fn evaluate_and_consume(
        &mut self,
        current_clipboard: &[u8],
        now: AbsoluteInstant,
    ) -> ClipboardWipeDecision {
        let decision = self.evaluate_wipe(current_clipboard, now);
        if matches!(
            decision,
            ClipboardWipeDecision::WipeClipboard | ClipboardWipeDecision::SkipUserReplacedContent
        ) {
            self.disarm();
        }
        decision
    }

    /// Clears the tracked fingerprint and timestamp without touching the OS clipboard.
    pub fn disarm(&mut self) {
        self.fingerprint = None;
        self.copied_at = None;
    }
}

fn constant_time_eq_32(lhs: &[u8; 32], rhs: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (a, b) in lhs.iter().zip(rhs.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

/// OS lifecycle or clock disruption observed by a platform listener.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SystemClockEvent {
    /// Device resumed from OS sleep, hibernate, or modern standby.
    ResumedFromSleep {
        /// Approximate time spent asleep.
        sleep_duration: Duration,
        /// Wall-clock instant observed immediately upon resume.
        resumed_at: AbsoluteInstant,
    },
    /// OS default timezone identifier changed (for example, after a flight or DST override).
    TimezoneChanged {
        /// Previously active IANA timezone identifier.
        previous_tz: String,
        /// Newly active IANA timezone identifier.
        current_tz: String,
        /// Wall-clock instant when the timezone change was observed.
        changed_at: AbsoluteInstant,
    },
    /// Wall clock stepped abruptly (NTP jump, manual clock edit, or VM snapshot restore).
    SystemClockJumped {
        /// Signed clock step in milliseconds (negative for backward jump).
        delta_ms: i64,
        /// Wall-clock instant after the jump.
        observed_at: AbsoluteInstant,
    },
    /// Operating system rebooted and transient OS alarm registrations may have been cleared.
    DeviceRebooted {
        /// Wall-clock instant observed after boot.
        booted_at: AbsoluteInstant,
    },
}

/// Deterministic reconciliation step emitted by [`SleepWakeReconciler`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReconcileAction {
    /// Re-resolve `FloatingLocal` alarms in the current timezone and diff the OS horizon.
    ReArmFloatingAlarms,
    /// Re-register all pending OS alarms from encrypted local state (after reboot or force-stop).
    ReArmAllOsAlarms,
    /// Recompute active `RunningAnchor` elapsed/remaining/overtime values against the new instant.
    ReconcileRunningAnchors,
    /// Push refreshed countdown state to Menu Bar, Tray, SNI, Dynamic Island, or Android Live Updates.
    RefreshLiveCountdowns,
    /// Surface a non-blocking warning that the system wall clock jumped significantly.
    WarnClockSkew {
        /// Signed clock jump in milliseconds.
        delta_ms: i64,
    },
}

/// Pure-Rust planner mapping OS sleep/wake, timezone, clock-jump, and reboot events to
/// deterministic reconciliation actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepWakeReconciler {
    skew_warn_threshold: Duration,
}

impl Default for SleepWakeReconciler {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl SleepWakeReconciler {
    /// Creates a reconciler with a custom clock-skew warning threshold.
    #[must_use]
    pub const fn new(skew_warn_threshold: Duration) -> Self {
        Self {
            skew_warn_threshold,
        }
    }

    /// Creates a reconciler using [`DEFAULT_CLOCK_SKEW_WARN_SECS`] (2 minutes).
    #[must_use]
    pub const fn with_defaults() -> Self {
        Self::new(Duration::from_secs(DEFAULT_CLOCK_SKEW_WARN_SECS))
    }

    /// Returns the clock-skew warning threshold.
    #[must_use]
    pub const fn skew_warn_threshold(&self) -> Duration {
        self.skew_warn_threshold
    }

    /// Translates `event` into an ordered list of [`ReconcileAction`]s.
    #[must_use]
    pub fn reconcile(&self, event: &SystemClockEvent) -> Vec<ReconcileAction> {
        match event {
            SystemClockEvent::ResumedFromSleep { .. } => vec![
                ReconcileAction::ReconcileRunningAnchors,
                ReconcileAction::RefreshLiveCountdowns,
                ReconcileAction::ReArmFloatingAlarms,
            ],
            SystemClockEvent::TimezoneChanged {
                previous_tz,
                current_tz,
                ..
            } => {
                if previous_tz == current_tz {
                    Vec::new()
                } else {
                    vec![
                        ReconcileAction::ReArmFloatingAlarms,
                        ReconcileAction::RefreshLiveCountdowns,
                    ]
                }
            }
            SystemClockEvent::SystemClockJumped { delta_ms, .. } => {
                let mut actions = vec![
                    ReconcileAction::ReconcileRunningAnchors,
                    ReconcileAction::ReArmFloatingAlarms,
                    ReconcileAction::RefreshLiveCountdowns,
                ];
                let abs_delta_ms = u128::from(delta_ms.unsigned_abs());
                if abs_delta_ms >= self.skew_warn_threshold.as_millis() {
                    actions.push(ReconcileAction::WarnClockSkew {
                        delta_ms: *delta_ms,
                    });
                }
                actions
            }
            SystemClockEvent::DeviceRebooted { .. } => vec![
                ReconcileAction::ReArmAllOsAlarms,
                ReconcileAction::ReArmFloatingAlarms,
                ReconcileAction::ReconcileRunningAnchors,
                ReconcileAction::RefreshLiveCountdowns,
            ],
        }
    }
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<KeystoreProvider>();
    assert_send_sync::<BiometricPolicy>();
    assert_send_sync::<PrivacyScreenState>();
    assert_send_sync::<EphemeralClipboardGuard>();
    assert_send_sync::<SystemClockEvent>();
    assert_send_sync::<ReconcileAction>();
    assert_send_sync::<SleepWakeReconciler>();
};
