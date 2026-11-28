//! Google Drive API v3 connector (`appDataFolder` and `drive.file` scopes).
//!
//! Features:
//! - OAuth 2.0 PKCE authorize URL builder.
//! - `changes.list` incremental cursor sync with automatic HTTP `410 Gone` full reconciliation signal.
//! - Strict 256 KiB (`262_144` B) aligned resumable upload chunker.
//! - Bidirectional `path <-> file_id` cache avoiding redundant Drive metadata searches.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::RwLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::BackendKind;
use crate::backends::{
    BackendCapabilities, CommitMeta, DeltaBatch, DeltaChange, DeltaCursor, DeltaSyncMode, PutItem,
    SyncBackend,
};
use crate::error::SyncError;
use crate::protocol::RemotePath;

/// Strict Google Drive resumable upload chunk alignment in bytes (256 KiB = `262_144` B).
pub const GDRIVE_CHUNK_ALIGN_BYTES: usize = 256 * 1024;

/// Default Google Drive resumable upload chunk size (`16 * 256 KiB = 4 MiB`).
pub const GDRIVE_DEFAULT_CHUNK_BYTES: usize = 16 * GDRIVE_CHUNK_ALIGN_BYTES;

/// Default Google Drive API v3 REST base URL.
pub const DEFAULT_GDRIVE_API_BASE: &str = "https://www.googleapis.com/drive/v3";

/// Default Google Drive resumable upload base URL.
pub const DEFAULT_GDRIVE_UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3";

/// Google Drive storage space selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoogleDriveSpace {
    /// Hidden application data folder (`spaces=appDataFolder`, parent `"appDataFolder"`).
    AppDataFolder,
    /// User-visible Drive folder accessible under the narrow `drive.file` scope.
    DriveFile {
        /// Parent Drive folder ID created or selected by the user.
        root_folder_id: String,
    },
}

impl GoogleDriveSpace {
    /// Returns the Drive v3 `spaces` query parameter value.
    #[must_use]
    pub const fn space_param(&self) -> &'static str {
        match self {
            Self::AppDataFolder => "appDataFolder",
            Self::DriveFile { .. } => "drive",
        }
    }

    /// Returns the Drive parent folder ID for newly created encrypted objects.
    #[must_use]
    pub fn parent_folder_id(&self) -> &str {
        match self {
            Self::AppDataFolder => "appDataFolder",
            Self::DriveFile { root_folder_id } => root_folder_id.as_str(),
        }
    }
}

/// OAuth 2.0 PKCE authorization parameters for Google Drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleDriveOAuthConfig {
    /// OAuth 2.0 client ID.
    pub client_id: String,
    /// Loopback or custom-scheme redirect URI.
    pub redirect_uri: String,
    /// Requested OAuth scopes (defaults to `https://www.googleapis.com/auth/drive.appdata`).
    pub scopes: Vec<String>,
}

impl GoogleDriveOAuthConfig {
    /// Builds a Google OAuth 2.0 PKCE (`S256`) authorization URL.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if required parameters are empty.
    pub fn build_pkce_authorize_url(
        &self,
        state: &str,
        code_challenge: &str,
    ) -> Result<String, SyncError> {
        if self.client_id.trim().is_empty()
            || self.redirect_uri.trim().is_empty()
            || state.trim().is_empty()
            || code_challenge.trim().is_empty()
        {
            return Err(SyncError::InvalidConfig(String::from(
                "google drive pkce parameters must be non-empty",
            )));
        }
        let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
            .map_err(|err| SyncError::InvalidConfig(err.to_string()))?;
        let scope_joined = if self.scopes.is_empty() {
            String::from("https://www.googleapis.com/auth/drive.appdata")
        } else {
            self.scopes.join(" ")
        };
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("access_type", "offline")
            .append_pair("prompt", "consent")
            .append_pair("scope", &scope_joined)
            .append_pair("state", state)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }
}

