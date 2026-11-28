//! Argon2id passcode key wrapping and no-link QR pairing payload codec (`ECQR1-`).

use argon2::{Algorithm, Argon2, Params, Version};
use ciborium::Value;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::aead::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, XCHACHA20_NONCE_LEN, generate_nonce,
    open_xchacha20, seal_xchacha20,
};
use crate::error::CryptoError;
use crate::identity::{SecretBytes, SymmetricKey, VaultId};

/// Salt length in bytes for Argon2id passcode wrapping (256 bits).
pub const PASSCODE_SALT_LEN: usize = 32;

/// Fixed non-URL prefix for offline device-pairing QR payloads.
pub const PAIRING_QR_PREFIX: &str = "ECQR1-";

/// Minimum allowed entropy byte length for no-link QR pairing codes (128 bits).
const MIN_PAIRING_ENTROPY_LEN: usize = 16;

/// Maximum allowed entropy byte length for no-link QR pairing codes (512 bits).
const MAX_PAIRING_ENTROPY_LEN: usize = 64;

/// Hard upper memory limit (1 GiB in KiB) enforced when unwrapping untrusted headers.
const MAX_ARGON2_MEMORY_KIB: u32 = 1_048_576;

/// Hard lower memory floor (1 MiB in KiB) enforced when unwrapping headers.
const MIN_ARGON2_MEMORY_KIB: u32 = 1_024;

/// Maximum allowed Argon2id time cost when unwrapping untrusted headers.
const MAX_ARGON2_TIME_COST: u32 = 32;

/// Maximum allowed Argon2id parallelism when unwrapping untrusted headers.
const MAX_ARGON2_PARALLELISM: u32 = 16;

/// Argon2id cost profile for passcode key wrapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Argon2Profile {
    /// Production OWASP/Ecclesia profile: `m = 65536 KiB (64 MiB), t = 3, p = 4`.
    Production,
    /// Fast profile (`m = 1024 KiB, t = 1, p = 1`) reserved for interactive tests.
    InteractiveTest,
}

impl Argon2Profile {
    /// Returns `(m_cost_kib, t_cost, p_cost)` for this Argon2id profile.
    #[must_use]
    pub const fn params_tuple(self) -> (u32, u32, u32) {
        match self {
            Self::Production => (65_536, 3, 4),
            Self::InteractiveTest => (1_024, 1, 1),
        }
    }

    /// Returns the stable numeric profile discriminant (`1 = Production`, `2 = InteractiveTest`).
    #[must_use]
    pub const fn id(self) -> u8 {
        match self {
            Self::Production => 1,
            Self::InteractiveTest => 2,
        }
    }
}

impl TryFrom<u8> for Argon2Profile {
    type Error = CryptoError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::Production),
            2 => Ok(Self::InteractiveTest),
            _ => Err(CryptoError::PasswordKdf(format!(
                "unknown argon2 profile id {value}"
            ))),
        }
    }
}

/// Passcode-wrapped secret bundle suitable for storage in `vault.header.json`.
///
/// Contains only public Argon2id parameters, random salt, nonce, and authenticated ciphertext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedSecret {
    version: u16,
    profile_id: u8,
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
    salt: [u8; PASSCODE_SALT_LEN],
    nonce: [u8; XCHACHA20_NONCE_LEN],
    ciphertext: Vec<u8>,
}

impl WrappedSecret {
    /// Returns the wire/schema version of this wrapped secret.
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// Returns the recorded Argon2id profile identifier.
    #[must_use]
    pub const fn profile_id(&self) -> u8 {
        self.profile_id
    }

    /// Returns `(m_cost_kib, t_cost, p_cost)` stored in the wrap header.
    #[must_use]
    pub const fn kdf_params(&self) -> (u32, u32, u32) {
        (self.m_cost_kib, self.t_cost, self.p_cost)
    }

    /// Returns the 32-byte Argon2id salt.
    #[must_use]
    pub const fn salt(&self) -> &[u8; PASSCODE_SALT_LEN] {
        &self.salt
    }

    /// Returns the 24-byte XChaCha20-Poly1305 nonce.
    #[must_use]
    pub const fn nonce(&self) -> &[u8; XCHACHA20_NONCE_LEN] {
        &self.nonce
    }

