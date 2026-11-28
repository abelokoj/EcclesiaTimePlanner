//! Encrypted local storage engine for Ecclesia Time Planner (Phase 1).
//!
//! Combines an AEAD-sealed in-memory SQLite + FTS5 index (`planner.db.ecdb`), sharded Loro
//! CRDT persistence, a keyed-BLAKE3 encrypted CAS blob store, a public bootstrap header
//! (`vault.header.json`), a write-only X25519 sealed inbox, and portable `.ectimebak` backups.

pub mod backup;
pub mod blobs;
pub mod crdt;
pub mod db;
pub mod error;
mod util;
pub mod vault;

pub use backup::{
    BACKUP_FILE_EXTENSION, BackupSummary, export_encrypted_backup, restore_encrypted_backup,
};
pub use blobs::{BLOBS_DIR_NAME, BlobId, BlobStore};
pub use crdt::{ShardKind, ShardManager};
pub use db::{DB_FILE_NAME, EncryptedDb, SearchHit, SyncStateRecord};
pub use error::StorageError;
pub use loro::VersionVector;
pub use vault::{
    HEADER_FILE_NAME, INBOX_DIR_NAME, InboxItem, LocalVault, NotificationPrivacy, SealedInbox,
    VAULT_HEADER_VERSION, VaultHeader,
};
