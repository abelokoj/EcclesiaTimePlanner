//! BIP-39 self-custody identity and HKDF-SHA256 domain-separated vault keyring.

use core::fmt;

use bip39::{Language, Mnemonic};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use secrecy::{ExposeSecret, SecretBox};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use x25519_dalek::{PublicKey as X25519PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::VAULT_HKDF_SALT;
use crate::error::CryptoError;

/// Length in bytes of all symmetric keys, Ed25519 seeds, X25519 keys, and vault identifiers.
const KEY_LEN: usize = 32;

/// HKDF info string for the Ed25519 vault identity keypair.
const INFO_IDENTITY: &[u8] = b"ecclesia-tp-identity-ed25519-v1";
/// HKDF info string for the master sync key (`K_sync`).
const INFO_SYNC_MASTER: &[u8] = b"ecclesia-tp-sync-master-v1";
/// HKDF info prefix for per-epoch sync keys (`K_epoch`).
const INFO_SYNC_EPOCH_PREFIX: &[u8] = b"ecclesia-tp-sync-epoch-v1";
/// HKDF info string for the SQLCipher 4 database key (`K_db`).
const INFO_LOCAL_DB: &[u8] = b"ecclesia-tp-local-db-v1";
/// HKDF info string for the local attachment/cache seal key (`K_local`).
const INFO_LOCAL_SEAL: &[u8] = b"ecclesia-tp-local-seal-v1";
/// HKDF info string for the write-only X25519 capture inbox keypair.
const INFO_CAPTURE_INBOX: &[u8] = b"ecclesia-tp-capture-inbox-x25519-v1";
/// HKDF info string for the HMAC-SHA256 remote path PRF and keyed BLAKE3 chunk ID key.
const INFO_REMOTE_PATH_PRF: &[u8] = b"ecclesia-tp-remote-path-prf-v1";
/// HKDF info string for sealing OAuth/PAT/CalDAV credentials at rest.
const INFO_CRED_SEAL: &[u8] = b"ecclesia-tp-cred-seal-v1";
/// HKDF info string for optional LAN P2P encrypted sync authentication.
const INFO_LAN_PSK: &[u8] = b"ecclesia-tp-lan-psk-v1";
/// HKDF info string for offline `.ectimebak` encrypted backup archives.
const INFO_BACKUP: &[u8] = b"ecclesia-tp-backup-v1";

type HmacSha256 = Hmac<Sha256>;

/// Supported BIP-39 mnemonic lengths for vault root entropy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordCount {
    /// 12-word recovery phrase backed by 128 bits of OS CSPRNG entropy.
    Words12,
    /// 24-word recovery phrase backed by 256 bits of OS CSPRNG entropy (recommended).
    Words24,
}

impl WordCount {
    /// Returns the number of entropy bytes corresponding to this word count.
    #[must_use]
    pub const fn entropy_len(self) -> usize {
        match self {
            Self::Words12 => 16,
            Self::Words24 => 32,
        }
    }

    /// Returns the number of English BIP-39 words (`12` or `24`).
    #[must_use]
    pub const fn word_count(self) -> usize {
        match self {
            Self::Words12 => 12,
            Self::Words24 => 24,
        }
    }
}

/// Variable-length secret byte buffer that redacts `Debug` output and zeroizes memory on drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SecretBytes(Zeroizing<Vec<u8>>);

impl SecretBytes {
    /// Wraps an owned byte vector so it is wiped when dropped.
    #[must_use]
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// Exposes the underlying secret byte slice.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }

    /// Returns the byte length of the secret buffer.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if the secret buffer contains zero bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SecretBytes").field(&"<redacted>").finish()
    }
}

/// Validated BIP-39 English recovery mnemonic stored in zeroizing memory.
pub struct RecoveryMnemonic {
    phrase: SecretBox<str>,
    word_count: WordCount,
}

impl ZeroizeOnDrop for RecoveryMnemonic {}

impl fmt::Debug for RecoveryMnemonic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoveryMnemonic")
            .field("word_count", &self.word_count)
            .field("phrase", &"<redacted>")
            .finish()
    }
}

