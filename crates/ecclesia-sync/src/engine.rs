//! Simultaneous multi-backend ECSP v1 orchestrator ([`SyncEngine`]) and zero-plaintext
//! Network & Crypto Inspector ([`AuditEvent`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use ecclesia_crypto::VaultKeyring;

use crate::BackendKind;
use crate::backends::{CommitMeta, DeltaCursor, DeltaSyncMode, PutItem, SyncBackend};
use crate::error::SyncError;
use crate::protocol::{
    ClockFastLanePacket, DeviceHead, EncryptedChunk, FastAdvanceOutcome, HeadAdvanceOutcome,
    MAX_CHUNK_BYTES, PeerWatermarkStore, RemotePath, RemotePathKind, SignedTombstone,
    VaultManifest, compute_merkle_root, decode_cbor, encode_cbor, open_delta_pack,
    reassemble_chunks, seal_delta_pack, split_into_chunks,
};

/// Direction of an audited network transfer or rejection in the Network & Crypto Inspector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuditDirection {
    /// Outbound encrypted upload to a remote backend.
    Upload,
    /// Inbound encrypted download from a remote backend.
    Download,
    /// Outbound deletion request on a remote backend.
    Delete,
    /// Rejected or quarantined remote object (signature, AAD, rollback, or equivocation error).
    Rejected,
}

/// High-level object classification recorded in [`AuditEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuditObjectClass {
    /// Vault bootstrap manifest (`manifest.ecv1`).
    Manifest,
    /// Signed device Merkle head (`heads/*.head`).
    Head,
    /// Signed live clock fast-lane packet (`fast/*.clock`).
    ClockFastLane,
    /// Encrypted CRDT incremental delta pack (`packs/*/*.pack`).
    DeltaPack,
    /// Encrypted content-addressed blob chunk (`blobs/*/*.chunk`).
    BlobChunk,
    /// Signed permanent deletion proof (`tombstones/*/*.tomb`).
    Tombstone,
    /// Write-only X25519 sealed capture inbox item (`inbox/*.sealed`).
    InboxSealed,
    /// Local Wi-Fi encrypted LAN P2P frame.
    LanFrame,
}

impl From<RemotePathKind> for AuditObjectClass {
    fn from(kind: RemotePathKind) -> Self {
        match kind {
            RemotePathKind::Manifest => Self::Manifest,
            RemotePathKind::Head => Self::Head,
            RemotePathKind::ClockFastLane => Self::ClockFastLane,
            RemotePathKind::Pack => Self::DeltaPack,
            RemotePathKind::BlobChunk => Self::BlobChunk,
            RemotePathKind::Tombstone => Self::Tombstone,
            RemotePathKind::Inbox => Self::InboxSealed,
        }
    }
}

/// Zero-plaintext Network & Crypto Inspector entry showing destination, blinded path, size, and kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    /// Remote destination or source backend kind.
    pub backend: BackendKind,
    /// Transfer direction or rejection marker.
    pub direction: AuditDirection,
    /// Strictly blinded remote path (never contains plaintext titles or filenames).
    pub path: String,
    /// Wire byte length transferred or inspected.
    pub byte_size: usize,
    /// ECSP v1 object classification.
    pub kind: AuditObjectClass,
}

/// Controls how [`SyncEngine::sync_once`] responds when an adversarial backend serves tampered
/// ciphertexts, rolled-back heads, equivocating heads, or forged tombstones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityHandling {
    /// Immediately abort and return the exact [`SyncError`] (leaving local state unmodified).
    StrictFail,
    /// Quarantine/reject the malicious object, record a [`SecurityEvent`], and continue syncing
    /// verified objects from honest peers and redundant backends.
    QuarantineAndReport,
}

/// Category of adversarial anomaly detected and rejected during sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityViolationKind {
    /// Ciphertext swap, bitflip, or AEAD/AAD authentication failure.
    CiphertextTamperOrSwap,
    /// Invalid or missing Ed25519 signature on a head, manifest, or fast-lane packet.
    InvalidSignature,
    /// Unsigned, forged, or tampered tombstone quarantined without deleting local state.
    ForgedTombstone,
    /// Remote device head or fast-lane sequence attempted to roll back.
    RollbackDetected,
    /// Remote device presented conflicting heads at the same sequence or broke prev-hash linkage.
    EquivocationDetected,
}

/// Detailed record of a security violation rejected by [`SyncEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityEvent {
    /// Backend that delivered the offending wire bytes.
    pub backend: BackendKind,
    /// Blinded remote path of the rejected object.
    pub path: String,
    /// Classified security violation kind.
    pub kind: SecurityViolationKind,
    /// Concise diagnostic message (never contains plaintext user data).
    pub detail: String,
}

