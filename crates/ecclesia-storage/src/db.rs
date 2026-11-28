//! AEAD-sealed in-memory SQLite + FTS5 local index and CRDT persistence database.
//!
//! While unlocked, SQLite runs exclusively inside `:memory:` RAM so zero plaintext database,
//! WAL, or SHM files ever touch disk. On [`EncryptedDb::flush`], the live database pages are
//! serialized in memory, compressed with Zstd, authenticated-encrypted with `K_db`
//! (`ObjectKind::LocalDb` + versioned CBOR AAD), and atomically replaced on disk.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use ecclesia_crypto::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, VaultKeyring, decrypt_framed, encrypt_framed,
};
use ecclesia_time_core::{RichTask, TaskStatus};
use rusqlite::{Connection, MAIN_DB, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::crdt::ShardKind;
use crate::error::StorageError;
use crate::util::{
    MAX_DECOMPRESSED_BYTES, atomic_write_file, compress_zstd, decompress_zstd_bounded,
};

/// Canonical filename for the AEAD-sealed local SQLite database inside a vault directory.
pub const DB_FILE_NAME: &str = "planner.db.ecdb";

/// Wire magic header identifying an encrypted Ecclesia local database container.
const ECDB_MAGIC: &[u8; 4] = b"ECDB";

/// Fixed cleartext container header length: `magic (4) + version (2) = 6`.
const ECDB_HEADER_LEN: usize = 6;

/// Domain label used to derive the deterministic 32-byte AAD `object_id` for `planner.db.ecdb`.
const LOCAL_DB_OBJECT_LABEL: &str = "ecclesia-tp-local-db-v1:planner.db.ecdb";

/// SQLite schema initialized on every newly created or opened in-memory database.
const SCHEMA_SQL: &str = r#"
PRAGMA secure_delete = ON;

CREATE TABLE IF NOT EXISTS loro_snapshots (
    shard_id TEXT PRIMARY KEY,
    bytes BLOB NOT NULL,
    updated_utc_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS loro_updates (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    shard_id TEXT NOT NULL,
    bytes BLOB NOT NULL,
    flushed INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_loro_updates_shard_flushed
    ON loro_updates (shard_id, flushed, id);

CREATE TABLE IF NOT EXISTS tasks_idx (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    notes TEXT NOT NULL,
    project TEXT NOT NULL,
    tags TEXT NOT NULL,
    status TEXT NOT NULL,
    priority TEXT NOT NULL,
    do_date TEXT,
    deadline TEXT,
    json_payload TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS fts_planner USING fts5(
    entity_id UNINDEXED,
    kind UNINDEXED,
    title,
    body,
    tags
);

CREATE TABLE IF NOT EXISTS sync_state (
    backend_id TEXT PRIMARY KEY,
    cursor TEXT,
    peer_heads_json TEXT NOT NULL,
    updated_utc_ms INTEGER NOT NULL
);
"#;

/// A single full-text search hit returned from the encrypted FTS5 index.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    /// Logical entity identifier (e.g. task numeric ID or inbox item hex ID).
    pub entity_id: String,
    /// Entity classification (e.g. `"task"`, `"inbox"`, `"note"`).
    pub kind: String,
    /// Indexed headline or title.
    pub title: String,
    /// Highlighted or truncated excerpt from the indexed body.
    pub snippet: String,
    /// SQLite FTS5 BM25 relevance score (lower / more negative indicates a stronger match).
    pub rank: f64,
}

/// Sync cursor and peer-head state stored per configured remote sync backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStateRecord {
    /// Stable backend identifier (e.g., `"github-main"`, `"onedrive-personal"`).
    pub backend_id: String,
    /// Optional opaque backend polling cursor or ETag.
    pub cursor: Option<String>,
    /// JSON-serialized map of known remote device Merkle heads.
    pub peer_heads_json: String,
    /// UTC timestamp in milliseconds when this sync checkpoint was updated.
    pub updated_utc_ms: i64,
}

/// AEAD-sealed in-memory SQLite + FTS5 database bound to a single encrypted file on disk.
pub struct EncryptedDb {
    path: PathBuf,
    conn: Connection,
    dirty: bool,
}

impl fmt::Debug for EncryptedDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EncryptedDb")
            .field("path", &self.path)
            .field("dirty", &self.dirty)
            .finish()
    }
}