impl RecoveryMnemonic {
    /// Generates a new offline BIP-39 English recovery phrase using the OS CSPRNG.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::RngFailure`] if the OS random source fails, or
    /// [`CryptoError::InvalidMnemonic`] if entropy encoding fails.
    pub fn generate(word_count: WordCount) -> Result<Self, CryptoError> {
        let mut entropy = Zeroizing::new(vec![0u8; word_count.entropy_len()]);
        getrandom::fill(&mut entropy).map_err(|err| CryptoError::RngFailure(err.to_string()))?;

        let mnemonic = Mnemonic::from_entropy_in(Language::English, &entropy)
            .map_err(|err| CryptoError::InvalidMnemonic(err.to_string()))?;
        let phrase = Zeroizing::new(mnemonic.to_string());
        Ok(Self {
            phrase: SecretBox::from(phrase.as_str().to_owned().into_boxed_str()),
            word_count,
        })
    }

    /// Parses and validates a 12- or 24-word English BIP-39 recovery phrase.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidMnemonic`] if any word is unknown, the checksum
    /// does not verify, or the word count is neither 12 nor 24.
    pub fn parse(phrase: &str) -> Result<Self, CryptoError> {
        let mnemonic = Mnemonic::parse_in(Language::English, phrase)
            .map_err(|err| CryptoError::InvalidMnemonic(err.to_string()))?;
        let word_count = match mnemonic.word_count() {
            12 => WordCount::Words12,
            24 => WordCount::Words24,
            other => {
                return Err(CryptoError::InvalidMnemonic(format!(
                    "unsupported word count {other}; expected 12 or 24"
                )));
            }
        };
        let normalized = Zeroizing::new(mnemonic.to_string());
        Ok(Self {
            phrase: SecretBox::from(normalized.as_str().to_owned().into_boxed_str()),
            word_count,
        })
    }

    /// Returns the validated word count (`Words12` or `Words24`).
    #[must_use]
    pub const fn word_count(&self) -> WordCount {
        self.word_count
    }

    /// Exposes the normalized recovery phrase string.
    ///
    /// Callers must never log, persist in plaintext, or copy this string into
    /// unzeroized long-lived buffers.
    #[must_use]
    pub fn phrase(&self) -> &str {
        self.phrase.expose_secret()
    }

    /// Derives the 64-byte BIP-39 PBKDF2-HMAC-SHA512 seed with an optional 25th passphrase.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidMnemonic`] if internal re-parsing fails.
    pub fn to_seed(&self, passphrase: Option<&str>) -> Result<Zeroizing<[u8; 64]>, CryptoError> {
        let mnemonic = Mnemonic::parse_in_normalized(Language::English, self.phrase())
            .map_err(|err| CryptoError::InvalidMnemonic(err.to_string()))?;
        let seed = mnemonic.to_seed(passphrase.unwrap_or(""));
        Ok(Zeroizing::new(seed))
    }
}

/// Public 32-byte vault identifier equal to the compressed Ed25519 verifying key bytes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct VaultId([u8; KEY_LEN]);

impl VaultId {
    /// Constructs a [`VaultId`] from raw 32-byte Ed25519 verifying key bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the raw 32-byte verifying key representation.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// Encodes the vault identifier as a 64-character lowercase hexadecimal string.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Parses a 64-character hexadecimal string into a [`VaultId`].
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidPublicKey`] if the hex string is malformed or not 32 bytes.
    pub fn from_hex(encoded: &str) -> Result<Self, CryptoError> {
        let mut bytes = [0u8; KEY_LEN];
        hex::decode_to_slice(encoded, &mut bytes).map_err(|_| CryptoError::InvalidPublicKey)?;
        Ok(Self(bytes))
    }

    /// Strictly verifies an Ed25519 signature against this vault's identity public key.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidPublicKey`] if the vault ID is not a valid Edwards point,
    /// or [`CryptoError::InvalidSignature`] if signature verification fails.
    pub fn verify_signature(
        &self,
        message: &[u8],
        signature: &[u8; 64],
    ) -> Result<(), CryptoError> {
        let verifying_key =
            VerifyingKey::from_bytes(&self.0).map_err(|_| CryptoError::InvalidPublicKey)?;
        let sig = Signature::from_bytes(signature);
        verifying_key
            .verify_strict(message, &sig)
            .map_err(|_| CryptoError::InvalidSignature)
    }
}

