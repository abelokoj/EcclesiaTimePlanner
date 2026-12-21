//! Deterministic in-memory [`SyncBackend`] with adversarial chaos-injection hooks.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use crate::BackendKind;
use crate::backends::{
    BackendCapabilities, CommitMeta, DeltaBatch, DeltaChange, DeltaCursor, DeltaSyncMode, PutItem,
    SyncBackend,
};
use crate::error::SyncError;
use crate::protocol::{MAX_CHUNK_BYTES, RemotePath};
use crate::public_hardening::{PublicHardeningPolicy, audit_public_payload};

#[derive(Debug, Default)]
struct MemoryStore {
    initialized: bool,
    objects: BTreeMap<String, Vec<u8>>,
    changelog: Vec<DeltaChange>,
    commits: Vec<CommitMeta>,
    force_cursor_reset: bool,
}

/// Shared deterministic in-memory backend supporting multi-device simulation and fault injection.
///
/// Cloning via [`Self::clone_handle`] shares the same underlying remote store so multiple
/// simulated [`crate::SyncEngine`] instances can synchronize through the same virtual cloud
/// provider. When constructed with [`BackendKind::GitHubPublic`] or [`BackendKind::GitLabPublic`],
/// [`PublicHardeningPolicy`] is automatically enforced on every [`SyncBackend::put_batch`].
#[derive(Debug)]
pub struct MemoryBackend {
    kind: BackendKind,
    hardening: PublicHardeningPolicy,
    store: Arc<RwLock<MemoryStore>>,
}

impl MemoryBackend {
    /// Creates a new isolated in-memory backend impersonating `kind`.
    #[must_use]
    pub fn new(kind: BackendKind) -> Self {
        Self {
            kind,
            hardening: PublicHardeningPolicy::new(),
            store: Arc::new(RwLock::new(MemoryStore::default())),
        }
    }

    /// Creates a new in-memory backend with an explicit [`PublicHardeningPolicy`].
    #[must_use]
    pub fn with_hardening_policy(kind: BackendKind, hardening: PublicHardeningPolicy) -> Self {
        Self {
            kind,
            hardening,
            store: Arc::new(RwLock::new(MemoryStore::default())),
        }
    }

    /// Returns a second handle connected to the exact same underlying remote store.
    #[must_use]
    pub fn clone_handle(&self) -> Self {
        Self {
            kind: self.kind,
            hardening: self.hardening,
            store: Arc::clone(&self.store),
        }
    }

    /// Returns a snapshot of every `(path, raw_bytes)` currently stored on the remote server.
    #[must_use]
    pub fn snapshot_objects(&self) -> BTreeMap<String, Vec<u8>> {
        let guard = self.store.read().expect("memory backend lock poisoned");
        guard.objects.clone()
    }

    /// Returns every [`CommitMeta`] recorded by `put_batch` (hardened for public Git backends).
    #[must_use]
    pub fn recorded_commits(&self) -> Vec<CommitMeta> {
        let guard = self.store.read().expect("memory backend lock poisoned");
        guard.commits.clone()
    }

    /// Adversarial hook: malicious server swaps the raw ciphertexts stored at `path_a` and `path_b`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::NotFound`] if either path is absent.
    pub fn inject_swap_ciphertext(
        &self,
        path_a: &RemotePath,
        path_b: &RemotePath,
    ) -> Result<(), SyncError> {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        let bytes_a = guard
            .objects
            .get(path_a.as_str())
            .cloned()
            .ok_or_else(|| SyncError::NotFound(path_a.as_str().to_owned()))?;
        let bytes_b = guard
            .objects
            .get(path_b.as_str())
            .cloned()
            .ok_or_else(|| SyncError::NotFound(path_b.as_str().to_owned()))?;
        guard.objects.insert(path_a.as_str().to_owned(), bytes_b);
        guard.objects.insert(path_b.as_str().to_owned(), bytes_a);
        guard.changelog.push(DeltaChange::Upserted(path_a.clone()));
        guard.changelog.push(DeltaChange::Upserted(path_b.clone()));
        Ok(())
    }

    /// Adversarial hook: malicious server overwrites `path` with arbitrary `raw_bytes`
    /// (used to inject rollbacks, equivocating heads, or forged/unsigned tombstones).
    pub fn inject_raw_overwrite(&self, path: &RemotePath, raw_bytes: Vec<u8>) {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        guard.objects.insert(path.as_str().to_owned(), raw_bytes);
        guard.changelog.push(DeltaChange::Upserted(path.clone()));
    }

