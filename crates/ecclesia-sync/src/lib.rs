//! Encrypted multi-backend sync protocol (ECSP v1), Public-Repo Hardening,
//! Fast-Lane clock convergence, and LAN P2P transport (Phase 6).

pub mod backends;
pub mod engine;
pub mod error;
pub mod lan_p2p;
pub mod protocol;
pub mod public_hardening;

use std::fmt;

use serde::{Deserialize, Serialize};

pub use backends::{
    BackendCapabilities, CommitMeta, DeltaBatch, DeltaChange, DeltaCursor, DeltaSyncMode,
    GitHubAuth, GitHubBackend, GitHubConfig, GitHubWriteCoalescer, GitLabAuth, GitLabBackend,
    GitLabConfig, GoogleDriveBackend, GoogleDriveConfig, GoogleDriveSpace, LocalFolderBackend,
    MemoryBackend, OneDriveBackend, OneDriveConfig, OneDriveFolderScope, PutItem, SyncBackend,
};
pub use engine::{
    AuditDirection, AuditEvent, AuditObjectClass, ClockFastLaneState, LiveClockEntry,
    LocalReplicaState, OccurrenceAckEntry, SecurityEvent, SecurityHandling, SecurityViolationKind,
    SyncEngine, SyncRecord, SyncReport,
};
pub use error::SyncError;
pub use lan_p2p::{
    DEFAULT_LAN_MULTICAST_ADDR, DecodedLanFrame, LAN_FRAME_HEADER_LEN, LAN_FRAME_MAGIC,
    LanFrameKind, LanP2pTransport, LanUdpNode,
};
pub use protocol::{
    ClockFastLanePacket, DeviceHead, EncryptedChunk, FastAdvanceOutcome, HeadAdvanceOutcome,
    MAX_CHUNK_BYTES, PeerWatermark, PeerWatermarkStore, RemotePath, RemotePathKind,
    SignedTombstone, VaultManifest, compute_merkle_root, open_delta_pack, reassemble_chunks,
    seal_delta_pack, split_into_chunks,
};
pub use public_hardening::{
    CommitIdentity, CompactionDecision, CompactionReason, HardenedCommitMeta, PublicAuditReport,
    PublicHardeningPolicy, QuantizePolicy, REPO_SIZE_WARN_BYTES, SYNTHETIC_AUTHOR_EMAIL,
    SYNTHETIC_AUTHOR_NAME, SYNTHETIC_COMMIT_MESSAGE, SizeGuardStatus, SyncJitterPlan,
    audit_public_payload,
};

/// Supported zero-knowledge remote storage backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

impl BackendKind {
    /// Returns `true` when this backend is a public Git repository requiring Public-Repo Hardening.
    #[must_use]
    pub const fn is_public_git(self) -> bool {
        matches!(self, Self::GitHubPublic | Self::GitLabPublic)
    }

    /// Returns `true` when this backend is any Git-backed remote (GitHub or GitLab).
    #[must_use]
    pub const fn is_git(self) -> bool {
        matches!(
            self,
            Self::GitHubPrivate | Self::GitHubPublic | Self::GitLabPrivate | Self::GitLabPublic
        )
    }

    /// Returns a stable lowercase string label for diagnostics and inspector logs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneDrive => "onedrive",
            Self::GoogleDrive => "google_drive",
            Self::GitHubPrivate => "github_private",
            Self::GitHubPublic => "github_public",
            Self::GitLabPrivate => "gitlab_private",
            Self::GitLabPublic => "gitlab_public",
            Self::LanP2p => "lan_p2p",
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
