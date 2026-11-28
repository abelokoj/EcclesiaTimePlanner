//! Internal atomic file persistence, bounded Zstd compression, and CSPRNG ID helpers.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use ecclesia_crypto::generate_nonce;
use zeroize::Zeroizing;

use crate::error::StorageError;

/// Default Zstd compression level balancing local flush speed and compact disk footprint.
pub(crate) const ZSTD_LEVEL: i32 = 3;

/// Hard upper bound (256 MiB) for decompressed local SQLite databases and backup payloads.
pub(crate) const MAX_DECOMPRESSED_BYTES: usize = 256 * 1024 * 1024;

/// Atomically writes `bytes` to `target_path` by writing a sibling `.tmp` file,
/// syncing it to durable storage, and renaming it over `target_path`.
pub(crate) fn atomic_write_file(target_path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    if let Some(parent) = target_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_path_for(target_path);
    let write_result = (|| -> Result<(), StorageError> {
        let mut file = File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StorageError::Io(err));
    }

    Ok(())
}

/// Computes the deterministic sibling temporary path `<filename>.tmp` for atomic replacement.
pub(crate) fn temp_path_for(target_path: &Path) -> PathBuf {
    let mut os = target_path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}

/// Compresses `plaintext` with Zstd into a zeroizing buffer.
pub(crate) fn compress_zstd(plaintext: &[u8]) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    let compressed = zstd::bulk::compress(plaintext, ZSTD_LEVEL)
        .map_err(|err| StorageError::Compression(err.to_string()))?;
    Ok(Zeroizing::new(compressed))
}

/// Decompresses a Zstd payload into a zeroizing buffer while enforcing `max_len`.
pub(crate) fn decompress_zstd_bounded(
    compressed: &[u8],
    max_len: usize,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    let decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed))
        .map_err(|err| StorageError::Compression(err.to_string()))?;
    let mut limited = decoder.take((max_len as u64).saturating_add(1));
    let mut out = Zeroizing::new(Vec::new());
    limited
        .read_to_end(&mut out)
        .map_err(|err| StorageError::Compression(err.to_string()))?;
    if out.len() > max_len {
        return Err(StorageError::PayloadTooLarge {
            size: out.len(),
            max: max_len,
        });
    }
    Ok(out)
}

/// Generates 32 cryptographically random bytes using `ecclesia-crypto`'s OS CSPRNG nonce source.
pub(crate) fn random_object_id() -> Result<[u8; 32], StorageError> {
    let first = generate_nonce()?;
    let second = generate_nonce()?;
    let mut out = [0u8; 32];
    out[..24].copy_from_slice(&first);
    out[24..32].copy_from_slice(&second[..8]);
    Ok(out)
}