/// Deterministic LWW CRDT record synchronized inside encrypted delta packs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRecord {
    /// Logical entity identifier (e.g., task UUID, event ID, habit ID).
    pub entity_id: String,
    /// Hybrid Logical Clock timestamp in Unix milliseconds.
    pub hlc_ms: i64,
    /// Blinded identifier of the authoring device (used for deterministic tie-breaking).
    pub author_device_blind: String,
    /// Opaque serialized entity state bytes.
    pub payload: Vec<u8>,
}

impl SyncRecord {
    fn wins_over(&self, existing: &Self) -> bool {
        if self.hlc_ms != existing.hlc_ms {
            return self.hlc_ms > existing.hlc_ms;
        }
        if self.author_device_blind != existing.author_device_blind {
            return self.author_device_blind > existing.author_device_blind;
        }
        blake3::hash(&self.payload).as_bytes() > blake3::hash(&existing.payload).as_bytes()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DeltaPackBody {
    device_id_blind: String,
    hlc_ms: i64,
    records: Vec<SyncRecord>,
}

/// Live drift-free clock anchor entry replicated over Fast-Lane (`fast/<hmac>.clock`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveClockEntry {
    /// Logical timer/stopwatch/Pomodoro identifier.
    pub clock_id: String,
    /// Hybrid Logical Clock timestamp of the last anchor transition (Unix ms).
    pub hlc_ms: i64,
    /// Blinded identifier of the device that emitted this transition.
    pub device_id_blind: String,
    /// Compact serialized `RunningAnchor` snapshot bytes.
    pub anchor_bytes: Vec<u8>,
}

impl LiveClockEntry {
    fn wins_over(&self, existing: &Self) -> bool {
        if self.hlc_ms != existing.hlc_ms {
            return self.hlc_ms > existing.hlc_ms;
        }
        if self.device_id_blind != existing.device_id_blind {
            return self.device_id_blind > existing.device_id_blind;
        }
        blake3::hash(&self.anchor_bytes).as_bytes()
            > blake3::hash(&existing.anchor_bytes).as_bytes()
    }
}

/// Alarm / timer occurrence dismissal record replicated over Fast-Lane (`OccurrenceAck`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OccurrenceAckEntry {
    /// Stable occurrence key (e.g., `"alarm-0700@2026-11-28"`).
    pub occurrence_key: String,
    /// Unix ms timestamp when the occurrence was acknowledged/dismissed.
    pub dismissed_at_ms: i64,
    /// Blinded identifier of the dismissing device.
    pub device_id_blind: String,
}

impl OccurrenceAckEntry {
    fn wins_over(&self, existing: &Self) -> bool {
        if self.dismissed_at_ms != existing.dismissed_at_ms {
            return self.dismissed_at_ms > existing.dismissed_at_ms;
        }
        self.device_id_blind > existing.device_id_blind
    }
}

/// Merged live clocks & alarm acknowledgements payload synced over Fast-Lane.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockFastLaneState {
    /// Active or paused live timer/Pomodoro anchors keyed by `clock_id`.
    pub running_anchors: BTreeMap<String, LiveClockEntry>,
    /// Dismissed alarm/timer occurrences keyed by `occurrence_key`.
    pub occurrence_acks: BTreeMap<String, OccurrenceAckEntry>,
}

impl ClockFastLaneState {
    /// Merges `other` into `self` using deterministic HLC + blinded-device-ID tie-breaking.
    pub fn merge_from(&mut self, other: &Self) {
        for (id, incoming) in &other.running_anchors {
            let replace = self
                .running_anchors
                .get(id)
                .is_none_or(|cur| incoming.wins_over(cur));
            if replace {
                self.running_anchors.insert(id.clone(), incoming.clone());
            }
        }
        for (key, incoming) in &other.occurrence_acks {
            let replace = self
                .occurrence_acks
                .get(key)
                .is_none_or(|cur| incoming.wins_over(cur));
            if replace {
                self.occurrence_acks.insert(key.clone(), incoming.clone());
            }
        }
    }
}

/// Converged local replica state managed by [`SyncEngine`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalReplicaState {
    /// Active non-deleted records keyed by `entity_id`.
    pub records: BTreeMap<String, SyncRecord>,
    /// Verified Ed25519-signed deletion tombstones keyed by `entity_id`.
    pub tombstones: BTreeMap<String, SignedTombstone>,
    /// Live `RunningAnchor` and `OccurrenceAck` fast-lane clock state.
    pub clocks_live: ClockFastLaneState,
    /// Decrypted content-addressed blob chunks keyed by 32-byte keyed BLAKE3 chunk ID.
    pub chunks: BTreeMap<[u8; 32], Vec<u8>>,
}

