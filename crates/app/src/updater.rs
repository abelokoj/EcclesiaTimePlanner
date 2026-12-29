//! Native desktop self-updater powered by `nsh-updater`.
//!
//! Checks GitHub Releases (`releases/latest/download/latest.json`), verifies
//! optional Ed25519 manifest signatures and archive SHA-256 digests, downloads
//! with live progress, stages the replacement bundle next to the installation,
//! and applies it via Install & Relaunch or Install on Quit.
//!
//! Zero network traffic runs unless the user explicitly clicks "Check for
//! updates" in Settings or opts in to update notifications during installation
//! or in Settings.

use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ecclesia_time_platform::local_app_data_dir;
use nsh_updater::install::{Installation, Staged};
use nsh_updater::{Config, Download};

/// GitHub `owner/repo` serving `releases/latest/download/latest.json`.
pub(crate) const UPDATE_GITHUB_REPO: &str = "abelokoj/EcclesiaTimePlanner";

/// Canonical GitHub Releases fallback URL when in-place replacement is unavailable.
pub(crate) const RELEASES_PAGE_URL: &str =
    "https://github.com/abelokoj/EcclesiaTimePlanner/releases/latest";

/// Canonical GitHub repository URL shown on the About page.
pub(crate) const REPOSITORY_URL: &str = "https://github.com/abelokoj/EcclesiaTimePlanner";

/// GitHub Issues URL shown on the About page.
pub(crate) const ISSUES_URL: &str = "https://github.com/abelokoj/EcclesiaTimePlanner/issues";

/// GitHub Discussions URL shown on the About page.
pub(crate) const DISCUSSIONS_URL: &str =
    "https://github.com/abelokoj/EcclesiaTimePlanner/discussions";

/// GitHub API endpoint used as a fallback if a published release lacks `latest.json`.
const GITHUB_LATEST_API_URL: &str =
    "https://api.github.com/repos/abelokoj/EcclesiaTimePlanner/releases/latest";

/// Optional Ed25519 public key (base64, from `nsh keygen`) that locks manifests to signed releases.
pub(crate) const UPDATE_PUBLIC_KEY: Option<&str> = None;

/// Application bundle identifier matching `app/nsh.json`.
const APP_ID: &str = "org.ecclesiasoftlabs.timeplanner";

/// Running crate semver string.
pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Metadata describing an available update verified by `nsh-updater`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UpdateInfo {
    pub(crate) version: String,
    pub(crate) notes: Option<String>,
    pub(crate) url: String,
    pub(crate) sha256: Option<String>,
    pub(crate) size: Option<u64>,
    pub(crate) can_install: bool,
}

/// Reactive UI status for the Software Updates section in Settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum AppUpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate {
        version: String,
    },
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        received: u64,
        total: Option<u64>,
    },
    ReadyToInstall {
        info: UpdateInfo,
    },
    ScheduledOnQuit {
        version: String,
    },
    Error(String),
}

struct UpdaterRuntime {
    pending_status: Mutex<Option<AppUpdateStatus>>,
    staged: Mutex<Option<Staged>>,
    install_on_quit: AtomicBool,
    cancel_download: Arc<AtomicBool>,
    busy: AtomicBool,
}

impl UpdaterRuntime {
    fn new() -> Self {
        Self {
            pending_status: Mutex::new(None),
            staged: Mutex::new(None),
            install_on_quit: AtomicBool::new(false),
            cancel_download: Arc::new(AtomicBool::new(false)),
            busy: AtomicBool::new(false),
        }
    }
}

static RUNTIME: std::sync::OnceLock<UpdaterRuntime> = std::sync::OnceLock::new();

fn rt() -> &'static UpdaterRuntime {
    RUNTIME.get_or_init(UpdaterRuntime::new)
}

fn push_status(status: AppUpdateStatus) {
    if let Ok(mut guard) = rt().pending_status.lock() {
        *guard = Some(status);
    }
}

/// Drains the latest background updater status update, if any.
#[must_use]
pub(crate) fn poll_status() -> Option<AppUpdateStatus> {
    rt().pending_status.lock().ok().and_then(|mut g| g.take())
}

