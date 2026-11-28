//! Adversarial 5-device chaos simulator for ECSP v1 multi-backend sync & LAN P2P.
//!
//! Verifies:
//! 1. Five devices editing concurrently while going offline/online across two simultaneous
//!    backends (`OneDrive` + `GitHubPublic`) converge to the exact same state.
//! 2. Concurrent Pomodoro `RunningAnchor` transitions and `OccurrenceAck` alarm dismissals
//!    converge cleanly over Fast-Lane (`fast/<hmac>.clock`) and `< 100 ms` LAN UDP loopback.
//! 3. Malicious server ciphertext swapping is caught via CBOR AAD.
//! 4. Forced rollback attack is caught via [`PeerWatermarkStore`].
//! 5. Equivocation attack is caught via [`PeerWatermarkStore`].
//! 6. Forged / unsigned deletion tombstones are quarantined and NEVER delete local state.
//! 7. Public GitHub hardening audit proves zero plaintext leakage, zero unblinded paths,
//!    synthetic `"sync"` commit metadata, quantized timestamps, and `>= 4 KiB` PADME padding
//!    on every remote object, plus zero plaintext in the Network & Crypto Inspector log.

use std::time::{Duration, Instant};

use ecclesia_crypto::{
    EcspEnvelope, ObjectKind, PADME_MIN_LEN, RecoveryMnemonic, VaultKeyring, WordCount,
};
use ecclesia_sync::{
    AuditDirection, BackendKind, DeviceHead, LanFrameKind, LanUdpNode, MemoryBackend, RemotePath,
    SYNTHETIC_AUTHOR_EMAIL, SYNTHETIC_AUTHOR_NAME, SYNTHETIC_COMMIT_MESSAGE, SecurityHandling,
    SecurityViolationKind, SyncEngine, SyncError, audit_public_payload, compute_merkle_root,
};

fn shared_vault_keyring() -> VaultKeyring {
    let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
    VaultKeyring::from_mnemonic(&mnemonic, Some("ecclesia-chaos-passphrase")).unwrap()
}

