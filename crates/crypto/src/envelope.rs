//! PADME logarithmic length padding and ECSP v1 wire envelope framing.

use std::io::{Cursor, Read};

use crate::ECSP_MAGIC;
use crate::aead::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, POLY1305_TAG_LEN, XCHACHA20_NONCE_LEN,
    generate_nonce, open_xchacha20, seal_xchacha20,
};
use crate::error::CryptoError;
use crate::identity::VaultKeyring;

/// Minimum PADME padded buffer size in bytes (4 KiB floor).
pub const PADME_MIN_LEN: usize = 4096;

/// Fixed cleartext ECSP v1 header size in bytes:
/// `magic (4) + version (2) + kind (1) + key_epoch (4) + nonce (24) = 35`.
pub const ECSP_HEADER_LEN: usize = 35;

/// Fixed Ed25519 signature trailer size in bytes.
pub const ED25519_SIGNATURE_LEN: usize = 64;

/// Hard upper bound (64 MiB) for a single ECSP envelope payload to prevent zip-bomb OOMs.
pub const MAX_ENVELOPE_PAYLOAD_LEN: usize = 64 * 1024 * 1024;

/// Prefix length in bytes for the big-endian `u32` unpadded payload length inside PADME frames.
const PADME_LENGTH_PREFIX_LEN: usize = 4;

/// Default Zstd compression level balancing sync speed and compact pack sizes.
const DEFAULT_ZSTD_LEVEL: i32 = 3;

/// Computes the exact PADME padded bucket size for `unpadded_len`, applying the 4 KiB floor.
///
/// Follows the PURBs PADME specification (Nikitin et al., PoPETs 2019):
/// - `e = floor(log2(L))`
/// - `s = floor(log2(e)) + 1`
/// - `z = e - s`
/// - `m = (1 << z) - 1`
/// - `padded = (L + m) & !m`
///
/// For every `L >= 4096`, `z >= 8`, so every returned bucket size is a multiple of 256.
#[must_use]
pub fn padme_bucket_len(unpadded_len: usize) -> usize {
    let length = unpadded_len.max(PADME_MIN_LEN);
    let e = (usize::BITS - 1) - length.leading_zeros();
    let s = (u32::BITS - e.leading_zeros()).max(1);
    if e <= s {
        return length;
    }
    let z = e - s;
    let mask = (1usize << z) - 1;
    // Saturating add avoids overflow on extreme inputs; caller enforces MAX_ENVELOPE_PAYLOAD_LEN.
    length.saturating_add(mask) & !mask
}

/// Frames `payload` with a 4-byte big-endian length prefix and zero-pads to its PADME bucket.
///
/// # Errors
///
/// Returns [`CryptoError::PayloadTooLarge`] if `payload.len()` exceeds
/// [`MAX_ENVELOPE_PAYLOAD_LEN`].
pub fn pad_padme(payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if payload.len() > MAX_ENVELOPE_PAYLOAD_LEN {
        return Err(CryptoError::PayloadTooLarge {
            size: payload.len(),
            max: MAX_ENVELOPE_PAYLOAD_LEN,
        });
    }
    let payload_len_u32 =
        u32::try_from(payload.len()).map_err(|_| CryptoError::PayloadTooLarge {
            size: payload.len(),
            max: MAX_ENVELOPE_PAYLOAD_LEN,
        })?;
    let framed_len = PADME_LENGTH_PREFIX_LEN + payload.len();
    let target_len = padme_bucket_len(framed_len);

    let mut out = vec![0u8; target_len];
    out[..PADME_LENGTH_PREFIX_LEN].copy_from_slice(&payload_len_u32.to_be_bytes());
    out[PADME_LENGTH_PREFIX_LEN..framed_len].copy_from_slice(payload);
    Ok(out)
}