/// Configuration for [`GoogleDriveBackend`].
#[derive(Clone)]
pub struct GoogleDriveConfig {
    /// OAuth 2.0 Bearer access token (redacted in `Debug` output).
    pub access_token: String,
    /// Target storage space (`AppDataFolder` or `DriveFile`).
    pub space: GoogleDriveSpace,
    /// Google Drive API v3 base URL.
    pub api_base_url: String,
    /// Google Drive resumable upload base URL.
    pub upload_base_url: String,
    /// Resumable chunk size in bytes (must be a positive multiple of 256 KiB).
    pub chunk_size_bytes: usize,
    /// HTTP timeout in seconds.
    pub timeout_secs: u64,
}

impl GoogleDriveConfig {
    /// Creates a Google Drive v3 configuration with default endpoints and 4 MiB chunks.
    #[must_use]
    pub fn new(access_token: impl Into<String>, space: GoogleDriveSpace) -> Self {
        Self {
            access_token: access_token.into(),
            space,
            api_base_url: String::from(DEFAULT_GDRIVE_API_BASE),
            upload_base_url: String::from(DEFAULT_GDRIVE_UPLOAD_BASE),
            chunk_size_bytes: GDRIVE_DEFAULT_CHUNK_BYTES,
            timeout_secs: 30,
        }
    }
}

impl fmt::Debug for GoogleDriveConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleDriveConfig")
            .field("access_token", &"<redacted>")
            .field("space", &self.space)
            .field("api_base_url", &self.api_base_url)
            .field("upload_base_url", &self.upload_base_url)
            .field("chunk_size_bytes", &self.chunk_size_bytes)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

/// A single 256 KiB aligned chunk range for a Google Drive resumable upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GDriveChunkRange {
    /// Inclusive starting byte offset.
    pub start: usize,
    /// Inclusive ending byte offset.
    pub end_inclusive: usize,
    /// Total file size in bytes.
    pub total_bytes: usize,
}

impl GDriveChunkRange {
    /// Formats the HTTP `Content-Range` header (`bytes start-end/total`).
    #[must_use]
    pub fn content_range_header(self) -> String {
        format!(
            "bytes {}-{}/{}",
            self.start, self.end_inclusive, self.total_bytes
        )
    }

    /// Returns the number of bytes in this chunk.
    #[must_use]
    pub const fn len(self) -> usize {
        self.end_inclusive - self.start + 1
    }

    /// Returns `true` if this chunk has zero bytes (always `false` for valid ranges).
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// Plans strict 256 KiB (`262_144` B) aligned resumable upload chunks for Google Drive.
///
/// Every non-final chunk has length equal to `chunk_size`, which MUST be a positive multiple
/// of [`GDRIVE_CHUNK_ALIGN_BYTES`] (`262_144`).
///
/// # Errors
///
/// Returns [`SyncError::InvalidConfig`] if `total_bytes == 0`, `chunk_size == 0`, or
/// `chunk_size` is not a multiple of `262_144`.
pub fn plan_resumable_chunks(
    total_bytes: usize,
    chunk_size: usize,
) -> Result<Vec<GDriveChunkRange>, SyncError> {
    if total_bytes == 0 {
        return Err(SyncError::InvalidConfig(String::from(
            "gdrive total_bytes must be greater than zero",
        )));
    }
    if chunk_size == 0 || !chunk_size.is_multiple_of(GDRIVE_CHUNK_ALIGN_BYTES) {
        return Err(SyncError::InvalidConfig(format!(
            "gdrive chunk_size {chunk_size} must be a positive multiple of {GDRIVE_CHUNK_ALIGN_BYTES} (256 KiB)"
        )));
    }

    let mut out = Vec::with_capacity(total_bytes.div_ceil(chunk_size));
    let mut start = 0usize;
    while start < total_bytes {
        let len = (total_bytes - start).min(chunk_size);
        let end_inclusive = start + len - 1;
        out.push(GDriveChunkRange {
            start,
            end_inclusive,
            total_bytes,
        });
        start += len;
    }
    Ok(out)
}

#[derive(Debug, Default)]
struct FileIdCache {
    path_to_id: BTreeMap<String, String>,
    id_to_path: BTreeMap<String, String>,
}

impl FileIdCache {
    fn insert(&mut self, path: &RemotePath, file_id: String) {
        let key = path.as_str().to_owned();
        if let Some(old_id) = self.path_to_id.insert(key.clone(), file_id.clone()) {
            self.id_to_path.remove(&old_id);
        }
        self.id_to_path.insert(file_id, key);
    }

