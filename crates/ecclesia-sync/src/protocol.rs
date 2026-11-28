//! ECSP v1 encrypted sync protocol: blinded paths, Merkle heads, fast-lane clocks,
//! signed tombstones, anti-rollback watermarks, and convergent chunking.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use ecclesia_crypto::{CryptoError, ECSP_PROTOCOL_VERSION, EcspEnvelope, ObjectKind, VaultKeyring};

use crate::error::SyncError;

/// Maximum plaintext byte size per encrypted content-addressed blob chunk (4 MiB).
///
/// 4 MiB (`4_194_304` bytes) is an exact multiple of Google Drive's 256 KiB resumable
/// alignment, stays friendly to OneDrive's 320 KiB upload-session chunks and direct-PUT
/// ceiling, and avoids GitHub/GitLab single-blob limits.
pub const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// Domain prefix for deriving 32-byte AAD object identifiers from canonical remote paths.
const PATH_OID_DOMAIN: &[u8] = b"ecsp-v1-remote-path-oid\0";

/// Domain prefix for empty Merkle roots.
const MERKLE_EMPTY_DOMAIN: &[u8] = b"ecsp-v1-merkle-empty";

/// Domain byte for Merkle leaf hashing (RFC 6962 second-preimage resistance).
const MERKLE_LEAF_PREFIX: u8 = 0x00;

/// Domain byte for Merkle interior node hashing.
const MERKLE_NODE_PREFIX: u8 = 0x01;

/// Semantic classification of a validated ECSP v1 [`RemotePath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RemotePathKind {
    /// Vault bootstrap manifest (`manifest.ecv1`).
    Manifest,
    /// Ed25519-signed device Merkle head (`heads/<64-hex>.head`).
    Head,
    /// Ed25519-signed fast-lane live clocks snapshot (`fast/<64-hex>.clock`).
    ClockFastLane,
    /// Encrypted CRDT incremental delta pack (`packs/<2-hex>/<62-hex>.pack`).
    Pack,
    /// Encrypted content-addressed attachment/audio chunk (`blobs/<2-hex>/<62-hex>.chunk`).
    BlobChunk,
    /// Ed25519-signed permanent deletion proof (`tombstones/<2-hex>/<62-hex>.tomb`).
    Tombstone,
    /// Write-only X25519 sealed capture inbox item (`inbox/<64-hex>.sealed`).
    Inbox,
}

impl RemotePathKind {
    /// Returns the ECSP v1 [`ObjectKind`] bound in AEAD AAD for this path kind.
    #[must_use]
    pub const fn expected_object_kind(self) -> ObjectKind {
        match self {
            Self::Manifest | Self::Head => ObjectKind::Head,
            Self::ClockFastLane => ObjectKind::ClockFastLane,
            Self::Pack => ObjectKind::DeltaPack,
            Self::BlobChunk => ObjectKind::BlobChunk,
            Self::Tombstone => ObjectKind::Tombstone,
            Self::Inbox => ObjectKind::InboxSealed,
        }
    }
}

/// Strictly validated blinded remote path conforming to ECSP v1 layout.
///
/// Permitted path forms:
/// - `manifest.ecv1`
/// - `heads/<64-hex>.head`
/// - `fast/<64-hex>.clock`
/// - `packs/<2-hex>/<62-hex>.pack`
/// - `blobs/<2-hex>/<62-hex>.chunk`
/// - `tombstones/<2-hex>/<62-hex>.tomb`
/// - `inbox/<64-hex>.sealed`
///
/// Unblinded filenames, directory traversal (`..`), uppercase hex, and extra segments are
/// rejected at construction time so invalid paths are unrepresentable.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RemotePath {
    raw: String,
    kind: RemotePathKind,
}

impl RemotePath {
    /// Returns the canonical vault manifest path (`manifest.ecv1`).
    #[must_use]
    pub fn manifest() -> Self {
        Self {
            raw: String::from("manifest.ecv1"),
            kind: RemotePathKind::Manifest,
        }
    }

    /// Constructs `heads/<device_id_blind>.head` after validating 64 lowercase hex chars.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if `device_id_blind` is not 64 lowercase hex chars.
    pub fn head(device_id_blind: &str) -> Result<Self, SyncError> {
        validate_hex_exact(device_id_blind, 64)?;
        Ok(Self {
            raw: format!("heads/{device_id_blind}.head"),
            kind: RemotePathKind::Head,
        })
    }

    /// Constructs `fast/<device_id_blind>.clock` after validating 64 lowercase hex chars.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if `device_id_blind` is not 64 lowercase hex chars.
    pub fn fast_clock(device_id_blind: &str) -> Result<Self, SyncError> {
        validate_hex_exact(device_id_blind, 64)?;
        Ok(Self {
            raw: format!("fast/{device_id_blind}.clock"),
            kind: RemotePathKind::ClockFastLane,
        })
    }

    /// Constructs fan-out path `packs/<2>/<62>.pack` from a 64-char lowercase hex identifier.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if `pack_id_hex` is not 64 lowercase hex chars.
    pub fn pack(pack_id_hex: &str) -> Result<Self, SyncError> {
        validate_hex_exact(pack_id_hex, 64)?;
        let (prefix, rest) = pack_id_hex.split_at(2);
        Ok(Self {
            raw: format!("packs/{prefix}/{rest}.pack"),
            kind: RemotePathKind::Pack,
        })
    }