/// Validates canonical PADME framing and returns the original unpadded payload slice.
///
/// # Errors
///
/// Returns [`CryptoError::InvalidPadding`] if the buffer is below [`PADME_MIN_LEN`],
/// the encoded length exceeds the buffer, the total length does not match the canonical
/// PADME bucket for that payload length, or any trailing pad byte is non-zero.
pub fn unpad_padme(padded: &[u8]) -> Result<&[u8], CryptoError> {
    if padded.len() < PADME_MIN_LEN {
        return Err(CryptoError::InvalidPadding(
            "buffer shorter than 4 KiB floor",
        ));
    }
    let len_bytes: [u8; PADME_LENGTH_PREFIX_LEN] = padded[..PADME_LENGTH_PREFIX_LEN]
        .try_into()
        .map_err(|_| CryptoError::InvalidPadding("missing length prefix"))?;
    let payload_len = u32::from_be_bytes(len_bytes) as usize;
    let framed_len = PADME_LENGTH_PREFIX_LEN
        .checked_add(payload_len)
        .ok_or(CryptoError::InvalidPadding("length prefix overflow"))?;
    if framed_len > padded.len() {
        return Err(CryptoError::InvalidPadding(
            "declared payload length exceeds padded buffer",
        ));
    }
    let expected_len = padme_bucket_len(framed_len);
    if padded.len() != expected_len {
        return Err(CryptoError::InvalidPadding(
            "buffer length does not match canonical padme bucket",
        ));
    }
    if padded[framed_len..].iter().any(|&byte| byte != 0) {
        return Err(CryptoError::InvalidPadding("non-zero padding tail byte"));
    }
    Ok(&padded[PADME_LENGTH_PREFIX_LEN..framed_len])
}

/// ECSP v1 encrypted sync wire envelope.
///
/// Wire layout:
/// `ECSP (4B) | version (u16 BE) | kind (u8) | key_epoch (u32 BE) | nonce (24B)`
/// `| ciphertext_and_tag (Zstd + PADME + XChaCha20-Poly1305 with CBOR AAD)`
/// `| optional signature (64B Ed25519 over BLAKE3(Header || Ciphertext))`
///
/// Signatures are mandatory for [`ObjectKind::Head`], [`ObjectKind::ClockFastLane`],
/// and [`ObjectKind::Tombstone`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EcspEnvelope {
    version: u16,
    kind: ObjectKind,
    key_epoch: u32,
    nonce: [u8; XCHACHA20_NONCE_LEN],
    ciphertext: Vec<u8>,
    signature: Option<[u8; ED25519_SIGNATURE_LEN]>,
}

impl EcspEnvelope {
    /// Seals `plaintext` into an ECSP v1 envelope, signing automatically when `kind` requires it.
    ///
    /// # Errors
    ///
    /// Propagates compression, padding, key derivation, RNG, or AEAD errors.
    pub fn seal(
        keyring: &VaultKeyring,
        kind: ObjectKind,
        object_id: [u8; 32],
        key_epoch: u32,
        plaintext: &[u8],
    ) -> Result<Self, CryptoError> {
        if kind.requires_signature() {
            Self::seal_signed(keyring, kind, object_id, key_epoch, plaintext)
        } else {
            Self::seal_unsigned(keyring, kind, object_id, key_epoch, plaintext)
        }
    }

    /// Seals `plaintext` and attaches a 64-byte Ed25519 signature over `BLAKE3(Header || Ciphertext)`.
    ///
    /// # Errors
    ///
    /// Propagates compression, padding, key derivation, RNG, or AEAD errors.
    pub fn seal_signed(
        keyring: &VaultKeyring,
        kind: ObjectKind,
        object_id: [u8; 32],
        key_epoch: u32,
        plaintext: &[u8],
    ) -> Result<Self, CryptoError> {
        let mut envelope = Self::seal_core(keyring, kind, object_id, key_epoch, plaintext)?;
        let digest = envelope.signing_digest();
        envelope.signature = Some(keyring.identity().sign(&digest));
        Ok(envelope)
    }

    /// Seals `plaintext` without an Ed25519 signature for kinds where signing is optional.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::SignatureRequired`] if `kind` requires a mandatory signature
    /// (`Head`, `ClockFastLane`, or `Tombstone`).
    pub fn seal_unsigned(
        keyring: &VaultKeyring,
        kind: ObjectKind,
        object_id: [u8; 32],
        key_epoch: u32,
        plaintext: &[u8],
    ) -> Result<Self, CryptoError> {
        if kind.requires_signature() {
            return Err(CryptoError::SignatureRequired(kind.as_u8()));
        }
        Self::seal_core(keyring, kind, object_id, key_epoch, plaintext)
    }