    /// Returns the authenticated ciphertext bytes.
    #[must_use]
    pub fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }

    /// Serializes this wrapped secret into CBOR bytes.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::CborEncoding`] if serialization fails.
    pub fn to_cbor_bytes(&self) -> Result<Vec<u8>, CryptoError> {
        let mut out = Vec::new();
        ciborium::into_writer(self, &mut out)
            .map_err(|err| CryptoError::CborEncoding(err.to_string()))?;
        Ok(out)
    }

    /// Deserializes a [`WrappedSecret`] from CBOR bytes.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::CborEncoding`] if deserialization fails.
    pub fn from_cbor_bytes(bytes: &[u8]) -> Result<Self, CryptoError> {
        ciborium::from_reader(bytes).map_err(|err| CryptoError::CborEncoding(err.to_string()))
    }
}

/// Wraps `secret` under `passcode` using Argon2id, a random 32-byte salt, and XChaCha20-Poly1305 + AAD.
///
/// The Argon2id cost parameters, profile identifier, and salt are cryptographically bound into
/// the CBOR AAD object identifier so header tampering is rejected during unwrap.
///
/// # Errors
///
/// Returns [`CryptoError::RngFailure`], [`CryptoError::PasswordKdf`],
/// [`CryptoError::CborEncoding`], or [`CryptoError::AeadEncryption`].
pub fn wrap_secret_with_passcode(
    passcode: &[u8],
    secret: &[u8],
    vault_id: VaultId,
    profile: Argon2Profile,
) -> Result<WrappedSecret, CryptoError> {
    let (m_cost_kib, t_cost, p_cost) = profile.params_tuple();
    let mut salt = [0u8; PASSCODE_SALT_LEN];
    getrandom::fill(&mut salt).map_err(|err| CryptoError::RngFailure(err.to_string()))?;

    let kek = derive_argon2_key(passcode, &salt, m_cost_kib, t_cost, p_cost)?;
    let nonce = generate_nonce()?;
    let aad = passcode_wrap_aad(vault_id, profile.id(), m_cost_kib, t_cost, p_cost, &salt)?;
    let ciphertext = seal_xchacha20(&kek, &nonce, &aad, secret)?;

    Ok(WrappedSecret {
        version: ECSP_PROTOCOL_VERSION,
        profile_id: profile.id(),
        m_cost_kib,
        t_cost,
        p_cost,
        salt,
        nonce,
        ciphertext,
    })
}

/// Unwraps a [`WrappedSecret`] using `passcode` and verifies Argon2id parameter binding via AAD.
///
/// # Errors
///
/// Returns [`CryptoError::InvalidEnvelope`] if the version is unsupported,
/// [`CryptoError::PasswordKdf`] if the stored KDF parameters are outside safe bounds, or
/// [`CryptoError::AeadDecryption`] if the passcode is wrong or header/ciphertext was tampered.
pub fn unwrap_secret_with_passcode(
    passcode: &[u8],
    wrapped: &WrappedSecret,
    vault_id: VaultId,
) -> Result<SecretBytes, CryptoError> {
    if wrapped.version != ECSP_PROTOCOL_VERSION {
        return Err(CryptoError::InvalidEnvelope(
            "unsupported wrapped secret version",
        ));
    }
    let _profile = Argon2Profile::try_from(wrapped.profile_id)?;
    validate_argon2_bounds(wrapped.m_cost_kib, wrapped.t_cost, wrapped.p_cost)?;

    let kek = derive_argon2_key(
        passcode,
        &wrapped.salt,
        wrapped.m_cost_kib,
        wrapped.t_cost,
        wrapped.p_cost,
    )?;
    let aad = passcode_wrap_aad(
        vault_id,
        wrapped.profile_id,
        wrapped.m_cost_kib,
        wrapped.t_cost,
        wrapped.p_cost,
        &wrapped.salt,
    )?;
    let plaintext = open_xchacha20(&kek, &wrapped.nonce, &aad, &wrapped.ciphertext)?;
    Ok(SecretBytes::from_vec(plaintext))
}

fn validate_argon2_bounds(m_cost_kib: u32, t_cost: u32, p_cost: u32) -> Result<(), CryptoError> {
    if !(MIN_ARGON2_MEMORY_KIB..=MAX_ARGON2_MEMORY_KIB).contains(&m_cost_kib) {
        return Err(CryptoError::PasswordKdf(
            "argon2 memory cost outside safe bounds".to_owned(),
        ));
    }
    if !(1..=MAX_ARGON2_TIME_COST).contains(&t_cost) {
        return Err(CryptoError::PasswordKdf(
            "argon2 time cost outside safe bounds".to_owned(),
        ));
    }
    if !(1..=MAX_ARGON2_PARALLELISM).contains(&p_cost) {
        return Err(CryptoError::PasswordKdf(
            "argon2 parallelism outside safe bounds".to_owned(),
        ));
    }
    Ok(())
}

