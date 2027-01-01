//! Encrypted local workspace persistence (`vault.ecbin`) and passphrase-wrapped
//! portable encrypted backups (`.ecclesia`) for Ecclesia Time Planner v3.
//!
//! Uses `XChaCha20-Poly1305` + versioned CBOR AAD (`ObjectKind::LocalDb`) derived
//! from the vault's BIP-39 recovery identity, and `Argon2id` + `XChaCha20-Poly1305`
//! for user-initiated encrypted file copies.

use std::path::{Path, PathBuf};

use ecclesia_crypto::{
    AadContext, Argon2Profile, ECSP_PROTOCOL_VERSION, ObjectKind, RecoveryMnemonic, VaultId,
    VaultKeyring, WrappedSecret, decrypt_framed, encrypt_framed, unwrap_secret_with_passcode,
    wrap_secret_with_passcode,
};
use ecclesia_time_platform::local_app_data_dir;
use serde::{Deserialize, Serialize};

use crate::state::{
    CountdownTimer, FocusState, HabitItem, MilestoneItem, ProjectFolder, ProjectItem, ReminderItem,
    RunningCounter, Settings, StopwatchState, TaskItem, TimeLogItem, WorldCity,
    default_project_folders,
};

const VAULT_FILE_NAME: &str = "vault.ecbin";
const IDENTITY_FILE_NAME: &str = "vault.identity";
const SNAPSHOT_OBJECT_ID: [u8; 32] = *b"ecclesia-time-workspace-state-v3";
const EXPORT_VAULT_ID: [u8; 32] = *b"ecclesia-time-portable-copy-v003";

/// Current schema version for v3 workspace snapshots.
pub(crate) const V3_SCHEMA_VERSION: u32 = 3;

/// Complete serializable snapshot of all v3 workspace state and settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct V3WorkspaceSnapshot {
    pub(crate) schema_version: u32,
    pub(crate) recovery_phrase: String,
    #[serde(default = "default_project_folders")]
    pub(crate) project_folders: Vec<ProjectFolder>,
    pub(crate) projects: Vec<ProjectItem>,
    pub(crate) tasks: Vec<TaskItem>,
    pub(crate) logs: Vec<TimeLogItem>,
    pub(crate) habits: Vec<HabitItem>,
    pub(crate) reminders: Vec<ReminderItem>,
    pub(crate) timers: Vec<CountdownTimer>,
    #[serde(default)]
    pub(crate) milestones: Vec<MilestoneItem>,
    #[serde(default)]
    pub(crate) running: Vec<RunningCounter>,
    pub(crate) world_cities: Vec<WorldCity>,
    pub(crate) focus: FocusState,
    #[serde(default)]
    pub(crate) stopwatch: StopwatchState,
    #[serde(default)]
    pub(crate) settings: Settings,
    pub(crate) next_id: u64,
}

/// Returns `true` when running under `cargo test` or the NSH headless test runner
/// so automated tests stay isolated from the user's real local vault and settings.
#[must_use]
pub(crate) fn is_ephemeral_test_process() -> bool {
    if cfg!(test) {
        return true;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let file_name = exe
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if file_name.contains("headless")
        || file_name.contains("-test")
        || file_name.starts_with("app-")
    {
        return true;
    }
    let path_str = exe.to_string_lossy().to_ascii_lowercase();
    path_str.contains("\\deps\\") || path_str.contains("/deps/")
}

fn default_vault_dir() -> Option<PathBuf> {
    if is_ephemeral_test_process() {
        return None;
    }
    local_app_data_dir()
}

fn aad_for(keyring: &VaultKeyring) -> AadContext {
    AadContext::new(
        ECSP_PROTOCOL_VERSION,
        keyring.vault_id(),
        ObjectKind::LocalDb,
        SNAPSHOT_OBJECT_ID,
        0,
    )
}

/// Loads and decrypts the persisted v3 workspace snapshot from the local app data directory.
#[must_use]
pub(crate) fn load_workspace_snapshot() -> Option<V3WorkspaceSnapshot> {
    let dir = default_vault_dir()?;
    load_workspace_snapshot_from_dir(&dir)
}

/// Encrypts and atomically saves `snapshot` into the local app data directory.
pub(crate) fn save_workspace_snapshot(snapshot: &V3WorkspaceSnapshot) {
    let Some(dir) = default_vault_dir() else {
        return;
    };
    let _ = save_workspace_snapshot_to_dir(&dir, snapshot);
}

/// Removes the persisted encrypted workspace file.
pub(crate) fn clear_workspace_snapshot() {
    let Some(dir) = default_vault_dir() else {
        return;
    };
    let _ = std::fs::remove_file(dir.join(VAULT_FILE_NAME));
}

/// Loads and decrypts a v3 workspace snapshot from an explicit directory.
#[must_use]
pub(crate) fn load_workspace_snapshot_from_dir(dir: &Path) -> Option<V3WorkspaceSnapshot> {
    let phrase_raw = std::fs::read_to_string(dir.join(IDENTITY_FILE_NAME)).ok()?;
    let mnemonic = RecoveryMnemonic::parse(phrase_raw.trim()).ok()?;
    let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).ok()?;
    let sealed = std::fs::read(dir.join(VAULT_FILE_NAME)).ok()?;
    let aad = aad_for(&keyring);
    let plaintext = decrypt_framed(keyring.local_db(), &aad, &sealed).ok()?;
    let snap = serde_json::from_slice::<V3WorkspaceSnapshot>(&plaintext).ok()?;
    if snap.schema_version != V3_SCHEMA_VERSION || snap.projects.is_empty() {
        return None;
    }
    Some(snap)
}

