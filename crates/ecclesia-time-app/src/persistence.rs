//! Encrypted local workspace persistence (`vault.ecbin`).
//!
//! Serializes user workspace state (tasks, time blocks, alarms, pinned world cities,
//! milestones, habits, focus logs, time logs, W1–W4 work-time/billing/activity data,
//! and sync target attachment flags) and seals it on disk with `XChaCha20-Poly1305` +
//! versioned CBOR AAD (`ObjectKind::LocalDb`) derived via HKDF-SHA256 from the vault's
//! BIP-39 recovery identity.
//!
//! Zero plaintext task titles, alarms, clients, activity crumbs, reflections, or habit
//! names are ever written to disk.

use std::path::{Path, PathBuf};

use ecclesia_clocks::{FocusSessionLog, alarm::AlarmSpec, milestone::Milestone};
use ecclesia_crypto::{
    AadContext, ECSP_PROTOCOL_VERSION, ObjectKind, RecoveryMnemonic, VaultKeyring, decrypt_framed,
    encrypt_framed,
};
use ecclesia_sync::BackendKind;
use ecclesia_time_core::{
    ActiveWorkShift, ActivityCrumb, ActivityPrivacyPolicy, ActivityRule, Client, CurrencyCode,
    ExpenseEntry, HabitTracker, LeaveAllowance, LeaveEntry, ProjectBillingConfig, RoundingRule,
    TagModifierRule, TaskGraph, TimeBlock, TimeLogEntry, WorkFavorite, WorkSchedule,
};
use ecclesia_time_platform::local_app_data_dir;
use serde::{Deserialize, Serialize};

use crate::state::{EventReminder, WorldCityPin};

const VAULT_FILE_NAME: &str = "vault.ecbin";
const IDENTITY_FILE_NAME: &str = "vault.identity";
const SNAPSHOT_OBJECT_ID: [u8; 32] = *b"ecclesia-time-workspace-state-v1";

/// Default OS idle recovery threshold in minutes (`5` minutes).
pub(crate) const DEFAULT_IDLE_THRESHOLD_MINUTES: u16 = 5;

const fn default_idle_threshold_minutes() -> u16 {
    DEFAULT_IDLE_THRESHOLD_MINUTES
}

/// Serializable snapshot of all user-authored workspace data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct WorkspaceSnapshot {
    pub(crate) schema_version: u32,
    pub(crate) recovery_phrase: String,
    pub(crate) task_graph: TaskGraph,
    pub(crate) time_blocks: Vec<TimeBlock>,
    pub(crate) world_cities: Vec<WorldCityPin>,
    pub(crate) alarms: Vec<AlarmSpec>,
    #[serde(default)]
    pub(crate) reminders: Vec<EventReminder>,
    pub(crate) milestones: Vec<Milestone>,
    pub(crate) habits: HabitTracker,
    pub(crate) focus_logs: Vec<FocusSessionLog>,
    pub(crate) time_logs: Vec<TimeLogEntry>,
    pub(crate) attached_backends: Vec<BackendKind>,
    pub(crate) next_id: u64,
    #[serde(default)]
    pub(crate) work_schedule: WorkSchedule,
    #[serde(default)]
    pub(crate) active_shift: Option<ActiveWorkShift>,
    #[serde(default)]
    pub(crate) parallel_shifts: Vec<ActiveWorkShift>,
    #[serde(default)]
    pub(crate) work_favorites: Vec<WorkFavorite>,
    #[serde(default)]
    pub(crate) leaves: Vec<LeaveEntry>,
    #[serde(default)]
    pub(crate) leave_allowance: LeaveAllowance,
    #[serde(default)]
    pub(crate) clients: Vec<Client>,
    #[serde(default)]
    pub(crate) project_billing: Vec<ProjectBillingConfig>,
    #[serde(default)]
    pub(crate) tag_modifiers: Vec<TagModifierRule>,
    #[serde(default)]
    pub(crate) expenses: Vec<ExpenseEntry>,
    #[serde(default)]
    pub(crate) rounding_rule: RoundingRule,
    #[serde(default)]
    pub(crate) currency: CurrencyCode,
    #[serde(default)]
    pub(crate) activity_policy: ActivityPrivacyPolicy,
    #[serde(default)]
    pub(crate) activity_rules: Vec<ActivityRule>,
    #[serde(default)]
    pub(crate) activity_crumbs: Vec<ActivityCrumb>,
    #[serde(default = "default_idle_threshold_minutes")]
    pub(crate) idle_threshold_minutes: u16,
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
    if file_name.contains("headless") || file_name.starts_with("app-") {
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

/// Loads and decrypts the persisted workspace snapshot from the default local app data directory.
#[must_use]
pub(crate) fn load_workspace_snapshot() -> Option<WorkspaceSnapshot> {
    let dir = default_vault_dir()?;
    load_workspace_snapshot_from_dir(&dir)
}

/// Encrypts and atomically saves `snapshot` into the default local app data directory.
pub(crate) fn save_workspace_snapshot(snapshot: &WorkspaceSnapshot) {
    let Some(dir) = default_vault_dir() else {
        return;
    };
    let _ = save_workspace_snapshot_to_dir(&dir, snapshot);
}

/// Removes the persisted encrypted workspace file (used when resetting to demo defaults).
pub(crate) fn clear_workspace_snapshot() {
    let Some(dir) = default_vault_dir() else {
        return;
    };
    let _ = std::fs::remove_file(dir.join(VAULT_FILE_NAME));
}

pub(crate) fn load_workspace_snapshot_from_dir(dir: &Path) -> Option<WorkspaceSnapshot> {
    let phrase_raw = std::fs::read_to_string(dir.join(IDENTITY_FILE_NAME)).ok()?;
    let mnemonic = RecoveryMnemonic::parse(phrase_raw.trim()).ok()?;
    let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).ok()?;
    let sealed = std::fs::read(dir.join(VAULT_FILE_NAME)).ok()?;
    let aad = aad_for(&keyring);
    let plaintext = decrypt_framed(keyring.local_db(), &aad, &sealed).ok()?;
    serde_json::from_slice::<WorkspaceSnapshot>(&plaintext).ok()
}