#[test]
fn five_device_multi_backend_offline_online_convergence_and_public_github_audit() {
    let keyring = shared_vault_keyring();

    // Two distinct shared remote backends: OneDrive + Public GitHub (Public-Repo Hardening ON!).
    let onedrive_hub = MemoryBackend::new(BackendKind::OneDrive);
    let github_public_hub = MemoryBackend::new(BackendKind::GitHubPublic);

    // 5 devices with mixed topologies:
    // - dev-1: OneDrive only
    // - dev-2: OneDrive + GitHubPublic (simultaneous multi-backend bridge!)
    // - dev-3: GitHubPublic only
    // - dev-4: OneDrive + GitHubPublic (simultaneous multi-backend bridge!)
    // - dev-5: GitHubPublic only (starts offline, joins late)
    let mut devices: Vec<SyncEngine> = (1..=5)
        .map(|i| SyncEngine::new(&keyring, &format!("device-{i}"), 1))
        .collect();

    devices[0].attach_backend(Box::new(onedrive_hub.clone_handle()));
    devices[1].attach_backend(Box::new(onedrive_hub.clone_handle()));
    devices[1].attach_backend(Box::new(github_public_hub.clone_handle()));
    devices[2].attach_backend(Box::new(github_public_hub.clone_handle()));
    devices[3].attach_backend(Box::new(onedrive_hub.clone_handle()));
    devices[3].attach_backend(Box::new(github_public_hub.clone_handle()));
    devices[4].attach_backend(Box::new(github_public_hub.clone_handle()));

    // Concurrent offline edits across all 5 devices, including overlapping keys and sensitive titles.
    let secret_phrases = [
        "CONFIDENTIAL_COUNSELING_NOTE_ALPHA",
        "SECRET_TAX_PREP_TASK_BETA",
        "PRIVATE_JOURNAL_GAMMA",
        "SHARED_AGENDA_CONFLICT_DELTA",
        "ALARM_WAKEUP_0530_EPSILON",
    ];

    devices[0].upsert_record("task-1", secret_phrases[0].as_bytes().to_vec(), 10_000);
    devices[0].upsert_record("shared-task", b"version-from-dev1".to_vec(), 10_100);
    devices[0].upsert_record("to-be-deleted", b"temporary item".to_vec(), 10_050);

    devices[1].upsert_record("task-2", secret_phrases[1].as_bytes().to_vec(), 10_200);
    devices[1].upsert_record("shared-task", b"version-from-dev2-winner".to_vec(), 10_500);

    devices[2].upsert_record("task-3", secret_phrases[2].as_bytes().to_vec(), 10_300);
    devices[3].upsert_record("task-4", secret_phrases[3].as_bytes().to_vec(), 10_400);
    // Device 3 stores a multi-chunk encrypted attachment blob.
    let attachment = vec![0xABu8; 9_000];
    let attachment_chunk_ids = devices[3].store_blob(&keyring, &attachment).unwrap();

    // Device 5 stays offline initially, edits a task, and later issues a legitimate signed delete.
    devices[4].upsert_record("task-5", secret_phrases[4].as_bytes().to_vec(), 10_600);
    devices[4].delete_record("to-be-deleted", 10_900);

    // Concurrent Pomodoro RunningAnchor updates + OccurrenceAck alarm dismissal over Fast-Lane.
    devices[0].update_running_anchor(
        "pomodoro-focus",
        b"running:25m:anchor=10000".to_vec(),
        10_000,
    );
    devices[2].update_running_anchor(
        "pomodoro-focus",
        b"paused:18m12s:anchor=10800".to_vec(),
        10_800,
    );
    devices[4].acknowledge_occurrence("morning-alarm@2026-11-28T05:30", 10_950);

    // Staggered offline/online sync rounds across both backends.
    let base_ts = 1_735_689_600 + 4_321;
    // Round 1: devices 1, 2, 3 come online.
    devices[0]
        .sync_once(&keyring, base_ts, SecurityHandling::StrictFail)
        .unwrap();
    devices[1]
        .sync_once(&keyring, base_ts + 10, SecurityHandling::StrictFail)
        .unwrap();
    devices[2]
        .sync_once(&keyring, base_ts + 20, SecurityHandling::StrictFail)
        .unwrap();

    // Round 2: devices 4 and 5 come online and bridge across both backends.
    devices[3]
        .sync_once(&keyring, base_ts + 30, SecurityHandling::StrictFail)
        .unwrap();
    devices[4]
        .sync_once(&keyring, base_ts + 40, SecurityHandling::StrictFail)
        .unwrap();

    // Round 3 & 4: full convergence pass across all 5 devices.
    for round in 0..2 {
        for (i, dev) in devices.iter_mut().enumerate() {
            let report = dev
                .sync_once(
                    &keyring,
                    base_ts + 100 + (round * 20) + (i as i64),
                    SecurityHandling::StrictFail,
                )
                .unwrap();
            assert!(
                report.security_events.is_empty(),
                "honest sync should have zero security rejections"
            );
        }
    }

    // Assert exact 5-way convergence across records, signed tombstones, and Fast-Lane clocks!
    let reference = devices[0].replica().clone();
    assert_eq!(reference.records.len(), 6, "5 unique tasks + 1 shared-task");
    assert!(
        !reference.records.contains_key("to-be-deleted"),
        "verified signed tombstone must delete target entity"
    );
    assert_eq!(
        reference.records["shared-task"].payload,
        b"version-from-dev2-winner"
    );
    assert_eq!(
        reference.clocks_live.running_anchors["pomodoro-focus"].anchor_bytes,
        b"paused:18m12s:anchor=10800"
    );
    assert!(
        reference
            .clocks_live
            .occurrence_acks
            .contains_key("morning-alarm@2026-11-28T05:30")
    );

    for (idx, dev) in devices.iter().enumerate() {
        assert_eq!(
            dev.replica().records,
            reference.records,
            "device {} records diverged",
            idx + 1
        );
        assert_eq!(
            dev.replica().tombstones,
            reference.tombstones,
            "device {} tombstones diverged",
            idx + 1
        );
        assert_eq!(
            dev.replica().clocks_live,
            reference.clocks_live,
            "device {} fast-lane clocks diverged",
            idx + 1
        );
        // Every device can reassemble the encrypted blob originally uploaded by device 4.
        let restored = dev.read_blob(&keyring, &attachment_chunk_ids).unwrap();
        assert_eq!(restored, attachment);
    }

    // Public GitHub Hardening Audit:
    // 1. Every single object stored on Public GitHub passes strict blinded-path + ECSP magic + >= 4 KiB PADME audit.
    // 2. Zero plaintext secret strings appear in ANY remote path or wire ciphertext.
    // 3. Every Git commit recorded on Public GitHub uses synthetic "sync" author/email/message & epoch 0 timestamp.
    let public_objects = github_public_hub.snapshot_objects();
    assert!(!public_objects.is_empty());
    for (path, wire_bytes) in &public_objects {
        let audit = audit_public_payload(path, wire_bytes)
            .unwrap_or_else(|e| panic!("public audit failed on {path}: {e}"));
        assert!(
            audit.padded_bucket_bytes >= PADME_MIN_LEN,
            "object {path} violated 4 KiB PADME floor"
        );
        for secret in &secret_phrases {
            assert!(
                !path.contains(secret),
                "secret leaked in public path {path}"
            );
            assert!(
                !wire_bytes
                    .windows(secret.len())
                    .any(|w| w == secret.as_bytes()),
                "secret plaintext leaked in public ciphertext at {path}"
            );
        }
    }

    let public_commits = github_public_hub.recorded_commits();
    assert!(!public_commits.is_empty());
    for commit in &public_commits {
        assert_eq!(commit.author_name, SYNTHETIC_AUTHOR_NAME);
        assert_eq!(commit.author_email, SYNTHETIC_AUTHOR_EMAIL);
        assert_eq!(commit.message, SYNTHETIC_COMMIT_MESSAGE);
        assert_eq!(commit.timestamp_unix_secs, 0);
    }

    // Network & Crypto Inspector log check: zero plaintext leaked anywhere in audit events.
    for dev in &devices {
        assert!(!dev.audit_log().is_empty());
        for ev in dev.audit_log() {
            assert!(
                RemotePath::parse(&ev.path).is_ok(),
                "audit path must be strictly blinded: {}",
                ev.path
            );
            for secret in &secret_phrases {
                assert!(!ev.path.contains(secret));
            }
        }
    }
}

