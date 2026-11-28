//! Encrypted multi-backend sync protocol (ECSP v1) and Fast-Lane clock convergence (Phase 6).

/// Supported zero-knowledge remote storage backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackendKind {
    /// Microsoft OneDrive (Graph API `approot` / visible folder).
    OneDrive,
    /// Google Drive (API v3 `appDataFolder` / `drive.file`).
    GoogleDrive,
    /// GitHub private repository.
    GitHubPrivate,
    /// GitHub public repository (enforces Public-Repo Hardening).
    GitHubPublic,
    /// GitLab private repository (cloud or self-hosted).
    GitLabPrivate,
    /// GitLab public repository (enforces Public-Repo Hardening).
    GitLabPublic,
    /// Local Wi-Fi encrypted LAN peer-to-peer sync.
    LanP2p,
}