impl EncryptedDb {
    /// Opens an existing AEAD-sealed database from `path` into RAM, or initializes a new one.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Crypto`] if AEAD authentication or CBOR AAD verification fails,
    /// [`StorageError::InvalidFormat`] if the file header is malformed, or I/O / SQLite errors.
    pub fn open(path: impl AsRef<Path>, keyring: &VaultKeyring) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        let mut conn = Connection::open_in_memory()?;

        if path.exists() {
            let sealed = fs::read(&path)?;
            let sqlite_bytes = unseal_db_bytes(&sealed, keyring)?;
            if sqlite_bytes.is_empty() {
                return Err(StorageError::InvalidFormat("empty sqlite database payload"));
            }
            conn.deserialize_read_exact(MAIN_DB, &sqlite_bytes[..], sqlite_bytes.len(), false)?;
        }

        conn.execute_batch(SCHEMA_SQL)?;

        Ok(Self {
            path,
            conn,
            dirty: false,
        })
    }

    /// Creates an in-memory [`EncryptedDb`] initialized directly from serialized SQLite pages.
    pub(crate) fn from_sqlite_bytes(
        path: PathBuf,
        sqlite_bytes: &[u8],
    ) -> Result<Self, StorageError> {
        if sqlite_bytes.is_empty() {
            return Err(StorageError::InvalidFormat("empty sqlite database payload"));
        }
        let mut conn = Connection::open_in_memory()?;
        conn.deserialize_read_exact(MAIN_DB, sqlite_bytes, sqlite_bytes.len(), false)?;
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self {
            path,
            conn,
            dirty: true,
        })
    }

    /// Returns the encrypted on-disk database file path (`planner.db.ecdb`).
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `true` when in-memory mutations have not yet been flushed to disk.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Serializes the in-memory SQLite database, encrypts it with `K_db`, and writes atomically.
    ///
    /// Uses `<path>.tmp` -> `sync_all` -> `rename` so a crash can never leave a torn ciphertext.
    ///
    /// # Errors
    ///
    /// Returns SQLite serialization, compression, cryptographic, or filesystem errors.
    pub fn flush(&mut self, keyring: &VaultKeyring) -> Result<(), StorageError> {
        let raw_pages = self.serialize_sqlite_bytes()?;
        let sealed = seal_db_bytes(&raw_pages, keyring)?;
        atomic_write_file(&self.path, &sealed)?;
        self.dirty = false;
        Ok(())
    }

    /// Flushes any dirty state to disk and closes the in-memory SQLite connection.
    ///
    /// # Errors
    ///
    /// Propagates any error encountered while flushing dirty changes before closing.
    pub fn close(mut self, keyring: &VaultKeyring) -> Result<(), StorageError> {
        if self.dirty || !self.path.exists() {
            self.flush(keyring)?;
        }
        drop(self.conn);
        Ok(())
    }

    /// Serializes live in-memory SQLite pages into a zeroizing byte vector.
    pub(crate) fn serialize_sqlite_bytes(&mut self) -> Result<Zeroizing<Vec<u8>>, StorageError> {
        let data = self.conn.serialize(MAIN_DB)?;
        let bytes = Zeroizing::new(data.to_vec());
        drop(data);
        Ok(bytes)
    }

    /// Persists a compacted Loro CRDT snapshot for `shard`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the upsert fails.
    pub fn save_loro_snapshot(
        &mut self,
        shard: ShardKind,
        bytes: &[u8],
        updated_utc_ms: i64,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO loro_snapshots (shard_id, bytes, updated_utc_ms)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(shard_id) DO UPDATE SET
                 bytes = excluded.bytes,
                 updated_utc_ms = excluded.updated_utc_ms",
            params![shard.shard_id(), bytes, updated_utc_ms],
        )?;
        self.dirty = true;
        Ok(())
    }

    /// Loads the persisted Loro CRDT snapshot bytes for `shard`, if present.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the query fails.
    pub fn load_loro_snapshot(&self, shard: ShardKind) -> Result<Option<Vec<u8>>, StorageError> {
        let bytes = self
            .conn
            .query_row(
                "SELECT bytes FROM loro_snapshots WHERE shard_id = ?1",
                params![shard.shard_id()],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        Ok(bytes)
    }

    /// Loads every persisted `(shard_id, bytes)` snapshot row ordered deterministically by `shard_id`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the query fails.
    pub fn load_all_loro_snapshots(&self) -> Result<Vec<(String, Vec<u8>)>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT shard_id, bytes FROM loro_snapshots ORDER BY shard_id ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Appends an incremental Loro CRDT update blob for `shard` and returns its row ID.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the insert fails.
    pub fn append_loro_update(
        &mut self,
        shard: ShardKind,
        bytes: &[u8],
    ) -> Result<i64, StorageError> {
        self.conn.execute(
            "INSERT INTO loro_updates (shard_id, bytes, flushed) VALUES (?1, ?2, 0)",
            params![shard.shard_id(), bytes],
        )?;
        self.dirty = true;
        Ok(self.conn.last_insert_rowid())
    }

    /// Loads all unflushed incremental Loro updates for `shard` in ascending row-ID order.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the query fails.
    pub fn load_unflushed_loro_updates(
        &self,
        shard: ShardKind,
    ) -> Result<Vec<(i64, Vec<u8>)>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, bytes FROM loro_updates
             WHERE shard_id = ?1 AND flushed = 0
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![shard.shard_id()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Loads all unflushed incremental Loro updates across every shard in insertion order.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the query fails.
    pub fn load_all_unflushed_loro_updates(&self) -> Result<Vec<(String, Vec<u8>)>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT shard_id, bytes FROM loro_updates
             WHERE flushed = 0
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Marks unflushed Loro updates for `shard` up to `up_to_id` (inclusive) as flushed.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the update fails.
    pub fn mark_loro_updates_flushed(
        &mut self,
        shard: ShardKind,
        up_to_id: i64,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "UPDATE loro_updates SET flushed = 1 WHERE shard_id = ?1 AND id <= ?2 AND flushed = 0",
            params![shard.shard_id(), up_to_id],
        )?;
        self.dirty = true;
        Ok(())
    }

    /// Marks all pending Loro updates for `shard` as flushed (called after snapshot compaction).
    pub(crate) fn mark_all_loro_updates_flushed(
        &mut self,
        shard: ShardKind,
    ) -> Result<(), StorageError> {
        let changed = self.conn.execute(
            "UPDATE loro_updates SET flushed = 1 WHERE shard_id = ?1 AND flushed = 0",
            params![shard.shard_id()],
        )?;
        if changed > 0 {
            self.dirty = true;
        }
        Ok(())
    }

    /// Inserts or updates a [`RichTask`] in both `tasks_idx` and the encrypted `fts_planner` index.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::IdOutOfRange`], [`StorageError::Json`], or [`StorageError::Sqlite`].
    pub fn upsert_task(&mut self, task: &RichTask, project_name: &str) -> Result<(), StorageError> {
        let task_id = i64::try_from(task.id).map_err(|_| StorageError::IdOutOfRange(task.id))?;
        let entity_id = task.id.to_string();
        let tags_joined = task.tags.join(" ");
        let status_label = format_task_status(&task.status);
        let priority_badge = task.priority.badge();
        let do_date = task.do_date.map(format_ymd);
        let deadline = task.hard_deadline.map(format_ymd);
        let json_payload = serde_json::to_string(task)?;

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO tasks_idx (
                id, title, notes, project, tags, status, priority, do_date, deadline, json_payload
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                notes = excluded.notes,
                project = excluded.project,
                tags = excluded.tags,
                status = excluded.status,
                priority = excluded.priority,
                do_date = excluded.do_date,
                deadline = excluded.deadline,
                json_payload = excluded.json_payload",
            params![
                task_id,
                task.title,
                task.notes_markdown,
                project_name,
                tags_joined,
                status_label,
                priority_badge,
                do_date,
                deadline,
                json_payload,
            ],
        )?;
        tx.execute(
            "DELETE FROM fts_planner WHERE entity_id = ?1 AND kind = 'task'",
            params![entity_id],
        )?;
        tx.execute(
            "INSERT INTO fts_planner (entity_id, kind, title, body, tags)
             VALUES (?1, 'task', ?2, ?3, ?4)",
            params![entity_id, task.title, task.notes_markdown, tags_joined],
        )?;
        tx.commit()?;
        self.dirty = true;
        Ok(())
    }

    /// Removes a task from both `tasks_idx` and `fts_planner`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::IdOutOfRange`] or [`StorageError::Sqlite`].
    pub fn delete_task(&mut self, task_id: u64) -> Result<(), StorageError> {
        let id = i64::try_from(task_id).map_err(|_| StorageError::IdOutOfRange(task_id))?;
        let entity_id = task_id.to_string();
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM tasks_idx WHERE id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM fts_planner WHERE entity_id = ?1 AND kind = 'task'",
            params![entity_id],
        )?;
        tx.commit()?;
        self.dirty = true;
        Ok(())
    }

    /// Retrieves a task by ID from `tasks_idx`, if present.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::IdOutOfRange`], [`StorageError::Sqlite`], or [`StorageError::Json`].
    pub fn task(&self, task_id: u64) -> Result<Option<RichTask>, StorageError> {
        let id = i64::try_from(task_id).map_err(|_| StorageError::IdOutOfRange(task_id))?;
        let payload = self
            .conn
            .query_row(
                "SELECT json_payload FROM tasks_idx WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match payload {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Lists every indexed [`RichTask`] ordered deterministically by task ID.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] or [`StorageError::Json`].
    pub fn list_tasks(&self) -> Result<Vec<RichTask>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT json_payload FROM tasks_idx ORDER BY id ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let payload = row?;
            out.push(serde_json::from_str(&payload)?);
        }
        Ok(out)
    }

    /// Upserts an arbitrary document (e.g., sealed inbox capture or note) into `fts_planner`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the FTS5 update fails.
    pub fn index_fts_document(
        &mut self,
        entity_id: &str,
        kind: &str,
        title: &str,
        body: &str,
        tags: &str,
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM fts_planner WHERE entity_id = ?1 AND kind = ?2",
            params![entity_id, kind],
        )?;
        tx.execute(
            "INSERT INTO fts_planner (entity_id, kind, title, body, tags)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![entity_id, kind, title, body, tags],
        )?;
        tx.commit()?;
        self.dirty = true;
        Ok(())
    }

    /// Searches `fts_planner` using safe literal phrase-quoted terms ranked by BM25.
    ///
    /// Splits `query` on whitespace and quotes each token so punctuation such as `.` or `-`
    /// never triggers an FTS5 parser syntax error.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the FTS5 query fails.
    pub fn search_fts(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>, StorageError> {
        let Some(safe_expr) = quote_fts5_terms(query) else {
            return Ok(Vec::new());
        };
        self.search_fts_raw(&safe_expr, limit)
    }

    /// Searches `fts_planner` using a raw SQLite FTS5 `MATCH` expression ranked by BM25.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if `fts5_expr` is invalid or query execution fails.
    pub fn search_fts_raw(
        &self,
        fts5_expr: &str,
        limit: usize,
    ) -> Result<Vec<SearchHit>, StorageError> {
        if fts5_expr.trim().is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT entity_id,
                    kind,
                    title,
                    snippet(fts_planner, 3, '[', ']', '...', 16),
                    bm25(fts_planner) AS rank
             FROM fts_planner
             WHERE fts_planner MATCH ?1
             ORDER BY rank ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts5_expr, limit_i64], |row| {
            Ok(SearchHit {
                entity_id: row.get(0)?,
                kind: row.get(1)?,
                title: row.get(2)?,
                snippet: row.get(3)?,
                rank: row.get(4)?,
            })
        })?;
        let mut hits = Vec::new();
        for row in rows {
            hits.push(row?);
        }
        Ok(hits)
    }

    /// Saves or updates remote sync backend cursor and peer-head metadata.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the upsert fails.
    pub fn save_sync_state(&mut self, record: &SyncStateRecord) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO sync_state (backend_id, cursor, peer_heads_json, updated_utc_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(backend_id) DO UPDATE SET
                 cursor = excluded.cursor,
                 peer_heads_json = excluded.peer_heads_json,
                 updated_utc_ms = excluded.updated_utc_ms",
            params![
                record.backend_id,
                record.cursor,
                record.peer_heads_json,
                record.updated_utc_ms,
            ],
        )?;
        self.dirty = true;
        Ok(())
    }

    /// Loads sync cursor and peer-head metadata for `backend_id`, if present.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Sqlite`] if the query fails.
    pub fn sync_state(&self, backend_id: &str) -> Result<Option<SyncStateRecord>, StorageError> {
        let record = self
            .conn
            .query_row(
                "SELECT backend_id, cursor, peer_heads_json, updated_utc_ms
                 FROM sync_state
                 WHERE backend_id = ?1",
                params![backend_id],
                |row| {
                    Ok(SyncStateRecord {
                        backend_id: row.get(0)?,
                        cursor: row.get(1)?,
                        peer_heads_json: row.get(2)?,
                        updated_utc_ms: row.get(3)?,
                    })
                },
            )
            .optional()?;
        Ok(record)
    }
}