    fn remove_by_path(&mut self, path: &RemotePath) -> Option<String> {
        let id = self.path_to_id.remove(path.as_str())?;
        self.id_to_path.remove(&id);
        Some(id)
    }

    fn remove_by_id(&mut self, file_id: &str) -> Option<String> {
        let path = self.id_to_path.remove(file_id)?;
        self.path_to_id.remove(&path);
        Some(path)
    }

    fn file_id(&self, path: &RemotePath) -> Option<String> {
        self.path_to_id.get(path.as_str()).cloned()
    }

    fn path_for_id(&self, file_id: &str) -> Option<String> {
        self.id_to_path.get(file_id).cloned()
    }
}

/// Google Drive API v3 [`SyncBackend`] client.
pub struct GoogleDriveBackend {
    config: GoogleDriveConfig,
    agent: ureq::Agent,
    cache: RwLock<FileIdCache>,
}

impl fmt::Debug for GoogleDriveBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleDriveBackend")
            .field("config", &self.config)
            .finish()
    }
}

impl GoogleDriveBackend {
    /// Creates a new [`GoogleDriveBackend`] after validating 256 KiB chunk alignment and URLs.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if chunk alignment or base URLs are invalid.
    pub fn new(config: GoogleDriveConfig) -> Result<Self, SyncError> {
        if config.chunk_size_bytes == 0
            || !config
                .chunk_size_bytes
                .is_multiple_of(GDRIVE_CHUNK_ALIGN_BYTES)
        {
            return Err(SyncError::InvalidConfig(format!(
                "chunk_size_bytes must be a positive multiple of {GDRIVE_CHUNK_ALIGN_BYTES}"
            )));
        }
        Url::parse(&config.api_base_url)
            .map_err(|err| SyncError::InvalidConfig(format!("invalid api_base_url: {err}")))?;
        Url::parse(&config.upload_base_url)
            .map_err(|err| SyncError::InvalidConfig(format!("invalid upload_base_url: {err}")))?;

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(config.timeout_secs.max(1))))
            .build()
            .into();

        Ok(Self {
            config,
            agent,
            cache: RwLock::new(FileIdCache::default()),
        })
    }

    /// Inserts or updates a cached `(path -> file_id)` mapping.
    pub fn cache_file_id(&self, path: &RemotePath, file_id: impl Into<String>) {
        let mut guard = self.cache.write().expect("gdrive cache lock poisoned");
        guard.insert(path, file_id.into());
    }

    /// Looks up the cached Google Drive `file_id` for `path`, if known.
    #[must_use]
    pub fn cached_file_id(&self, path: &RemotePath) -> Option<String> {
        let guard = self.cache.read().expect("gdrive cache lock poisoned");
        guard.file_id(path)
    }

    /// Builds the `changes.list` URL for the given page token.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if URL construction fails.
    pub fn changes_list_url(&self, page_token: &str) -> Result<String, SyncError> {
        let base = format!("{}/changes", self.config.api_base_url.trim_end_matches('/'));
        let mut url = Url::parse(&base).map_err(|err| SyncError::InvalidConfig(err.to_string()))?;
        url.query_pairs_mut()
            .append_pair("pageToken", page_token)
            .append_pair("spaces", self.config.space.space_param())
            .append_pair("includeRemoved", "true")
            .append_pair(
                "fields",
                "nextPageToken,newStartPageToken,changes(fileId,removed,file(id,name,trashed))",
            );
        Ok(url.into())
    }

    /// Builds the resumable upload initiation URL for creating or updating a file.
    #[must_use]
    pub fn resumable_upload_url(&self, existing_file_id: Option<&str>) -> String {
        let base = self.config.upload_base_url.trim_end_matches('/');
        match existing_file_id {
            Some(id) => format!("{base}/files/{id}?uploadType=resumable"),
            None => format!("{base}/files?uploadType=resumable"),
        }
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.config.access_token)
    }

    fn fetch_start_page_token(&self) -> Result<DeltaCursor, SyncError> {
        let url = format!(
            "{}/changes/startPageToken",
            self.config.api_base_url.trim_end_matches('/')
        );
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.bearer())
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "gdrive startPageToken failed with HTTP {status}"
            )));
        }
        let parsed: StartPageTokenResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        Ok(DeltaCursor::new(parsed.start_page_token))
    }

    fn refresh_cache(&self) -> Result<Vec<RemotePath>, SyncError> {
        let base = format!("{}/files", self.config.api_base_url.trim_end_matches('/'));
        let mut page_token: Option<String> = None;
        let mut paths = Vec::new();

        loop {
            let mut url =
                Url::parse(&base).map_err(|err| SyncError::InvalidConfig(err.to_string()))?;
            let q = format!(
                "'{}' in parents and trashed = false",
                self.config.space.parent_folder_id()
            );
            {
                let mut pairs = url.query_pairs_mut();
                pairs.append_pair("spaces", self.config.space.space_param());
                pairs.append_pair("q", &q);
                pairs.append_pair("fields", "nextPageToken,files(id,name)");
                pairs.append_pair("pageSize", "1000");
                if let Some(tok) = page_token.as_deref() {
                    pairs.append_pair("pageToken", tok);
                }
            }

            let mut res = self
                .agent
                .get(url.as_str())
                .header("Authorization", &self.bearer())
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if !(200..300).contains(&status) {
                return Err(SyncError::Transport(format!(
                    "gdrive files.list failed with HTTP {status}"
                )));
            }
            let page: FilesListResponse = res
                .body_mut()
                .read_json()
                .map_err(|err| SyncError::Serialization(err.to_string()))?;
            {
                let mut cache = self.cache.write().expect("gdrive cache lock poisoned");
                for file in page.files {
                    if let Ok(path) = RemotePath::parse(&file.name) {
                        cache.insert(&path, file.id);
                        paths.push(path);
                    }
                }
            }
            match page.next_page_token {
                Some(tok) if !tok.is_empty() => page_token = Some(tok),
                _ => break,
            }
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    fn upload_resumable_item(&self, item: &PutItem) -> Result<(), SyncError> {
        let existing_id = self.cached_file_id(&item.path);
        let init_url = self.resumable_upload_url(existing_id.as_deref());

        let metadata = if existing_id.is_some() {
            serde_json::json!({ "name": item.path.as_str() })
        } else {
            serde_json::json!({
                "name": item.path.as_str(),
                "parents": [self.config.space.parent_folder_id()]
            })
        };

        let init_res = if existing_id.is_some() {
            self.agent
                .patch(&init_url)
                .header("Authorization", &self.bearer())
                .header("X-Upload-Content-Type", "application/octet-stream")
                .header("X-Upload-Content-Length", &item.bytes.len().to_string())
                .send_json(&metadata)
        } else {
            self.agent
                .post(&init_url)
                .header("Authorization", &self.bearer())
                .header("X-Upload-Content-Type", "application/octet-stream")
                .header("X-Upload-Content-Length", &item.bytes.len().to_string())
                .send_json(&metadata)
        }
        .map_err(|err| SyncError::Transport(err.to_string()))?;

        let init_status = init_res.status().as_u16();
        if !(200..300).contains(&init_status) {
            return Err(SyncError::Transport(format!(
                "gdrive resumable init failed with HTTP {init_status}"
            )));
        }
        let upload_uri = init_res
            .headers()
            .get("Location")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                SyncError::Transport(String::from(
                    "gdrive resumable response missing Location header",
                ))
            })?
            .to_owned();

        let ranges = plan_resumable_chunks(item.bytes.len(), self.config.chunk_size_bytes)?;
        for range in ranges {
            let slice = &item.bytes[range.start..=range.end_inclusive];
            let mut res = self
                .agent
                .put(&upload_uri)
                .header("Content-Type", "application/octet-stream")
                .header("Content-Range", &range.content_range_header())
                .send(slice)
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if status == 308 {
                continue;
            }
            if (200..300).contains(&status) {
                if let Ok(created) = res.body_mut().read_json::<DriveFileMeta>() {
                    self.cache_file_id(&item.path, created.id);
                }
                continue;
            }
            return Err(SyncError::Transport(format!(
                "gdrive resumable chunk upload failed with HTTP {status}"
            )));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct StartPageTokenResponse {
    #[serde(rename = "startPageToken")]
    start_page_token: String,
}

#[derive(Deserialize)]
struct FilesListResponse {
    #[serde(default)]
    files: Vec<DriveFileMeta>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct DriveFileMeta {
    id: String,
    name: String,
    #[serde(default)]
    trashed: bool,
}

#[derive(Deserialize)]
struct ChangesListResponse {
    #[serde(default)]
    changes: Vec<DriveChangeItem>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
    #[serde(rename = "newStartPageToken")]
    new_start_page_token: Option<String>,
}

#[derive(Deserialize)]
struct DriveChangeItem {
    #[serde(rename = "fileId")]
    file_id: String,
    #[serde(default)]
    removed: bool,
    #[serde(default)]
    file: Option<DriveFileMeta>,
}

impl SyncBackend for GoogleDriveBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::GoogleDrive
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            max_single_put_bytes: GDRIVE_DEFAULT_CHUNK_BYTES,
            chunk_alignment_bytes: GDRIVE_CHUNK_ALIGN_BYTES,
            supports_atomic_batch: false,
            supports_delta_cursor: true,
            enforces_public_hardening: false,
        }
    }

    fn init_or_verify_root(&mut self) -> Result<(), SyncError> {
        let _ = self.refresh_cache()?;
        Ok(())
    }

    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError> {
        let all = self.refresh_cache()?;
        Ok(all
            .into_iter()
            .filter(|p| p.as_str().starts_with(prefix))
            .collect())
    }

    fn delta_since(&mut self, cursor: Option<&DeltaCursor>) -> Result<DeltaBatch, SyncError> {
        let Some(start_cursor) = cursor else {
            let paths = self.refresh_cache()?;
            let next_token = self.fetch_start_page_token()?;
            return Ok(DeltaBatch {
                changes: paths.into_iter().map(DeltaChange::Upserted).collect(),
                next_cursor: Some(next_token),
                mode: DeltaSyncMode::Incremental,
            });
        };

        let mut token = start_cursor.as_str().to_owned();
        let mut latest_by_path: BTreeMap<String, DeltaChange> = BTreeMap::new();
        let mut final_token = None;

        loop {
            let url = self.changes_list_url(&token)?;
            let mut res = self
                .agent
                .get(&url)
                .header("Authorization", &self.bearer())
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if status == 410 {
                // Google Drive signals expired change tokens with HTTP 410 Gone.
                return Ok(DeltaBatch {
                    changes: Vec::new(),
                    next_cursor: None,
                    mode: DeltaSyncMode::FullReconcileRequired,
                });
            }
            if status == 429 {
                return Err(SyncError::RateLimited {
                    retry_after_secs: 15,
                });
            }
            if !(200..300).contains(&status) {
                return Err(SyncError::Transport(format!(
                    "gdrive changes.list failed with HTTP {status}"
                )));
            }
            let page: ChangesListResponse = res
                .body_mut()
                .read_json()
                .map_err(|err| SyncError::Serialization(err.to_string()))?;

            {
                let mut cache = self.cache.write().expect("gdrive cache lock poisoned");
                for change in page.changes {
                    let is_deleted =
                        change.removed || change.file.as_ref().is_some_and(|f| f.trashed);
                    if is_deleted {
                        let maybe_path = change
                            .file
                            .as_ref()
                            .map(|f| f.name.clone())
                            .or_else(|| cache.remove_by_id(&change.file_id));
                        if let Some(raw_path) = maybe_path
                            && let Ok(parsed) = RemotePath::parse(&raw_path)
                        {
                            cache.remove_by_path(&parsed);
                            latest_by_path.insert(raw_path, DeltaChange::Deleted(parsed));
                        }
                    } else if let Some(file) = change.file
                        && let Ok(parsed) = RemotePath::parse(&file.name)
                    {
                        cache.insert(&parsed, file.id);
                        latest_by_path.insert(file.name, DeltaChange::Upserted(parsed));
                    } else if let Some(known) = cache.path_for_id(&change.file_id)
                        && let Ok(parsed) = RemotePath::parse(&known)
                    {
                        latest_by_path.insert(known, DeltaChange::Upserted(parsed));
                    }
                }
            }

            if let Some(new_start) = page.new_start_page_token {
                final_token = Some(DeltaCursor::new(new_start));
            }
            match page.next_page_token {
                Some(next) if !next.is_empty() => token = next,
                _ => break,
            }
        }

        Ok(DeltaBatch {
            changes: latest_by_path.into_values().collect(),
            next_cursor: final_token,
            mode: DeltaSyncMode::Incremental,
        })
    }

    fn get_bytes(&self, path: &RemotePath) -> Result<Vec<u8>, SyncError> {
        let file_id = match self.cached_file_id(path) {
            Some(id) => id,
            None => {
                let _ = self.refresh_cache()?;
                self.cached_file_id(path)
                    .ok_or_else(|| SyncError::NotFound(path.as_str().to_owned()))?
            }
        };
        let url = format!(
            "{}/files/{file_id}?alt=media",
            self.config.api_base_url.trim_end_matches('/')
        );
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.bearer())
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 404 {
            return Err(SyncError::NotFound(path.as_str().to_owned()));
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "gdrive download failed with HTTP {status}"
            )));
        }
        res.body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map_err(|err| SyncError::Transport(err.to_string()))
    }

    fn put_batch(&mut self, items: &[PutItem], _commit_meta: &CommitMeta) -> Result<(), SyncError> {
        for item in items {
            self.upload_resumable_item(item)?;
        }
        Ok(())
    }

    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError> {
        for path in paths {
            let Some(file_id) = self.cached_file_id(path) else {
                continue;
            };
            let url = format!(
                "{}/files/{file_id}",
                self.config.api_base_url.trim_end_matches('/')
            );
            let res = self
                .agent
                .delete(&url)
                .header("Authorization", &self.bearer())
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if status == 404 || (200..300).contains(&status) {
                let mut cache = self.cache.write().expect("gdrive cache lock poisoned");
                cache.remove_by_path(path);
            } else {
                return Err(SyncError::Transport(format!(
                    "gdrive delete failed with HTTP {status}"
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gdrive_resumable_chunks_strictly_enforce_256kib_alignment() {
        assert!(plan_resumable_chunks(500_000, 200_000).is_err());
        assert!(plan_resumable_chunks(0, GDRIVE_CHUNK_ALIGN_BYTES).is_err());

        let ranges = plan_resumable_chunks(600_000, GDRIVE_CHUNK_ALIGN_BYTES).unwrap();
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0].len(), 262_144);
        assert_eq!(ranges[1].len(), 262_144);
        assert_eq!(ranges[2].len(), 600_000 - 524_288);
        assert_eq!(ranges[0].content_range_header(), "bytes 0-262143/600000");
        assert_eq!(
            ranges[2].content_range_header(),
            "bytes 524288-599999/600000"
        );
    }

    #[test]
    fn gdrive_pkce_url_and_path_cache() {
        let oauth = GoogleDriveOAuthConfig {
            client_id: String::from("gid-123"),
            redirect_uri: String::from("http://127.0.0.1:50000/cb"),
            scopes: vec![],
        };
        let url = oauth.build_pkce_authorize_url("st1", "ch1").unwrap();
        assert!(url.contains("drive.appdata"));
        assert!(url.contains("code_challenge_method=S256"));

        let backend = GoogleDriveBackend::new(GoogleDriveConfig::new(
            "tok",
            GoogleDriveSpace::AppDataFolder,
        ))
        .unwrap();
        let path = RemotePath::manifest();
        backend.cache_file_id(&path, "file-xyz");
        assert_eq!(backend.cached_file_id(&path).as_deref(), Some("file-xyz"));
    }
}
