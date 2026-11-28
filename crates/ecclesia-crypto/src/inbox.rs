//! Write-only X25519 sealed capture inbox for locked quick-add, CLI, and share sheets.

use hkdf::Hkdf;
use sha2::Sha256;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::VAULT_HKDF_SALT;
use crate::aead::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, POLY1305_TAG_LEN, XCHACHA20_NONCE_LEN,
    generate_nonce, open_xchacha20, seal_xchacha20,
};
use crate::error::CryptoError;
use crate::identity::{InboxPublicKey, SymmetricKey, VaultId, VaultKeyring};

/// Fixed header length in bytes for a sealed inbox payload:
/// `version (2) + ephemeral_x25519_pub (32) + nonce (24) = 58`.
pub const INBOX_HEADER_LEN: usize = 2 + 32 + XCHACHA20_NONCE_LEN;

/// HKDF info domain prefix binding ephemeral and recipient X25519 keys plus vault ID.
const INFO_INBOX_SEAL: &[u8] = b"ecclesia-tp-inbox-seal-v1";

/// Seals `plaintext` to a vault's public X25519 capture inbox without needing vault unlock.
///
/// Uses a fresh ephemeral X25519 keypair, HKDF-SHA256 bound to both public keys and `vault_id`,
/// and XChaCha20-Poly1305 with mandatory versioned CBOR AAD (`ObjectKind::InboxSealed`).
///
/// # Errors
///
/// Returns [`CryptoError::RngFailure`] if the OS CSPRNG fails, [`CryptoError::InvalidPublicKey`]
/// if the recipient key produces a non-contributory DH secret, or [`CryptoError::KeyDerivation`] /
/// [`CryptoError::AeadEncryption`] / [`CryptoError::CborEncoding`] on cryptographic failure.
pub fn seal_to_inbox(
    recipient_pub: &InboxPublicKey,
    vault_id: VaultId,
    object_id: [u8; 32],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let mut eph_bytes = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *eph_bytes).map_err(|err| CryptoError::RngFailure(err.to_string()))?;
    let ephemeral_secret = StaticSecret::from(*eph_bytes);
    let ephemeral_pub = X25519PublicKey::from(&ephemeral_secret).to_bytes();

    let recipient = X25519PublicKey::from(*recipient_pub.as_bytes());
    let shared = ephemeral_secret.diffie_hellman(&recipient);
    if !shared.was_contributory() {
        return Err(CryptoError::InvalidPublicKey);
    }

    let seal_key = derive_inbox_seal_key(
        shared.as_bytes(),
        &ephemeral_pub,
        recipient_pub.as_bytes(),
        vault_id,
    )?;
    let nonce = generate_nonce()?;
    let aad = AadContext::v1(vault_id, ObjectKind::InboxSealed, object_id, 0);
    let ciphertext = seal_xchacha20(&seal_key, &nonce, &aad, plaintext)?;

    let mut out = Vec::with_capacity(INBOX_HEADER_LEN + ciphertext.len());
    out.extend_from_slice(&ECSP_PROTOCOL_VERSION.to_be_bytes());
    out.extend_from_slice(&ephemeral_pub);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypts and authenticates an item previously sealed with [`seal_to_inbox`].
///
/// # Errors
///
/// Returns [`CryptoError::InvalidEnvelope`] if the sealed buffer is truncated or has an
/// unsupported version, [`CryptoError::InvalidPublicKey`] if the ephemeral public key is
/// non-contributory, or [`CryptoError::AeadDecryption`] if authentication fails.
pub fn open_from_inbox(
    keyring: &VaultKeyring,
    object_id: [u8; 32],
    sealed: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if sealed.len() < INBOX_HEADER_LEN + POLY1305_TAG_LEN {
        return Err(CryptoError::InvalidEnvelope(
            "sealed inbox payload shorter than minimum size",
        ));
    }
    let version = u16::from_be_bytes([sealed[0], sealed[1]]);
    if version != ECSP_PROTOCOL_VERSION {
        return Err(CryptoError::InvalidEnvelope(
            "unsupported sealed inbox version",
        ));
    }
    let ephemeral_pub: [u8; 32] = sealed[2..34]
        .try_into()
        .map_err(|_| CryptoError::InvalidEnvelope("invalid ephemeral public key slice"))?;
    let nonce: [u8; XCHACHA20_NONCE_LEN] = sealed[34..INBOX_HEADER_LEN]
        .try_into()
        .map_err(|_| CryptoError::InvalidEnvelope("invalid nonce slice"))?;
    let ciphertext = &sealed[INBOX_HEADER_LEN..];

    let shared = keyring.capture_inbox().diffie_hellman(&ephemeral_pub)?;
    let seal_key = derive_inbox_seal_key(
        &shared,
        &ephemeral_pub,
        keyring.inbox_public_key().as_bytes(),
        keyring.vault_id(),
    )?;
    let aad = AadContext::v1(keyring.vault_id(), ObjectKind::InboxSealed, object_id, 0);
    open_xchacha20(&seal_key, &nonce, &aad, ciphertext)
}

fn derive_inbox_seal_key(
    shared_secret: &[u8; 32],
    ephemeral_pub: &[u8; 32],
    recipient_pub: &[u8; 32],
    vault_id: VaultId,
) -> Result<SymmetricKey, CryptoError> {
    let hkdf = Hkdf::<Sha256>::new(Some(VAULT_HKDF_SALT), shared_secret);
    let mut info = Vec::with_capacity(INFO_INBOX_SEAL.len() + 32 * 3);
    info.extend_from_slice(INFO_INBOX_SEAL);
    info.extend_from_slice(ephemeral_pub);
    info.extend_from_slice(recipient_pub);
    info.extend_from_slice(vault_id.as_bytes());

    let mut key = [0u8; 32];
    hkdf.expand(&info, &mut key)
        .map_err(|_| CryptoError::KeyDerivation)?;
    Ok(SymmetricKey::from_bytes(key))
}