/// Builds the `nsh-updater` [`Config`] for Ecclesia Time Planner.
#[must_use]
pub(crate) fn updater_config() -> Config {
    let mut cfg = Config::default();
    cfg.id = APP_ID.to_owned();
    cfg.version = CURRENT_VERSION.to_owned();
    cfg.name = Some("Ecclesia Time Planner".to_owned());
    cfg.github = Some(UPDATE_GITHUB_REPO.to_owned());
    cfg.public_key = UPDATE_PUBLIC_KEY.map(str::to_owned);
    cfg
}

/// Resolves the running desktop [`Installation`] (Windows dir, macOS `.app`, or Linux dir).
#[must_use]
pub(crate) fn current_installation() -> Option<Installation> {
    let exe = std::env::current_exe().ok()?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    let parent = exe.parent()?;
    let root = if cfg!(target_os = "macos") {
        // Inside `Ecclesia Time Planner.app/Contents/MacOS/ecclesia-time-planner`
        parent
            .parent()
            .and_then(Path::parent)
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
            .unwrap_or(parent)
    } else {
        parent
    };
    Installation::directory(root, &exe)
}

/// Removes leftover `.nsh-updater-old-*` files after an earlier self-update.
pub(crate) fn cleanup_leftovers_on_startup() {
    if let Some(inst) = current_installation() {
        inst.remove_leftovers();
    }
}

/// Finishes any update that the user scheduled with "Install on quit".
pub(crate) fn finish_staged_on_quit() {
    if !rt().install_on_quit.swap(false, Ordering::SeqCst) {
        return;
    }
    let staged = rt().staged.lock().ok().and_then(|mut g| g.take());
    if let Some(staged) = staged {
        let _ = staged.finish();
    }
}

/// Formats byte sizes cleanly (`3.2 MB`, `512 KB`, etc.).
#[must_use]
pub(crate) fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(12)))
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .into()
}