    /// Constructs fan-out path `blobs/<2>/<62>.chunk` from a 64-char lowercase hex chunk ID.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if `chunk_id_hex` is not 64 lowercase hex chars.
    pub fn blob_chunk(chunk_id_hex: &str) -> Result<Self, SyncError> {
        validate_hex_exact(chunk_id_hex, 64)?;
        let (prefix, rest) = chunk_id_hex.split_at(2);
        Ok(Self {
            raw: format!("blobs/{prefix}/{rest}.chunk"),
            kind: RemotePathKind::BlobChunk,
        })
    }

    /// Constructs fan-out path `tombstones/<2>/<62>.tomb` from a 64-char lowercase hex ID.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if `tomb_id_hex` is not 64 lowercase hex chars.
    pub fn tombstone(tomb_id_hex: &str) -> Result<Self, SyncError> {
        validate_hex_exact(tomb_id_hex, 64)?;
        let (prefix, rest) = tomb_id_hex.split_at(2);
        Ok(Self {
            raw: format!("tombstones/{prefix}/{rest}.tomb"),
            kind: RemotePathKind::Tombstone,
        })
    }

    /// Constructs `inbox/<item_id_hex>.sealed` from a 64-char lowercase hex identifier.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if `item_id_hex` is not 64 lowercase hex chars.
    pub fn inbox_item(item_id_hex: &str) -> Result<Self, SyncError> {
        validate_hex_exact(item_id_hex, 64)?;
        Ok(Self {
            raw: format!("inbox/{item_id_hex}.sealed"),
            kind: RemotePathKind::Inbox,
        })
    }

    /// Parses and strictly validates a raw relative path string against the ECSP v1 schema.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`] if the path is not one of the exact
    /// blinded ECSP v1 forms.
    pub fn parse(raw: &str) -> Result<Self, SyncError> {
        if raw == "manifest.ecv1" {
            return Ok(Self::manifest());
        }
        if raw.contains('\\') || raw.contains("..") || raw.starts_with('/') || raw.ends_with('/') {
            return Err(SyncError::InvalidRemotePath(raw.to_owned()));
        }

        let segments: Vec<&str> = raw.split('/').collect();
        match segments.as_slice() {
            ["heads", file] => {
                let stem = file
                    .strip_suffix(".head")
                    .ok_or_else(|| SyncError::InvalidRemotePath(raw.to_owned()))?;
                Self::head(stem)
            }
            ["fast", file] => {
                let stem = file
                    .strip_suffix(".clock")
                    .ok_or_else(|| SyncError::InvalidRemotePath(raw.to_owned()))?;
                Self::fast_clock(stem)
            }
            ["inbox", file] => {
                let stem = file
                    .strip_suffix(".sealed")
                    .ok_or_else(|| SyncError::InvalidRemotePath(raw.to_owned()))?;
                Self::inbox_item(stem)
            }
            ["packs", pfx, file] => {
                parse_fanout_path(raw, pfx, file, ".pack", RemotePathKind::Pack)
            }
            ["blobs", pfx, file] => {
                parse_fanout_path(raw, pfx, file, ".chunk", RemotePathKind::BlobChunk)
            }
            ["tombstones", pfx, file] => {
                parse_fanout_path(raw, pfx, file, ".tomb", RemotePathKind::Tombstone)
            }
            _ => Err(SyncError::InvalidRemotePath(raw.to_owned())),
        }
    }

    /// Returns the canonical slash-separated remote path string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Returns the semantic [`RemotePathKind`] of this path.
    #[must_use]
    pub const fn kind(&self) -> RemotePathKind {
        self.kind
    }

    /// Extracts the 64-character lowercase hex identifier embedded in this path, if any.
    ///
    /// Returns `None` for `manifest.ecv1`.
    #[must_use]
    pub fn embedded_hex_id(&self) -> Option<String> {
        match self.kind {
            RemotePathKind::Manifest => None,
            RemotePathKind::Head => self
                .raw
                .strip_prefix("heads/")
                .and_then(|s| s.strip_suffix(".head"))
                .map(str::to_owned),
            RemotePathKind::ClockFastLane => self
                .raw
                .strip_prefix("fast/")
                .and_then(|s| s.strip_suffix(".clock"))
                .map(str::to_owned),
            RemotePathKind::Inbox => self
                .raw
                .strip_prefix("inbox/")
                .and_then(|s| s.strip_suffix(".sealed"))
                .map(str::to_owned),
            RemotePathKind::Pack => extract_fanout_hex(&self.raw, "packs/", ".pack"),
            RemotePathKind::BlobChunk => extract_fanout_hex(&self.raw, "blobs/", ".chunk"),
            RemotePathKind::Tombstone => extract_fanout_hex(&self.raw, "tombstones/", ".tomb"),
        }
    }

    /// Computes the deterministic 32-byte AAD `object_id` binding ciphertexts strictly to this path.
    ///
    /// Any server attempt to swap ciphertext from one path to another (even within the same
    /// [`ObjectKind`]) fails XChaCha20-Poly1305 AAD verification because the derived
    /// `object_id` differs.
    #[must_use]
    pub fn object_id(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(PATH_OID_DOMAIN);
        hasher.update(self.raw.as_bytes());
        *hasher.finalize().as_bytes()
    }
}

impl fmt::Display for RemotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.raw)
    }
}

fn validate_hex_exact(s: &str, expected_len: usize) -> Result<(), SyncError> {
    if s.len() != expected_len || !s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(SyncError::InvalidRemotePath(format!(
            "expected {expected_len} lowercase hex characters"
        )));
    }
    Ok(())
}