impl LocalReplicaState {
    fn apply_record(&mut self, record: SyncRecord) {
        if let Some(tomb) = self.tombstones.get(&record.entity_id)
            && tomb.hlc_ms >= record.hlc_ms
        {
            return;
        }
        let replace = self
            .records
            .get(&record.entity_id)
            .is_none_or(|cur| record.wins_over(cur));
        if replace {
            self.records.insert(record.entity_id.clone(), record);
        }
    }

    fn apply_verified_tombstone(&mut self, tombstone: SignedTombstone) {
        let replace = self
            .tombstones
            .get(&tombstone.entity_id)
            .is_none_or(|cur| tombstone.hlc_ms > cur.hlc_ms);
        if replace {
            self.tombstones
                .insert(tombstone.entity_id.clone(), tombstone.clone());
        }
        if let Some(existing) = self.records.get(&tombstone.entity_id)
            && tombstone.hlc_ms >= existing.hlc_ms
        {
            self.records.remove(&tombstone.entity_id);
        }
    }
}

/// Summary report returned by [`SyncEngine::sync_once`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Number of attached backends synced in this cycle.
    pub backends_synced: usize,
    /// Number of peer [`DeviceHead`] objects newly verified and applied.
    pub heads_applied: usize,
    /// Number of encrypted CRDT delta packs newly decrypted and merged.
    pub packs_merged: usize,
    /// Number of fast-lane live clock packets newly verified and merged.
    pub fast_lane_merged: usize,
    /// Number of verified Ed25519-signed tombstones applied.
    pub tombstones_applied: usize,
    /// Total number of encrypted objects uploaded across all attached backends.
    pub objects_pushed: usize,
    /// Security anomalies detected and rejected during pull verification.
    pub security_events: Vec<SecurityEvent>,
}

struct AttachedBackend {
    backend: Box<dyn SyncBackend>,
    cursor: Option<DeltaCursor>,
    remote_hashes: BTreeMap<RemotePath, [u8; 32]>,
    initialized: bool,
}

impl fmt::Debug for AttachedBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachedBackend")
            .field("kind", &self.backend.kind())
            .field("initialized", &self.initialized)
            .field("tracked_objects", &self.remote_hashes.len())
            .finish()
    }
}

/// Simultaneous multi-backend ECSP v1 sync orchestrator for a single local device.
///
/// Drives `1..N` attached [`SyncBackend`]s concurrently (for example OneDrive + Public GitHub),
/// verifying Ed25519 signatures, CBOR AAD bindings, anti-rollback/equivocation watermarks, and
/// mandatory tombstone signatures before merging any remote data or mirroring encrypted objects
/// across redundant backends.
#[derive(Debug)]
pub struct SyncEngine {
    device_id_blind: String,
    key_epoch: u32,
    hlc_ms: i64,
    local_head_seq: u64,
    local_prev_head_hash: [u8; 32],
    local_fast_seq: u64,
    replica: LocalReplicaState,
    watermarks: PeerWatermarkStore,
    backends: Vec<AttachedBackend>,
    published_pack_refs: BTreeSet<String>,
    published_chunk_refs: BTreeSet<String>,
    merged_packs: BTreeSet<String>,
    dirty_records: Vec<SyncRecord>,
    dirty_tombstones: Vec<SignedTombstone>,
    dirty_chunks: Vec<EncryptedChunk>,
    dirty_fast_lane: bool,
    verified_wire_cache: BTreeMap<RemotePath, Vec<u8>>,
    audit_log: Vec<AuditEvent>,
}

impl SyncEngine {
    /// Creates a new [`SyncEngine`] for `device_label` (immediately blinded via `keyring.blind_hex`).
    #[must_use]
    pub fn new(keyring: &VaultKeyring, device_label: &str, key_epoch: u32) -> Self {
        Self {
            device_id_blind: keyring.blind_hex(device_label),
            key_epoch,
            hlc_ms: 0,
            local_head_seq: 0,
            local_prev_head_hash: [0u8; 32],
            local_fast_seq: 0,
            replica: LocalReplicaState::default(),
            watermarks: PeerWatermarkStore::new(),
            backends: Vec::new(),
            published_pack_refs: BTreeSet::new(),
            published_chunk_refs: BTreeSet::new(),
            merged_packs: BTreeSet::new(),
            dirty_records: Vec::new(),
            dirty_tombstones: Vec::new(),
            dirty_chunks: Vec::new(),
            dirty_fast_lane: false,
            verified_wire_cache: BTreeMap::new(),
            audit_log: Vec::new(),
        }
    }

    /// Attaches a remote storage backend to this engine (supports 1..N simultaneous backends).
    pub fn attach_backend(&mut self, backend: Box<dyn SyncBackend>) {
        self.backends.push(AttachedBackend {
            backend,
            cursor: None,
            remote_hashes: BTreeMap::new(),
            initialized: false,
        });
    }

    /// Returns this device's 64-character lowercase hex blinded identifier.
    #[must_use]
    pub fn device_id_blind(&self) -> &str {
        &self.device_id_blind
    }