fn db_aad(keyring: &VaultKeyring) -> AadContext {
    AadContext::v1(
        keyring.vault_id(),
        ObjectKind::LocalDb,
        keyring.blind_id(LOCAL_DB_OBJECT_LABEL),
        0,
    )
}

fn seal_db_bytes(sqlite_pages: &[u8], keyring: &VaultKeyring) -> Result<Vec<u8>, StorageError> {
    let compressed = compress_zstd(sqlite_pages)?;
    let aad = db_aad(keyring);
    let framed = encrypt_framed(keyring.local_db(), &aad, &compressed)?;

    let mut out = Vec::with_capacity(ECDB_HEADER_LEN + framed.len());
    out.extend_from_slice(ECDB_MAGIC);
    out.extend_from_slice(&ECSP_PROTOCOL_VERSION.to_be_bytes());
    out.extend_from_slice(&framed);
    Ok(out)
}

fn unseal_db_bytes(
    sealed: &[u8],
    keyring: &VaultKeyring,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    if sealed.len() < ECDB_HEADER_LEN {
        return Err(StorageError::InvalidFormat(
            "encrypted db shorter than header",
        ));
    }
    if &sealed[..4] != ECDB_MAGIC {
        return Err(StorageError::InvalidFormat("invalid ECDB magic header"));
    }
    let version = u16::from_be_bytes([sealed[4], sealed[5]]);
    if version != ECSP_PROTOCOL_VERSION {
        return Err(StorageError::InvalidFormat("unsupported ECDB version"));
    }
    let aad = db_aad(keyring);
    let compressed = Zeroizing::new(decrypt_framed(
        keyring.local_db(),
        &aad,
        &sealed[ECDB_HEADER_LEN..],
    )?);
    decompress_zstd_bounded(&compressed, MAX_DECOMPRESSED_BYTES)
}

fn format_ymd((year, month, day): (i32, u8, u8)) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

fn format_task_status(status: &TaskStatus) -> String {
    match status {
        TaskStatus::Inbox => "inbox".to_owned(),
        TaskStatus::Active => "active".to_owned(),
        TaskStatus::WaitingFor(party) => format!("waiting_for:{party}"),
        TaskStatus::Someday => "someday".to_owned(),
        TaskStatus::Completed => "completed".to_owned(),
        TaskStatus::Dropped => "dropped".to_owned(),
    }
}

fn quote_fts5_terms(query: &str) -> Option<String> {
    let mut quoted = Vec::new();
    for term in query.split_whitespace() {
        let escaped = term.replace('"', "\"\"");
        quoted.push(format!("\"{escaped}\""));
    }
    if quoted.is_empty() {
        None
    } else {
        Some(quoted.join(" "))
    }
}