fn parse_fanout_path(
    raw: &str,
    pfx: &str,
    file: &str,
    suffix: &str,
    kind: RemotePathKind,
) -> Result<RemotePath, SyncError> {
    validate_hex_exact(pfx, 2).map_err(|_| SyncError::InvalidRemotePath(raw.to_owned()))?;
    let stem = file
        .strip_suffix(suffix)
        .ok_or_else(|| SyncError::InvalidRemotePath(raw.to_owned()))?;
    validate_hex_exact(stem, 62).map_err(|_| SyncError::InvalidRemotePath(raw.to_owned()))?;
    Ok(RemotePath {
        raw: raw.to_owned(),
        kind,
    })
}

fn extract_fanout_hex(raw: &str, prefix: &str, suffix: &str) -> Option<String> {
    let body = raw.strip_prefix(prefix)?.strip_suffix(suffix)?;
    let (p, rest) = body.split_once('/')?;
    let mut out = String::with_capacity(64);
    out.push_str(p);
    out.push_str(rest);
    Some(out)
}

/// Vault-level ECSP v1 manifest stored at `manifest.ecv1` and signed by the vault identity key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultManifest {
    /// Wire protocol version (`1` for ECSP v1).
    pub protocol_version: u16,
    /// Hex-encoded 32-byte public vault identifier.
    pub vault_id_hex: String,
    /// Minimum accepted sync key epoch (older epochs are revoked).
    pub min_key_epoch: u32,
    /// Currently active sync key epoch for newly sealed objects.
    pub active_key_epoch: u32,
    /// Creation timestamp in Unix milliseconds.
    pub created_at_ms: i64,
}

impl VaultManifest {
    /// Creates a new ECSP v1 vault manifest for `keyring`.
    #[must_use]
    pub fn new(keyring: &VaultKeyring, active_key_epoch: u32, created_at_ms: i64) -> Self {
        Self {
            protocol_version: ECSP_PROTOCOL_VERSION,
            vault_id_hex: keyring.vault_id().to_hex(),
            min_key_epoch: active_key_epoch,
            active_key_epoch,
            created_at_ms,
        }
    }

    /// Seals and Ed25519-signs this manifest for storage at `manifest.ecv1`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] or [`SyncError::Crypto`] on failure.
    pub fn seal(&self, keyring: &VaultKeyring) -> Result<(RemotePath, Vec<u8>), SyncError> {
        let path = RemotePath::manifest();
        let cbor = encode_cbor(self)?;
        let envelope = EcspEnvelope::seal_signed(
            keyring,
            ObjectKind::Head,
            path.object_id(),
            self.active_key_epoch,
            &cbor,
        )?;
        Ok((path, envelope.encode()?))
    }

    /// Verifies the Ed25519 signature and decrypts `manifest.ecv1`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidSignature`], [`SyncError::Crypto`], or
    /// [`SyncError::Serialization`] if verification or decoding fails.
    pub fn open_verified(keyring: &VaultKeyring, wire_bytes: &[u8]) -> Result<Self, SyncError> {
        let path = RemotePath::manifest();
        let envelope = EcspEnvelope::decode(wire_bytes)?;
        let plaintext = envelope
            .open_verified_as(keyring, ObjectKind::Head, path.object_id())
            .map_err(|err| map_signed_crypto_err(err, &path))?;
        let manifest: Self = decode_cbor(&plaintext)?;
        if manifest.vault_id_hex != keyring.vault_id().to_hex() {
            return Err(SyncError::InvalidSignature {
                path: path.as_str().to_owned(),
            });
        }
        Ok(manifest)
    }
}

/// Per-device signed Merkle head stored at `heads/<device_id_blind>.head`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceHead {
    /// HMAC-SHA256 blinded device identifier (64 lowercase hex chars).
    pub device_id_blind: String,
    /// Strictly monotonic sequence number for this device.
    pub head_seq: u64,
    /// BLAKE3 hash of the previous canonical CBOR `DeviceHead` (`[0; 32]` for sequence 1).
    pub prev_head_hash: [u8; 32],
    /// Binary BLAKE3 Merkle root over all referenced packs and chunks.
    pub merkle_root: [u8; 32],
    /// Highest Hybrid Logical Clock timestamp observed by this device (Unix ms).
    pub hlc_max_ms: i64,
    /// Sync key epoch used to seal this head.
    pub key_epoch: u32,
    /// Blinded remote paths (or 64-hex IDs) of encrypted CRDT delta packs.
    pub pack_refs: Vec<String>,
    /// Blinded remote paths (or 64-hex IDs) of encrypted content-addressed blob chunks.
    pub chunk_refs: Vec<String>,
}

impl DeviceHead {
    /// Computes the deterministic BLAKE3 digest of this head's canonical CBOR encoding.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] if CBOR encoding fails.
    pub fn canonical_hash(&self) -> Result<[u8; 32], SyncError> {
        let bytes = encode_cbor(self)?;
        Ok(*blake3::hash(&bytes).as_bytes())
    }

    /// Computes the canonical remote path, seals, and Ed25519-signs this device head.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`], [`SyncError::Serialization`], or
    /// [`SyncError::Crypto`] on failure.
    pub fn seal(&self, keyring: &VaultKeyring) -> Result<(RemotePath, Vec<u8>), SyncError> {
        let path = RemotePath::head(&self.device_id_blind)?;
        let cbor = encode_cbor(self)?;
        let envelope = EcspEnvelope::seal_signed(
            keyring,
            ObjectKind::Head,
            path.object_id(),
            self.key_epoch,
            &cbor,
        )?;
        Ok((path, envelope.encode()?))
    }

