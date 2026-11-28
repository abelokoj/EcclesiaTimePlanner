//! Error types returned by zero-knowledge cryptographic operations.

use thiserror::Error;

/// Failure returned by cryptographic, framing, or key-derivation operations.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CryptoError {
    /// The operating system CSPRNG failed to produce random bytes.
    #[error("system random number generator failed: {0}")]
    RngFailure(String),

    /// A BIP-39 recovery mnemonic could not be generated or parsed.
    #[error("invalid bip-39 mnemonic: {0}")]
    InvalidMnemonic(String),

    /// HKDF-SHA256 key derivation failed.
    #[error("hkdf key derivation failed")]
    KeyDerivation,

    /// XChaCha20-Poly1305 authenticated encryption failed.
    #[error("aead encryption failed")]
    AeadEncryption,

    /// XChaCha20-Poly1305 authentication or decryption failed.
    #[error("aead authentication failed")]
    AeadDecryption,

    /// Deterministic CBOR encoding or decoding failed.
    #[error("cbor encoding error: {0}")]
    CborEncoding(String),

    /// Zstd compression or decompression failed.
    #[error("compression error: {0}")]
    Compression(String),

    /// PADME length padding was malformed or non-canonical.
    #[error("invalid padme padding: {0}")]
    InvalidPadding(&'static str),

    /// An ECSP wire envelope header or structure was invalid.
    #[error("invalid ecsp envelope: {0}")]
    InvalidEnvelope(&'static str),

    /// An object kind requiring an Ed25519 signature was missing one.
    #[error("ed25519 signature required for object kind {0}")]
    SignatureRequired(u8),

    /// Ed25519 signature verification failed.
    #[error("ed25519 signature verification failed")]
    InvalidSignature,

    /// A public key was malformed or produced a non-contributory DH shared secret.
    #[error("invalid public key or shared secret")]
    InvalidPublicKey,

    /// Argon2id passcode key derivation failed or parameters were invalid.
    #[error("argon2id key derivation error: {0}")]
    PasswordKdf(String),

    /// A no-link QR pairing payload was malformed or contained a forbidden URL.
    #[error("invalid qr pairing code: {0}")]
    InvalidPairingCode(&'static str),

    /// A payload exceeded the maximum permitted size budget.
    #[error("payload size {size} exceeds maximum {max}")]
    PayloadTooLarge {
        /// Observed or requested byte length.
        size: usize,
        /// Hard upper limit in bytes.
        max: usize,
    },
}

const _: () = {
    const fn assert_error_traits<T: std::error::Error + Send + Sync + 'static>() {}
    assert_error_traits::<CryptoError>();
};