fn fetch_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut resp = agent
        .get(url)
        .header(
            "User-Agent",
            concat!("EcclesiaTimePlanner/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| friendly_http_error(url, &e))?;
    let mut bytes = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Failed reading update manifest: {e}"))?;
    Ok(bytes)
}

fn friendly_http_error(url: &str, err: &ureq::Error) -> String {
    let raw = err.to_string();
    if raw.contains("404") {
        if url.ends_with("latest.json") {
            "No published update manifest was found yet on GitHub Releases (repository may be private or no release manifest is uploaded yet).".to_owned()
        } else {
            "The update file could not be found on GitHub Releases (HTTP 404).".to_owned()
        }
    } else if raw.contains("403") || raw.contains("401") {
        "GitHub denied access to the release manifest (repository may be private).".to_owned()
    } else if raw.to_ascii_lowercase().contains("dns")
        || raw.to_ascii_lowercase().contains("connect")
        || raw.to_ascii_lowercase().contains("timeout")
    {
        "Could not reach GitHub. Check your internet connection and try again.".to_owned()
    } else {
        format!("Update check failed: {raw}")
    }
}

/// Checks GitHub Releases on a background thread.
///
/// When `quiet` is `true` (opt-in startup check), up-to-date and offline errors
/// remain silent and leave the UI untouched.
pub(crate) fn spawn_check_for_update(quiet: bool) {
    if rt().busy.swap(true, Ordering::SeqCst) {
        return;
    }
    if !quiet {
        push_status(AppUpdateStatus::Checking);
    }

    std::thread::spawn(move || {
        let outcome = check_for_update_blocking();
        rt().busy.store(false, Ordering::SeqCst);
        match outcome {
            Ok(Some(info)) => push_status(AppUpdateStatus::Available(info)),
            Ok(None) => {
                if !quiet {
                    push_status(AppUpdateStatus::UpToDate {
                        version: CURRENT_VERSION.to_owned(),
                    });
                }
            }
            Err(msg) => {
                if !quiet {
                    push_status(AppUpdateStatus::Error(msg));
                }
            }
        }
    });
}

/// Returns `true` when `candidate` is strictly newer than `current` (semver `major.minor.patch`).
#[must_use]
pub(crate) fn is_newer_version(current: &str, candidate: &str) -> bool {
    let parse = |raw: &str| -> Option<(u64, u64, u64)> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let core = trimmed.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().unwrap_or("0").parse().ok()?;
        let patch = parts.next().unwrap_or("0").parse().ok()?;
        Some((major, minor, patch))
    };
    match (parse(current), parse(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Argus-inspired once-per-version update announcement filter.
///
/// Returns `Some(version)` when an available or ready update has not yet been
/// announced in this session and was not dismissed by the user.
#[must_use]
pub(crate) fn should_announce_update(
    status: &AppUpdateStatus,
    announced_version: Option<&str>,
    dismissed_version: Option<&str>,
) -> Option<String> {
    let version = match status {
        AppUpdateStatus::Available(info) | AppUpdateStatus::ReadyToInstall { info } => {
            info.version.as_str()
        }
        _ => return None,
    };
    if version.is_empty()
        || announced_version == Some(version)
        || dismissed_version == Some(version)
    {
        return None;
    }
    Some(version.to_owned())
}

fn check_for_update_blocking() -> Result<Option<UpdateInfo>, String> {
    let cfg = updater_config();
    cfg.validate()
        .map_err(|e| format!("Updater configuration invalid: {e}"))?;
    let agent = http_agent();
    let manifest_url = cfg.manifest_url();
    match fetch_bytes(&agent, &manifest_url) {
        Ok(manifest_bytes) => {
            let sig_bytes = match cfg.signature_url() {
                Some(sig_url) => Some(fetch_bytes(&agent, &sig_url)?),
                None => None,
            };
            let platform = nsh_updater::platform();
            let available = cfg
                .check(&manifest_bytes, sig_bytes.as_deref(), &platform)
                .map_err(|e| format!("Update verification failed: {e}"))?;
            let Some(avail) = available else {
                return Ok(None);
            };
            let can_install = avail.sha256.is_some()
                && current_installation().is_some_and(|inst| inst.can_install());
            Ok(Some(UpdateInfo {
                version: avail.version,
                notes: avail.notes,
                url: avail.url,
                sha256: avail.sha256,
                size: avail.size,
                can_install,
            }))
        }
        Err(manifest_err) => {
            // Fallback to GitHub Releases API when `latest.json` is not yet uploaded on the release.
            match check_github_releases_api_fallback(&agent) {
                Ok(found) => Ok(found),
                Err(_) => Err(manifest_err),
            }
        }
    }
}

fn check_github_releases_api_fallback(agent: &ureq::Agent) -> Result<Option<UpdateInfo>, String> {
    let bytes = fetch_bytes(agent, GITHUB_LATEST_API_URL)?;
    parse_github_release_json(&bytes, CURRENT_VERSION)
}

fn parse_github_release_json(
    bytes: &[u8],
    current_version: &str,
) -> Result<Option<UpdateInfo>, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    let tag = value
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim();
    let version = tag.trim_start_matches(['v', 'V']);
    if version.is_empty() || !is_newer_version(current_version, version) {
        return Ok(None);
    }
    let notes = value
        .get("body")
        .and_then(serde_json::Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let html_url = value
        .get("html_url")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(RELEASES_PAGE_URL)
        .to_owned();
    let (asset_url, asset_size) = select_platform_asset(&value).unwrap_or((html_url, None));
    Ok(Some(UpdateInfo {
        version: version.to_owned(),
        notes,
        url: asset_url,
        sha256: None,
        size: asset_size,
        can_install: false,
    }))
}

fn select_platform_asset(release: &serde_json::Value) -> Option<(String, Option<u64>)> {
    let assets = release.get("assets")?.as_array()?;
    let preferred_ext = if cfg!(target_os = "windows") {
        ".msi"
    } else if cfg!(target_os = "macos") {
        ".dmg"
    } else {
        ".deb"
    };
    for asset in assets {
        let name = asset
            .get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if name.to_ascii_lowercase().ends_with(preferred_ext)
            && let Some(url) = asset
                .get("browser_download_url")
                .and_then(serde_json::Value::as_str)
        {
            let size = asset.get("size").and_then(serde_json::Value::as_u64);
            return Some((url.to_owned(), size));
        }
    }
    None
}

/// Cancels an in-progress update download, if one is running.
pub(crate) fn cancel_download() {
    rt().cancel_download.store(true, Ordering::SeqCst);
}

/// Downloads, SHA-256 verifies, and stages the update archive on a background thread.
pub(crate) fn spawn_download_update(info: UpdateInfo) {
    if rt().busy.swap(true, Ordering::SeqCst) {
        return;
    }
    rt().cancel_download.store(false, Ordering::SeqCst);
    push_status(AppUpdateStatus::Downloading {
        info: info.clone(),
        received: 0,
        total: info.size,
    });

    std::thread::spawn(move || {
        let result = download_and_stage_blocking(&info, &rt().cancel_download);
        rt().busy.store(false, Ordering::SeqCst);
        match result {
            Ok(staged) => {
                if let Ok(mut guard) = rt().staged.lock() {
                    *guard = Some(staged);
                }
                rt().install_on_quit.store(false, Ordering::SeqCst);
                push_status(AppUpdateStatus::ReadyToInstall { info });
            }
            Err(DownloadErr::Cancelled) => {
                push_status(AppUpdateStatus::Available(info));
            }
            Err(DownloadErr::Failed(msg)) => {
                push_status(AppUpdateStatus::Error(msg));
            }
        }
    });
}

enum DownloadErr {
    Cancelled,
    Failed(String),
}

fn update_archive_path(url: &str, version: &str) -> Result<PathBuf, String> {
    let dir = local_app_data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("updates");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not prepare updates directory: {e}"))?;
    let ext = if url.ends_with(".tar.gz") {
        "tar.gz"
    } else if url.ends_with(".zip") {
        "zip"
    } else {
        "bin"
    };
    let clean_ver: String = version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    Ok(dir.join(format!("ecclesia-update-{clean_ver}.{ext}")))
}

fn download_and_stage_blocking(
    info: &UpdateInfo,
    cancel: &AtomicBool,
) -> Result<Staged, DownloadErr> {
    let Some(expected_sha) = info.sha256.as_deref() else {
        return Err(DownloadErr::Failed(
            "This release does not carry an archive digest for in-place updates; download from GitHub Releases instead.".to_owned(),
        ));
    };
    let Some(inst) = current_installation() else {
        return Err(DownloadErr::Failed(
            "Could not locate the installed application directory.".to_owned(),
        ));
    };
    if !inst.can_install() {
        return Err(DownloadErr::Failed(
            "The installation folder is read-only. Download the installer from GitHub Releases to update.".to_owned(),
        ));
    }

    let archive_path =
        update_archive_path(&info.url, &info.version).map_err(DownloadErr::Failed)?;
    let _ = fs::remove_file(&archive_path);

    let agent = http_agent();
    let mut resp = agent
        .get(&info.url)
        .header(
            "User-Agent",
            concat!("EcclesiaTimePlanner/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| DownloadErr::Failed(friendly_http_error(&info.url, &e)))?;

    let mut file = File::create(&archive_path)
        .map_err(|e| DownloadErr::Failed(format!("Could not create download file: {e}")))?;
    let mut verifier = Download::new(expected_sha, info.size);
    let mut reader = resp.body_mut().as_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut last_emit = 0u64;

    loop {
        if cancel.load(Ordering::SeqCst) {
            drop(file);
            let _ = fs::remove_file(&archive_path);
            return Err(DownloadErr::Cancelled);
        }
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&archive_path);
            DownloadErr::Failed(format!("Download interrupted: {e}"))
        })?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(&archive_path);
            DownloadErr::Failed(format!("Could not write download file: {e}"))
        })?;
        let received = verifier.update(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(&archive_path);
            DownloadErr::Failed(format!("Download integrity check failed: {e}"))
        })?;
        if received.saturating_sub(last_emit) >= 256 * 1024 || info.size == Some(received) {
            last_emit = received;
            push_status(AppUpdateStatus::Downloading {
                info: info.clone(),
                received,
                total: info.size,
            });
        }
    }
    drop(file);

    verifier.finish().map_err(|e| {
        let _ = fs::remove_file(&archive_path);
        DownloadErr::Failed(format!("Update archive SHA-256 mismatch: {e}"))
    })?;

    let staged = inst.stage(&archive_path).map_err(|e| {
        let _ = fs::remove_file(&archive_path);
        DownloadErr::Failed(format!("Could not stage update package: {e}"))
    })?;
    let _ = fs::remove_file(&archive_path);
    Ok(staged)
}

