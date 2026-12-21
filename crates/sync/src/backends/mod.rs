//! Unified [`SyncBackend`] abstraction and concrete storage connectors.

pub mod gdrive;
pub mod github;
pub mod gitlab;
pub mod local_folder;
pub mod memory;
pub mod onedrive;

use serde::{Deserialize, Serialize};

use crate::BackendKind;
use crate::error::SyncError;
use crate::protocol::RemotePath;

pub use gdrive::{
    GDRIVE_CHUNK_ALIGN_BYTES, GDRIVE_DEFAULT_CHUNK_BYTES, GDriveChunkRange, GoogleDriveBackend,
    GoogleDriveConfig, GoogleDriveOAuthConfig, GoogleDriveSpace,
};
pub use github::{
    GitHubAuth, GitHubBackend, GitHubCommitPayload, GitHubConfig, GitHubTreeEntry,
    GitHubWriteCoalescer,
};
pub use gitlab::{
    GitLabActionKind, GitLabAuth, GitLabBackend, GitLabCommitAction, GitLabCommitRequest,
    GitLabConfig,
};
pub use local_folder::LocalFolderBackend;
pub use memory::MemoryBackend;
pub use onedrive::{
    ONEDRIVE_DEFAULT_CHUNK_BYTES, ONEDRIVE_DIRECT_PUT_MAX_BYTES, ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES,
    OneDriveBackend, OneDriveConfig, OneDriveDeltaItem, OneDriveFolderScope, OneDriveOAuthConfig,
    OneDriveUploadRange,
};

/// Static transport and protocol capabilities reported by a [`SyncBackend`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendCapabilities {
    /// Maximum byte size allowed for a single direct PUT before resumable chunking is used.
    pub max_single_put_bytes: usize,
    /// Mandatory chunk alignment in bytes for resumable upload sessions (`1` if unconstrained).
    pub chunk_alignment_bytes: usize,
    /// Whether `put_batch` commits multiple files atomically.
    pub supports_atomic_batch: bool,
    /// Whether `delta_since` supports incremental cursor pagination.
    pub supports_delta_cursor: bool,
    /// Whether this backend automatically enforces [`crate::public_hardening::PublicHardeningPolicy`].
    pub enforces_public_hardening: bool,
}

/// Opaque backend-specific incremental delta cursor token.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeltaCursor(pub String);

impl DeltaCursor {
    /// Wraps a raw backend cursor token string.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// Returns the underlying opaque cursor string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Indicates whether a [`DeltaBatch`] can be applied incrementally or requires full reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaSyncMode {
    /// Changes represent an incremental delta from the supplied cursor (or initial snapshot).
    Incremental,
    /// Cursor expired (e.g., HTTP `410 Gone`); caller must run a full `list_paths` reconciliation.
    FullReconcileRequired,
}

/// A single remote object creation, update, or deletion reported by [`SyncBackend::delta_since`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaChange {
    /// The remote object at this blinded path was created or updated.
    Upserted(RemotePath),
    /// The remote object at this blinded path was deleted.
    Deleted(RemotePath),
}

/// Batch of incremental remote changes returned by [`SyncBackend::delta_since`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaBatch {
    /// Deduplicated ordered list of remote changes.
    pub changes: Vec<DeltaChange>,
    /// Cursor token to supply on the next `delta_since` call.
    pub next_cursor: Option<DeltaCursor>,
    /// Whether incremental application is valid or full reconciliation is required.
    pub mode: DeltaSyncMode,
}

/// Encrypted object ready to upload via [`SyncBackend::put_batch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutItem {
    /// Strictly validated blinded remote path.
    pub path: RemotePath,
    /// Wire-encoded ECSP v1 envelope bytes.
    pub bytes: Vec<u8>,
}

impl PutItem {
    /// Constructs a new [`PutItem`].
    #[must_use]
    pub fn new(path: RemotePath, bytes: Vec<u8>) -> Self {
        Self { path, bytes }
    }
}

/// Commit metadata accompanying a [`SyncBackend::put_batch`] call.
///
/// On public Git backends (`GitHubPublic` and `GitLabPublic`), every field is automatically
/// replaced by [`crate::public_hardening::PublicHardeningPolicy::harden_commit`] so no real
/// author, email, message, or timezone ever leaves the device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitMeta {
    /// Commit message (replaced with `"sync"` on public Git backends).
    pub message: String,
    /// Author name (replaced with `"sync"` on public Git backends).
    pub author_name: String,
    /// Author email (replaced with `"sync@ecclesia.invalid"` on public Git backends).
    pub author_email: String,
    /// Raw Unix timestamp in seconds (quantized on public Git backends).
    pub timestamp_unix_secs: i64,
}

impl CommitMeta {
    /// Creates default synthetic commit metadata for the supplied Unix timestamp.
    #[must_use]
    pub fn synthetic(timestamp_unix_secs: i64) -> Self {
        Self {
            message: String::from(crate::public_hardening::SYNTHETIC_COMMIT_MESSAGE),
            author_name: String::from(crate::public_hardening::SYNTHETIC_AUTHOR_NAME),
            author_email: String::from(crate::public_hardening::SYNTHETIC_AUTHOR_EMAIL),
            timestamp_unix_secs,
        }
    }
}

/// Unified zero-knowledge remote storage backend interface.
pub trait SyncBackend: Send + Sync {
    /// Returns the provider kind of this backend.
    fn kind(&self) -> BackendKind;

    /// Returns static transport and protocol capabilities of this backend.
    fn capabilities(&self) -> BackendCapabilities;

    /// Initializes the remote vault root directory/repository or verifies access.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError`] if the backend is unreachable, unauthenticated, or invalid.
    fn init_or_verify_root(&mut self) -> Result<(), SyncError>;

    /// Lists all valid blinded remote paths matching `prefix` (empty string lists all objects).
    ///
    /// # Errors
    ///
    /// Returns [`SyncError`] on transport, I/O, or path validation failure.
    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError>;

    /// Fetches incremental remote changes since `cursor` (or initial state when `None`).
    ///
    /// # Errors
    ///
    /// Returns [`SyncError`] on transport or cursor errors.
    fn delta_since(&mut self, cursor: Option<&DeltaCursor>) -> Result<DeltaBatch, SyncError>;

    /// Downloads raw wire bytes stored at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::NotFound`] if the object does not exist, or another [`SyncError`]
    /// on transport/I/O failure.
    fn get_bytes(&self, path: &RemotePath) -> Result<Vec<u8>, SyncError>;

    /// Uploads a batch of encrypted items with commit metadata.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::PublicHardeningViolation`] on public Git backends if any item fails
    /// audit, or another [`SyncError`] on transport/I/O failure.
    fn put_batch(&mut self, items: &[PutItem], commit_meta: &CommitMeta) -> Result<(), SyncError>;

    /// Deletes a batch of remote paths.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError`] on transport/I/O failure.
    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError>;
}
