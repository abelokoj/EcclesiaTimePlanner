//! Public vault bootstrap header, write-only sealed inbox, and unlocked [`LocalVault`] coordinator.

use std::fs;
use std::path::{Path, PathBuf};

use ecclesia_clocks::FocusSessionLog;
use ecclesia_crypto::{
    InboxPublicKey, VaultId, VaultKeyring, WrappedSecret, open_from_inbox, seal_to_inbox,
};
use ecclesia_time_core::RichTask;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::blobs::BlobStore;
use crate::crdt::{ShardKind, ShardManager};
use crate::db::{DB_FILE_NAME, EncryptedDb, SearchHit};
use crate::error::StorageError;
use crate::util::{atomic_write_file, random_object_id};

/// Canonical filename for the public bootstrap header inside a vault directory.
pub const HEADER_FILE_NAME: &str = "vault.header.json";

/// Subdirectory name under `<vault_dir>` storing locked-mode sealed capture inbox blobs.
pub const INBOX_DIR_NAME: &str = "inbox";

/// Current schema version for `vault.header.json`.
pub const VAULT_HEADER_VERSION: u16 = 1;

/// Default UI theme identifier stored in a fresh vault bootstrap header.
const DEFAULT_THEME_ID: &str = "paper";

/// Three-tier OS notification privacy policy stored in the public bootstrap header (AGENTS.md D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NotificationPrivacy {
    /// Display full task and alarm titles on OS notifications.
    Full,
    /// Redact task and alarm titles while the device or vault is locked.
    #[default]
    RedactedWhenLocked,
    /// Always emit generic notification text without task or alarm titles.
    AlwaysRedacted,
}

/// Public pre-unlock bootstrap metadata persisted as `vault.header.json`.
///
/// Contains **zero** tasks, notes, schedules, alarms, or secret key material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultHeader {
    /// Header schema version (`1`).
    pub schema_version: u16,
    /// Public 64-character lowercase hex vault identity (Ed25519 verifying key).
    pub vault_id_hex: String,
    /// Public 64-character lowercase hex X25519 capture inbox key for locked quick-add.
    pub inbox_public_key_hex: String,
    /// Selected UI theme token identifier (`"paper"`, `"snow"`, `"dawn"`, `"ink"`, `"nord"`, `"forge"`).
    pub theme_id: String,
    /// OS notification privacy redaction tier.
    pub notification_privacy: NotificationPrivacy,
    /// Optional Argon2id + XChaCha20-Poly1305 passcode wrap of the local unlock secret.
    pub passcode_wrap: Option<WrappedSecret>,
}

impl VaultHeader {
    /// Constructs a new [`VaultHeader`] populated strictly with public bootstrap fields.
    #[must_use]
    pub fn new(
        keyring: &VaultKeyring,
        theme_id: impl Into<String>,
        notification_privacy: NotificationPrivacy,
    ) -> Self {
        Self {
            schema_version: VAULT_HEADER_VERSION,
            vault_id_hex: keyring.vault_id().to_hex(),
            inbox_public_key_hex: keyring.inbox_public_key().to_hex(),
            theme_id: theme_id.into(),
            notification_privacy,
            passcode_wrap: None,
        }
    }

    /// Parses and returns the public [`VaultId`] recorded in this header.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crypto`] if `vault_id_hex` is malformed.
    pub fn vault_id(&self) -> Result<VaultId, StorageError> {
        Ok(VaultId::from_hex(&self.vault_id_hex)?)
    }

    /// Parses and returns the public X25519 [`InboxPublicKey`] recorded in this header.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crypto`] if `inbox_public_key_hex` is malformed.
    pub fn inbox_public_key(&self) -> Result<InboxPublicKey, StorageError> {
        Ok(InboxPublicKey::from_hex(&self.inbox_public_key_hex)?)
    }

    /// Updates the optional Argon2id [`WrappedSecret`] passcode envelope.
    pub fn set_passcode_wrap(&mut self, wrap: Option<WrappedSecret>) {
        self.passcode_wrap = wrap;
    }

    /// Atomically writes this header to `<vault_dir>/vault.header.json`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Json`] or [`StorageError::Io`].
    pub fn save(&self, vault_dir: impl AsRef<Path>) -> Result<(), StorageError> {
        let path = vault_dir.as_ref().join(HEADER_FILE_NAME);
        let bytes = serde_json::to_vec_pretty(self)?;
        atomic_write_file(&path, &bytes)
    }

    /// Loads and validates `<vault_dir>/vault.header.json`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`], [`StorageError::Json`], or [`StorageError::InvalidFormat`].
    pub fn load(vault_dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = vault_dir.as_ref().join(HEADER_FILE_NAME);
        let bytes = fs::read(&path)?;
        let header: Self = serde_json::from_slice(&bytes)?;
        if header.schema_version != VAULT_HEADER_VERSION {
            return Err(StorageError::InvalidFormat(
                "unsupported vault header schema version",
            ));
        }
        let _ = header.vault_id()?;
        let _ = header.inbox_public_key()?;
        Ok(header)
    }
}