pub(crate) fn save_workspace_snapshot_to_dir(
    dir: &Path,
    snapshot: &WorkspaceSnapshot,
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

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecclesia_crypto::WordCount;
    use ecclesia_time_core::RichTask;

    #[test]
    fn encrypted_workspace_round_trips_with_zero_plaintext_on_disk() {
        let dir =
            std::env::temp_dir().join(format!("ecclesia-time-persist-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).expect("generate mnemonic");
        let canary_title = "SECRET_CANARY_TASK_TITLE_9911";
        let canary_client = "SECRET_CANARY_CLIENT_ACME";
        let canary_window = "SECRET_CANARY_WINDOW_TITLE";
        let mut graph = TaskGraph::new();
        graph
            .add_task(RichTask::new(1, canary_title))
            .expect("add canary task");

        let snap = WorkspaceSnapshot {
            schema_version: 2,
            recovery_phrase: mnemonic.phrase().to_owned(),
            task_graph: graph,
            time_blocks: Vec::new(),
            world_cities: vec![WorldCityPin {
                city: "Dublin".to_owned(),
                tz_id: "Europe/Dublin".to_owned(),
            }],
            alarms: Vec::new(),
            reminders: Vec::new(),
            milestones: Vec::new(),
            habits: HabitTracker::new(),
            focus_logs: Vec::new(),
            time_logs: Vec::new(),
            attached_backends: vec![BackendKind::OneDrive],
            next_id: 200,
            work_schedule: WorkSchedule::default(),
            active_shift: None,
            parallel_shifts: Vec::new(),
            work_favorites: Vec::new(),
            leaves: Vec::new(),
            leave_allowance: LeaveAllowance::default(),
            clients: vec![Client {
                id: 1,
                name: canary_client.to_owned(),
                currency: CurrencyCode::Eur,
                default_rate_cents_per_hour: Some(14_000),
                billing_email: "billing@secret.example".to_owned(),
                billing_address: String::new(),
                rounding_rule: RoundingRule::default(),
                archived: false,
            }],
            project_billing: Vec::new(),
            tag_modifiers: Vec::new(),
            expenses: Vec::new(),
            rounding_rule: RoundingRule::default(),
            currency: CurrencyCode::Eur,
            activity_policy: ActivityPrivacyPolicy::default(),
            activity_rules: Vec::new(),
            activity_crumbs: vec![ActivityCrumb {
                start_utc_ms: 1_000_000,
                end_utc_ms: 1_060_000,
                app_name: "Code.exe".to_owned(),
                window_title: canary_window.to_owned(),
                is_afk: false,
            }],
            idle_threshold_minutes: DEFAULT_IDLE_THRESHOLD_MINUTES,
        };

        save_workspace_snapshot_to_dir(&dir, &snap).expect("save encrypted snapshot");

        let raw_vault = std::fs::read(dir.join(VAULT_FILE_NAME)).expect("read vault file");
        let raw_lossy = String::from_utf8_lossy(&raw_vault);
        assert!(
            !raw_lossy.contains(canary_title),
            "vault.ecbin must never contain plaintext task titles"
        );
        assert!(
            !raw_lossy.contains("Dublin"),
            "vault.ecbin must never contain plaintext city names"
        );
        assert!(
            !raw_lossy.contains(canary_client),
            "vault.ecbin must never contain plaintext client names"
        );
        assert!(
            !raw_lossy.contains(canary_window),
            "vault.ecbin must never contain plaintext activity window titles"
        );

        let loaded = load_workspace_snapshot_from_dir(&dir).expect("decrypt and load snapshot");
        assert_eq!(loaded.next_id, 200);
        assert_eq!(
            loaded.task_graph.task(1).map(|t| t.title.as_str()),
            Some(canary_title)
        );
        assert_eq!(loaded.world_cities.len(), 1);
        assert_eq!(loaded.world_cities[0].city, "Dublin");
        assert_eq!(loaded.clients.len(), 1);
        assert_eq!(loaded.clients[0].name, canary_client);
        assert_eq!(loaded.currency, CurrencyCode::Eur);
        assert!(!loaded.activity_policy.enabled);
        assert_eq!(loaded.idle_threshold_minutes, 5);
        assert_eq!(loaded.activity_crumbs.len(), 1);
        assert_eq!(loaded.activity_crumbs[0].window_title, canary_window);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_v1_snapshot_deserializes_with_sane_w1_w4_defaults() {
        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).expect("generate mnemonic");
        let legacy_json = serde_json::json!({
            "schema_version": 1,
            "recovery_phrase": mnemonic.phrase(),
            "task_graph": TaskGraph::new(),
            "time_blocks": [],
            "world_cities": [],
            "alarms": [],
            "milestones": [],
            "habits": HabitTracker::new(),
            "focus_logs": [],
            "time_logs": [],
            "attached_backends": [],
            "next_id": 100
        });
        let parsed: WorkspaceSnapshot =
            serde_json::from_value(legacy_json).expect("legacy v1 snapshot must deserialize");
        assert!(!parsed.activity_policy.enabled);
        assert_eq!(
            parsed.idle_threshold_minutes,
            DEFAULT_IDLE_THRESHOLD_MINUTES
        );
        assert_eq!(parsed.currency, CurrencyCode::Usd);
        assert!(parsed.active_shift.is_none());
        assert!(parsed.clients.is_empty());
    }
}
