//! End-to-end integration tests and mandatory raw-disk forensics canary suite for `ecclesia-storage`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ecclesia_crypto::{
    Argon2Profile, RecoveryMnemonic, VaultKeyring, WordCount, unwrap_secret_with_passcode,
    wrap_secret_with_passcode,
};
use ecclesia_storage::{
    DB_FILE_NAME, HEADER_FILE_NAME, LocalVault, NotificationPrivacy, SealedInbox, ShardKind,
    ShardManager, StorageError, SyncStateRecord, VaultHeader, export_encrypted_backup,
    restore_encrypted_backup,
};
use ecclesia_time_core::{Priority, RichTask, TaskStatus};
use serde_json::json;
use tempfile::TempDir;

const CANARY_MED: &str = "CANARY_MED_9941";
const CANARY_GPS: &str = "CANARY_GPS_40.7128";
const CANARY_SERMON: &str = "CANARY_PRIVATE_SERMON_772";
const CANARY_WRAP_SECRET: &str = "CANARY_PASSCODE_SECRET_551";

fn test_keyring(seed_byte: u8) -> VaultKeyring {
    VaultKeyring::from_seed(&[seed_byte; 64]).expect("deterministic test keyring")
}

fn collect_all_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).expect("read directory during forensics walk");
        for entry in entries {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            let ft = entry.file_type().expect("file type");
            if ft.is_dir() {
                stack.push(path);
            } else if ft.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn raw_disk_forensics_canary_and_reopen_fts5_performance() {
    let temp = TempDir::new().expect("temp dir");
    let vault_dir = temp.path().join("vault");
    let backup_path = temp.path().join("vault-backup.ectimebak");

    let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).expect("mnemonic");
    let keyring = VaultKeyring::from_mnemonic(&mnemonic, Some("canary-25th")).expect("keyring");

    let mut vault = LocalVault::open(&vault_dir, &keyring).expect("open fresh vault");

    // Configure public header including an Argon2id passcode wrap containing a canary secret.
    let wrapped = wrap_secret_with_passcode(
        b"correct-horse-battery-staple",
        CANARY_WRAP_SECRET.as_bytes(),
        keyring.vault_id(),
        Argon2Profile::InteractiveTest,
    )
    .expect("wrap passcode secret");
    vault.header_mut().theme_id = "ink".to_owned();
    vault.header_mut().notification_privacy = NotificationPrivacy::AlwaysRedacted;
    vault.header_mut().set_passcode_wrap(Some(wrapped));

    // Write canary secrets into RichTask -> tasks_idx + FTS5 + ActiveTasks CRDT shard.
    let mut medical_task = RichTask::new(101, format!("Refill prescription {CANARY_MED}"));
    medical_task.notes_markdown = format!(
        "Clinic coordinates {CANARY_GPS}. Also review {CANARY_SERMON} before Sunday service."
    );
    medical_task.priority = Priority::P1;
    medical_task.status = TaskStatus::Active;
    medical_task.do_date = Some((2026, 11, 28));
    medical_task.hard_deadline = Some((2026, 11, 30));
    medical_task.tags = vec![
        "health".to_owned(),
        CANARY_MED.to_owned(),
        "private".to_owned(),
    ];
    vault
        .upsert_task(&medical_task, "Personal Health")
        .expect("upsert canary task");

    // Write canary secrets into additional Loro CRDT shards (including monthly shards).
    let archive_shard = ShardKind::archive(2026, 11).expect("valid month");
    let cal_shard = ShardKind::cal_blocks(2026, 11).expect("valid month");
    vault
        .crdt_mut()
        .put_json(
            ShardKind::Catalog,
            "workspace:notes",
            &json!({"memo": CANARY_SERMON}),
        )
        .expect("catalog crdt");
    vault
        .crdt_mut()
        .put_json(
            ShardKind::ClocksLive,
            "alarm:morning",
            &json!({"label": CANARY_MED, "utc_ms": 1_795_850_000_000_i64}),
        )
        .expect("clocks_live crdt");
    vault
        .crdt_mut()
        .put_json(archive_shard, "done:99", &json!({"summary": CANARY_GPS}))
        .expect("archive crdt");
    vault
        .crdt_mut()
        .put_json(
            cal_shard,
            "block:2026-11-28:0900",
            &json!({"title": CANARY_SERMON, "location": CANARY_GPS}),
        )
        .expect("cal_blocks crdt");

    // Write sync_state record with sensitive cursor/peer metadata.
    vault
        .db_mut()
        .save_sync_state(&SyncStateRecord {
            backend_id: "github-private".to_owned(),
            cursor: Some(format!("etag-{CANARY_MED}")),
            peer_heads_json: json!({"dev1": CANARY_SERMON}).to_string(),
            updated_utc_ms: 1_795_850_000_000,
        })
        .expect("save sync state");

    // Write canary secrets into encrypted local CAS blob store and verify deduplication.
    let blob_payload = format!("audio-memo:{CANARY_MED}|{CANARY_GPS}|{CANARY_SERMON}");
    let blob_id = vault
        .blobs()
        .put(&keyring, blob_payload.as_bytes())
        .expect("put encrypted blob");
    let blob_id_dup = vault
        .blobs()
        .put(&keyring, blob_payload.as_bytes())
        .expect("deduplicate encrypted blob");
    assert_eq!(blob_id, blob_id_dup);

    let blob_path = vault.blobs().blob_path(blob_id);
    assert!(blob_path.exists(), "encrypted blob must exist on disk");
    assert_eq!(
        blob_path.extension().and_then(|s| s.to_str()),
        Some("enc"),
        "blob filename must end with .enc"
    );

    // Also verify FocusSessionLog persistence in ClocksLive & FTS5 stays 100% encrypted on disk.
    let session_json = json!({
        "task_id": 101,
        "intention": format!("Deep study {CANARY_SERMON}"),
        "reflection": format!("Logged note {CANARY_MED}"),
        "distraction_tags": ["phone"],
        "planned_ms": 1_500_000_u64,
        "actual_ms": 1_500_000_u64,
        "overtime_ms": 0_u64,
        "completed_at": 1_795_850_050_000_i64,
        "garden_species": "OliveTree"
    });
    let focus_session: ecclesia_clocks::FocusSessionLog =
        serde_json::from_value(session_json).expect("construct focus session log");
    vault
        .record_focus_session("sess-001", &focus_session)
        .expect("record focus session");

    // Export an encrypted .ectimebak backup BEFORE locking so the walk scans it too.
    let backup_summary =
        export_encrypted_backup(&mut vault, &keyring, &backup_path, 1_795_850_100_000)
            .expect("export encrypted backup");
    assert_eq!(backup_summary.blob_count, 1);

    // Flush and lock the vault (consumes LocalVault, drops all in-memory SQLite + Loro caches).
    vault
        .lock(&keyring, 1_795_850_200_000)
        .expect("flush and lock vault");

    // Seal a canary item into the write-only inbox WHILE THE VAULT IS LOCKED.
    let inbox = SealedInbox::new(&vault_dir);
    let sealed_id = inbox
        .seal_item_from_header(
            format!("Quick capture while locked: {CANARY_MED} @ {CANARY_GPS} ({CANARY_SERMON})")
                .as_bytes(),
        )
        .expect("seal item while vault is locked");
    assert_eq!(sealed_id.len(), 64);
    assert_eq!(inbox.pending_count().expect("pending count"), 1);

    // RAW-DISK FORENSICS WALK: scan EVERY single file in temp (vault_dir + .ectimebak backup).
    let all_files = collect_all_files(temp.path());
    assert!(
        all_files.len() >= 4,
        "expected header, encrypted db, blob, inbox file, and backup on disk; found {all_files:?}"
    );

    let canaries: [&[u8]; 5] = [
        CANARY_MED.as_bytes(),
        CANARY_GPS.as_bytes(),
        CANARY_SERMON.as_bytes(),
        CANARY_WRAP_SECRET.as_bytes(),
        b"SQLite format 3\0",
    ];

    for file_path in &all_files {
        let name = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        assert!(
            !name.ends_with("-wal")
                && !name.ends_with("-shm")
                && !name.ends_with(".tmp")
                && !name.ends_with(".sqlite")
                && !name.ends_with(".db"),
            "forbidden plaintext/temp SQLite artifact found on disk: {file_path:?}"
        );

        let raw = fs::read(file_path).expect("read file for forensics check");
        for canary in canaries {
            assert!(
                !contains_subslice(&raw, canary),
                "FORENSICS FAILURE: canary {:?} leaked in plaintext inside {:?}",
                String::from_utf8_lossy(canary),
                file_path
            );
        }
    }

    // Verify vault.header.json only holds public bootstrap fields.
    let loaded_header = VaultHeader::load(&vault_dir).expect("load public header");
    assert_eq!(loaded_header.theme_id, "ink");
    assert_eq!(
        loaded_header.notification_privacy,
        NotificationPrivacy::AlwaysRedacted
    );
    let unwrapped = unwrap_secret_with_passcode(
        b"correct-horse-battery-staple",
        loaded_header
            .passcode_wrap
            .as_ref()
            .expect("passcode wrap present"),
        keyring.vault_id(),
    )
    .expect("unwrap passcode secret");
    assert_eq!(unwrapped.as_bytes(), CANARY_WRAP_SECRET.as_bytes());

    // REOPEN VAULT and verify FTS5 search finds canary tasks in < 10 ms!
    let mut reopened = LocalVault::open(&vault_dir, &keyring).expect("reopen vault");

    let start = Instant::now();
    let hits_med = reopened
        .search_fts(CANARY_MED, 10)
        .expect("fts5 search for CANARY_MED");
    let elapsed_med = start.elapsed();

    let start_gps = Instant::now();
    let hits_gps = reopened
        .search_fts(CANARY_GPS, 10)
        .expect("fts5 search for CANARY_GPS");
    let elapsed_gps = start_gps.elapsed();

    assert_eq!(hits_med.len(), 2);
    assert!(hits_med.iter().any(|h| h.entity_id == "101"));
    assert!(hits_med.iter().any(|h| h.entity_id == "sess-001"));
    assert!(
        elapsed_med.as_millis() < 10,
        "encrypted FTS5 search took {:?} (budget < 10 ms)",
        elapsed_med
    );

    assert_eq!(
        reopened
            .focus_session("sess-001")
            .expect("load focus session"),
        Some(focus_session)
    );

    assert_eq!(hits_gps.len(), 1);
    assert_eq!(hits_gps[0].entity_id, "101");
    assert!(
        elapsed_gps.as_millis() < 10,
        "encrypted FTS5 GPS search took {:?} (budget < 10 ms)",
        elapsed_gps
    );

    // Verify hydrated CRDT shards and encrypted blobs survive lock/reopen intact.
    assert_eq!(
        reopened.crdt().get_json(archive_shard, "done:99"),
        Some(json!({"summary": CANARY_GPS}))
    );
    assert_eq!(
        reopened.crdt().get_json(cal_shard, "block:2026-11-28:0900"),
        Some(json!({"title": CANARY_SERMON, "location": CANARY_GPS}))
    );
    assert_eq!(
        reopened.blobs().read(&keyring, blob_id).expect("read blob"),
        blob_payload.as_bytes()
    );
    let restored_sync = reopened
        .db()
        .sync_state("github-private")
        .expect("load sync_state")
        .expect("sync_state present");
    assert_eq!(
        restored_sync.cursor.as_deref(),
        Some("etag-CANARY_MED_9941")
    );

    // Drain sealed inbox upon unlock and verify ingestion + file removal.
    let drained = reopened
        .drain_inbox(&keyring)
        .expect("drain sealed inbox on unlock");
    assert_eq!(drained.len(), 1);
    assert_eq!(drained[0].id_hex, sealed_id);
    assert!(
        String::from_utf8_lossy(&drained[0].payload).contains(CANARY_SERMON),
        "drained inbox payload must match sealed content"
    );
    assert_eq!(
        reopened.inbox().pending_count().expect("inbox empty"),
        0,
        "processed .sealed inbox files must be removed after drain"
    );
    assert!(
        reopened
            .crdt()
            .get_json(ShardKind::ActiveTasks, &format!("inbox:{sealed_id}"))
            .is_some(),
        "drained inbox item must be ingested into ActiveTasks CRDT shard"
    );
    let inbox_hits = reopened
        .search_fts(CANARY_SERMON, 10)
        .expect("search drained inbox in fts5");
    assert_eq!(
        inbox_hits.len(),
        3,
        "FTS5 should now match the original task, focus session, and drained sealed inbox item"
    );

    reopened
        .lock(&keyring, 1_795_850_300_000)
        .expect("re-lock vault");
}