#[test]
fn malicious_server_ciphertext_swap_is_caught_via_cbor_aad() {
    let keyring = shared_vault_keyring();
    let hub = MemoryBackend::new(BackendKind::OneDrive);

    let mut dev_a = SyncEngine::new(&keyring, "dev-a", 1);
    let mut dev_b = SyncEngine::new(&keyring, "dev-b", 1);
    dev_a.attach_backend(Box::new(hub.clone_handle()));
    dev_b.attach_backend(Box::new(hub.clone_handle()));

    // Dev A publishes two separate delta packs across two sync cycles.
    dev_a.upsert_record("task-alpha", b"alpha".to_vec(), 1_000);
    dev_a
        .sync_once(&keyring, 1_700_000_000, SecurityHandling::StrictFail)
        .unwrap();
    dev_a.upsert_record("task-beta", b"beta".to_vec(), 2_000);
    dev_a
        .sync_once(&keyring, 1_700_000_010, SecurityHandling::StrictFail)
        .unwrap();

    // Malicious server swaps the ciphertexts of the two valid encrypted delta packs!
    let packs: Vec<RemotePath> = hub
        .snapshot_objects()
        .keys()
        .filter(|k| k.starts_with("packs/"))
        .map(|k| RemotePath::parse(k).unwrap())
        .collect();
    assert_eq!(packs.len(), 2);
    hub.inject_swap_ciphertext(&packs[0], &packs[1]).unwrap();

    // Dev B pulls in StrictFail mode -> MUST reject via Poly1305 CBOR AAD mismatch!
    let err = dev_b
        .sync_once(&keyring, 1_700_000_020, SecurityHandling::StrictFail)
        .expect_err("ciphertext swap must fail AAD authentication");
    assert!(
        matches!(err, SyncError::Crypto(_)),
        "expected Crypto AEAD/AAD error, got {err:?}"
    );
    assert!(
        dev_b.replica().records.is_empty(),
        "no tampered records may be merged"
    );
    assert!(
        dev_b
            .audit_log()
            .iter()
            .any(|e| e.direction == AuditDirection::Rejected)
    );
}