    fn seal_core(
        keyring: &VaultKeyring,
        kind: ObjectKind,
        object_id: [u8; 32],
        key_epoch: u32,
        plaintext: &[u8],
    ) -> Result<Self, CryptoError> {
        if plaintext.len() > MAX_ENVELOPE_PAYLOAD_LEN {
            return Err(CryptoError::PayloadTooLarge {
                size: plaintext.len(),
                max: MAX_ENVELOPE_PAYLOAD_LEN,
            });
        }
        let compressed = zstd::bulk::compress(plaintext, DEFAULT_ZSTD_LEVEL)
            .map_err(|err| CryptoError::Compression(err.to_string()))?;
        let padded = pad_padme(&compressed)?;
        let epoch_key = keyring.derive_epoch_key(key_epoch)?;
        let nonce = generate_nonce()?;
        let aad = AadContext::v1(keyring.vault_id(), kind, object_id, key_epoch);
        let ciphertext = seal_xchacha20(&epoch_key, &nonce, &aad, &padded)?;

        Ok(Self {
            version: ECSP_PROTOCOL_VERSION,
            kind,
            key_epoch,
            nonce,
            ciphertext,
            signature: None,
        })
    }

    /// Serializes this envelope into its ECSP v1 wire byte representation.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::SignatureRequired`] if `kind` mandates a signature and
    /// none is present.
    pub fn encode(&self) -> Result<Vec<u8>, CryptoError> {
        if self.kind.requires_signature() && self.signature.is_none() {
            return Err(CryptoError::SignatureRequired(self.kind.as_u8()));
        }
        let sig_len = usize::from(self.signature.is_some()) * ED25519_SIGNATURE_LEN;
        let mut out = Vec::with_capacity(ECSP_HEADER_LEN + self.ciphertext.len() + sig_len);
        out.extend_from_slice(&self.header_bytes());
        out.extend_from_slice(&self.ciphertext);
        if let Some(sig) = &self.signature {
            out.extend_from_slice(sig);
        }
        Ok(out)
    }

    /// Parses an ECSP v1 wire envelope without decrypting its payload.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidEnvelope`] if the magic bytes, version, object kind,
    /// or total frame length are invalid.
    pub fn decode(bytes: &[u8]) -> Result<Self, CryptoError> {
        if bytes.len() < ECSP_HEADER_LEN + POLY1305_TAG_LEN {
            return Err(CryptoError::InvalidEnvelope(
                "envelope shorter than minimum size",
            ));
        }
        if &bytes[..4] != ECSP_MAGIC {
            return Err(CryptoError::InvalidEnvelope("invalid ECSP magic header"));
        }
        let version = u16::from_be_bytes([bytes[4], bytes[5]]);
        if version != ECSP_PROTOCOL_VERSION {
            return Err(CryptoError::InvalidEnvelope(
                "unsupported ECSP protocol version",
            ));
        }
        let kind = ObjectKind::try_from(bytes[6])?;
        let key_epoch = u32::from_be_bytes([bytes[7], bytes[8], bytes[9], bytes[10]]);
        let nonce: [u8; XCHACHA20_NONCE_LEN] = bytes[11..ECSP_HEADER_LEN]
            .try_into()
            .map_err(|_| CryptoError::InvalidEnvelope("invalid nonce slice"))?;

        let rest = &bytes[ECSP_HEADER_LEN..];
        let (ciphertext, signature) = if kind.requires_signature() {
            if rest.len() < POLY1305_TAG_LEN + ED25519_SIGNATURE_LEN {
                return Err(CryptoError::InvalidEnvelope(
                    "signed envelope shorter than tag plus signature",
                ));
            }
            let split = rest.len() - ED25519_SIGNATURE_LEN;
            let sig: [u8; ED25519_SIGNATURE_LEN] = rest[split..]
                .try_into()
                .map_err(|_| CryptoError::InvalidEnvelope("invalid signature slice"))?;
            (rest[..split].to_vec(), Some(sig))
        } else {
            // Every PADME bucket >= 4096 is a multiple of 256, so an unsigned ciphertext has
            // length == 16 (mod 256) whereas an optionally signed one has length == 80 (mod 256).
            let signed_min = PADME_MIN_LEN + POLY1305_TAG_LEN + ED25519_SIGNATURE_LEN;
            if rest.len() >= signed_min
                && (rest.len() - ED25519_SIGNATURE_LEN) % 256 == POLY1305_TAG_LEN
            {
                let split = rest.len() - ED25519_SIGNATURE_LEN;
                let sig: [u8; ED25519_SIGNATURE_LEN] = rest[split..]
                    .try_into()
                    .map_err(|_| CryptoError::InvalidEnvelope("invalid signature slice"))?;
                (rest[..split].to_vec(), Some(sig))
            } else {
                (rest.to_vec(), None)
            }
        };

        Ok(Self {
            version,
            kind,
            key_epoch,
            nonce,
            ciphertext,
            signature,
        })
    }

