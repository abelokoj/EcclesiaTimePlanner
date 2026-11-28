//! Atomic local filesystem / Syncthing folder [`SyncBackend`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::BackendKind;
use crate::backends::{
    BackendCapabilities, CommitMeta, DeltaBatch, DeltaChange, DeltaCursor, DeltaSyncMode, PutItem,
    SyncBackend,
};
use crate::error::SyncError;
use crate::protocol::{MAX_CHUNK_BYTES, RemotePath};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Atomic local-folder backend suitable for local directories, Syncthing, or mounted drives.
///
/// Every object write stages bytes into a sibling temporary file and atomically renames it
/// into place so concurrent readers never observe torn ECSP envelopes.
#[derive(Debug)]
pub struct LocalFolderBackend {
    root: PathBuf,
    kind: BackendKind,
    last_snapshot: BTreeMap<String, [u8; 32]>,
    cursor_gen: u64,
}

impl LocalFolderBackend {
    /// Creates a [`LocalFolderBackend`] rooted at `root`.
    #[must_use]
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
            kind: BackendKind::LanP2p,
            last_snapshot: BTreeMap::new(),
            cursor_gen: 0,
        }
    }

    /// Returns the filesystem root directory of this backend.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve_path(&self, path: &RemotePath) -> PathBuf {
        let mut full = self.root.clone();
        for segment in path.as_str().split('/') {
            full.push(segment);
        }
        full
    }

    fn collect_valid_files(&self) -> Result<BTreeMap<String, PathBuf>, SyncError> {
        let mut out = BTreeMap::new();
        if !self.root.exists() {
            return Ok(out);
        }
        walk_dir(&self.root, &self.root, &mut out)?;
        Ok(out)
    }
}

fn walk_dir(
    root: &Path,
    current: &Path,
    out: &mut BTreeMap<String, PathBuf>,
) -> Result<(), SyncError> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            walk_dir(root, &path, out)?;
        } else if file_type.is_file() {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with(".ecsp-tmp-") {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                let normalized = rel.to_string_lossy().replace('\\', "/");
                if RemotePath::parse(&normalized).is_ok() {
                    out.insert(normalized, path);
                }
            }
        }
    }
    Ok(())
}

impl SyncBackend for LocalFolderBackend {
    fn kind(&self) -> BackendKind {
        self.kind
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            max_single_put_bytes: MAX_CHUNK_BYTES,
            chunk_alignment_bytes: 1,
            supports_atomic_batch: false,
            supports_delta_cursor: true,
            enforces_public_hardening: false,
        }
    }

    fn init_or_verify_root(&mut self) -> Result<(), SyncError> {
        fs::create_dir_all(&self.root)?;
        for sub in ["heads", "fast", "packs", "blobs", "tombstones", "inbox"] {
            fs::create_dir_all(self.root.join(sub))?;
        }
        Ok(())
    }

    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError> {
        let files = self.collect_valid_files()?;
        let mut out = Vec::new();
        for rel in files.keys() {
            if rel.starts_with(prefix) {
                out.push(RemotePath::parse(rel)?);
            }
        }
        Ok(out)
    }

    fn delta_since(&mut self, cursor: Option<&DeltaCursor>) -> Result<DeltaBatch, SyncError> {
        let files = self.collect_valid_files()?;
        let mut current_hashes = BTreeMap::new();
        for (rel, full_path) in &files {
            let bytes = fs::read(full_path)?;
            current_hashes.insert(rel.clone(), *blake3::hash(&bytes).as_bytes());
        }

        let mut changes = Vec::new();
        if cursor.is_none() {
            for rel in current_hashes.keys() {
                changes.push(DeltaChange::Upserted(RemotePath::parse(rel)?));
            }
        } else {
            for (rel, hash) in &current_hashes {
                if self.last_snapshot.get(rel) != Some(hash) {
                    changes.push(DeltaChange::Upserted(RemotePath::parse(rel)?));
                }
            }
            for old_rel in self.last_snapshot.keys() {
                if !current_hashes.contains_key(old_rel) {
                    changes.push(DeltaChange::Deleted(RemotePath::parse(old_rel)?));
                }
            }
        }

        self.last_snapshot = current_hashes;
        self.cursor_gen = self.cursor_gen.saturating_add(1);

        Ok(DeltaBatch {
            changes,
            next_cursor: Some(DeltaCursor::new(format!("local-{}", self.cursor_gen))),
            mode: DeltaSyncMode::Incremental,
        })
    }

    fn get_bytes(&self, path: &RemotePath) -> Result<Vec<u8>, SyncError> {
        let full = self.resolve_path(path);
        match fs::read(&full) {
            Ok(bytes) => Ok(bytes),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Err(SyncError::NotFound(path.as_str().to_owned()))
            }
            Err(err) => Err(SyncError::Io(err)),
        }
    }

    fn put_batch(&mut self, items: &[PutItem], _commit_meta: &CommitMeta) -> Result<(), SyncError> {
        for item in items {
            let dest = self.resolve_path(&item.path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp_name = format!(".ecsp-tmp-{}-{seq}", std::process::id());
            let tmp_path = dest.with_file_name(tmp_name);
            fs::write(&tmp_path, &item.bytes)?;
            // On Windows, fs::rename may fail if dest already exists on older FS layers;
            // remove-then-rename fallback keeps writes reliable while still atomic on creation.
            if let Err(rename_err) = fs::rename(&tmp_path, &dest) {
                if dest.exists() {
                    let _ = fs::remove_file(&dest);
                    fs::rename(&tmp_path, &dest)?;
                } else {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(SyncError::Io(rename_err));
                }
            }
        }
        Ok(())
    }

    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError> {
        for path in paths {
            let full = self.resolve_path(path);
            match fs::remove_file(&full) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(SyncError::Io(err)),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::seal_delta_pack;
    use ecclesia_crypto::{RecoveryMnemonic, VaultKeyring, WordCount};

    #[test]
    fn local_folder_atomic_round_trip_and_delta() {
        let dir = tempfile::tempdir().unwrap();
        let mut backend = LocalFolderBackend::new(dir.path());
        backend.init_or_verify_root().unwrap();

        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
        let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).unwrap();
        let (path, _, wire) = seal_delta_pack(&keyring, 1, b"hello local folder").unwrap();

        backend
            .put_batch(
                &[PutItem::new(path.clone(), wire.clone())],
                &CommitMeta::synthetic(0),
            )
            .unwrap();
        assert_eq!(backend.get_bytes(&path).unwrap(), wire);
        assert_eq!(backend.list_paths("packs/").unwrap(), vec![path.clone()]);

        let first_delta = backend.delta_since(None).unwrap();
        assert_eq!(
            first_delta.changes,
            vec![DeltaChange::Upserted(path.clone())]
        );

        backend.delete_batch(std::slice::from_ref(&path)).unwrap();
        let second_delta = backend
            .delta_since(first_delta.next_cursor.as_ref())
            .unwrap();
        assert_eq!(second_delta.changes, vec![DeltaChange::Deleted(path)]);
    }
}