#[test]
fn loro_two_device_concurrent_offline_merge_is_deterministic() {
    let mut desktop = ShardManager::with_peer_id(10_001);
    let mut mobile = ShardManager::with_peer_id(20_002);

    let cal_shard = ShardKind::cal_blocks(2026, 11).expect("valid month");

    // Seed shared baseline across ActiveTasks and monthly CalBlocks.
    desktop
        .put_json(
            ShardKind::ActiveTasks,
            "task:1",
            &json!({"title": "Shared baseline task", "done": false}),
        )
        .expect("desktop baseline task");
    desktop
        .put_json(
            cal_shard,
            "slot:0900",
            &json!({"title": "Deep work block", "minutes": 90}),
        )
        .expect("desktop baseline cal block");

    let snap_tasks = desktop
        .export_snapshot(ShardKind::ActiveTasks)
        .expect("export tasks snapshot");
    let snap_cal = desktop
        .export_snapshot(cal_shard)
        .expect("export cal snapshot");

    mobile
        .import_bytes(ShardKind::ActiveTasks, &snap_tasks)
        .expect("mobile import tasks");
    mobile
        .import_bytes(cal_shard, &snap_cal)
        .expect("mobile import cal");

    let desktop_vv_tasks = desktop.version(ShardKind::ActiveTasks);
    let mobile_vv_tasks = mobile.version(ShardKind::ActiveTasks);
    let desktop_vv_cal = desktop.version(cal_shard);
    let mobile_vv_cal = mobile.version(cal_shard);

    // Offline divergent edits on desktop and mobile.
    desktop
        .put_json(
            ShardKind::ActiveTasks,
            "task:desktop_only",
            &json!({"title": "Prepare quarterly roadmap"}),
        )
        .expect("desktop task");
    desktop
        .put_json(
            ShardKind::ActiveTasks,
            "task:1",
            &json!({"title": "Updated on desktop", "done": false}),
        )
        .expect("desktop conflict write");
    desktop
        .put_json(
            cal_shard,
            "slot:1100",
            &json!({"title": "Design review", "minutes": 45}),
        )
        .expect("desktop cal write");

    mobile
        .put_json(
            ShardKind::ActiveTasks,
            "task:mobile_only",
            &json!({"title": "Pick up groceries"}),
        )
        .expect("mobile task");
    mobile
        .put_json(
            ShardKind::ActiveTasks,
            "task:1",
            &json!({"title": "Updated on mobile", "done": true}),
        )
        .expect("mobile conflict write");
    mobile
        .remove_key(cal_shard, "slot:0900")
        .expect("mobile remove cal block");

    // Exchange incremental updates (export_updates_since).
    let delta_d_tasks = desktop
        .export_updates_since(ShardKind::ActiveTasks, &mobile_vv_tasks)
        .expect("desktop delta tasks");
    let delta_m_tasks = mobile
        .export_updates_since(ShardKind::ActiveTasks, &desktop_vv_tasks)
        .expect("mobile delta tasks");

    let delta_d_cal = desktop
        .export_updates_since(cal_shard, &mobile_vv_cal)
        .expect("desktop delta cal");
    let delta_m_cal = mobile
        .export_updates_since(cal_shard, &desktop_vv_cal)
        .expect("mobile delta cal");

    desktop
        .import_bytes(ShardKind::ActiveTasks, &delta_m_tasks)
        .expect("desktop import mobile tasks");
    mobile
        .import_bytes(ShardKind::ActiveTasks, &delta_d_tasks)
        .expect("mobile import desktop tasks");

    desktop
        .import_bytes(cal_shard, &delta_m_cal)
        .expect("desktop import mobile cal");
    mobile
        .import_bytes(cal_shard, &delta_d_cal)
        .expect("mobile import desktop cal");

    // Both devices must converge to byte-for-byte identical JSON maps for every shard.
    assert_eq!(
        desktop.shard_entries(ShardKind::ActiveTasks),
        mobile.shard_entries(ShardKind::ActiveTasks)
    );
    assert_eq!(
        desktop.shard_entries(cal_shard),
        mobile.shard_entries(cal_shard)
    );
    assert!(
        desktop
            .get_json(ShardKind::ActiveTasks, "task:desktop_only")
            .is_some()
    );
    assert!(
        desktop
            .get_json(ShardKind::ActiveTasks, "task:mobile_only")
            .is_some()
    );
    assert_eq!(desktop.get_json(cal_shard, "slot:0900"), None);
    assert!(desktop.get_json(cal_shard, "slot:1100").is_some());
}

