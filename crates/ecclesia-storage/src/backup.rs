//! Portable offline encrypted backup archives (`.ectimebak`) sealed with `K_backup`.

use std::fs;
use std::path::Path;

use ecclesia_crypto::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, POLY1305_TAG_LEN, VaultId, VaultKeyring,
    XCHACHA20_NONCE_LEN, decrypt_framed, encrypt_framed,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::blobs::{BlobId, BlobStore};
use crate::db::{DB_FILE_NAME, EncryptedDb};
use crate::error::StorageError;
use crate::util::{
    MAX_DECOMPRESSED_BYTES, atomic_write_file, compress_zstd, decompress_zstd_bounded,
    random_object_id,
};
use crate::vault::{LocalVault, VaultHeader};

/// Recommended filename extension for portable offline encrypted vault backups.
pub const BACKUP_FILE_EXTENSION: &str = "ectimebak";

/// Wire magic header identifying an Ecclesia Time Planner `.ectimebak` archive.
const ECBK_MAGIC: &[u8; 4] = b"ECBK";

/// Fixed cleartext backup header size: `magic (4) + version (2) + vault_id (32) + backup_id (32) = 70`.
const ECBK_HEADER_LEN: usize = 4 + 2 + 32 + 32;

/// Summary metadata returned after exporting or restoring an `.ectimebak` backup archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSummary {
    /// Owning vault identifier bound into the archive header and AEAD AAD.
    pub vault_id: VaultId,
    /// UTC creation timestamp recorded inside the authenticated archive payload.
    pub created_utc_ms: i64,
    /// Number of content-addressed encrypted blobs included in the archive.
    pub blob_count: usize,
    /// Uncompressed SQLite database image size in bytes.
    pub db_byte_len: usize,
}

#[derive(Serialize, Deserialize)]
struct BackupBlobEntry {
    id_hex: String,
    #[serde(with = "serde_bytes_vec")]
    plaintext: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct BackupPayload {
    format_version: u16,
    created_utc_ms: i64,
    vault_id_hex: String,
    header: VaultHeader,
    #[serde(with = "serde_bytes_vec")]
    sqlite_db_bytes: Vec<u8>,
    blobs: Vec<BackupBlobEntry>,
}

mod serde_bytes_vec {
    use serde::{Deserializer, Serializer};

    pub(super) fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_bytes(bytes)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct BytesVisitor;