#[test]
fn forced_rollback_and_equivocation_attacks_are_caught_by_watermark_store() {
    let keyring = shared_vault_keyring();
    let hub = MemoryBackend::new(BackendKind::OneDrive);

    let mut dev_a = SyncEngine::new(&keyring, "dev-a", 1);
    let mut dev_b = SyncEngine::new(&keyring, "dev-b", 1);
    dev_a.attach_backend(Box::new(hub.clone_handle()));
    dev_b.attach_backend(Box::new(hub.clone_handle()));

    // Seq 1
    dev_a.upsert_record("task-1", b"v1".to_vec(), 1_000);
    dev_a
        .sync_once(&keyring, 1_700_000_000, SecurityHandling::StrictFail)
        .unwrap();
    let head_path = RemotePath::head(dev_a.device_id_blind()).unwrap();
    let seq1_head_wire = hub.snapshot_objects()[head_path.as_str()].clone();

    // Seq 2
    dev_a.upsert_record("task-2", b"v2".to_vec(), 2_000);
    dev_a
        .sync_once(&keyring, 1_700_000_010, SecurityHandling::StrictFail)
        .unwrap();

    // Dev B legitimately syncs up to Seq 2.
    dev_b
        .sync_once(&keyring, 1_700_000_020, SecurityHandling::StrictFail)
        .unwrap();
    assert_eq!(dev_b.replica().records.len(), 2);

    // ATTACK 1: Malicious server rolls back dev-a's head on the server to Seq 1!
    hub.inject_raw_overwrite(&head_path, seq1_head_wire);
    let rollback_err = dev_b
        .sync_once(&keyring, 1_700_000_030, SecurityHandling::StrictFail)
        .expect_err("rollback to seq 1 must be detected");
    assert!(
        matches!(
            rollback_err,
            SyncError::RollbackDetected {
                seen_seq: 2,
                incoming_seq: 1,
                ..
            }
        ),
        "expected RollbackDetected(seen=2, incoming=1), got {rollback_err:?}"
    );

    // ATTACK 2: Equivocation — conflicting validly-signed head at the SAME seq 2!
    let equivocating_head = DeviceHead {
        device_id_blind: dev_a.device_id_blind().to_owned(),
        head_seq: 2,
        prev_head_hash: [0x11u8; 32],
        merkle_root: compute_merkle_root(&[[0x22u8; 32]]),
        hlc_max_ms: 9_999,
        key_epoch: 1,
        pack_refs: vec![],
        chunk_refs: vec![],
    };
    let (_p, equiv_wire) = equivocating_head.seal(&keyring).unwrap();
    hub.inject_raw_overwrite(&head_path, equiv_wire);

    let equiv_err = dev_b
        .sync_once(&keyring, 1_700_000_040, SecurityHandling::StrictFail)
        .expect_err("equivocating head at seq 2 must be detected");
    assert!(
        matches!(equiv_err, SyncError::EquivocationDetected { seq: 2, .. }),
        "expected EquivocationDetected(seq=2), got {equiv_err:?}"
    );
}