#[test]
fn encrypted_backup_round_trip_and_tamper_rejection() {
    let temp = TempDir::new().expect("temp dir");
    let src_dir = temp.path().join("src_vault");
    let dst_dir = temp.path().join("restored_vault");
    let bak_path = temp.path().join("snapshot.ectimebak");

    let keyring = test_keyring(0x42);
    let wrong_keyring = test_keyring(0x99);

    let mut vault = LocalVault::open(&src_dir, &keyring).expect("open src vault");
    vault.header_mut().theme_id = "nord".to_owned();

    let mut task = RichTask::new(7, format!("Restore check {CANARY_MED}"));
    task.notes_markdown = format!("Encrypted notes {CANARY_SERMON}");
    task.tags = vec!["backup".to_owned()];
    vault.upsert_task(&task, "Ops").expect("upsert task");

    let blob_a = vault
        .blobs()
        .put(&keyring, b"custom-chime-pcm-data-1")
        .expect("put blob a");
    let blob_b = vault
        .blobs()
        .put(
            &keyring,
            format!("secret-attachment-{CANARY_GPS}").as_bytes(),
        )
        .expect("put blob b");

    let exported = export_encrypted_backup(&mut vault, &keyring, &bak_path, 1_795_860_000_000)
        .expect("export");
    assert_eq!(exported.blob_count, 2);
    assert_eq!(exported.vault_id, keyring.vault_id());

    // Wrong vault keyring must be rejected cleanly.
    let err = restore_encrypted_backup(&wrong_keyring, &bak_path, temp.path().join("wrong"))
        .expect_err("wrong keyring must fail");
    assert!(
        matches!(err, StorageError::VaultMismatch { .. }),
        "expected VaultMismatch, got {err:?}"
    );

    // Tampering with ciphertext must fail AEAD verification.
    let tampered_ct_path = temp.path().join("tampered_ct.ectimebak");
    let mut tampered_ct = fs::read(&bak_path).expect("read backup");
    let last = tampered_ct.len() - 1;
    tampered_ct[last] ^= 0x01;
    fs::write(&tampered_ct_path, &tampered_ct).expect("write tampered ct");
    assert!(
        restore_encrypted_backup(&keyring, &tampered_ct_path, temp.path().join("bad_ct")).is_err(),
        "bit flip in backup ciphertext must be rejected"
    );

    // Tampering with header backup_id (bytes 38..70) must fail AAD verification.
    let tampered_aad_path = temp.path().join("tampered_aad.ectimebak");
    let mut tampered_aad = fs::read(&bak_path).expect("read backup");
    tampered_aad[40] ^= 0x80;
    fs::write(&tampered_aad_path, &tampered_aad).expect("write tampered aad");
    assert!(
        restore_encrypted_backup(&keyring, &tampered_aad_path, temp.path().join("bad_aad"))
            .is_err(),
        "bit flip in backup_id AAD field must be rejected"
    );

    // Valid restore recovers header, tasks, FTS5 index, Loro CRDT shards, and every CAS blob!
    let restored_summary =
        restore_encrypted_backup(&keyring, &bak_path, &dst_dir).expect("restore backup");
    assert_eq!(restored_summary.blob_count, 2);
    assert_eq!(restored_summary.created_utc_ms, 1_795_860_000_000);

    let restored_vault = LocalVault::open(&dst_dir, &keyring).expect("open restored vault");
    assert_eq!(restored_vault.header().theme_id, "nord");
    assert_eq!(
        restored_vault.db().task(7).expect("query restored task"),
        Some(task)
    );
    assert_eq!(
        restored_vault
            .search_fts(CANARY_SERMON, 5)
            .expect("fts5 on restored vault")
            .len(),
        1
    );
    assert_eq!(
        restored_vault
            .blobs()
            .read(&keyring, blob_a)
            .expect("read restored blob a"),
        b"custom-chime-pcm-data-1"
    );
    assert_eq!(
        restored_vault
            .blobs()
            .read(&keyring, blob_b)
            .expect("read restored blob b"),
        format!("secret-attachment-{CANARY_GPS}").as_bytes()
    );
    assert!(dst_dir.join(HEADER_FILE_NAME).exists());
    assert!(dst_dir.join(DB_FILE_NAME).exists());
}