impl fmt::Display for VaultId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for VaultId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VaultId").field(&self.to_hex()).finish()
    }
}

/// 32-byte symmetric key stored in zeroizing memory with redacted `Debug` formatting.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SymmetricKey(Zeroizing<[u8; KEY_LEN]>);

impl SymmetricKey {
    /// Wraps 32 bytes of key material in a zeroizing container.
    #[must_use]
    pub fn from_bytes(mut bytes: [u8; KEY_LEN]) -> Self {
        let key = Zeroizing::new(bytes);
        bytes.zeroize();
        Self(key)
    }

    /// Generates a fresh 32-byte symmetric key using the OS CSPRNG.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::RngFailure`] if the OS random source fails.
    pub fn random() -> Result<Self, CryptoError> {
        let mut bytes = Zeroizing::new([0u8; KEY_LEN]);
        getrandom::fill(&mut *bytes).map_err(|err| CryptoError::RngFailure(err.to_string()))?;
        Ok(Self(bytes))
    }

    /// Exposes the raw 32-byte key material.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl fmt::Debug for SymmetricKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SymmetricKey").field(&"<redacted>").finish()
    }
}

/// Public 32-byte X25519 key for the write-only sealed capture inbox.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InboxPublicKey([u8; KEY_LEN]);

impl InboxPublicKey {
    /// Constructs an [`InboxPublicKey`] from raw 32-byte Montgomery coordinates.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    /// Returns the raw 32-byte public key.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// Encodes the public key as a 64-character lowercase hexadecimal string.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    /// Parses a 64-character hexadecimal string into an [`InboxPublicKey`].
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidPublicKey`] if the hex string is malformed or not 32 bytes.
    pub fn from_hex(encoded: &str) -> Result<Self, CryptoError> {
        let mut bytes = [0u8; KEY_LEN];
        hex::decode_to_slice(encoded, &mut bytes).map_err(|_| CryptoError::InvalidPublicKey)?;
        Ok(Self(bytes))
    }
}

impl fmt::Display for InboxPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for InboxPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("InboxPublicKey")
            .field(&self.to_hex())
            .finish()
    }
}

/// X25519 static keypair for decrypting items sealed to the write-only capture inbox.
pub struct InboxKeypair {
    secret: StaticSecret,
    public: InboxPublicKey,
}

impl ZeroizeOnDrop for InboxKeypair {}

impl InboxKeypair {
    fn from_seed(mut seed: [u8; KEY_LEN]) -> Self {
        let secret = StaticSecret::from(seed);
        seed.zeroize();
        let public = InboxPublicKey(X25519PublicKey::from(&secret).to_bytes());
        Self { secret, public }
    }

    /// Returns the public X25519 key safe to expose to locked quick-capture surfaces.
    #[must_use]
    pub const fn public_key(&self) -> InboxPublicKey {
        self.public
    }

    /// Computes a contributory X25519 Diffie-Hellman shared secret with an ephemeral peer key.
    pub(crate) fn diffie_hellman(
        &self,
        peer_public: &[u8; KEY_LEN],
    ) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
        let peer = X25519PublicKey::from(*peer_public);
        let shared = self.secret.diffie_hellman(&peer);
        if !shared.was_contributory() {
            return Err(CryptoError::InvalidPublicKey);
        }
        Ok(Zeroizing::new(shared.to_bytes()))
    }
}

impl fmt::Debug for InboxKeypair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InboxKeypair")
            .field("public", &self.public)
            .field("secret", &"<redacted>")
            .finish()
    }
}

/// Ed25519 vault identity keypair used to sign ECSP heads, clock fast-lane snapshots, and tombstones.
pub struct IdentityKeypair {
    signing_key: SigningKey,
    vault_id: VaultId,
}

impl ZeroizeOnDrop for IdentityKeypair {}

impl IdentityKeypair {
    fn from_seed(mut seed: [u8; KEY_LEN]) -> Self {
        let signing_key = SigningKey::from_bytes(&seed);
        seed.zeroize();
        let vault_id = VaultId(signing_key.verifying_key().to_bytes());
        Self {
            signing_key,
            vault_id,
        }
    }

    /// Returns the vault's public identifier (Ed25519 verifying key bytes).
    #[must_use]
    pub const fn vault_id(&self) -> VaultId {
        self.vault_id
    }

    /// Signs `message` deterministically with Ed25519 and returns the 64-byte signature.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing_key.sign(message).to_bytes()
    }

    /// Strictly verifies a 64-byte Ed25519 signature over `message`.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidSignature`] if verification fails.
    pub fn verify(&self, message: &[u8], signature: &[u8; 64]) -> Result<(), CryptoError> {
        self.vault_id.verify_signature(message, signature)
    }
}