    /// Returns a read-only view of the converged local replica state.
    #[must_use]
    pub const fn replica(&self) -> &LocalReplicaState {
        &self.replica
    }

    /// Returns the peer anti-rollback and equivocation watermark store.
    #[must_use]
    pub const fn watermarks(&self) -> &PeerWatermarkStore {
        &self.watermarks
    }

    /// Returns the zero-plaintext Network & Crypto Inspector audit log.
    #[must_use]
    pub fn audit_log(&self) -> &[AuditEvent] {
        &self.audit_log
    }

    /// Records a local entity upsert and queues it for the next encrypted delta pack.
    pub fn upsert_record(&mut self, entity_id: impl Into<String>, payload: Vec<u8>, now_ms: i64) {
        let ts = self.advance_hlc(now_ms);
        let record = SyncRecord {
            entity_id: entity_id.into(),
            hlc_ms: ts,
            author_device_blind: self.device_id_blind.clone(),
            payload,
        };
        self.replica.apply_record(record.clone());
        self.dirty_records.push(record);
    }

    /// Permanently deletes `entity_id` locally and queues a mandatory Ed25519-signed tombstone.
    pub fn delete_record(&mut self, entity_id: impl Into<String>, now_ms: i64) {
        let ts = self.advance_hlc(now_ms);
        let tomb = SignedTombstone {
            entity_id: entity_id.into(),
            key_epoch: self.key_epoch,
            hlc_ms: ts,
        };
        self.replica.apply_verified_tombstone(tomb.clone());
        self.dirty_tombstones.push(tomb);
    }

    /// Updates a live Pomodoro/timer `RunningAnchor` over the zero-tick-spam Fast-Lane.
    pub fn update_running_anchor(
        &mut self,
        clock_id: impl Into<String>,
        anchor_bytes: Vec<u8>,
        now_ms: i64,
    ) {
        let ts = self.advance_hlc(now_ms);
        let entry = LiveClockEntry {
            clock_id: clock_id.into(),
            hlc_ms: ts,
            device_id_blind: self.device_id_blind.clone(),
            anchor_bytes,
        };
        self.replica
            .clocks_live
            .running_anchors
            .insert(entry.clock_id.clone(), entry);
        self.dirty_fast_lane = true;
    }

    /// Records an alarm/timer `OccurrenceAck` dismissal over the Fast-Lane.
    pub fn acknowledge_occurrence(&mut self, occurrence_key: impl Into<String>, now_ms: i64) {
        let ts = self.advance_hlc(now_ms);
        let entry = OccurrenceAckEntry {
            occurrence_key: occurrence_key.into(),
            dismissed_at_ms: ts,
            device_id_blind: self.device_id_blind.clone(),
        };
        self.replica
            .clocks_live
            .occurrence_acks
            .insert(entry.occurrence_key.clone(), entry);
        self.dirty_fast_lane = true;
    }

    /// Splits a binary attachment/audio payload into convergent encrypted ECSP blob chunks.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::ChunkReassembly`] or [`SyncError::Crypto`] on failure.
    pub fn store_blob(
        &mut self,
        keyring: &VaultKeyring,
        plaintext: &[u8],
    ) -> Result<Vec<[u8; 32]>, SyncError> {
        let chunks = split_into_chunks(keyring, self.key_epoch, plaintext, MAX_CHUNK_BYTES)?;
        let mut ids = Vec::with_capacity(chunks.len());
        for (chunk, slice) in chunks.iter().zip(if plaintext.is_empty() {
            vec![&[][..]]
        } else {
            plaintext.chunks(MAX_CHUNK_BYTES).collect()
        }) {
            self.replica.chunks.insert(chunk.chunk_id, slice.to_vec());
            ids.push(chunk.chunk_id);
        }
        self.dirty_chunks.extend(chunks);
        Ok(ids)
    }

    /// Reassembles a previously synced or stored blob from encrypted chunks in the cache.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::NotFound`] if any chunk is missing, or [`SyncError::ChunkReassembly`]
    /// / [`SyncError::Crypto`] on verification failure.
    pub fn read_blob(
        &self,
        keyring: &VaultKeyring,
        chunk_ids: &[[u8; 32]],
    ) -> Result<Vec<u8>, SyncError> {
        let mut wire_slices: Vec<&[u8]> = Vec::with_capacity(chunk_ids.len());
        for id in chunk_ids {
            let path = RemotePath::blob_chunk(&hex::encode(id))?;
            let wire = self
                .verified_wire_cache
                .get(&path)
                .ok_or_else(|| SyncError::NotFound(path.as_str().to_owned()))?;
            wire_slices.push(wire.as_slice());
        }
        reassemble_chunks(keyring, chunk_ids, &wire_slices)
    }