#[test]
fn tamper_in_db_or_blob_fails_aead_authentication() {
    let temp = TempDir::new().expect("temp dir");
    let vault_dir = temp.path().join("tamper_vault");
    let keyring = test_keyring(0x77);
    let wrong_keyring = test_keyring(0x78);

    let mut vault = LocalVault::open(&vault_dir, &keyring).expect("open vault");
    vault
        .upsert_task(&RichTask::new(1, "Immutable secret"), "Work")
        .expect("upsert");
    let blob_id = vault
        .blobs()
        .put(&keyring, b"authenticated blob bytes")
        .expect("put blob");
    vault.lock(&keyring, 1_795_870_000_000).expect("lock vault");

    // Wrong keyring rejected on vault open.
    assert!(matches!(
        LocalVault::open(&vault_dir, &wrong_keyring),
        Err(StorageError::VaultMismatch { .. })
    ));

    // Bit flip in encrypted blob rejected on read.
    let blob_path = ecclesia_storage::BlobStore::new(&vault_dir).blob_path(blob_id);
    let mut blob_bytes = fs::read(&blob_path).expect("read blob file");
    let last_idx = blob_bytes.len() - 1;
    blob_bytes[last_idx] ^= 0xFF;
    fs::write(&blob_path, &blob_bytes).expect("write tampered blob");
    assert!(
        ecclesia_storage::BlobStore::new(&vault_dir)
            .read(&keyring, blob_id)
            .is_err(),
        "tampered CAS blob must fail AEAD authentication"
    );

    // Bit flip in planner.db.ecdb rejected on open.
    let db_path = vault_dir.join(DB_FILE_NAME);
    let mut db_bytes = fs::read(&db_path).expect("read db file");
    let db_last = db_bytes.len() - 1;
    db_bytes[db_last] ^= 0x01;
    fs::write(&db_path, &db_bytes).expect("write tampered db");
    assert!(
        LocalVault::open(&vault_dir, &keyring).is_err(),
        "tampered planner.db.ecdb must fail AEAD authentication"
    );
}