    /// Verifies signature (if mandatory or present), decrypts AEAD + CBOR AAD, unpads PADME,
    /// and decompresses Zstd payload.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::SignatureRequired`] if a mandatory signature is absent,
    /// [`CryptoError::InvalidSignature`] if Ed25519 verification fails,
    /// [`CryptoError::AeadDecryption`] if Poly1305 authentication fails,
    /// [`CryptoError::InvalidPadding`] if PADME validation fails, or
    /// [`CryptoError::Compression`] / [`CryptoError::PayloadTooLarge`] on decompression failure.
    pub fn open_verified(
        &self,
        keyring: &VaultKeyring,
        object_id: [u8; 32],
    ) -> Result<Vec<u8>, CryptoError> {
        if self.version != ECSP_PROTOCOL_VERSION {
            return Err(CryptoError::InvalidEnvelope(
                "unsupported ECSP protocol version",
            ));
        }

        // Verify-then-decrypt whenever a signature is mandatory or present.
        match &self.signature {
            Some(sig) => {
                let digest = self.signing_digest();
                keyring.vault_id().verify_signature(&digest, sig)?;
            }
            None if self.kind.requires_signature() => {
                return Err(CryptoError::SignatureRequired(self.kind.as_u8()));
            }
            None => {}
        }

        let epoch_key = keyring.derive_epoch_key(self.key_epoch)?;
        let aad = AadContext::v1(keyring.vault_id(), self.kind, object_id, self.key_epoch);
        let padded = open_xchacha20(&epoch_key, &self.nonce, &aad, &self.ciphertext)?;
        let compressed = unpad_padme(&padded)?;
        decompress_bounded(compressed, MAX_ENVELOPE_PAYLOAD_LEN)
    }

    /// Verifies that the envelope matches `expected_kind`, then opens and verifies it.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidEnvelope`] if `self.kind() != expected_kind`, plus any
    /// error from [`Self::open_verified`].
    pub fn open_verified_as(
        &self,
        keyring: &VaultKeyring,
        expected_kind: ObjectKind,
        object_id: [u8; 32],
    ) -> Result<Vec<u8>, CryptoError> {
        if self.kind != expected_kind {
            return Err(CryptoError::InvalidEnvelope("unexpected object kind"));
        }
        self.open_verified(keyring, object_id)
    }

    /// Returns the 35-byte cleartext ECSP v1 header bytes.
    #[must_use]
    pub fn header_bytes(&self) -> [u8; ECSP_HEADER_LEN] {
        let mut header = [0u8; ECSP_HEADER_LEN];
        header[..4].copy_from_slice(ECSP_MAGIC);
        header[4..6].copy_from_slice(&self.version.to_be_bytes());
        header[6] = self.kind.as_u8();
        header[7..11].copy_from_slice(&self.key_epoch.to_be_bytes());
        header[11..ECSP_HEADER_LEN].copy_from_slice(&self.nonce);
        header
    }

    /// Computes `BLAKE3(Header || Ciphertext)` used as the Ed25519 signing digest.
    #[must_use]
    pub fn signing_digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.header_bytes());
        hasher.update(&self.ciphertext);
        *hasher.finalize().as_bytes()
    }

    /// Returns the ECSP wire protocol version.
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// Returns the envelope's object classification.
    #[must_use]
    pub const fn kind(&self) -> ObjectKind {
        self.kind
    }

    /// Returns the sync key epoch used to encrypt this envelope.
    #[must_use]
    pub const fn key_epoch(&self) -> u32 {
        self.key_epoch
    }

    /// Returns the 24-byte XChaCha20-Poly1305 nonce.
    #[must_use]
    pub const fn nonce(&self) -> &[u8; XCHACHA20_NONCE_LEN] {
        &self.nonce
    }

    /// Returns the encrypted ciphertext + Poly1305 authentication tag.
    #[must_use]
    pub fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }

    /// Returns the optional 64-byte Ed25519 signature.
    #[must_use]
    pub const fn signature(&self) -> Option<&[u8; ED25519_SIGNATURE_LEN]> {
        self.signature.as_ref()
    }
}

fn decompress_bounded(compressed: &[u8], max_len: usize) -> Result<Vec<u8>, CryptoError> {
    let decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed))
        .map_err(|err| CryptoError::Compression(err.to_string()))?;
    let mut limited = decoder.take((max_len as u64).saturating_add(1));
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|err| CryptoError::Compression(err.to_string()))?;
    if out.len() > max_len {
        return Err(CryptoError::PayloadTooLarge {
            size: out.len(),
            max: max_len,
        });
    }
    Ok(out)
}
