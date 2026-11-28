//! Zero-knowledge cryptographic primitives for Ecclesia Time Planner (Phase 1).
//!
//! Domain-separated HKDF-SHA256 salt ensures cryptographic independence from sibling
//! Ecclesia applications even when importing the same BIP-39 recovery phrase.

pub mod aead;
pub mod envelope;
pub mod error;
pub mod identity;
pub mod inbox;
pub mod passcode;

/// HKDF-SHA256 domain-separation salt for Ecclesia Time Planner v1 vaults.
pub const VAULT_HKDF_SALT: &[u8] = b"ecclesiatimeplanner-v1";

/// Wire magic header for ECSP v1 encrypted sync envelopes.
pub const ECSP_MAGIC: &[u8; 4] = b"ECSP";

pub use aead::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, POLY1305_TAG_LEN, XCHACHA20_NONCE_LEN,
    decrypt_framed, encrypt_framed, generate_nonce, open_xchacha20, seal_xchacha20,
};
pub use envelope::{
    ECSP_HEADER_LEN, ED25519_SIGNATURE_LEN, EcspEnvelope, MAX_ENVELOPE_PAYLOAD_LEN, PADME_MIN_LEN,
    pad_padme, padme_bucket_len, unpad_padme,
};
pub use error::CryptoError;
pub use identity::{
    IdentityKeypair, InboxKeypair, InboxPublicKey, RecoveryMnemonic, SecretBytes, SymmetricKey,
    VaultId, VaultKeyring, WordCount,
};
pub use inbox::{INBOX_HEADER_LEN, open_from_inbox, seal_to_inbox};
pub use passcode::{
    Argon2Profile, PAIRING_QR_PREFIX, PASSCODE_SALT_LEN, WrappedSecret, decode_pairing_qr,
    encode_pairing_qr, unwrap_secret_with_passcode, validate_pairing_qr, wrap_secret_with_passcode,
};