#[test]
fn forged_and_unsigned_tombstones_are_quarantined_and_never_delete_local_state() {
    let keyring = shared_vault_keyring();
    let attacker_keyring = shared_vault_keyring();
    let hub = MemoryBackend::new(BackendKind::OneDrive);

    let mut dev_a = SyncEngine::new(&keyring, "dev-a", 1);
    let mut dev_b = SyncEngine::new(&keyring, "dev-b", 1);
    dev_a.attach_backend(Box::new(hub.clone_handle()));
    dev_b.attach_backend(Box::new(hub.clone_handle()));

    dev_a.upsert_record("precious-sermon", b"do not delete me".to_vec(), 1_000);
    dev_a
        .sync_once(&keyring, 1_700_000_000, SecurityHandling::StrictFail)
        .unwrap();
    dev_b
        .sync_once(&keyring, 1_700_000_010, SecurityHandling::StrictFail)
        .unwrap();
    assert!(dev_b.replica().records.contains_key("precious-sermon"));

    // ATTACK 1: Forged tombstone signed by a different vault keypair!
    let forged_tomb = ecclesia_sync::SignedTombstone {
        entity_id: String::from("precious-sermon"),
        key_epoch: 1,
        hlc_ms: 99_999,
    };
    let (forged_path, forged_wire) = forged_tomb.seal(&attacker_keyring).unwrap();
    hub.inject_raw_overwrite(&forged_path, forged_wire);

    // ATTACK 2: Unsigned garbage / wrong-kind envelope planted at a tombstone path!
    let unsigned_path = RemotePath::tombstone(&"f".repeat(64)).unwrap();
    let unsigned_env = EcspEnvelope::seal_unsigned(
        &keyring,
        ObjectKind::DeltaPack,
        unsigned_path.object_id(),
        1,
        b"fake unsigned delete",
    )
    .unwrap();
    hub.inject_raw_overwrite(&unsigned_path, unsigned_env.encode().unwrap());

    // StrictFail rejects immediately without deleting local data.
    let strict_err = dev_b
        .sync_once(&keyring, 1_700_000_020, SecurityHandling::StrictFail)
        .expect_err("forged tombstone must fail strict verification");
    assert!(matches!(strict_err, SyncError::QuarantinedTombstone { .. }));
    assert!(dev_b.replica().records.contains_key("precious-sermon"));

    // QuarantineAndReport quarantines BOTH forged tombstones and preserves local data!
    hub.inject_cursor_reset();
    let report = dev_b
        .sync_once(
            &keyring,
            1_700_000_030,
            SecurityHandling::QuarantineAndReport,
        )
        .unwrap();
    assert_eq!(report.tombstones_applied, 0);
    assert_eq!(report.security_events.len(), 2);
    assert!(
        report
            .security_events
            .iter()
            .all(|e| e.kind == SecurityViolationKind::ForgedTombstone)
    );
    assert_eq!(
        dev_b.replica().records["precious-sermon"].payload,
        b"do not delete me"
    );
}

#[test]
fn lan_p2p_udp_propagates_live_pomodoro_and_alarm_dismissal_under_100ms() {
    let keyring = shared_vault_keyring();
    let mut desktop = SyncEngine::new(&keyring, "desktop", 1);
    let mut phone = SyncEngine::new(&keyring, "phone", 1);

    desktop.update_running_anchor("pomodoro-1", b"running:25m".to_vec(), 50_000);
    desktop.acknowledge_occurrence("alarm-0600@2026-11-28", 50_010);

    let desktop_node = LanUdpNode::bind_loopback(keyring.blind_id("desktop")).unwrap();
    let mut phone_node = LanUdpNode::bind_loopback(keyring.blind_id("phone")).unwrap();

    let payload = desktop.encode_lan_fast_lane_payload().unwrap();
    let start = Instant::now();
    desktop_node
        .send_frame_to(
            &keyring,
            phone_node.local_addr().unwrap(),
            LanFrameKind::ClockFastLane,
            &payload,
        )
        .unwrap();
    let (_src, frame) = phone_node
        .recv_frame(&keyring)
        .unwrap()
        .expect("phone must receive LAN fast-lane frame");
    phone.apply_lan_fast_lane_payload(&frame.payload).unwrap();
    let elapsed = start.elapsed();

    assert!(
        elapsed < Duration::from_millis(100),
        "LAN P2P live clock propagation exceeded 100ms: {elapsed:?}"
    );
    assert_eq!(
        phone.replica().clocks_live.running_anchors["pomodoro-1"].anchor_bytes,
        b"running:25m"
    );
    assert!(
        phone
            .replica()
            .clocks_live
            .occurrence_acks
            .contains_key("alarm-0600@2026-11-28")
    );
}
