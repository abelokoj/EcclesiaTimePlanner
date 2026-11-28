//! Target-gated OS bridges for hardware security, exact alarms, and live countdown surfaces (Phases 1 & 5).

/// Notification lock-screen privacy level (AGENTS.md D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NotificationPrivacy {
    /// Show full task and alarm titles in OS notifications.
    Full,
    /// Show generic non-sensitive alerts while the vault is locked.
    #[default]
    RedactedWhenLocked,
    /// Never write user task or alarm titles to any OS notification daemon.
    AlwaysPrivate,
}
