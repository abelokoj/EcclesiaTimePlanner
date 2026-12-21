//! XChaCha20-Poly1305 authenticated encryption with mandatory versioned CBOR AAD.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use ciborium::Value;

use crate::error::CryptoError;
use crate::identity::{SymmetricKey, VaultId};

/// Nonce length in bytes for XChaCha20-Poly1305 (192 bits).
pub const XCHACHA20_NONCE_LEN: usize = 24;

/// Poly1305 authentication tag length in bytes (128 bits).
pub const POLY1305_TAG_LEN: usize = 16;

/// Current ECSP wire protocol and AAD schema version (`1`).
pub const ECSP_PROTOCOL_VERSION: u16 = 1;

/// Domain classification tag bound into every ciphertext's versioned CBOR AAD.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ObjectKind {
    /// Ed25519-signed device Merkle head manifest.
    Head = 1,
    /// Encrypted CRDT incremental delta pack.
    DeltaPack = 2,
    /// Encrypted CRDT compacted snapshot.
    Snapshot = 3,
    /// Content-addressed encrypted attachment or audio chunk.
    BlobChunk = 4,
    /// Ed25519-signed permanent deletion proof.
    Tombstone = 5,
    /// Write-only X25519 sealed capture inbox item.
    InboxSealed = 6,
    /// Ed25519-signed fast-lane live timer and alarm clock state.
    ClockFastLane = 7,
    /// Local SQLCipher database metadata or envelope.
    LocalDb = 8,
    /// Local encrypted attachment or audio cache blob.
    LocalBlob = 9,
    /// Sealed remote credential, passcode wrap, or token.
    Credential = 10,
    /// Portable offline encrypted `.ectimebak` archive.
    BackupArchive = 11,
}

impl ObjectKind {
    /// Returns the stable wire discriminant byte for this object kind.
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Returns `true` when ECSP v1 mandates an Ed25519 signature over this object kind.
    #[must_use]
    pub const fn requires_signature(self) -> bool {
        matches!(self, Self::Head | Self::ClockFastLane | Self::Tombstone)
    }
}

impl TryFrom<u8> for ObjectKind {
    type Error = CryptoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Head),
            2 => Ok(Self::DeltaPack),
            3 => Ok(Self::Snapshot),
            4 => Ok(Self::BlobChunk),
            5 => Ok(Self::Tombstone),
            6 => Ok(Self::InboxSealed),
            7 => Ok(Self::ClockFastLane),
            8 => Ok(Self::LocalDb),
            9 => Ok(Self::LocalBlob),
            10 => Ok(Self::Credential),
            11 => Ok(Self::BackupArchive),
            _ => Err(CryptoError::InvalidEnvelope("unknown object kind")),
        }
    }
}

/// Mandatory versioned Associated Data context bound to every AEAD ciphertext.
///
/// Serializes deterministically as the 5-element CBOR array
/// `[version, vault_id, kind, object_id, key_epoch]`, preventing ciphertext
/// swapping, splicing, cross-object replay, or cross-vault substitution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AadContext {
    /// Protocol and AAD schema version (`1` for ECSP v1).
    pub version: u16,
    /// Owning vault's 32-byte public identity.
    pub vault_id: VaultId,
    /// Semantic object classification.
    pub kind: ObjectKind,
    /// Content or logical 32-byte object identifier.
    pub object_id: [u8; 32],
    /// Sync key epoch (`0` for non-epoch-rotated objects).
    pub key_epoch: u32,
}

impl AadContext {
    /// Constructs an [`AadContext`] with an explicit version.
    #[must_use]
    pub const fn new(
        version: u16,
        vault_id: VaultId,
        kind: ObjectKind,
        object_id: [u8; 32],
        key_epoch: u32,
    ) -> Self {
        Self {
            version,
            vault_id,
            kind,
            object_id,
            key_epoch,
        }
    }

    /// Constructs an ECSP v1 [`AadContext`] with [`ECSP_PROTOCOL_VERSION`].
    #[must_use]
    pub const fn v1(
        vault_id: VaultId,
        kind: ObjectKind,
        object_id: [u8; 32],
        key_epoch: u32,
    ) -> Self {
        Self::new(ECSP_PROTOCOL_VERSION, vault_id, kind, object_id, key_epoch)
    }