    /// Verifies the Ed25519 signature, decrypts, and validates path binding for a device head.
    ///
    /// Returns both the verified [`DeviceHead`] and its canonical 32-byte BLAKE3 hash.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`], [`SyncError::InvalidSignature`],
    /// [`SyncError::Crypto`], or [`SyncError::Serialization`] on failure.
    pub fn open_verified(
        keyring: &VaultKeyring,
        path: &RemotePath,
        wire_bytes: &[u8],
    ) -> Result<(Self, [u8; 32]), SyncError> {
        if path.kind() != RemotePathKind::Head {
            return Err(SyncError::InvalidRemotePath(path.as_str().to_owned()));
        }
        let envelope = EcspEnvelope::decode(wire_bytes)?;
        let plaintext = envelope
            .open_verified_as(keyring, ObjectKind::Head, path.object_id())
            .map_err(|err| map_signed_crypto_err(err, path))?;
        let head: Self = decode_cbor(&plaintext)?;
        if path.embedded_hex_id().as_deref() != Some(head.device_id_blind.as_str()) {
            return Err(SyncError::InvalidSignature {
                path: path.as_str().to_owned(),
            });
        }
        let hash = *blake3::hash(&plaintext).as_bytes();
        Ok((head, hash))
    }
}

/// Tiny PADME-padded signed fast-lane packet for zero-tick-spam live clock & alarm sync.
///
/// Stored at `fast/<device_id_blind>.clock` and updated only on anchor transitions
/// (start, pause, resume, lap, reset, or `OccurrenceAck` alarm dismissal).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockFastLanePacket {
    /// HMAC-SHA256 blinded device identifier (64 lowercase hex chars).
    pub device_id_blind: String,
    /// Monotonically increasing fast-lane packet sequence number.
    pub seq: u64,
    /// Hybrid Logical Clock timestamp (Unix ms).
    pub hlc_ms: i64,
    /// Compact serialized `clocks_live` payload (`RunningAnchor`s & `OccurrenceAck`s).
    pub clocks_live_bytes: Vec<u8>,
}

impl ClockFastLanePacket {
    /// Seals and Ed25519-signs this fast-lane packet for storage at `fast/<device_id_blind>.clock`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`], [`SyncError::Serialization`], or
    /// [`SyncError::Crypto`] on failure.
    pub fn seal(
        &self,
        keyring: &VaultKeyring,
        key_epoch: u32,
    ) -> Result<(RemotePath, Vec<u8>), SyncError> {
        let path = RemotePath::fast_clock(&self.device_id_blind)?;
        let cbor = encode_cbor(self)?;
        let envelope = EcspEnvelope::seal_signed(
            keyring,
            ObjectKind::ClockFastLane,
            path.object_id(),
            key_epoch,
            &cbor,
        )?;
        Ok((path, envelope.encode()?))
    }

    /// Verifies the Ed25519 signature, decrypts, and validates path binding for a fast-lane packet.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidRemotePath`], [`SyncError::InvalidSignature`],
    /// [`SyncError::Crypto`], or [`SyncError::Serialization`] on failure.
    pub fn open_verified(
        keyring: &VaultKeyring,
        path: &RemotePath,
        wire_bytes: &[u8],
    ) -> Result<Self, SyncError> {
        if path.kind() != RemotePathKind::ClockFastLane {
            return Err(SyncError::InvalidRemotePath(path.as_str().to_owned()));
        }
        let envelope = EcspEnvelope::decode(wire_bytes)?;
        let plaintext = envelope
            .open_verified_as(keyring, ObjectKind::ClockFastLane, path.object_id())
            .map_err(|err| map_signed_crypto_err(err, path))?;
        let packet: Self = decode_cbor(&plaintext)?;
        if path.embedded_hex_id().as_deref() != Some(packet.device_id_blind.as_str()) {
            return Err(SyncError::InvalidSignature {
                path: path.as_str().to_owned(),
            });
        }
        Ok(packet)
    }
}

/// Ed25519-signed permanent deletion proof stored at `tombstones/<2>/<62>.tomb`.
///
/// Unsigned, forged, or tampered tombstones are rejected as [`SyncError::QuarantinedTombstone`]
/// and must NEVER delete local state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedTombstone {
    /// Logical identifier of the permanently deleted entity.
    pub entity_id: String,
    /// Sync key epoch active when this tombstone was sealed.
    pub key_epoch: u32,
    /// Hybrid Logical Clock timestamp of deletion (Unix ms).
    pub hlc_ms: i64,
}

impl SignedTombstone {
    /// Computes the deterministic vault-scoped 64-hex tombstone identifier for this deletion proof.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] if CBOR encoding fails.
    pub fn tombstone_id_hex(&self, keyring: &VaultKeyring) -> Result<String, SyncError> {
        let cbor = encode_cbor(self)?;
        Ok(hex::encode(keyring.keyed_chunk_id(&cbor)))
    }

    /// Seals and Ed25519-signs this tombstone for storage at `tombstones/<2>/<62>.tomb`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`], [`SyncError::InvalidRemotePath`], or
    /// [`SyncError::Crypto`] on failure.
    pub fn seal(&self, keyring: &VaultKeyring) -> Result<(RemotePath, Vec<u8>), SyncError> {
        let cbor = encode_cbor(self)?;
        let tomb_id_hex = hex::encode(keyring.keyed_chunk_id(&cbor));
        let path = RemotePath::tombstone(&tomb_id_hex)?;
        let envelope = EcspEnvelope::seal_signed(
            keyring,
            ObjectKind::Tombstone,
            path.object_id(),
            self.key_epoch,
            &cbor,
        )?;
        Ok((path, envelope.encode()?))
    }