/// A decrypted capture item drained from the write-only [`SealedInbox`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboxItem {
    /// 64-character lowercase hex identifier matching `<id_hex>.sealed`.
    pub id_hex: String,
    /// Authenticated plaintext bytes originally sealed while the vault was locked.
    pub payload: Vec<u8>,
}

/// Write-only X25519 sealed capture inbox rooted at `<vault_dir>/inbox/`.
///
/// Supports sealing new quick-capture items while the vault is locked (using only public keys
/// from `vault.header.json`) and draining/decrypting them upon unlock with `&VaultKeyring`.
#[derive(Debug, Clone)]
pub struct SealedInbox {
    vault_dir: PathBuf,
    inbox_dir: PathBuf,
}

impl SealedInbox {
    /// Constructs a [`SealedInbox`] for `vault_dir`.
    #[must_use]
    pub fn new(vault_dir: impl AsRef<Path>) -> Self {
        let vault_dir = vault_dir.as_ref().to_path_buf();
        let inbox_dir = vault_dir.join(INBOX_DIR_NAME);
        Self {
            vault_dir,
            inbox_dir,
        }
    }

    /// Returns the directory containing `.sealed` inbox files (`<vault_dir>/inbox`).
    #[must_use]
    pub fn inbox_dir(&self) -> &Path {
        &self.inbox_dir
    }

    /// Seals `plaintext` using `recipient_pub` and `vault_id`, writing `<inbox>/<hex_id>.sealed`.
    ///
    /// Works even when the vault is locked and no secret key material is in memory.
    ///
    /// # Errors
    ///
    /// Returns cryptographic or filesystem errors.
    pub fn seal_item(
        &self,
        recipient_pub: &InboxPublicKey,
        vault_id: VaultId,
        plaintext: &[u8],
    ) -> Result<String, StorageError> {
        let object_id = random_object_id()?;
        let id_hex = hex::encode(object_id);
        let sealed = seal_to_inbox(recipient_pub, vault_id, object_id, plaintext)?;
        let path = self.inbox_dir.join(format!("{id_hex}.sealed"));
        atomic_write_file(&path, &sealed)?;
        Ok(id_hex)
    }

    /// Loads public keys from `<vault_dir>/vault.header.json` and seals `plaintext` into the inbox.
    ///
    /// # Errors
    ///
    /// Returns header loading, cryptographic, or filesystem errors.
    pub fn seal_item_from_header(&self, plaintext: &[u8]) -> Result<String, StorageError> {
        let header = VaultHeader::load(&self.vault_dir)?;
        let recipient_pub = header.inbox_public_key()?;
        let vault_id = header.vault_id()?;
        self.seal_item(&recipient_pub, vault_id, plaintext)
    }

    /// Returns the number of pending `.sealed` files waiting in `<vault_dir>/inbox/`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`] if reading the inbox directory fails.
    pub fn pending_count(&self) -> Result<usize, StorageError> {
        Ok(self.list_sealed_files()?.len())
    }

    /// Decrypts and authenticates every `.sealed` inbox file, removes processed files, and returns them.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::InvalidFormat`], [`StorageError::Crypto`], or [`StorageError::Io`].
    pub fn drain_inbox(&self, keyring: &VaultKeyring) -> Result<Vec<InboxItem>, StorageError> {
        let decoded = self.read_and_decrypt_all(keyring)?;
        let mut items = Vec::with_capacity(decoded.len());
        for (path, item) in decoded {
            fs::remove_file(path)?;
            items.push(item);
        }
        Ok(items)
    }

    /// Decrypts all pending `.sealed` files without removing them yet, returning `(path, item)` pairs.
    pub(crate) fn read_and_decrypt_all(
        &self,
        keyring: &VaultKeyring,
    ) -> Result<Vec<(PathBuf, InboxItem)>, StorageError> {
        let files = self.list_sealed_files()?;
        let mut out = Vec::with_capacity(files.len());
        for (id_hex, object_id, path) in files {
            let sealed = fs::read(&path)?;
            let payload = open_from_inbox(keyring, object_id, &sealed)?;
            out.push((path, InboxItem { id_hex, payload }));
        }
        Ok(out)
    }