    /// Deterministically encodes this context as canonical CBOR bytes.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::CborEncoding`] if CBOR serialization fails.
    pub fn to_cbor_bytes(&self) -> Result<Vec<u8>, CryptoError> {
        let value = Value::Array(vec![
            Value::Integer(self.version.into()),
            Value::Bytes(self.vault_id.as_bytes().to_vec()),
            Value::Integer(self.kind.as_u8().into()),
            Value::Bytes(self.object_id.to_vec()),
            Value::Integer(self.key_epoch.into()),
        ]);
        let mut out = Vec::with_capacity(80);
        ciborium::into_writer(&value, &mut out)
            .map_err(|err| CryptoError::CborEncoding(err.to_string()))?;
        Ok(out)
    }
}

/// Generates a fresh 24-byte XChaCha20-Poly1305 nonce from the OS CSPRNG.
///
/// # Errors
///
/// Returns [`CryptoError::RngFailure`] if the OS random source fails.
pub fn generate_nonce() -> Result<[u8; XCHACHA20_NONCE_LEN], CryptoError> {
    let mut nonce = [0u8; XCHACHA20_NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|err| CryptoError::RngFailure(err.to_string()))?;
    Ok(nonce)
}

/// Encrypts `plaintext` with XChaCha20-Poly1305 binding `aad` as deterministic CBOR AAD.
///
/// # Errors
///
/// Returns [`CryptoError::CborEncoding`] if AAD serialization fails or
/// [`CryptoError::AeadEncryption`] if encryption fails.
pub fn seal_xchacha20(
    key: &SymmetricKey,
    nonce: &[u8; XCHACHA20_NONCE_LEN],
    aad: &AadContext,
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let aad_bytes = aad.to_cbor_bytes()?;
    let cipher = XChaCha20Poly1305::new(key.as_bytes().into());
    let xnonce = XNonce::from(*nonce);
    cipher
        .encrypt(
            &xnonce,
            Payload {
                msg: plaintext,
                aad: &aad_bytes,
            },
        )
        .map_err(|_| CryptoError::AeadEncryption)
}

/// Decrypts and authenticates `ciphertext` with XChaCha20-Poly1305 and expected CBOR AAD.
///
/// # Errors
///
/// Returns [`CryptoError::CborEncoding`] if AAD serialization fails or
/// [`CryptoError::AeadDecryption`] if authentication fails for any reason.
pub fn open_xchacha20(
    key: &SymmetricKey,
    nonce: &[u8; XCHACHA20_NONCE_LEN],
    aad: &AadContext,
    ciphertext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if ciphertext.len() < POLY1305_TAG_LEN {
        return Err(CryptoError::AeadDecryption);
    }
    let aad_bytes = aad.to_cbor_bytes()?;
    let cipher = XChaCha20Poly1305::new(key.as_bytes().into());
    let xnonce = XNonce::from(*nonce);
    cipher
        .decrypt(
            &xnonce,
            Payload {
                msg: ciphertext,
                aad: &aad_bytes,
            },
        )
        .map_err(|_| CryptoError::AeadDecryption)
}

/// Encrypts `plaintext` with a fresh random 24-byte nonce, returning `nonce || ciphertext_and_tag`.
///
/// # Errors
///
/// Returns [`CryptoError::RngFailure`], [`CryptoError::CborEncoding`], or
/// [`CryptoError::AeadEncryption`].
pub fn encrypt_framed(
    key: &SymmetricKey,
    aad: &AadContext,
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let nonce = generate_nonce()?;
    let ciphertext = seal_xchacha20(key, &nonce, aad, plaintext)?;
    let mut framed = Vec::with_capacity(XCHACHA20_NONCE_LEN + ciphertext.len());
    framed.extend_from_slice(&nonce);
    framed.extend_from_slice(&ciphertext);
    Ok(framed)
}

/// Decrypts a framed payload (`nonce || ciphertext_and_tag`) produced by [`encrypt_framed`].
///
/// # Errors
///
/// Returns [`CryptoError::AeadDecryption`] if the frame is truncated or authentication fails,
/// or [`CryptoError::CborEncoding`] if AAD serialization fails.
pub fn decrypt_framed(
    key: &SymmetricKey,
    aad: &AadContext,
    framed: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    if framed.len() < XCHACHA20_NONCE_LEN + POLY1305_TAG_LEN {
        return Err(CryptoError::AeadDecryption);
    }
    let (nonce_slice, ciphertext) = framed.split_at(XCHACHA20_NONCE_LEN);
    let nonce: [u8; XCHACHA20_NONCE_LEN] = nonce_slice
        .try_into()
        .map_err(|_| CryptoError::AeadDecryption)?;
    open_xchacha20(key, &nonce, aad, ciphertext)
}
