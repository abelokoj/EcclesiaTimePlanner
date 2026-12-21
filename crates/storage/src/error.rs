//! Error types for the encrypted local storage engine.

use thiserror::Error;

/// Failure returned by encrypted local vault, database, CRDT, blob, inbox, or backup operations.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum StorageError {
    /// Filesystem I/O operation failed.
    #[error("storage i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// Cryptographic authentication, encryption, or key-derivation operation failed.
    #[error("storage crypto error: {0}")]
    Crypto(#[from] ecclesia_crypto::CryptoError),

    /// In-memory SQLite or FTS5 operation failed.
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// Loro CRDT document operation, export, or merge failed.
    #[error("crdt error: {0}")]
    Crdt(String),

    /// JSON serialization or deserialization failed.
    #[error("json codec error: {0}")]
    Json(#[from] serde_json::Error),

    /// CBOR serialization or deserialization failed.
    #[error("cbor codec error: {0}")]
    Cbor(String),

    /// Zstd compression or decompression failed.
    #[error("compression error: {0}")]
    Compression(String),

    /// An on-disk container, header, or archive failed structural validation.
    #[error("invalid storage format: {0}")]
    InvalidFormat(&'static str),

    /// A CRDT shard identifier string could not be parsed.
    #[error("invalid crdt shard identifier: {0}")]
    InvalidShard(String),

    /// A monthly shard specified a calendar month outside `1..=12`.
    #[error("invalid calendar month {0}; expected 1..=12")]
    InvalidMonth(u8),

    /// An integer identifier could not be represented in SQLite's signed 64-bit integer type.
    #[error("identifier {0} exceeds sqlite i64 range")]
    IdOutOfRange(u64),

    /// The vault directory or backup archive belongs to a different [`ecclesia_crypto::VaultId`].
    #[error("vault id mismatch: expected {expected}, found {found}")]
    VaultMismatch {
        /// Vault identifier derived from the supplied keyring.
        expected: String,
        /// Vault identifier recorded on disk or in the archive.
        found: String,
    },

    /// Requested encrypted CAS blob was not found on disk.
    #[error("encrypted blob not found: {0}")]
    BlobNotFound(String),

    /// A payload exceeded the hard memory safety budget during decompression or import.
    #[error("payload size {size} exceeds maximum {max}")]
    PayloadTooLarge {
        /// Observed byte length.
        size: usize,
        /// Configured upper bound in bytes.
        max: usize,
    },
}

const _: () = {
    const fn assert_error_traits<T: std::error::Error + Send + Sync + 'static>() {}
    assert_error_traits::<StorageError>();
};