impl fmt::Debug for IdentityKeypair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdentityKeypair")
            .field("vault_id", &self.vault_id)
            .field("signing_key", &"<redacted>")
            .finish()
    }
}

/// Complete domain-separated keyring for an unlocked Ecclesia Time Planner vault.
///
/// All nine keys are derived via HKDF-SHA256 using [`VAULT_HKDF_SALT`] and distinct
/// info strings so no key material is shared across subsystems or sibling apps.
pub struct VaultKeyring {
    identity: IdentityKeypair,
    sync_master: SymmetricKey,
    local_db: SymmetricKey,
    local_seal: SymmetricKey,
    capture_inbox: InboxKeypair,
    remote_path_prf: SymmetricKey,
    cred_seal: SymmetricKey,
    lan_psk: SymmetricKey,
    backup: SymmetricKey,
}

impl ZeroizeOnDrop for VaultKeyring {}

impl fmt::Debug for VaultKeyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultKeyring")
            .field("vault_id", &self.identity.vault_id())
            .field("inbox_public_key", &self.capture_inbox.public_key())
            .field("keys", &"<redacted>")
            .finish()
    }
}

impl VaultKeyring {
    /// Derives the complete 9-key vault hierarchy from a BIP-39 recovery phrase and optional 25th passphrase.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::InvalidMnemonic`] if seed derivation fails, or
    /// [`CryptoError::KeyDerivation`] if HKDF expansion fails.
    pub fn from_mnemonic(
        mnemonic: &RecoveryMnemonic,
        passphrase: Option<&str>,
    ) -> Result<Self, CryptoError> {
        let seed = mnemonic.to_seed(passphrase)?;
        Self::from_seed(&seed)
    }