/// Encrypts and atomically writes `snapshot` into `dir`.
pub(crate) fn save_workspace_snapshot_to_dir(
    dir: &Path,
    snapshot: &V3WorkspaceSnapshot,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create vault dir: {e}"))?;
    let mnemonic = RecoveryMnemonic::parse(snapshot.recovery_phrase.trim())
        .map_err(|e| format!("parse vault mnemonic: {e}"))?;
    let keyring = VaultKeyring::from_mnemonic(&mnemonic, None)
        .map_err(|e| format!("derive vault keyring: {e}"))?;

    let plaintext =
        serde_json::to_vec(snapshot).map_err(|e| format!("serialize workspace: {e}"))?;
    let aad = aad_for(&keyring);
    let sealed = encrypt_framed(keyring.local_db(), &aad, &plaintext)
        .map_err(|e| format!("encrypt workspace: {e}"))?;

    atomic_write(
        &dir.join(IDENTITY_FILE_NAME),
        snapshot.recovery_phrase.as_bytes(),
    )?;
    atomic_write(&dir.join(VAULT_FILE_NAME), &sealed)?;
    Ok(())
}

/// Exports a passphrase-encrypted `.ecclesia` backup file using Argon2id + XChaCha20-Poly1305.
pub(crate) fn export_encrypted_copy(
    path: &Path,
    passphrase: &str,
    snapshot: &V3WorkspaceSnapshot,
) -> Result<(), String> {
    if passphrase.len() < 10 {
        return Err("Use a passphrase with at least 10 characters.".to_owned());
    }
    let plaintext = serde_json::to_vec(snapshot).map_err(|e| format!("serialize backup: {e}"))?;
    let profile = if is_ephemeral_test_process() {
        Argon2Profile::InteractiveTest
    } else {
        Argon2Profile::Production
    };
    let wrapped = wrap_secret_with_passcode(
        passphrase.as_bytes(),
        &plaintext,
        VaultId::from_bytes(EXPORT_VAULT_ID),
        profile,
    )
    .map_err(|e| format!("encrypt backup: {e}"))?;
    let bytes = wrapped
        .to_cbor_bytes()
        .map_err(|e| format!("encode backup: {e}"))?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("create folder: {e}"))?;
    }
    atomic_write(path, &bytes)
}

/// Decrypts and loads a passphrase-encrypted `.ecclesia` backup file.
pub(crate) fn import_encrypted_copy(
    path: &Path,
    passphrase: &str,
) -> Result<V3WorkspaceSnapshot, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read backup: {e}"))?;
    let wrapped = WrappedSecret::from_cbor_bytes(&bytes)
        .map_err(|_| "This file is not a valid planner backup.".to_owned())?;
    let secret = unwrap_secret_with_passcode(
        passphrase.as_bytes(),
        &wrapped,
        VaultId::from_bytes(EXPORT_VAULT_ID),
    )
    .map_err(|_| "Could not open file. Check the file and passphrase.".to_owned())?;
    let snap = serde_json::from_slice::<V3WorkspaceSnapshot>(secret.as_bytes())
        .map_err(|_| "This file is not a compatible planner save.".to_owned())?;
    if snap.projects.is_empty() {
        return Err("This file contains no projects.".to_owned());
    }
    Ok(snap)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::seed_snapshot;

    #[test]
    fn encrypted_v3_vault_and_portable_backup_round_trip_with_zero_plaintext() {
        let dir =
            std::env::temp_dir().join(format!("ecclesia-v3-persist-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let mut snap = seed_snapshot("2026-12-15", 1_797_339_600_000);
        let canary = "SECRET_V3_CANARY_TASK_8842";
        snap.tasks[0].title = canary.to_owned();

        save_workspace_snapshot_to_dir(&dir, &snap).expect("save v3 vault");
        let raw = std::fs::read(dir.join(VAULT_FILE_NAME)).expect("read vault.ecbin");
        assert!(
            !String::from_utf8_lossy(&raw).contains(canary),
            "vault.ecbin must never contain plaintext task titles"
        );

        let loaded = load_workspace_snapshot_from_dir(&dir).expect("decrypt v3 vault");
        assert_eq!(loaded.tasks[0].title, canary);
        assert_eq!(loaded.projects.len(), 4);

        let copy_path = dir.join("backup.ecclesia");
        export_encrypted_copy(&copy_path, "correct-horse-battery", &snap).expect("export copy");
        let raw_copy = std::fs::read(&copy_path).expect("read backup");
        assert!(!String::from_utf8_lossy(&raw_copy).contains(canary));

        assert!(import_encrypted_copy(&copy_path, "wrong-passphrase-123").is_err());
        let imported =
            import_encrypted_copy(&copy_path, "correct-horse-battery").expect("import copy");
        assert_eq!(imported.tasks[0].title, canary);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