fn derive_argon2_key(
    passcode: &[u8],
    salt: &[u8; PASSCODE_SALT_LEN],
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<SymmetricKey, CryptoError> {
    let params = Params::new(m_cost_kib, t_cost, p_cost, Some(32))
        .map_err(|err| CryptoError::PasswordKdf(err.to_string()))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(passcode, salt, &mut *key)
        .map_err(|err| CryptoError::PasswordKdf(err.to_string()))?;
    Ok(SymmetricKey::from_bytes(*key))
}

fn passcode_wrap_aad(
    vault_id: VaultId,
    profile_id: u8,
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
    salt: &[u8; PASSCODE_SALT_LEN],
) -> Result<AadContext, CryptoError> {
    let descriptor = Value::Array(vec![
        Value::Text("ecclesia-tp-passcode-wrap-v1".to_owned()),
        Value::Integer(profile_id.into()),
        Value::Integer(m_cost_kib.into()),
        Value::Integer(t_cost.into()),
        Value::Integer(p_cost.into()),
        Value::Bytes(salt.to_vec()),
    ]);
    let mut encoded = Vec::with_capacity(96);
    ciborium::into_writer(&descriptor, &mut encoded)
        .map_err(|err| CryptoError::CborEncoding(err.to_string()))?;
    let object_id = *blake3::hash(&encoded).as_bytes();
    Ok(AadContext::v1(
        vault_id,
        ObjectKind::Credential,
        object_id,
        0,
    ))
}

/// Encodes raw pairing entropy into a strictly non-URL QR payload (`ECQR1-<hex_entropy>`).
///
/// # Errors
///
/// Returns [`CryptoError::InvalidPairingCode`] if `entropy.len()` is outside `16..=64` bytes.
pub fn encode_pairing_qr(entropy: &[u8]) -> Result<String, CryptoError> {
    if !(MIN_PAIRING_ENTROPY_LEN..=MAX_PAIRING_ENTROPY_LEN).contains(&entropy.len()) {
        return Err(CryptoError::InvalidPairingCode(
            "entropy length must be between 16 and 64 bytes",
        ));
    }
    Ok(format!("{PAIRING_QR_PREFIX}{}", hex::encode(entropy)))
}

/// Validates that `code` is a well-formed, non-URL `ECQR1-<hex_entropy>` pairing payload.
///
/// Rejects HTTP/HTTPS/custom-scheme URLs, slashes, query strings, fragments, and whitespace.
///
/// # Errors
///
/// Returns [`CryptoError::InvalidPairingCode`] if `code` fails any format or safety check.
pub fn validate_pairing_qr(code: &str) -> Result<(), CryptoError> {
    let _hex_part = extract_pairing_hex(code)?;
    Ok(())
}

/// Validates and decodes a no-link QR pairing payload (`ECQR1-<hex_entropy>`) into zeroizing bytes.
///
/// # Errors
///
/// Returns [`CryptoError::InvalidPairingCode`] if `code` contains a URL, has an invalid
/// prefix or hex encoding, or decodes to fewer than 16 or more than 64 bytes.
pub fn decode_pairing_qr(code: &str) -> Result<SecretBytes, CryptoError> {
    let hex_part = extract_pairing_hex(code)?;
    let decoded = hex::decode(hex_part)
        .map_err(|_| CryptoError::InvalidPairingCode("invalid hexadecimal entropy"))?;
    Ok(SecretBytes::from_vec(decoded))
}

fn extract_pairing_hex(code: &str) -> Result<&str, CryptoError> {
    if code.contains("://")
        || code.contains('/')
        || code.contains('\\')
        || code.contains('?')
        || code.contains('#')
        || code.contains('@')
        || code.contains(':')
        || code.chars().any(char::is_whitespace)
    {
        return Err(CryptoError::InvalidPairingCode(
            "urls, schemes, delimiters, and whitespace are forbidden",
        ));
    }
    let Some(hex_part) = code.strip_prefix(PAIRING_QR_PREFIX) else {
        return Err(CryptoError::InvalidPairingCode("missing ECQR1- prefix"));
    };
    if hex_part.is_empty() || !hex_part.len().is_multiple_of(2) {
        return Err(CryptoError::InvalidPairingCode(
            "hex entropy must have non-empty even length",
        ));
    }
    if !hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CryptoError::InvalidPairingCode(
            "payload must contain only ascii hex digits",
        ));
    }
    let byte_len = hex_part.len() / 2;
    if !(MIN_PAIRING_ENTROPY_LEN..=MAX_PAIRING_ENTROPY_LEN).contains(&byte_len) {
        return Err(CryptoError::InvalidPairingCode(
            "decoded entropy length must be between 16 and 64 bytes",
        ));
    }
    Ok(hex_part)
}
