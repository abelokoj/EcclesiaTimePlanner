//! Encrypted local Content-Addressed Storage (CAS) blob store for attachments and custom audio.
//!
//! Blobs are addressed by vault-scoped keyed BLAKE3 (`VaultKeyring::keyed_chunk_id`) for
//! convergent deduplication without leaking content hashes across vaults, encrypted with
//! `K_local` (`ObjectKind::LocalBlob` + versioned CBOR AAD), and stored at
//! `<vault_dir>/blobs/<2-hex>/<62-hex>.enc`.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use ecclesia_crypto::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, VaultKeyring, decrypt_framed, encrypt_framed,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::StorageError;
use crate::util::atomic_write_file;

/// Subdirectory name under `<vault_dir>` storing content-addressed encrypted blobs.
pub const BLOBS_DIR_NAME: &str = "blobs";

/// Wire magic header identifying an encrypted local CAS blob file.
const ECBL_MAGIC: &[u8; 4] = b"ECBL";

/// Fixed cleartext blob header length: `magic (4) + version (2) = 6`.
const ECBL_HEADER_LEN: usize = 6;

/// Keyed-BLAKE3 32-byte content identifier for an encrypted local CAS blob.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BlobId([u8; 32]);

impl BlobId {
    /// Constructs a [`BlobId`] from raw 32-byte keyed-BLAKE3 digest bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Returns the raw 32-byte keyed-BLAKE3 digest.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Encodes the blob identifier as a 64-character lowercase hexadecimal string.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Parses a 64-character hexadecimal string into a [`BlobId`].
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::InvalidFormat`] if `encoded` is not 64 valid hex characters.
    pub fn from_hex(encoded: &str) -> Result<Self, StorageError> {
        let mut bytes = [0u8; 32];
        hex::decode_to_slice(encoded, &mut bytes)
            .map_err(|_| StorageError::InvalidFormat("invalid 64-char hex blob id"))?;
        Ok(Self(bytes))
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("BlobId").field(&self.to_hex()).finish()
    }
}

/// Encrypted local CAS blob store rooted at `<vault_dir>/blobs/`.
#[derive(Debug, Clone)]
pub struct BlobStore {
    blobs_dir: PathBuf,
}

impl BlobStore {
    /// Constructs a [`BlobStore`] rooted at `<vault_dir>/blobs`.
    #[must_use]
    pub fn new(vault_dir: impl AsRef<Path>) -> Self {
        Self {
            blobs_dir: vault_dir.as_ref().join(BLOBS_DIR_NAME),
        }
    }

    /// Returns the root directory where encrypted blobs are stored (`<vault_dir>/blobs`).
    #[must_use]
    pub fn root_dir(&self) -> &Path {
        &self.blobs_dir
    }

    /// Returns the sharded filesystem path `<blobs_dir>/<2-hex>/<62-hex>.enc` for `id`.
    #[must_use]
    pub fn blob_path(&self, id: BlobId) -> PathBuf {
        let hex_id = id.to_hex();
        let (prefix, rest) = hex_id.split_at(2);
        self.blobs_dir.join(prefix).join(format!("{rest}.enc"))
    }

    /// Encrypts and stores `plaintext` under its vault-scoped keyed-BLAKE3 [`BlobId`].
    ///
    /// If an encrypted blob with the same [`BlobId`] already exists on disk, deduplicates
    /// without rewriting it.
    ///
    /// # Errors
    ///
    /// Returns cryptographic or filesystem errors.
    pub fn put(&self, keyring: &VaultKeyring, plaintext: &[u8]) -> Result<BlobId, StorageError> {
        let id = BlobId::from_bytes(keyring.keyed_chunk_id(plaintext));
        let path = self.blob_path(id);
        if path.exists() {
            return Ok(id);
        }

        let aad = blob_aad(keyring, id);
        let framed = encrypt_framed(keyring.local_seal(), &aad, plaintext)?;
        let mut out = Vec::with_capacity(ECBL_HEADER_LEN + framed.len());
        out.extend_from_slice(ECBL_MAGIC);
        out.extend_from_slice(&ECSP_PROTOCOL_VERSION.to_be_bytes());
        out.extend_from_slice(&framed);

        atomic_write_file(&path, &out)?;
        Ok(id)
    }

    /// Reads, authenticates, decrypts, and content-verifies the blob identified by `id`.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::BlobNotFound`] if the blob is absent, [`StorageError::InvalidFormat`]
    /// if the container header or keyed-BLAKE3 digest does not match, or [`StorageError::Crypto`]
    /// if AEAD authentication fails.
    pub fn read(&self, keyring: &VaultKeyring, id: BlobId) -> Result<Vec<u8>, StorageError> {
        let path = self.blob_path(id);
        if !path.exists() {
            return Err(StorageError::BlobNotFound(id.to_hex()));
        }
        let sealed = fs::read(&path)?;
        if sealed.len() < ECBL_HEADER_LEN {
            return Err(StorageError::InvalidFormat(
                "encrypted blob shorter than header",
            ));
        }
        if &sealed[..4] != ECBL_MAGIC {
            return Err(StorageError::InvalidFormat("invalid ECBL magic header"));
        }
        let version = u16::from_be_bytes([sealed[4], sealed[5]]);
        if version != ECSP_PROTOCOL_VERSION {
            return Err(StorageError::InvalidFormat("unsupported ECBL version"));
        }

        let aad = blob_aad(keyring, id);
        let plaintext = Zeroizing::new(decrypt_framed(
            keyring.local_seal(),
            &aad,
            &sealed[ECBL_HEADER_LEN..],
        )?);
        let actual_id = BlobId::from_bytes(keyring.keyed_chunk_id(&plaintext));
        if actual_id != id {
            return Err(StorageError::InvalidFormat(
                "decrypted blob digest does not match content address",
            ));
        }
        Ok(plaintext.to_vec())
    }

    /// Returns `true` if an encrypted blob file exists for `id`.
    #[must_use]
    pub fn contains(&self, id: BlobId) -> bool {
        self.blob_path(id).exists()
    }

    /// Removes the encrypted blob file for `id`, if present.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`] if deletion fails for a reason other than `NotFound`.
    pub fn remove(&self, id: BlobId) -> Result<(), StorageError> {
        let path = self.blob_path(id);
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(StorageError::Io(err)),
        }
    }

    /// Lists all [`BlobId`] entries present on disk in deterministic sorted order.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::Io`] or [`StorageError::InvalidFormat`] on unreadable or malformed entries.
    pub fn list_ids(&self) -> Result<Vec<BlobId>, StorageError> {
        if !self.blobs_dir.exists() {
            return Ok(Vec::new());
        }
        let mut ids = Vec::new();
        for prefix_entry in fs::read_dir(&self.blobs_dir)? {
            let prefix_entry = prefix_entry?;
            if !prefix_entry.file_type()?.is_dir() {
                continue;
            }
            let prefix_name = prefix_entry.file_name();
            let Some(prefix_str) = prefix_name.to_str() else {
                continue;
            };
            if prefix_str.len() != 2 || !prefix_str.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            for blob_entry in fs::read_dir(prefix_entry.path())? {
                let blob_entry = blob_entry?;
                if !blob_entry.file_type()?.is_file() {
                    continue;
                }
                let file_name = blob_entry.file_name();
                let Some(file_str) = file_name.to_str() else {
                    continue;
                };
                let Some(stem) = file_str.strip_suffix(".enc") else {
                    continue;
                };
                if stem.len() != 62 {
                    continue;
                }
                let full_hex = format!("{prefix_str}{stem}");
                ids.push(BlobId::from_hex(&full_hex)?);
            }
        }
        ids.sort();
        Ok(ids)
    }
}

fn blob_aad(keyring: &VaultKeyring, id: BlobId) -> AadContext {
    AadContext::v1(keyring.vault_id(), ObjectKind::LocalBlob, *id.as_bytes(), 0)
}