    fn list_sealed_files(&self) -> Result<Vec<(String, [u8; 32], PathBuf)>, StorageError> {
        if !self.inbox_dir.exists() {
            return Ok(Vec::new());
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(&self.inbox_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            let Some(id_hex) = name_str.strip_suffix(".sealed") else {
                continue;
            };
            let mut object_id = [0u8; 32];
            hex::decode_to_slice(id_hex, &mut object_id)
                .map_err(|_| StorageError::InvalidFormat("invalid sealed inbox filename hex"))?;
            entries.push((id_hex.to_owned(), object_id, entry.path()));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }
}

/// Unlocked local vault coordinating the encrypted SQLite/FTS5 index, sharded Loro CRDTs,
/// encrypted CAS blob store, public bootstrap header, and sealed capture inbox.
#[derive(Debug)]
pub struct LocalVault {
    vault_dir: PathBuf,
    header: VaultHeader,
    header_dirty: bool,
    db: EncryptedDb,
    crdt: ShardManager,
    blobs: BlobStore,
    inbox: SealedInbox,
}

impl LocalVault {
    /// Opens an existing encrypted vault in `vault_dir` or bootstraps a brand-new vault directory.
    ///
    /// Hydrates all persisted Loro CRDT snapshots and unflushed updates into RAM from the
    /// AEAD-sealed in-memory SQLite database.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::VaultMismatch`] if `vault.header.json` belongs to another vault,
    /// or propagates database, CRDT, cryptographic, and I/O errors.
    pub fn open(vault_dir: impl AsRef<Path>, keyring: &VaultKeyring) -> Result<Self, StorageError> {
        let vault_dir = vault_dir.as_ref().to_path_buf();
        fs::create_dir_all(&vault_dir)?;

        let header_path = vault_dir.join(HEADER_FILE_NAME);
        let header = if header_path.exists() {
            let loaded = VaultHeader::load(&vault_dir)?;
            let found_id = loaded.vault_id()?;
            if found_id != keyring.vault_id() {
                return Err(StorageError::VaultMismatch {
                    expected: keyring.vault_id().to_hex(),
                    found: found_id.to_hex(),
                });
            }
            loaded
        } else {
            let fresh = VaultHeader::new(
                keyring,
                DEFAULT_THEME_ID,
                NotificationPrivacy::RedactedWhenLocked,
            );
            fresh.save(&vault_dir)?;
            fresh
        };

        let db = EncryptedDb::open(vault_dir.join(DB_FILE_NAME), keyring)?;
        let mut crdt = ShardManager::new();

        for (shard_id, bytes) in db.load_all_loro_snapshots()? {
            let shard: ShardKind = shard_id.parse()?;
            crdt.hydrate_bytes(shard, &bytes)?;
        }
        for (shard_id, bytes) in db.load_all_unflushed_loro_updates()? {
            let shard: ShardKind = shard_id.parse()?;
            crdt.hydrate_bytes(shard, &bytes)?;
        }

        let blobs = BlobStore::new(&vault_dir);
        let inbox = SealedInbox::new(&vault_dir);

        Ok(Self {
            vault_dir,
            header,
            header_dirty: false,
            db,
            crdt,
            blobs,
            inbox,
        })
    }

    /// Returns the root directory of this local vault.
    #[must_use]
    pub fn vault_dir(&self) -> &Path {
        &self.vault_dir
    }

    /// Returns the public bootstrap [`VaultHeader`].
    #[must_use]
    pub const fn header(&self) -> &VaultHeader {
        &self.header
    }

    /// Returns a mutable reference to the public bootstrap [`VaultHeader`], marking it dirty.
    pub fn header_mut(&mut self) -> &mut VaultHeader {
        self.header_dirty = true;
        &mut self.header
    }

    /// Returns a shared reference to the in-memory [`EncryptedDb`].
    #[must_use]
    pub const fn db(&self) -> &EncryptedDb {
        &self.db
    }

    /// Returns a mutable reference to the in-memory [`EncryptedDb`].
    pub fn db_mut(&mut self) -> &mut EncryptedDb {
        &mut self.db
    }

    /// Returns a shared reference to the sharded Loro [`ShardManager`].
    #[must_use]
    pub const fn crdt(&self) -> &ShardManager {
        &self.crdt
    }

    /// Returns a mutable reference to the sharded Loro [`ShardManager`].
    pub fn crdt_mut(&mut self) -> &mut ShardManager {
        &mut self.crdt
    }

    /// Returns a reference to the encrypted CAS [`BlobStore`].
    #[must_use]
    pub const fn blobs(&self) -> &BlobStore {
        &self.blobs
    }

    /// Returns a reference to the write-only [`SealedInbox`].
    #[must_use]
    pub const fn inbox(&self) -> &SealedInbox {
        &self.inbox
    }

    /// Upserts `task` into both the encrypted SQLite/FTS5 index and the `ActiveTasks` CRDT shard.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`], [`StorageError::Json`], or [`StorageError::Crdt`].
    pub fn upsert_task(&mut self, task: &RichTask, project_name: &str) -> Result<(), StorageError> {
        let task_json = serde_json::to_value(task)?;
        self.crdt.put_json(
            ShardKind::ActiveTasks,
            &format!("task:{}", task.id),
            &task_json,
        )?;
        self.db.upsert_task(task, project_name)?;
        Ok(())
    }

    /// Persists a completed [`FocusSessionLog`] into `ClocksLive` and indexes its reflection in FTS5.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Json`], [`StorageError::Crdt`], or [`StorageError::Sqlite`].
    pub fn record_focus_session(
        &mut self,
        session_id: &str,
        session: &FocusSessionLog,
    ) -> Result<(), StorageError> {
        let key = format!("focus_session:{session_id}");
        let value = serde_json::to_value(session)?;
        self.crdt.put_json(ShardKind::ClocksLive, &key, &value)?;
        let tags = session.distraction_tags.join(" ");
        self.db.index_fts_document(
            session_id,
            "focus_session",
            &session.intention,
            &session.reflection,
            &tags,
        )?;
        Ok(())
    }

    /// Reads a persisted [`FocusSessionLog`] by `session_id` from the `ClocksLive` CRDT shard.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Json`] if the stored entry cannot be decoded as a [`FocusSessionLog`].
    pub fn focus_session(&self, session_id: &str) -> Result<Option<FocusSessionLog>, StorageError> {
        let key = format!("focus_session:{session_id}");
        match self.crdt.get_json(ShardKind::ClocksLive, &key) {
            Some(val) => Ok(Some(serde_json::from_value(val)?)),
            None => Ok(None),
        }
    }

    /// Searches the encrypted FTS5 index for `query`, returning up to `limit` BM25-ranked hits.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the FTS5 query fails.
    pub fn search_fts(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StorageError> {
        self.db.search_fts(query, limit)
    }

    /// Decrypts every pending sealed inbox item, ingests it into the `ActiveTasks` CRDT shard and
    /// FTS5 index, and removes the processed `.sealed` files from disk.
    ///
    /// # Errors
    ///
    /// Returns cryptographic, CRDT, SQLite, or I/O errors.
    pub fn drain_inbox(&mut self, keyring: &VaultKeyring) -> Result<Vec<InboxItem>, StorageError> {
        let decoded = self.inbox.read_and_decrypt_all(keyring)?;
        let mut ingested = Vec::with_capacity(decoded.len());

        for (path, item) in decoded {
            let key = format!("inbox:{}", item.id_hex);
            let value = match serde_json::from_slice::<JsonValue>(&item.payload) {
                Ok(parsed) => parsed,
                Err(_) => match std::str::from_utf8(&item.payload) {
                    Ok(text) => JsonValue::String(text.to_owned()),
                    Err(_) => JsonValue::String(hex::encode(&item.payload)),
                },
            };
            self.crdt.put_json(ShardKind::ActiveTasks, &key, &value)?;

            if let Ok(text) = std::str::from_utf8(&item.payload) {
                self.db
                    .index_fts_document(&item.id_hex, "inbox", "Sealed Inbox", text, "inbox")?;
            }

            fs::remove_file(path)?;
            ingested.push(item);
        }

        Ok(ingested)
    }

    /// Persists all dirty Loro CRDT shard snapshots into SQLite, seals `planner.db.ecdb` atomically,
    /// and saves `vault.header.json` if modified.
    ///
    /// # Errors
    ///
    /// Returns CRDT, SQLite, compression, cryptographic, or filesystem errors.
    pub fn flush(&mut self, keyring: &VaultKeyring, now_utc_ms: i64) -> Result<(), StorageError> {
        let dirty_shards = self.crdt.dirty_shards();
        for shard in dirty_shards {
            let snapshot = self.crdt.export_snapshot(shard)?;
            self.db.save_loro_snapshot(shard, &snapshot, now_utc_ms)?;
            self.db.mark_all_loro_updates_flushed(shard)?;
            self.crdt.mark_clean(shard);
        }

        if self.db.is_dirty() || !self.db.path().exists() {
            self.db.flush(keyring)?;
        }

        if self.header_dirty {
            self.header.save(&self.vault_dir)?;
            self.header_dirty = false;
        }

        Ok(())
    }

    /// Flushes all dirty state cleanly, drops all in-memory CRDT caches, and closes the in-memory DB.
    ///
    /// Consumes `self` so no unlocked database handle or CRDT cache can remain accessible afterward.
    ///
    /// # Errors
    ///
    /// Propagates any error encountered during the final flush.
    pub fn lock(mut self, keyring: &VaultKeyring, now_utc_ms: i64) -> Result<(), StorageError> {
        self.flush(keyring, now_utc_ms)?;
        self.crdt.clear();
        self.db.close(keyring)?;
        Ok(())
    }
}