        impl<'de> serde::de::Visitor<'de> for BytesVisitor {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a byte buffer or sequence of bytes")
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(v.to_vec())
            }

            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Self::Value, E>
            where
                E: serde::de::Error,
            {
                Ok(v)
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut out = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(byte) = seq.next_element::<u8>()? {
                    out.push(byte);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_byte_buf(BytesVisitor)
    }
}

/// Exports the entire unlocked `vault` (header, SQLite/FTS5/Loro DB, and all encrypted CAS blobs)
/// into a portable `.ectimebak` archive sealed with `K_backup` and `ObjectKind::BackupArchive` AAD.
///
/// Flushes `vault` before exporting so every pending CRDT mutation is captured.
///
/// # Errors
///
/// Returns CRDT, SQLite, CBOR, compression, cryptographic, or filesystem errors.
pub fn export_encrypted_backup(
    vault: &mut LocalVault,
    keyring: &VaultKeyring,
    dest_path: impl AsRef<Path>,
    now_utc_ms: i64,
) -> Result<BackupSummary, StorageError> {
    vault.flush(keyring, now_utc_ms)?;

    let sqlite_bytes = vault.db_mut().serialize_sqlite_bytes()?;
    let db_byte_len = sqlite_bytes.len();

    let blob_ids = vault.blobs().list_ids()?;
    let mut blobs = Vec::with_capacity(blob_ids.len());
    for id in blob_ids {
        let plaintext = vault.blobs().read(keyring, id)?;
        blobs.push(BackupBlobEntry {
            id_hex: id.to_hex(),
            plaintext,
        });
    }
    let blob_count = blobs.len();

    let payload = BackupPayload {
        format_version: ECSP_PROTOCOL_VERSION,
        created_utc_ms: now_utc_ms,
        vault_id_hex: keyring.vault_id().to_hex(),
        header: vault.header().clone(),
        sqlite_db_bytes: sqlite_bytes.to_vec(),
        blobs,
    };

    let mut cbor_buf = Zeroizing::new(Vec::new());
    ciborium::into_writer(&payload, &mut *cbor_buf)
        .map_err(|err| StorageError::Cbor(err.to_string()))?;
    let compressed = compress_zstd(&cbor_buf)?;

    let backup_id = random_object_id()?;
    let aad = AadContext::v1(keyring.vault_id(), ObjectKind::BackupArchive, backup_id, 0);
    let framed = encrypt_framed(keyring.backup(), &aad, &compressed)?;

    let mut archive = Vec::with_capacity(ECBK_HEADER_LEN + framed.len());
    archive.extend_from_slice(ECBK_MAGIC);
    archive.extend_from_slice(&ECSP_PROTOCOL_VERSION.to_be_bytes());
    archive.extend_from_slice(keyring.vault_id().as_bytes());
    archive.extend_from_slice(&backup_id);
    archive.extend_from_slice(&framed);

    atomic_write_file(dest_path.as_ref(), &archive)?;

    Ok(BackupSummary {
        vault_id: keyring.vault_id(),
        created_utc_ms: now_utc_ms,
        blob_count,
        db_byte_len,
    })
}

/// Verifies, decrypts, and restores an `.ectimebak` archive into `dest_dir`.
///
/// Re-seals the local SQLite database with `K_db` and every restored CAS blob with `K_local`
/// using fresh random nonces. Rejects tampered headers, ciphertexts, or mismatched vaults.
///
/// # Errors
///
/// Returns [`StorageError::InvalidFormat`], [`StorageError::VaultMismatch`],
/// [`StorageError::Crypto`], [`StorageError::Compression`], [`StorageError::Cbor`], or I/O errors.
pub fn restore_encrypted_backup(
    keyring: &VaultKeyring,
    src_path: impl AsRef<Path>,
    dest_dir: impl AsRef<Path>,
) -> Result<BackupSummary, StorageError> {
    let archive = fs::read(src_path.as_ref())?;
    let min_len = ECBK_HEADER_LEN + XCHACHA20_NONCE_LEN + POLY1305_TAG_LEN;
    if archive.len() < min_len {
        return Err(StorageError::InvalidFormat(
            "backup archive shorter than minimum size",
        ));
    }
    if &archive[..4] != ECBK_MAGIC {
        return Err(StorageError::InvalidFormat("invalid ECBK magic header"));
    }
    let version = u16::from_be_bytes([archive[4], archive[5]]);
    if version != ECSP_PROTOCOL_VERSION {
        return Err(StorageError::InvalidFormat(
            "unsupported backup archive version",
        ));
    }

    let vault_id_bytes: [u8; 32] = archive[6..38]
        .try_into()
        .map_err(|_| StorageError::InvalidFormat("invalid backup vault id slice"))?;
    let archive_vault_id = VaultId::from_bytes(vault_id_bytes);
    if archive_vault_id != keyring.vault_id() {
        return Err(StorageError::VaultMismatch {
            expected: keyring.vault_id().to_hex(),
            found: archive_vault_id.to_hex(),
        });
    }

    let backup_id: [u8; 32] = archive[38..70]
        .try_into()
        .map_err(|_| StorageError::InvalidFormat("invalid backup id slice"))?;
    let aad = AadContext::v1(keyring.vault_id(), ObjectKind::BackupArchive, backup_id, 0);

    let compressed = Zeroizing::new(decrypt_framed(
        keyring.backup(),
        &aad,
        &archive[ECBK_HEADER_LEN..],
    )?);
    let cbor_bytes = decompress_zstd_bounded(&compressed, MAX_DECOMPRESSED_BYTES)?;
    let payload: BackupPayload = ciborium::from_reader(cbor_bytes.as_slice())
        .map_err(|err| StorageError::Cbor(err.to_string()))?;

    if payload.format_version != ECSP_PROTOCOL_VERSION {
        return Err(StorageError::InvalidFormat(
            "unsupported backup payload version",
        ));
    }
    if payload.vault_id_hex != keyring.vault_id().to_hex() {
        return Err(StorageError::VaultMismatch {
            expected: keyring.vault_id().to_hex(),
            found: payload.vault_id_hex,
        });
    }

    let dest_dir = dest_dir.as_ref();
    fs::create_dir_all(dest_dir)?;
    payload.header.save(dest_dir)?;

    let db_byte_len = payload.sqlite_db_bytes.len();
    let db = EncryptedDb::from_sqlite_bytes(dest_dir.join(DB_FILE_NAME), &payload.sqlite_db_bytes)?;
    db.close(keyring)?;

    let blob_store = BlobStore::new(dest_dir);
    for entry in &payload.blobs {
        let expected_id = BlobId::from_hex(&entry.id_hex)?;
        let restored_id = blob_store.put(keyring, &entry.plaintext)?;
        if restored_id != expected_id {
            return Err(StorageError::InvalidFormat(
                "restored blob digest does not match backup manifest",
            ));
        }
    }

    Ok(BackupSummary {
        vault_id: keyring.vault_id(),
        created_utc_ms: payload.created_utc_ms,
        blob_count: payload.blobs.len(),
        db_byte_len,
    })
}