    /// Strictly verifies the mandatory Ed25519 signature and AEAD binding on a tombstone.
    ///
    /// Any unsigned envelope, forged signature, wrong vault key, path swap, or corrupted
    /// payload produces [`SyncError::QuarantinedTombstone`] so callers never delete local state.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::QuarantinedTombstone`] if any cryptographic or structural check fails.
    pub fn open_verified(
        keyring: &VaultKeyring,
        path: &RemotePath,
        wire_bytes: &[u8],
    ) -> Result<Self, SyncError> {
        if path.kind() != RemotePathKind::Tombstone {
            return Err(SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: String::from("path is not a tombstone path"),
            });
        }
        let envelope =
            EcspEnvelope::decode(wire_bytes).map_err(|err| SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: err.to_string(),
            })?;
        if envelope.kind() != ObjectKind::Tombstone {
            return Err(SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: format!("unexpected envelope kind {:?}", envelope.kind()),
            });
        }
        if envelope.signature().is_none() {
            return Err(SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: String::from("missing mandatory ed25519 signature"),
            });
        }
        let plaintext = envelope
            .open_verified_as(keyring, ObjectKind::Tombstone, path.object_id())
            .map_err(|err| SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: err.to_string(),
            })?;
        let tombstone: Self =
            decode_cbor(&plaintext).map_err(|err| SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: err.to_string(),
            })?;
        let expected_id = hex::encode(keyring.keyed_chunk_id(&plaintext));
        if path.embedded_hex_id().as_deref() != Some(expected_id.as_str()) {
            return Err(SyncError::QuarantinedTombstone {
                path: path.as_str().to_owned(),
                reason: String::from("tombstone path id mismatch"),
            });
        }
        Ok(tombstone)
    }
}

/// Outcome returned when verifying an incoming [`DeviceHead`] against [`PeerWatermarkStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadAdvanceOutcome {
    /// Head sequence advanced strictly beyond the previously known watermark.
    Advanced,
    /// Exact same `(head_seq, head_hash)` was already verified earlier (idempotent re-fetch).
    AlreadySeen,
}

/// Outcome returned when verifying an incoming [`ClockFastLanePacket`] against [`PeerWatermarkStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastAdvanceOutcome {
    /// Fast-lane sequence advanced strictly beyond the previously known watermark.
    Advanced,
    /// Exact same fast-lane sequence was already processed earlier.
    AlreadySeen,
}

/// Highest verified head and fast-lane watermark observed for a single peer device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerWatermark {
    /// Highest verified [`DeviceHead::head_seq`] for this device (`0` if none seen yet).
    pub head_seq: u64,
    /// Canonical BLAKE3 hash of the verified head at `head_seq`.
    pub head_hash: [u8; 32],
    /// Highest verified [`ClockFastLanePacket::seq`] for this device (`0` if none seen yet).
    pub fast_seq: u64,
}

/// Anti-rollback and equivocation guard tracking verified watermarks per blinded peer device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerWatermarkStore {
    peers: BTreeMap<String, PeerWatermark>,
}

impl PeerWatermarkStore {
    /// Creates an empty [`PeerWatermarkStore`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the stored watermark for `device_id_blind`, if any.
    #[must_use]
    pub fn peer(&self, device_id_blind: &str) -> Option<&PeerWatermark> {
        self.peers.get(device_id_blind)
    }

    /// Returns the number of tracked peer devices.
    #[must_use]
    pub fn len(&self) -> usize {
        self.peers.len()
    }