    /// Derives the complete 9-key vault hierarchy directly from a 64-byte BIP-39 seed.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::KeyDerivation`] if HKDF expansion fails.
    pub fn from_seed(seed: &[u8; 64]) -> Result<Self, CryptoError> {
        let hkdf = Hkdf::<Sha256>::new(Some(VAULT_HKDF_SALT), seed);

        let identity = IdentityKeypair::from_seed(expand_32(&hkdf, INFO_IDENTITY)?);
        let sync_master = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_SYNC_MASTER)?);
        let local_db = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_LOCAL_DB)?);
        let local_seal = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_LOCAL_SEAL)?);
        let capture_inbox = InboxKeypair::from_seed(expand_32(&hkdf, INFO_CAPTURE_INBOX)?);
        let remote_path_prf = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_REMOTE_PATH_PRF)?);
        let cred_seal = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_CRED_SEAL)?);
        let lan_psk = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_LAN_PSK)?);
        let backup = SymmetricKey::from_bytes(expand_32(&hkdf, INFO_BACKUP)?);

        Ok(Self {
            identity,
            sync_master,
            local_db,
            local_seal,
            capture_inbox,
            remote_path_prf,
            cred_seal,
            lan_psk,
            backup,
        })
    }

    /// Returns the public [`VaultId`] (Ed25519 verifying key bytes).
    #[must_use]
    pub const fn vault_id(&self) -> VaultId {
        self.identity.vault_id()
    }

    /// Returns the Ed25519 vault identity keypair.
    #[must_use]
    pub const fn identity(&self) -> &IdentityKeypair {
        &self.identity
    }

    /// Returns the master sync key (`K_sync`).
    #[must_use]
    pub const fn sync_master(&self) -> &SymmetricKey {
        &self.sync_master
    }

    /// Derives the per-epoch XChaCha20-Poly1305 sync key `K_epoch` from `sync_master`.
    ///
    /// # Errors
    ///
    /// Returns [`CryptoError::KeyDerivation`] if HKDF expansion fails.
    pub fn derive_epoch_key(&self, epoch: u32) -> Result<SymmetricKey, CryptoError> {
        let hkdf = Hkdf::<Sha256>::new(Some(VAULT_HKDF_SALT), self.sync_master.as_bytes());
        let mut info = Vec::with_capacity(INFO_SYNC_EPOCH_PREFIX.len() + 4);
        info.extend_from_slice(INFO_SYNC_EPOCH_PREFIX);
        info.extend_from_slice(&epoch.to_be_bytes());
        Ok(SymmetricKey::from_bytes(expand_32(&hkdf, &info)?))
    }

    /// Returns the local SQLCipher 4 database key (`K_db`).
    #[must_use]
    pub const fn local_db(&self) -> &SymmetricKey {
        &self.local_db
    }

    /// Returns the local attachment and cache seal key (`K_local`).
    #[must_use]
    pub const fn local_seal(&self) -> &SymmetricKey {
        &self.local_seal
    }

    /// Returns the write-only X25519 capture inbox keypair.
    #[must_use]
    pub const fn capture_inbox(&self) -> &InboxKeypair {
        &self.capture_inbox
    }

    /// Returns the public X25519 key for the write-only capture inbox.
    #[must_use]
    pub const fn inbox_public_key(&self) -> InboxPublicKey {
        self.capture_inbox.public_key()
    }

    /// Returns the HMAC-SHA256 / keyed-BLAKE3 remote path PRF key.
    #[must_use]
    pub const fn remote_path_prf(&self) -> &SymmetricKey {
        &self.remote_path_prf
    }

    /// Returns the credential seal key for OAuth tokens, PATs, and CalDAV secrets.
    #[must_use]
    pub const fn cred_seal(&self) -> &SymmetricKey {
        &self.cred_seal
    }

    /// Returns the LAN P2P encrypted sync pre-shared key.
    #[must_use]
    pub const fn lan_psk(&self) -> &SymmetricKey {
        &self.lan_psk
    }

    /// Returns the offline `.ectimebak` archive encryption key.
    #[must_use]
    pub const fn backup(&self) -> &SymmetricKey {
        &self.backup
    }

    /// Deterministically blinds an internal label or device identifier via HMAC-SHA256.
    #[must_use]
    pub fn blind_id(&self, label: &str) -> [u8; KEY_LEN] {
        let mut mac = <HmacSha256 as KeyInit>::new_from_slice(self.remote_path_prf.as_bytes())
            .expect("HMAC-SHA256 accepts any key length");
        mac.update(label.as_bytes());
        let tag = mac.finalize().into_bytes();
        let mut out = [0u8; KEY_LEN];
        out.copy_from_slice(&tag);
        out
    }

    /// Returns the 64-character lowercase hexadecimal blinded identifier for `label`.
    #[must_use]
    pub fn blind_hex(&self, label: &str) -> String {
        hex::encode(self.blind_id(label))
    }

    /// Computes a vault-scoped keyed BLAKE3 content identifier for convergent chunk deduplication.
    #[must_use]
    pub fn keyed_chunk_id(&self, plaintext: &[u8]) -> [u8; KEY_LEN] {
        *blake3::keyed_hash(self.remote_path_prf.as_bytes(), plaintext).as_bytes()
    }
}

fn expand_32(hkdf: &Hkdf<Sha256>, info: &[u8]) -> Result<[u8; KEY_LEN], CryptoError> {
    let mut out = [0u8; KEY_LEN];
    hkdf.expand(info, &mut out)
        .map_err(|_| CryptoError::KeyDerivation)?;
    Ok(out)
}

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<VaultKeyring>();
    assert_send_sync::<RecoveryMnemonic>();
    assert_send_sync::<SymmetricKey>();
    assert_send_sync::<VaultId>();
    assert_send_sync::<InboxPublicKey>();
    assert_send_sync::<SecretBytes>();
};