    /// Executes a complete simultaneous multi-backend sync cycle:
    /// 1. Pull from every attached backend -> verify signatures, AAD & anti-rollback -> decrypt & merge.
    /// 2. Seal dirty local delta packs, blob chunks, signed tombstones, device head, and fast-lane packet.
    /// 3. Push local updates and mirror verified encrypted objects across all attached backends.
    ///
    /// # Errors
    ///
    /// Propagates transport/crypto errors, and in [`SecurityHandling::StrictFail`] mode returns
    /// the exact security error ([`SyncError::RollbackDetected`],
    /// [`SyncError::EquivocationDetected`], [`SyncError::QuarantinedTombstone`], or
    /// [`SyncError::Crypto`]) immediately without modifying local state.
    pub fn sync_once(
        &mut self,
        keyring: &VaultKeyring,
        now_unix_secs: i64,
        security_handling: SecurityHandling,
    ) -> Result<SyncReport, SyncError> {
        let mut report = SyncReport {
            backends_synced: self.backends.len(),
            ..SyncReport::default()
        };

        // Phase 1: Pull and strictly verify from all attached backends.
        for idx in 0..self.backends.len() {
            self.pull_backend(idx, keyring, security_handling, &mut report)?;
        }

        // Phase 2: Seal dirty local state into ECSP v1 envelopes.
        self.seal_dirty_local_state(keyring, now_unix_secs)?;

        // Phase 3: Push & replicate verified encrypted objects to every attached backend.
        let commit_meta = CommitMeta::synthetic(now_unix_secs);
        for idx in 0..self.backends.len() {
            self.push_backend(idx, &commit_meta, &mut report)?;
        }

        Ok(report)
    }