    /// Returns `true` if no peers have been recorded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    /// Verifies `head` against the peer's stored watermark and advances it on success.
    ///
    /// Rejects:
    /// - any replay with `head.head_seq < seen.head_seq` ([`SyncError::RollbackDetected`])
    /// - any equivocation with `head.head_seq == seen.head_seq` and `head_hash != seen.head_hash`
    ///   ([`SyncError::EquivocationDetected`])
    /// - any consecutive head (`head_seq == seen.head_seq + 1`) whose `prev_head_hash` does not
    ///   link to `seen.head_hash` ([`SyncError::EquivocationDetected`])
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::RollbackDetected`] or [`SyncError::EquivocationDetected`].
    pub fn verify_and_advance_head(
        &mut self,
        head: &DeviceHead,
        head_hash: [u8; 32],
    ) -> Result<HeadAdvanceOutcome, SyncError> {
        if head.head_seq == 0 {
            return Err(SyncError::RollbackDetected {
                device_id_blind: head.device_id_blind.clone(),
                seen_seq: 1,
                incoming_seq: 0,
            });
        }

        if let Some(seen) = self.peers.get_mut(&head.device_id_blind) {
            if seen.head_seq > 0 {
                if head.head_seq < seen.head_seq {
                    return Err(SyncError::RollbackDetected {
                        device_id_blind: head.device_id_blind.clone(),
                        seen_seq: seen.head_seq,
                        incoming_seq: head.head_seq,
                    });
                }
                if head.head_seq == seen.head_seq {
                    if head_hash == seen.head_hash {
                        return Ok(HeadAdvanceOutcome::AlreadySeen);
                    }
                    return Err(SyncError::EquivocationDetected {
                        device_id_blind: head.device_id_blind.clone(),
                        seq: head.head_seq,
                    });
                }
                if head.head_seq == seen.head_seq.saturating_add(1)
                    && head.prev_head_hash != seen.head_hash
                {
                    return Err(SyncError::EquivocationDetected {
                        device_id_blind: head.device_id_blind.clone(),
                        seq: head.head_seq,
                    });
                }
            }
            seen.head_seq = head.head_seq;
            seen.head_hash = head_hash;
            return Ok(HeadAdvanceOutcome::Advanced);
        }

        self.peers.insert(
            head.device_id_blind.clone(),
            PeerWatermark {
                head_seq: head.head_seq,
                head_hash,
                fast_seq: 0,
            },
        );
        Ok(HeadAdvanceOutcome::Advanced)
    }

    /// Verifies `packet` against the peer's fast-lane watermark and advances it on success.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::RollbackDetected`] if `packet.seq < seen.fast_seq` or `packet.seq == 0`.
    pub fn verify_and_advance_fast(
        &mut self,
        packet: &ClockFastLanePacket,
    ) -> Result<FastAdvanceOutcome, SyncError> {
        if packet.seq == 0 {
            return Err(SyncError::RollbackDetected {
                device_id_blind: packet.device_id_blind.clone(),
                seen_seq: 1,
                incoming_seq: 0,
            });
        }

        if let Some(seen) = self.peers.get_mut(&packet.device_id_blind) {
            if packet.seq < seen.fast_seq {
                return Err(SyncError::RollbackDetected {
                    device_id_blind: packet.device_id_blind.clone(),
                    seen_seq: seen.fast_seq,
                    incoming_seq: packet.seq,
                });
            }
            if packet.seq == seen.fast_seq {
                return Ok(FastAdvanceOutcome::AlreadySeen);
            }
            seen.fast_seq = packet.seq;
            return Ok(FastAdvanceOutcome::Advanced);
        }

        self.peers.insert(
            packet.device_id_blind.clone(),
            PeerWatermark {
                head_seq: 0,
                head_hash: [0u8; 32],
                fast_seq: packet.seq,
            },
        );
        Ok(FastAdvanceOutcome::Advanced)
    }

    /// Encodes the watermark store as canonical CBOR for local persistence.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] if CBOR encoding fails.
    pub fn to_cbor_bytes(&self) -> Result<Vec<u8>, SyncError> {
        encode_cbor(self)
    }

    /// Decodes a watermark store previously serialized with [`Self::to_cbor_bytes`].
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] if CBOR decoding fails.
    pub fn from_cbor_bytes(bytes: &[u8]) -> Result<Self, SyncError> {
        decode_cbor(bytes)
    }
}

/// Computes a deterministic binary BLAKE3 Merkle root over `hashes`.
///
/// Uses domain-separated leaf (`0x00 || leaf`) and interior (`0x01 || left || right`)
/// hashing to resist second-preimage attacks. Odd levels duplicate their final node.
#[must_use]
pub fn compute_merkle_root(hashes: &[[u8; 32]]) -> [u8; 32] {
    if hashes.is_empty() {
        return *blake3::hash(MERKLE_EMPTY_DOMAIN).as_bytes();
    }

    let mut level: Vec<[u8; 32]> = hashes
        .iter()
        .map(|leaf| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(&[MERKLE_LEAF_PREFIX]);
            hasher.update(leaf);
            *hasher.finalize().as_bytes()
        })
        .collect();

    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            let left = pair[0];
            let right = if pair.len() == 2 { pair[1] } else { pair[0] };
            let mut hasher = blake3::Hasher::new();
            hasher.update(&[MERKLE_NODE_PREFIX]);
            hasher.update(&left);
            hasher.update(&right);
            next.push(*hasher.finalize().as_bytes());
        }
        level = next;
    }

    level[0]
}

/// A single encrypted content-addressed blob chunk ready for remote upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedChunk {
    /// Vault-scoped keyed BLAKE3 chunk identifier (`keyring.keyed_chunk_id(plaintext_slice)`).
    pub chunk_id: [u8; 32],
    /// 64-character lowercase hex encoding of `chunk_id`.
    pub chunk_id_hex: String,
    /// Canonical blinded remote path (`blobs/<2>/<62>.chunk`).
    pub path: RemotePath,
    /// Wire-encoded ECSP v1 envelope bytes.
    pub wire_bytes: Vec<u8>,
}

/// Splits `plaintext` into encrypted ECSP v1 chunks of at most `max_chunk_bytes` each.
///
/// Chunk identifiers are computed via [`VaultKeyring::keyed_chunk_id`] for vault-scoped
/// convergent deduplication without cross-vault correlation.
///
/// # Errors
///
/// Returns [`SyncError::ChunkReassembly`] if `max_chunk_bytes` is `0` or exceeds
/// [`MAX_CHUNK_BYTES`], or [`SyncError::Crypto`] if envelope sealing fails.
pub fn split_into_chunks(
    keyring: &VaultKeyring,
    key_epoch: u32,
    plaintext: &[u8],
    max_chunk_bytes: usize,
) -> Result<Vec<EncryptedChunk>, SyncError> {
    if max_chunk_bytes == 0 || max_chunk_bytes > MAX_CHUNK_BYTES {
        return Err(SyncError::ChunkReassembly {
            reason: format!(
                "max_chunk_bytes {max_chunk_bytes} must be within 1..={MAX_CHUNK_BYTES}"
            ),
        });
    }

    let slices: Vec<&[u8]> = if plaintext.is_empty() {
        vec![&[]]
    } else {
        plaintext.chunks(max_chunk_bytes).collect()
    };

    let mut out = Vec::with_capacity(slices.len());
    for slice in slices {
        let chunk_id = keyring.keyed_chunk_id(slice);
        let chunk_id_hex = hex::encode(chunk_id);
        let path = RemotePath::blob_chunk(&chunk_id_hex)?;
        let envelope = EcspEnvelope::seal_unsigned(
            keyring,
            ObjectKind::BlobChunk,
            path.object_id(),
            key_epoch,
            slice,
        )?;
        out.push(EncryptedChunk {
            chunk_id,
            chunk_id_hex,
            path,
            wire_bytes: envelope.encode()?,
        });
    }
    Ok(out)
}