/// Applies the staged update right now and relaunches into the new version.
pub(crate) fn apply_install_and_relaunch() -> Result<(), String> {
    let staged = rt()
        .staged
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .ok_or_else(|| "No downloaded update is ready to install.".to_owned())?;
    rt().install_on_quit.store(false, Ordering::SeqCst);
    staged
        .finish()
        .map_err(|e| format!("Could not install update: {e}"))?;
    nsh_core::element::desktop::restart();
    Ok(())
}

/// Marks the staged update to finish replacing files cleanly when the user quits.
pub(crate) fn schedule_install_on_quit(version: String) -> Result<(), String> {
    let has_staged = rt().staged.lock().ok().is_some_and(|g| g.is_some());
    if !has_staged {
        return Err("No downloaded update is ready to stage.".to_owned());
    }
    rt().install_on_quit.store(true, Ordering::SeqCst);
    push_status(AppUpdateStatus::ScheduledOnQuit { version });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updater_config_points_to_abelokoj_github_manifest() {
        let cfg = updater_config();
        cfg.validate()
            .expect("default updater config must validate");
        assert_eq!(
            cfg.manifest_url(),
            "https://github.com/abelokoj/EcclesiaTimePlanner/releases/latest/download/latest.json"
        );
    }

    #[test]
    fn manifest_check_detects_newer_version_and_skips_same_or_older() {
        let cfg = updater_config();
        let plat = nsh_updater::platform();
        let newer = serde_json::json!({
            "id": APP_ID,
            "version": "9.9.9",
            "notes": "Fresh desktop release",
            "platforms": {
                &plat: {
                    "url": "https://github.com/abelokoj/EcclesiaTimePlanner/releases/download/v9.9.9/EcclesiaTimePlanner-v9.9.9-win-x64.zip",
                    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "size": 123456
                }
            }
        });
        let found = cfg
            .check(&serde_json::to_vec(&newer).unwrap(), None, &plat)
            .expect("valid manifest")
            .expect("newer version should be offered");
        assert_eq!(found.version, "9.9.9");
        assert_eq!(found.notes.as_deref(), Some("Fresh desktop release"));

        let same = serde_json::json!({
            "id": APP_ID,
            "version": CURRENT_VERSION,
            "platforms": {
                &plat: {
                    "url": "https://github.com/abelokoj/EcclesiaTimePlanner/releases/download/v0.1.0/app.zip",
                    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                }
            }
        });
        assert!(
            cfg.check(&serde_json::to_vec(&same).unwrap(), None, &plat)
                .expect("valid same-version manifest")
                .is_none()
        );
    }

    #[test]
    fn format_bytes_human_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(64_000), "64 KB");
        assert_eq!(format_bytes(19_250_000), "19.2 MB");
    }

    #[test]
    fn semver_and_once_per_version_announcement_rules() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));

        let info = UpdateInfo {
            version: "0.2.0".to_owned(),
            notes: Some("Polish and fixes".to_owned()),
            url: RELEASES_PAGE_URL.to_owned(),
            sha256: None,
            size: None,
            can_install: false,
        };
        let status = AppUpdateStatus::Available(info);
        assert_eq!(
            should_announce_update(&status, None, None),
            Some("0.2.0".to_owned())
        );
        assert_eq!(should_announce_update(&status, Some("0.2.0"), None), None);
        assert_eq!(should_announce_update(&status, None, Some("0.2.0")), None);
        assert_eq!(
            should_announce_update(&status, Some("0.1.5"), Some("0.1.5")),
            Some("0.2.0".to_owned())
        );
    }

    #[test]
    fn github_release_api_fallback_detects_newer_version() {
        let payload = br#"{
            "tag_name": "v0.2.0",
            "body": "Added nsh-ui polish and About page.",
            "html_url": "https://github.com/abelokoj/EcclesiaTimePlanner/releases/tag/v0.2.0",
            "assets": []
        }"#;
        let found = parse_github_release_json(payload, "0.1.0")
            .expect("json parses")
            .expect("newer version found");
        assert_eq!(found.version, "0.2.0");
        assert_eq!(
            found.notes.as_deref(),
            Some("Added nsh-ui polish and About page.")
        );

        let same = parse_github_release_json(payload, "0.2.0").expect("json parses");
        assert!(same.is_none());
    }
}