    /// Records a LAN P2P fast-lane payload directly received via [`crate::lan_p2p::LanUdpNode`].
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] if the inner fast-lane state is malformed.
    pub fn apply_lan_fast_lane_payload(&mut self, payload: &[u8]) -> Result<(), SyncError> {
        let incoming: ClockFastLaneState = decode_cbor(payload)?;
        self.replica.clocks_live.merge_from(&incoming);
        self.audit_log.push(AuditEvent {
            backend: BackendKind::LanP2p,
            direction: AuditDirection::Download,
            path: String::from("lan://fast-lane"),
            byte_size: payload.len(),
            kind: AuditObjectClass::LanFrame,
        });
        Ok(())
    }

    /// Encodes the current local `clocks_live` state for direct LAN P2P broadcast.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::Serialization`] if CBOR encoding fails.
    pub fn encode_lan_fast_lane_payload(&self) -> Result<Vec<u8>, SyncError> {
        encode_cbor(&self.replica.clocks_live)
    }

    fn advance_hlc(&mut self, now_ms: i64) -> i64 {
        let next = self.hlc_ms.saturating_add(1).max(now_ms);
        self.hlc_ms = next;
        next
    }

    fn pull_backend(
        &mut self,
        idx: usize,
        keyring: &VaultKeyring,
        security_handling: SecurityHandling,
        report: &mut SyncReport,
    ) -> Result<(), SyncError> {
        if !self.backends[idx].initialized {
            self.backends[idx].backend.init_or_verify_root()?;
            self.backends[idx].initialized = true;
        }
        let kind = self.backends[idx].backend.kind();

        // Attempt incremental delta; fall back to full list_paths if cursor expired (410 Gone).
        let cursor = self.backends[idx].cursor.clone();
        let delta = self.backends[idx].backend.delta_since(cursor.as_ref())?;
        let candidate_paths: Vec<RemotePath> = match delta.mode {
            DeltaSyncMode::Incremental => {
                self.backends[idx].cursor = delta.next_cursor;
                delta
                    .changes
                    .into_iter()
                    .filter_map(|c| match c {
                        crate::backends::DeltaChange::Upserted(p) => Some(p),
                        crate::backends::DeltaChange::Deleted(p) => {
                            self.backends[idx].remote_hashes.remove(&p);
                            None
                        }
                    })
                    .collect()
            }
            DeltaSyncMode::FullReconcileRequired => {
                self.backends[idx].cursor = None;
                self.backends[idx].backend.list_paths("")?
            }
        };

        // Partition by path kind so heads are verified first, then packs/chunks, fast-lane, tombstones.
        let mut manifests = Vec::new();
        let mut heads = Vec::new();
        let mut fast_lanes = Vec::new();
        let mut tombstones = Vec::new();
        let mut direct_packs = Vec::new();
        let mut direct_chunks = Vec::new();

        for path in candidate_paths {
            match path.kind() {
                RemotePathKind::Manifest => manifests.push(path),
                RemotePathKind::Head => heads.push(path),
                RemotePathKind::ClockFastLane => fast_lanes.push(path),
                RemotePathKind::Tombstone => tombstones.push(path),
                RemotePathKind::Pack => direct_packs.push(path),
                RemotePathKind::BlobChunk => direct_chunks.push(path),
                RemotePathKind::Inbox => {}
            }
        }

        // 1. Verify manifest if present.
        for path in manifests {
            let wire = self.download_audited(idx, &path)?;
            match VaultManifest::open_verified(keyring, &wire) {
                Ok(_manifest) => {
                    self.record_verified_object(idx, path, wire);
                }
                Err(err) => {
                    self.handle_security_error(
                        kind,
                        &path,
                        wire.len(),
                        err,
                        security_handling,
                        report,
                    )?;
                }
            }
        }

        // 2. Verify signed device heads + anti-rollback/equivocation watermarks.
        let mut referenced_packs: BTreeSet<RemotePath> = BTreeSet::new();
        let mut referenced_chunks: BTreeSet<RemotePath> = BTreeSet::new();

        for path in heads {
            let wire = self.download_audited(idx, &path)?;
            let (head, head_hash) = match DeviceHead::open_verified(keyring, &path, &wire) {
                Ok(verified) => verified,
                Err(err) => {
                    self.handle_security_error(
                        kind,
                        &path,
                        wire.len(),
                        err,
                        security_handling,
                        report,
                    )?;
                    continue;
                }
            };

            // Self-head does not trigger peer rollback; still verify signature & AAD above.
            if head.device_id_blind != self.device_id_blind {
                match self.watermarks.verify_and_advance_head(&head, head_hash) {
                    Ok(HeadAdvanceOutcome::Advanced) => {
                        report.heads_applied += 1;
                    }
                    Ok(HeadAdvanceOutcome::AlreadySeen) => {}
                    Err(err) => {
                        self.handle_security_error(
                            kind,
                            &path,
                            wire.len(),
                            err,
                            security_handling,
                            report,
                        )?;
                        continue;
                    }
                }
            }

            for pack_ref in &head.pack_refs {
                if let Ok(p) = RemotePath::parse(pack_ref) {
                    referenced_packs.insert(p);
                }
            }
            for chunk_ref in &head.chunk_refs {
                if let Ok(p) = RemotePath::parse(chunk_ref) {
                    referenced_chunks.insert(p);
                }
            }
            self.hlc_ms = self.hlc_ms.max(head.hlc_max_ms);
            self.record_verified_object(idx, path, wire);
        }

        // Also include packs/chunks observed directly on the backend (e.g., incremental updates).
        for p in direct_packs {
            referenced_packs.insert(p);
        }
        for c in direct_chunks {
            referenced_chunks.insert(c);
        }

        // 3. Fetch, decrypt, verify AAD, and merge encrypted delta packs.
        for path in referenced_packs {
            if self.merged_packs.contains(path.as_str()) {
                // Still track that this backend already holds this pack if it came from delta.
                if let Some(existing) = self.verified_wire_cache.get(&path) {
                    let digest = *blake3::hash(existing).as_bytes();
                    self.backends[idx].remote_hashes.insert(path, digest);
                }
                continue;
            }
            let wire = match self.download_audited(idx, &path) {
                Ok(bytes) => bytes,
                Err(SyncError::NotFound(_)) => continue,
                Err(err) => return Err(err),
            };
            let plain = match open_delta_pack(keyring, &path, &wire) {
                Ok(p) => p,
                Err(err) => {
                    self.handle_security_error(
                        kind,
                        &path,
                        wire.len(),
                        err,
                        security_handling,
                        report,
                    )?;
                    continue;
                }
            };
            let body: DeltaPackBody = decode_cbor(&plain)?;
            self.hlc_ms = self.hlc_ms.max(body.hlc_ms);
            for rec in body.records {
                self.hlc_ms = self.hlc_ms.max(rec.hlc_ms);
                self.replica.apply_record(rec);
            }
            self.merged_packs.insert(path.as_str().to_owned());
            self.record_verified_object(idx, path, wire);
            report.packs_merged += 1;
        }

        // 4. Fetch & verify encrypted content-addressed blob chunks.
        for path in referenced_chunks {
            if self.verified_wire_cache.contains_key(&path) {
                continue;
            }
            let wire = match self.download_audited(idx, &path) {
                Ok(bytes) => bytes,
                Err(SyncError::NotFound(_)) => continue,
                Err(err) => return Err(err),
            };
            let Some(hex_id) = path.embedded_hex_id() else {
                continue;
            };
            let mut chunk_id = [0u8; 32];
            if hex::decode_to_slice(&hex_id, &mut chunk_id).is_err() {
                continue;
            }
            match reassemble_chunks(keyring, &[chunk_id], &[wire.as_slice()]) {
                Ok(plain) => {
                    self.replica.chunks.insert(chunk_id, plain);
                    self.record_verified_object(idx, path, wire);
                }
                Err(err) => {
                    self.handle_security_error(
                        kind,
                        &path,
                        wire.len(),
                        err,
                        security_handling,
                        report,
                    )?;
                }
            }
        }

        // 5. Fetch & verify signed Fast-Lane live clock packets (`fast/<hmac>.clock`).
        for path in fast_lanes {
            let wire = self.download_audited(idx, &path)?;
            let packet = match ClockFastLanePacket::open_verified(keyring, &path, &wire) {
                Ok(p) => p,
                Err(err) => {
                    self.handle_security_error(
                        kind,
                        &path,
                        wire.len(),
                        err,
                        security_handling,
                        report,
                    )?;
                    continue;
                }
            };
            if packet.device_id_blind != self.device_id_blind {
                match self.watermarks.verify_and_advance_fast(&packet) {
                    Ok(FastAdvanceOutcome::Advanced) => {
                        let incoming_state: ClockFastLaneState =
                            decode_cbor(&packet.clocks_live_bytes)?;
                        self.replica.clocks_live.merge_from(&incoming_state);
                        self.hlc_ms = self.hlc_ms.max(packet.hlc_ms);
                        report.fast_lane_merged += 1;
                    }
                    Ok(FastAdvanceOutcome::AlreadySeen) => {}
                    Err(err) => {
                        self.handle_security_error(
                            kind,
                            &path,
                            wire.len(),
                            err,
                            security_handling,
                            report,
                        )?;
                        continue;
                    }
                }
            }
            self.record_verified_object(idx, path, wire);
        }

        // 6. Fetch & strictly verify Ed25519-signed deletion tombstones.
        // Unsigned or forged tombstones are quarantined and NEVER delete local state.
        for path in tombstones {
            let wire = self.download_audited(idx, &path)?;
            match SignedTombstone::open_verified(keyring, &path, &wire) {
                Ok(tomb) => {
                    self.hlc_ms = self.hlc_ms.max(tomb.hlc_ms);
                    self.replica.apply_verified_tombstone(tomb);
                    self.record_verified_object(idx, path, wire);
                    report.tombstones_applied += 1;
                }
                Err(err) => {
                    self.handle_security_error(
                        kind,
                        &path,
                        wire.len(),
                        err,
                        security_handling,
                        report,
                    )?;
                }
            }
        }

        Ok(())
    }

    fn seal_dirty_local_state(
        &mut self,
        keyring: &VaultKeyring,
        now_unix_secs: i64,
    ) -> Result<(), SyncError> {
        // Ensure manifest exists in cache.
        let manifest_path = RemotePath::manifest();
        if !self.verified_wire_cache.contains_key(&manifest_path) {
            let manifest =
                VaultManifest::new(keyring, self.key_epoch, now_unix_secs.saturating_mul(1000));
            let (path, wire) = manifest.seal(keyring)?;
            self.verified_wire_cache.insert(path, wire);
        }

        let mut head_dirty = false;

        if !self.dirty_records.is_empty() {
            let records = std::mem::take(&mut self.dirty_records);
            let body = DeltaPackBody {
                device_id_blind: self.device_id_blind.clone(),
                hlc_ms: self.hlc_ms,
                records,
            };
            let plain = encode_cbor(&body)?;
            let (pack_path, _pack_id, wire) = seal_delta_pack(keyring, self.key_epoch, &plain)?;
            self.published_pack_refs
                .insert(pack_path.as_str().to_owned());
            self.merged_packs.insert(pack_path.as_str().to_owned());
            self.verified_wire_cache.insert(pack_path, wire);
            head_dirty = true;
        }

        if !self.dirty_chunks.is_empty() {
            let chunks = std::mem::take(&mut self.dirty_chunks);
            for chunk in chunks {
                self.published_chunk_refs
                    .insert(chunk.path.as_str().to_owned());
                self.verified_wire_cache
                    .insert(chunk.path, chunk.wire_bytes);
            }
            head_dirty = true;
        }

        if !self.dirty_tombstones.is_empty() {
            let tombs = std::mem::take(&mut self.dirty_tombstones);
            for tomb in tombs {
                let (path, wire) = tomb.seal(keyring)?;
                self.verified_wire_cache.insert(path, wire);
            }
            head_dirty = true;
        }

        if head_dirty {
            self.local_head_seq = self.local_head_seq.saturating_add(1);
            let pack_refs: Vec<String> = self.published_pack_refs.iter().cloned().collect();
            let chunk_refs: Vec<String> = self.published_chunk_refs.iter().cloned().collect();

            let mut leaf_hashes = Vec::with_capacity(pack_refs.len() + chunk_refs.len());
            for r in pack_refs.iter().chain(chunk_refs.iter()) {
                leaf_hashes.push(*blake3::hash(r.as_bytes()).as_bytes());
            }
            let merkle_root = compute_merkle_root(&leaf_hashes);

            let head = DeviceHead {
                device_id_blind: self.device_id_blind.clone(),
                head_seq: self.local_head_seq,
                prev_head_hash: self.local_prev_head_hash,
                merkle_root,
                hlc_max_ms: self.hlc_ms,
                key_epoch: self.key_epoch,
                pack_refs,
                chunk_refs,
            };
            let head_hash = head.canonical_hash()?;
            let (head_path, head_wire) = head.seal(keyring)?;
            self.local_prev_head_hash = head_hash;
            self.verified_wire_cache.insert(head_path, head_wire);
        }

        if self.dirty_fast_lane {
            self.dirty_fast_lane = false;
            self.local_fast_seq = self.local_fast_seq.saturating_add(1);
            let clocks_live_bytes = encode_cbor(&self.replica.clocks_live)?;
            let packet = ClockFastLanePacket {
                device_id_blind: self.device_id_blind.clone(),
                seq: self.local_fast_seq,
                hlc_ms: self.hlc_ms,
                clocks_live_bytes,
            };
            let (fast_path, fast_wire) = packet.seal(keyring, self.key_epoch)?;
            self.verified_wire_cache.insert(fast_path, fast_wire);
        }

        Ok(())
    }

    fn push_backend(
        &mut self,
        idx: usize,
        commit_meta: &CommitMeta,
        report: &mut SyncReport,
    ) -> Result<(), SyncError> {
        let kind = self.backends[idx].backend.kind();
        let mut to_push = Vec::new();
        let mut hashes_to_record = Vec::new();

        for (path, wire) in &self.verified_wire_cache {
            let wire_hash = *blake3::hash(wire).as_bytes();
            let already_present = self.backends[idx]
                .remote_hashes
                .get(path)
                .is_some_and(|h| *h == wire_hash);
            if !already_present {
                to_push.push(PutItem::new(path.clone(), wire.clone()));
                hashes_to_record.push((path.clone(), wire_hash, wire.len()));
            }
        }

        if to_push.is_empty() {
            return Ok(());
        }

        self.backends[idx]
            .backend
            .put_batch(&to_push, commit_meta)?;

        for (path, wire_hash, byte_size) in hashes_to_record {
            self.backends[idx]
                .remote_hashes
                .insert(path.clone(), wire_hash);
            self.audit_log.push(AuditEvent {
                backend: kind,
                direction: AuditDirection::Upload,
                path: path.as_str().to_owned(),
                byte_size,
                kind: AuditObjectClass::from(path.kind()),
            });
            report.objects_pushed += 1;
        }
        Ok(())
    }

    fn download_audited(&mut self, idx: usize, path: &RemotePath) -> Result<Vec<u8>, SyncError> {
        let kind = self.backends[idx].backend.kind();
        let bytes = self.backends[idx].backend.get_bytes(path)?;
        self.audit_log.push(AuditEvent {
            backend: kind,
            direction: AuditDirection::Download,
            path: path.as_str().to_owned(),
            byte_size: bytes.len(),
            kind: AuditObjectClass::from(path.kind()),
        });
        Ok(bytes)
    }

    fn record_verified_object(&mut self, idx: usize, path: RemotePath, wire: Vec<u8>) {
        let digest = *blake3::hash(&wire).as_bytes();
        self.backends[idx]
            .remote_hashes
            .insert(path.clone(), digest);
        self.verified_wire_cache.insert(path, wire);
    }

    fn handle_security_error(
        &mut self,
        backend: BackendKind,
        path: &RemotePath,
        byte_size: usize,
        err: SyncError,
        security_handling: SecurityHandling,
        report: &mut SyncReport,
    ) -> Result<(), SyncError> {
        let violation_kind = match &err {
            SyncError::RollbackDetected { .. } => SecurityViolationKind::RollbackDetected,
            SyncError::EquivocationDetected { .. } => SecurityViolationKind::EquivocationDetected,
            SyncError::QuarantinedTombstone { .. } => SecurityViolationKind::ForgedTombstone,
            SyncError::InvalidSignature { .. } => SecurityViolationKind::InvalidSignature,
            _ => SecurityViolationKind::CiphertextTamperOrSwap,
        };

        self.audit_log.push(AuditEvent {
            backend,
            direction: AuditDirection::Rejected,
            path: path.as_str().to_owned(),
            byte_size,
            kind: AuditObjectClass::from(path.kind()),
        });
        report.security_events.push(SecurityEvent {
            backend,
            path: path.as_str().to_owned(),
            kind: violation_kind,
            detail: err.to_string(),
        });

        match security_handling {
            SecurityHandling::StrictFail => Err(err),
            SecurityHandling::QuarantineAndReport => Ok(()),
        }
    }
}