/// Decrypts, authenticates, and reassembles chunks in `expected_chunk_ids` order.
///
/// Verifies both ECSP v1 AEAD/AAD binding to each chunk's [`RemotePath`] and that each
/// decrypted plaintext slice matches `keyring.keyed_chunk_id(&plain) == expected_id`.
///
/// # Errors
///
/// Returns [`SyncError::ChunkReassembly`] if chunk counts or content hashes mismatch, or
/// [`SyncError::Crypto`] if decryption or AAD authentication fails.
pub fn reassemble_chunks(
    keyring: &VaultKeyring,
    expected_chunk_ids: &[[u8; 32]],
    wire_chunks: &[&[u8]],
) -> Result<Vec<u8>, SyncError> {
    if expected_chunk_ids.len() != wire_chunks.len() {
        return Err(SyncError::ChunkReassembly {
            reason: format!(
                "expected {} chunks but received {}",
                expected_chunk_ids.len(),
                wire_chunks.len()
            ),
        });
    }

    let mut out = Vec::new();
    for (chunk_id, wire) in expected_chunk_ids.iter().zip(wire_chunks.iter()) {
        let chunk_id_hex = hex::encode(chunk_id);
        let path = RemotePath::blob_chunk(&chunk_id_hex)?;
        let envelope = EcspEnvelope::decode(wire)?;
        let plain = envelope.open_verified_as(keyring, ObjectKind::BlobChunk, path.object_id())?;
        let computed = keyring.keyed_chunk_id(&plain);
        if computed != *chunk_id {
            return Err(SyncError::ChunkReassembly {
                reason: format!("chunk content hash mismatch for {chunk_id_hex}"),
            });
        }
        out.extend_from_slice(&plain);
    }
    Ok(out)
}

/// Seals a CRDT incremental delta pack at `packs/<2>/<62>.pack`.
///
/// # Errors
///
/// Returns [`SyncError::InvalidRemotePath`] or [`SyncError::Crypto`] on failure.
pub fn seal_delta_pack(
    keyring: &VaultKeyring,
    key_epoch: u32,
    plaintext: &[u8],
) -> Result<(RemotePath, [u8; 32], Vec<u8>), SyncError> {
    let pack_id = keyring.keyed_chunk_id(plaintext);
    let path = RemotePath::pack(&hex::encode(pack_id))?;
    let envelope = EcspEnvelope::seal_unsigned(
        keyring,
        ObjectKind::DeltaPack,
        path.object_id(),
        key_epoch,
        plaintext,
    )?;
    Ok((path, pack_id, envelope.encode()?))
}

/// Opens and authenticates a CRDT incremental delta pack stored at `path`.
///
/// # Errors
///
/// Returns [`SyncError::InvalidRemotePath`] if `path` is not a pack path, or
/// [`SyncError::Crypto`] if decryption or path-bound AAD fails.
pub fn open_delta_pack(
    keyring: &VaultKeyring,
    path: &RemotePath,
    wire_bytes: &[u8],
) -> Result<Vec<u8>, SyncError> {
    if path.kind() != RemotePathKind::Pack {
        return Err(SyncError::InvalidRemotePath(path.as_str().to_owned()));
    }
    let envelope = EcspEnvelope::decode(wire_bytes)?;
    let plaintext = envelope.open_verified_as(keyring, ObjectKind::DeltaPack, path.object_id())?;
    Ok(plaintext)
}

pub(crate) fn encode_cbor<T: Serialize>(value: &T) -> Result<Vec<u8>, SyncError> {
    let mut out = Vec::new();
    ciborium::into_writer(value, &mut out)
        .map_err(|err| SyncError::Serialization(err.to_string()))?;
    Ok(out)
}

pub(crate) fn decode_cbor<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, SyncError> {
    ciborium::from_reader(bytes).map_err(|err| SyncError::Serialization(err.to_string()))
}