    /// Adversarial hook: flips a byte at `byte_offset` in the stored ciphertext at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::NotFound`] if `path` is absent or [`SyncError::InvalidConfig`] if
    /// `byte_offset` is out of bounds.
    pub fn inject_bitflip(&self, path: &RemotePath, byte_offset: usize) -> Result<(), SyncError> {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        let entry = guard
            .objects
            .get_mut(path.as_str())
            .ok_or_else(|| SyncError::NotFound(path.as_str().to_owned()))?;
        let entry_len = entry.len();
        let slot = entry.get_mut(byte_offset).ok_or_else(|| {
            SyncError::InvalidConfig(format!(
                "bitflip offset {byte_offset} out of bounds for len {entry_len}"
            ))
        })?;
        *slot ^= 0x80;
        guard.changelog.push(DeltaChange::Upserted(path.clone()));
        Ok(())
    }

    /// Adversarial hook: simulates an expired delta cursor (`410 Gone`) on the next `delta_since`.
    pub fn inject_cursor_reset(&self) {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        guard.force_cursor_reset = true;
    }
}

impl SyncBackend for MemoryBackend {
    fn kind(&self) -> BackendKind {
        self.kind
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            max_single_put_bytes: MAX_CHUNK_BYTES,
            chunk_alignment_bytes: 1,
            supports_atomic_batch: true,
            supports_delta_cursor: true,
            enforces_public_hardening: self.kind.is_public_git(),
        }
    }

    fn init_or_verify_root(&mut self) -> Result<(), SyncError> {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        guard.initialized = true;
        Ok(())
    }

    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError> {
        let guard = self.store.read().expect("memory backend lock poisoned");
        let mut out = Vec::new();
        for key in guard.objects.keys() {
            if key.starts_with(prefix) {
                out.push(RemotePath::parse(key)?);
            }
        }
        Ok(out)
    }

    fn delta_since(&mut self, cursor: Option<&DeltaCursor>) -> Result<DeltaBatch, SyncError> {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        if guard.force_cursor_reset {
            guard.force_cursor_reset = false;
            return Ok(DeltaBatch {
                changes: Vec::new(),
                next_cursor: None,
                mode: DeltaSyncMode::FullReconcileRequired,
            });
        }

        let start_idx: usize = match cursor {
            None => {
                let changes = guard
                    .objects
                    .keys()
                    .map(|k| RemotePath::parse(k).map(DeltaChange::Upserted))
                    .collect::<Result<Vec<_>, _>>()?;
                let next_cursor = Some(DeltaCursor::new(guard.changelog.len().to_string()));
                return Ok(DeltaBatch {
                    changes,
                    next_cursor,
                    mode: DeltaSyncMode::Incremental,
                });
            }
            Some(c) => c
                .as_str()
                .parse::<usize>()
                .map_err(|_| SyncError::CursorExpired)?,
        };

        if start_idx > guard.changelog.len() {
            return Ok(DeltaBatch {
                changes: Vec::new(),
                next_cursor: None,
                mode: DeltaSyncMode::FullReconcileRequired,
            });
        }

        // Deduplicate keeping the latest event per path.
        let mut latest_by_path: BTreeMap<String, DeltaChange> = BTreeMap::new();
        for event in &guard.changelog[start_idx..] {
            let key = match event {
                DeltaChange::Upserted(p) | DeltaChange::Deleted(p) => p.as_str().to_owned(),
            };
            latest_by_path.insert(key, event.clone());
        }

        Ok(DeltaBatch {
            changes: latest_by_path.into_values().collect(),
            next_cursor: Some(DeltaCursor::new(guard.changelog.len().to_string())),
            mode: DeltaSyncMode::Incremental,
        })
    }

    fn get_bytes(&self, path: &RemotePath) -> Result<Vec<u8>, SyncError> {
        let guard = self.store.read().expect("memory backend lock poisoned");
        guard
            .objects
            .get(path.as_str())
            .cloned()
            .ok_or_else(|| SyncError::NotFound(path.as_str().to_owned()))
    }

    fn put_batch(&mut self, items: &[PutItem], commit_meta: &CommitMeta) -> Result<(), SyncError> {
        if items.is_empty() {
            return Ok(());
        }

        let effective_meta = if self.kind.is_public_git() {
            for item in items {
                audit_public_payload(item.path.as_str(), &item.bytes)?;
            }
            let hardened = self
                .hardening
                .harden_commit(commit_meta.timestamp_unix_secs);
            CommitMeta {
                message: hardened.message,
                author_name: hardened.author.name,
                author_email: hardened.author.email,
                timestamp_unix_secs: hardened.timestamp_unix_secs,
            }
        } else {
            commit_meta.clone()
        };

        let mut guard = self.store.write().expect("memory backend lock poisoned");
        guard.initialized = true;
        for item in items {
            guard
                .objects
                .insert(item.path.as_str().to_owned(), item.bytes.clone());
            guard
                .changelog
                .push(DeltaChange::Upserted(item.path.clone()));
        }
        guard.commits.push(effective_meta);
        Ok(())
    }

    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError> {
        let mut guard = self.store.write().expect("memory backend lock poisoned");
        for path in paths {
            if guard.objects.remove(path.as_str()).is_some() {
                guard.changelog.push(DeltaChange::Deleted(path.clone()));
            }
        }
        Ok(())
    }
}
