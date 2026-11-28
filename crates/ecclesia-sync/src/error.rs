//! Error types for ECSP v1 sync protocol, remote backends, and LAN P2P transport.

use thiserror::Error;

use ecclesia_crypto::CryptoError;

/// Failure returned by ECSP v1 protocol, backend connectors, or multi-backend orchestration.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SyncError {
    /// Underlying cryptographic verification, framing, or encryption error.
    #[error("crypto error: {0}")]
    Crypto(#[from] CryptoError),

    /// A remote path violated the ECSP v1 strict blinded-path grammar.
    #[error("invalid blinded remote path: {0}")]
    InvalidRemotePath(String),

    /// Canonical CBOR or JSON serialization/deserialization failed.
    #[error("serialization error: {0}")]
    Serialization(String),

    /// Ed25519 signature verification failed on a signed ECSP object.
    #[error("invalid ed25519 signature for {path}")]
    InvalidSignature {
        /// Blinded remote path of the rejected object.
        path: String,
    },

    /// An unsigned, forged, or tampered deletion tombstone was quarantined and never applied.
    #[error("quarantined untrusted tombstone at {path}: {reason}")]
    QuarantinedTombstone {
        /// Blinded remote path of the quarantined tombstone.
        path: String,
        /// Human-readable reason the tombstone failed verification.
        reason: String,
    },

    /// A remote device head or fast-lane packet attempted to roll back sequence state.
    #[error(
        "rollback detected for device {device_id_blind}: incoming seq {incoming_seq} < seen seq {seen_seq}"
    )]
    RollbackDetected {
        /// Blinded device identifier whose head rolled back.
        device_id_blind: String,
        /// Highest previously verified sequence number.
        seen_seq: u64,
        /// Incoming lower sequence number presented by the remote store.
        incoming_seq: u64,
    },

    /// A remote device presented two different signed heads for the same sequence or broke chain continuity.
    #[error("equivocation detected for device {device_id_blind} at seq {seq}")]
    EquivocationDetected {
        /// Blinded device identifier exhibiting equivocation.
        device_id_blind: String,
        /// Sequence number at which conflicting state was observed.
        seq: u64,
    },

    /// Chunk splitting or reassembly failed validation or integrity checks.
    #[error("chunk error: {reason}")]
    ChunkReassembly {
        /// Explanation of the chunking or reassembly failure.
        reason: String,
    },

    /// A public Git repository payload failed Public-Repo Hardening audit checks.
    #[error("public hardening violation at {path}: {reason}")]
    PublicHardeningViolation {
        /// Path that violated public repository hardening rules.
        path: String,
        /// Specific audit check that failed.
        reason: String,
    },

    /// The requested remote path does not exist on the backend.
    #[error("remote object not found: {0}")]
    NotFound(String),

    /// The remote backend throttled requests and supplied a retry delay.
    #[error("backend rate limited; retry after {retry_after_secs}s")]
    RateLimited {
        /// Recommended delay in seconds before retrying.
        retry_after_secs: u64,
    },

    /// A backend delta cursor expired (e.g., HTTP 410 Gone) and requires full reconciliation.
    #[error("delta cursor expired; full reconciliation required")]
    CursorExpired,

    /// Remote state conflicted with the expected parent revision or precondition.
    #[error("remote conflict: {0}")]
    Conflict(String),

    /// A LAN P2P frame replayed a previously observed nonce.
    #[error("replayed lan frame from peer {peer_id} with nonce {nonce_hex}")]
    ReplayDetected {
        /// Blinded peer identifier.
        peer_id: String,
        /// Hex-encoded 24-byte nonce that was replayed.
        nonce_hex: String,
    },

    /// HTTP, socket, or backend transport failure.
    #[error("transport error: {0}")]
    Transport(String),

    /// Local filesystem or socket I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Invalid backend or protocol configuration parameter.
    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
}

const _: () = {
    const fn assert_error_traits<T: std::error::Error + Send + Sync + 'static>() {}
    assert_error_traits::<SyncError>();
};