fn map_signed_crypto_err(err: CryptoError, path: &RemotePath) -> SyncError {
    match err {
        CryptoError::InvalidSignature | CryptoError::SignatureRequired(_) => {
            SyncError::InvalidSignature {
                path: path.as_str().to_owned(),
            }
        }
        other => SyncError::Crypto(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecclesia_crypto::{RecoveryMnemonic, WordCount};

    fn test_keyring() -> VaultKeyring {
        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
        VaultKeyring::from_mnemonic(&mnemonic, None).unwrap()
    }

    #[test]
    fn remote_path_enforces_strict_blinded_grammar() {
        let hex64 = "a".repeat(64);
        assert_eq!(RemotePath::manifest().as_str(), "manifest.ecv1");
        assert_eq!(
            RemotePath::parse("manifest.ecv1").unwrap().kind(),
            RemotePathKind::Manifest
        );

        let head = RemotePath::head(&hex64).unwrap();
        assert_eq!(RemotePath::parse(head.as_str()).unwrap(), head);

        let fast = RemotePath::fast_clock(&hex64).unwrap();
        assert_eq!(RemotePath::parse(fast.as_str()).unwrap(), fast);

        let pack = RemotePath::pack(&hex64).unwrap();
        assert_eq!(pack.as_str(), format!("packs/aa/{}.pack", "a".repeat(62)));
        assert_eq!(RemotePath::parse(pack.as_str()).unwrap(), pack);

        let chunk = RemotePath::blob_chunk(&hex64).unwrap();
        assert_eq!(RemotePath::parse(chunk.as_str()).unwrap(), chunk);

        let tomb = RemotePath::tombstone(&hex64).unwrap();
        assert_eq!(RemotePath::parse(tomb.as_str()).unwrap(), tomb);

        let inbox = RemotePath::inbox_item(&hex64).unwrap();
        assert_eq!(RemotePath::parse(inbox.as_str()).unwrap(), inbox);

        for invalid in [
            "tasks/my-secret-todo.json",
            "heads/../manifest.ecv1",
            "heads/UPPERCASE.head",
            "packs/aa/short.pack",
            "/manifest.ecv1",
            "blobs/aa/bb/cc.chunk",
        ] {
            assert!(
                RemotePath::parse(invalid).is_err(),
                "expected invalid path rejection for {invalid}"
            );
        }
    }

    #[test]
    fn merkle_root_is_deterministic_and_sensitive() {
        let h1 = *blake3::hash(b"pack-1").as_bytes();
        let h2 = *blake3::hash(b"pack-2").as_bytes();
        let h3 = *blake3::hash(b"pack-3").as_bytes();

        assert_eq!(compute_merkle_root(&[]), compute_merkle_root(&[]));
        let root_a = compute_merkle_root(&[h1, h2, h3]);
        let root_b = compute_merkle_root(&[h1, h2, h3]);
        let root_reordered = compute_merkle_root(&[h2, h1, h3]);
        assert_eq!(root_a, root_b);
        assert_ne!(root_a, root_reordered);
    }

    #[test]
    fn chunk_split_and_reassemble_round_trip() {
        let keyring = test_keyring();
        let data = vec![0x5Au8; 10_000];
        let chunks = split_into_chunks(&keyring, 1, &data, 4096).unwrap();
        assert_eq!(chunks.len(), 3);

        let ids: Vec<[u8; 32]> = chunks.iter().map(|c| c.chunk_id).collect();
        let wires: Vec<&[u8]> = chunks.iter().map(|c| c.wire_bytes.as_slice()).collect();
        let restored = reassemble_chunks(&keyring, &ids, &wires).unwrap();
        assert_eq!(restored, data);
    }

    #[test]
    fn watermark_store_detects_rollback_and_equivocation() {
        let keyring = test_keyring();
        let dev = keyring.blind_hex("laptop-1");
        let mut store = PeerWatermarkStore::new();

        let h1 = DeviceHead {
            device_id_blind: dev.clone(),
            head_seq: 1,
            prev_head_hash: [0u8; 32],
            merkle_root: compute_merkle_root(&[]),
            hlc_max_ms: 1000,
            key_epoch: 1,
            pack_refs: vec![],
            chunk_refs: vec![],
        };
        let hash1 = h1.canonical_hash().unwrap();
        assert_eq!(
            store.verify_and_advance_head(&h1, hash1).unwrap(),
            HeadAdvanceOutcome::Advanced
        );
        assert_eq!(
            store.verify_and_advance_head(&h1, hash1).unwrap(),
            HeadAdvanceOutcome::AlreadySeen
        );

        let mut h1_fork = h1.clone();
        h1_fork.hlc_max_ms = 2000;
        let hash1_fork = h1_fork.canonical_hash().unwrap();
        assert!(matches!(
            store.verify_and_advance_head(&h1_fork, hash1_fork),
            Err(SyncError::EquivocationDetected { seq: 1, .. })
        ));

        let h2 = DeviceHead {
            head_seq: 2,
            prev_head_hash: hash1,
            hlc_max_ms: 2000,
            ..h1.clone()
        };
        let hash2 = h2.canonical_hash().unwrap();
        assert_eq!(
            store.verify_and_advance_head(&h2, hash2).unwrap(),
            HeadAdvanceOutcome::Advanced
        );

        assert!(matches!(
            store.verify_and_advance_head(&h1, hash1),
            Err(SyncError::RollbackDetected {
                seen_seq: 2,
                incoming_seq: 1,
                ..
            })
        ));
    }

    #[test]
    fn forged_tombstone_is_quarantined() {
        let keyring = test_keyring();
        let tomb = SignedTombstone {
            entity_id: String::from("task-42"),
            key_epoch: 1,
            hlc_ms: 9000,
        };
        let (path, mut wire) = tomb.seal(&keyring).unwrap();
        assert_eq!(
            SignedTombstone::open_verified(&keyring, &path, &wire).unwrap(),
            tomb
        );

        // Corrupt last byte of Ed25519 signature.
        let last = wire.len() - 1;
        wire[last] ^= 0xFF;
        assert!(matches!(
            SignedTombstone::open_verified(&keyring, &path, &wire),
            Err(SyncError::QuarantinedTombstone { .. })
        ));
    }
}
