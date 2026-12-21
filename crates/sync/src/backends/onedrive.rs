//! Microsoft OneDrive connector (Microsoft Graph API v1.0 `approot` and visible folder).
//!
//! Features:
//! - OAuth 2.0 PKCE authorize URL builder.
//! - `/delta` cursor deduplication keeping the last occurrence per item ID.
//! - Direct `PUT` for objects `< 4 MiB` and 320 KiB (`327_680` B) aligned upload sessions for `>= 4 MiB`.
//! - HTTP `429 Too Many Requests` + `Retry-After` backoff math.

use std::collections::BTreeMap;
use std::fmt;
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

/// Maximum byte size for a single-shot OneDrive `PUT .../content` upload (4 MiB).
pub const ONEDRIVE_DIRECT_PUT_MAX_BYTES: usize = 4 * 1024 * 1024;

/// Mandatory OneDrive upload-session chunk alignment in bytes (320 KiB = `327_680` B).
pub const ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES: usize = 320 * 1024;

/// Default OneDrive upload-session chunk size (`10 * 320 KiB = 3_276_800` B).
pub const ONEDRIVE_DEFAULT_CHUNK_BYTES: usize = 10 * ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES;

/// Default Microsoft Graph REST API v1.0 base URL.
pub const DEFAULT_GRAPH_API_BASE: &str = "https://graph.microsoft.com/v1.0";

/// Default Microsoft identity platform OAuth2 tenant (`consumers` / `common`).
pub const DEFAULT_MICROSOFT_TENANT: &str = "common";

/// OneDrive vault root placement scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OneDriveFolderScope {
    /// Hidden application-private folder (`me/drive/special/approot`).
    AppRoot,
    /// User-visible named folder under the OneDrive root (`me/drive/root:/<folder_name>`).
    VisibleFolder {
        /// Top-level folder name inside the user's OneDrive root.
        folder_name: String,
    },
}

/// OAuth 2.0 PKCE authorization parameters for Microsoft OneDrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneDriveOAuthConfig {
    /// Registered public client / application ID.
    pub client_id: String,
    /// Loopback or custom-scheme redirect URI.
    pub redirect_uri: String,
    /// Microsoft identity tenant (`common`, `consumers`, or directory tenant ID).
    pub tenant: String,
    /// Requested OAuth scopes (e.g., `Files.ReadWrite.AppFolder offline_access`).
    pub scopes: Vec<String>,
}

impl OneDriveOAuthConfig {
    /// Builds a Microsoft OAuth 2.0 PKCE (`S256`) authorization URL.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if `client_id`, `redirect_uri`, `state`, or
    /// `code_challenge` is empty or produces an invalid URL.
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
                "onedrive pkce parameters must be non-empty",
            )));
        }
        let tenant = if self.tenant.trim().is_empty() {
            DEFAULT_MICROSOFT_TENANT
        } else {
            self.tenant.trim()
        };
        let base = format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/authorize");
        let mut url = Url::parse(&base)
            .map_err(|err| SyncError::InvalidConfig(format!("invalid authorize url: {err}")))?;
        let scope_joined = if self.scopes.is_empty() {
            String::from("Files.ReadWrite.AppFolder offline_access")
        } else {
            self.scopes.join(" ")
        };
        url.query_pairs_mut()
            .append_pair("client_id", &self.client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("response_mode", "query")
            .append_pair("scope", &scope_joined)
            .append_pair("state", state)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.into())
    }
}

/// Configuration for [`OneDriveBackend`].
#[derive(Clone)]
pub struct OneDriveConfig {
    /// OAuth 2.0 Bearer access token (redacted in `Debug` output).
    pub access_token: String,
    /// Root folder scope (`AppRoot` or `VisibleFolder`).
    pub scope: OneDriveFolderScope,
    /// Microsoft Graph API base URL (defaults to `https://graph.microsoft.com/v1.0`).
    pub graph_base_url: String,
    /// Upload session chunk size in bytes (must be a non-zero multiple of 320 KiB).
    pub upload_chunk_bytes: usize,
    /// Maximum HTTP request timeout in seconds.
    pub timeout_secs: u64,
}

impl OneDriveConfig {
    /// Creates a new configuration using Microsoft Graph v1.0 and `AppRoot`.
    #[must_use]
    pub fn new(access_token: impl Into<String>, scope: OneDriveFolderScope) -> Self {
        Self {
            access_token: access_token.into(),
            scope,
            graph_base_url: String::from(DEFAULT_GRAPH_API_BASE),
            upload_chunk_bytes: ONEDRIVE_DEFAULT_CHUNK_BYTES,
            timeout_secs: 30,
        }
    }
}

impl fmt::Debug for OneDriveConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OneDriveConfig")
            .field("access_token", &"<redacted>")
            .field("scope", &self.scope)
            .field("graph_base_url", &self.graph_base_url)
            .field("upload_chunk_bytes", &self.upload_chunk_bytes)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

/// A single byte-range chunk planned for a OneDrive resumable upload session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OneDriveUploadRange {
    /// Inclusive starting byte offset.
    pub start: usize,
    /// Inclusive ending byte offset.
    pub end_inclusive: usize,
    /// Total upload size in bytes.
    pub total_bytes: usize,
}

impl OneDriveUploadRange {
    /// Formats the HTTP `Content-Range` header value (`bytes start-end/total`).
    #[must_use]
    pub fn content_range_header(self) -> String {
        format!(
            "bytes {}-{}/{}",
            self.start, self.end_inclusive, self.total_bytes
        )
    }
}

/// Plans 320 KiB aligned byte ranges for a OneDrive resumable upload session.
///
/// # Errors
///
/// Returns [`SyncError::InvalidConfig`] if `total_bytes == 0`, `chunk_size == 0`, or
/// `chunk_size` is not a multiple of [`ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES`] (320 KiB).
pub fn plan_upload_session_chunks(
    total_bytes: usize,
    chunk_size: usize,
) -> Result<Vec<OneDriveUploadRange>, SyncError> {
    if total_bytes == 0 {
        return Err(SyncError::InvalidConfig(String::from(
            "upload session total_bytes must be greater than zero",
        )));
    }
    if chunk_size == 0 || !chunk_size.is_multiple_of(ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES) {
        return Err(SyncError::InvalidConfig(format!(
            "onedrive chunk_size {chunk_size} must be a positive multiple of {ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES}"
        )));
    }

    let mut ranges = Vec::with_capacity(total_bytes.div_ceil(chunk_size));
    let mut start = 0usize;
    while start < total_bytes {
        let len = (total_bytes - start).min(chunk_size);
        let end_inclusive = start + len - 1;
        ranges.push(OneDriveUploadRange {
            start,
            end_inclusive,
            total_bytes,
        });
        start += len;
    }
    Ok(ranges)
}

/// Computes backoff delay in seconds when OneDrive returns HTTP `429 Too Many Requests`.
///
/// Honors a numeric `Retry-After` header value when supplied (clamped to `1..=max_backoff_secs`),
/// and otherwise falls back to bounded exponential backoff (`2^attempt` capped at `max_backoff_secs`).
#[must_use]
pub fn compute_retry_delay_secs(
    retry_after_header: Option<&str>,
    attempt: u32,
    max_backoff_secs: u64,
) -> u64 {
    let cap = max_backoff_secs.max(1);
    if let Some(raw) = retry_after_header
        && let Ok(parsed) = raw.trim().parse::<u64>()
    {
        return parsed.clamp(1, cap);
    }
    let exp = 1u64.checked_shl(attempt.min(30)).unwrap_or(cap);
    exp.clamp(1, cap)
}

/// Raw delta entry returned by Microsoft Graph `/delta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OneDriveDeltaItem {
    /// Stable OneDrive driveItem ID.
    pub id: String,
    /// Relative path beneath the vault root, if resolvable.
    pub relative_path: Option<String>,
    /// Indicates whether the Graph item carries a `deleted` facet.
    pub is_deleted: bool,
}

/// Deduplicates a Graph `/delta` feed by keeping the **last** occurrence of each item ID.
///
/// Microsoft Graph `/delta` guarantees that if the same item appears multiple times across
/// pages, only the final occurrence reflects its current state. Non-ECSP paths are ignored.
#[must_use]
pub fn deduplicate_delta_items(items: &[OneDriveDeltaItem]) -> Vec<DeltaChange> {
    // Track last index per item id while preserving order of last appearance.
    let mut last_index: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, item) in items.iter().enumerate() {
        last_index.insert(item.id.as_str(), idx);
    }

    let mut ordered: Vec<(usize, &OneDriveDeltaItem)> = last_index
        .into_values()
        .map(|idx| (idx, &items[idx]))
        .collect();
    ordered.sort_by_key(|(idx, _)| *idx);

    let mut changes = Vec::new();
    for (_, item) in ordered {
        let Some(rel) = item.relative_path.as_deref() else {
            continue;
        };
        let Ok(path) = RemotePath::parse(rel) else {
            continue;
        };
        if item.is_deleted {
            changes.push(DeltaChange::Deleted(path));
        } else {
            changes.push(DeltaChange::Upserted(path));
        }
    }
    changes
}

/// Microsoft OneDrive Graph API v1.0 [`SyncBackend`] client.
pub struct OneDriveBackend {
    config: OneDriveConfig,
    agent: ureq::Agent,
}

impl fmt::Debug for OneDriveBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OneDriveBackend")
            .field("config", &self.config)
            .finish()
    }
}

impl OneDriveBackend {
    /// Constructs a new [`OneDriveBackend`] after validating chunk alignment.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if `upload_chunk_bytes` is not a positive multiple
    /// of 320 KiB or if `graph_base_url` is not a valid URL.
    pub fn new(config: OneDriveConfig) -> Result<Self, SyncError> {
        if config.upload_chunk_bytes == 0
            || !config
                .upload_chunk_bytes
                .is_multiple_of(ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES)
        {
            return Err(SyncError::InvalidConfig(format!(
                "upload_chunk_bytes must be a positive multiple of {ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES}"
            )));
        }
        Url::parse(&config.graph_base_url)
            .map_err(|err| SyncError::InvalidConfig(format!("invalid graph_base_url: {err}")))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(config.timeout_secs.max(1))))
            .build()
            .into();
        Ok(Self { config, agent })
    }

    /// Returns the Graph API URL representing the configured vault root folder.
    #[must_use]
    pub fn root_url(&self) -> String {
        let base = self.config.graph_base_url.trim_end_matches('/');
        match &self.config.scope {
            OneDriveFolderScope::AppRoot => format!("{base}/me/drive/special/approot"),
            OneDriveFolderScope::VisibleFolder { folder_name } => {
                let clean = folder_name.trim_matches('/');
                format!("{base}/me/drive/root:/{clean}")
            }
        }
    }

    /// Builds the Graph API URL for reading or directly uploading `path` (`< 4 MiB`).
    #[must_use]
    pub fn item_content_url(&self, path: &RemotePath) -> String {
        let base = self.config.graph_base_url.trim_end_matches('/');
        match &self.config.scope {
            OneDriveFolderScope::AppRoot => {
                format!(
                    "{base}/me/drive/special/approot:/{}:/content",
                    path.as_str()
                )
            }
            OneDriveFolderScope::VisibleFolder { folder_name } => {
                let clean = folder_name.trim_matches('/');
                format!("{base}/me/drive/root:/{clean}/{}:/content", path.as_str())
            }
        }
    }

    /// Builds the Graph API URL for addressing the item resource itself (e.g., `DELETE`).
    #[must_use]
    pub fn item_resource_url(&self, path: &RemotePath) -> String {
        let base = self.config.graph_base_url.trim_end_matches('/');
        match &self.config.scope {
            OneDriveFolderScope::AppRoot => {
                format!("{base}/me/drive/special/approot:/{}:", path.as_str())
            }
            OneDriveFolderScope::VisibleFolder { folder_name } => {
                let clean = folder_name.trim_matches('/');
                format!("{base}/me/drive/root:/{clean}/{}:", path.as_str())
            }
        }
    }

    /// Builds the Graph API URL to create a resumable upload session (`>= 4 MiB`).
    #[must_use]
    pub fn create_upload_session_url(&self, path: &RemotePath) -> String {
        let base = self.config.graph_base_url.trim_end_matches('/');
        match &self.config.scope {
            OneDriveFolderScope::AppRoot => format!(
                "{base}/me/drive/special/approot:/{}:/createUploadSession",
                path.as_str()
            ),
            OneDriveFolderScope::VisibleFolder { folder_name } => {
                let clean = folder_name.trim_matches('/');
                format!(
                    "{base}/me/drive/root:/{clean}/{}:/createUploadSession",
                    path.as_str()
                )
            }
        }
    }

    /// Builds the Graph API `/delta` URL for either initial enumeration or incremental polling.
    #[must_use]
    pub fn delta_url(&self, cursor: Option<&DeltaCursor>) -> String {
        if let Some(c) = cursor {
            return c.as_str().to_owned();
        }
        let base = self.config.graph_base_url.trim_end_matches('/');
        match &self.config.scope {
            OneDriveFolderScope::AppRoot => format!("{base}/me/drive/special/approot/delta"),
            OneDriveFolderScope::VisibleFolder { folder_name } => {
                let clean = folder_name.trim_matches('/');
                format!("{base}/me/drive/root:/{clean}:/delta")
            }
        }
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.config.access_token)
    }

    fn upload_resumable(&self, item: &PutItem) -> Result<(), SyncError> {
        let session_url = self.create_upload_session_url(&item.path);
        let body = serde_json::json!({
            "item": {
                "@microsoft.graph.conflictBehavior": "replace"
            }
        });
        let mut res = self
            .agent
            .post(&session_url)
            .header("Authorization", &self.bearer())
            .send_json(&body)
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 429 {
            let delay = retry_after_from_response(&res, 1);
            return Err(SyncError::RateLimited {
                retry_after_secs: delay,
            });
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "onedrive createUploadSession failed with HTTP {status}"
            )));
        }
        let session: UploadSessionResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;

        let ranges = plan_upload_session_chunks(item.bytes.len(), self.config.upload_chunk_bytes)?;
        for range in ranges {
            let slice = &item.bytes[range.start..=range.end_inclusive];
            let chunk_res = self
                .agent
                .put(&session.upload_url)
                .header("Content-Range", &range.content_range_header())
                .send(slice)
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let chunk_status = chunk_res.status().as_u16();
            if chunk_status == 429 {
                let delay = retry_after_from_response(&chunk_res, 1);
                return Err(SyncError::RateLimited {
                    retry_after_secs: delay,
                });
            }
            if !(200..300).contains(&chunk_status) {
                return Err(SyncError::Transport(format!(
                    "onedrive upload session chunk failed with HTTP {chunk_status}"
                )));
            }
        }
        Ok(())
    }

    fn strip_root_prefix(&self, raw_parent_path: &str, name: &str) -> Option<String> {
        let joined = if raw_parent_path.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", raw_parent_path.trim_end_matches('/'))
        };
        let after_colon = joined
            .split_once("root:/")
            .map(|(_, r)| r)
            .unwrap_or(&joined);
        let rel = match &self.config.scope {
            OneDriveFolderScope::AppRoot => after_colon
                .strip_prefix("Apps/")
                .and_then(|s| s.split_once('/').map(|(_, rest)| rest))
                .unwrap_or(after_colon),
            OneDriveFolderScope::VisibleFolder { folder_name } => {
                let prefix = format!("{}/", folder_name.trim_matches('/'));
                after_colon.strip_prefix(&prefix).unwrap_or(after_colon)
            }
        };
        let cleaned = rel.trim_start_matches('/');
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned.to_owned())
        }
    }
}

#[derive(Deserialize)]
struct UploadSessionResponse {
    #[serde(rename = "uploadUrl")]
    upload_url: String,
}

#[derive(Deserialize)]
struct GraphDeltaPage {
    #[serde(default)]
    value: Vec<GraphDriveItem>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
    #[serde(rename = "@odata.deltaLink")]
    delta_link: Option<String>,
}

#[derive(Deserialize)]
struct GraphDriveItem {
    id: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    deleted: Option<serde_json::Value>,
    #[serde(rename = "parentReference", default)]
    parent_reference: Option<GraphParentReference>,
}

#[derive(Deserialize)]
struct GraphParentReference {
    #[serde(default)]
    path: Option<String>,
}

fn retry_after_from_response<B>(res: &ureq::http::Response<B>, attempt: u32) -> u64 {
    let header_val = res
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok());
    compute_retry_delay_secs(header_val, attempt, 300)
}

impl SyncBackend for OneDriveBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::OneDrive
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            max_single_put_bytes: ONEDRIVE_DIRECT_PUT_MAX_BYTES,
            chunk_alignment_bytes: ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES,
            supports_atomic_batch: false,
            supports_delta_cursor: true,
            enforces_public_hardening: false,
        }
    }

    fn init_or_verify_root(&mut self) -> Result<(), SyncError> {
        let res = self
            .agent
            .get(&self.root_url())
            .header("Authorization", &self.bearer())
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 429 {
            return Err(SyncError::RateLimited {
                retry_after_secs: retry_after_from_response(&res, 1),
            });
        }
        if (200..300).contains(&status) {
            return Ok(());
        }
        Err(SyncError::Transport(format!(
            "onedrive root verification failed with HTTP {status}"
        )))
    }

    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError> {
        let mut next_url = Some(self.delta_url(None));
        let mut collected = Vec::new();
        while let Some(url) = next_url.take() {
            let mut res = self
                .agent
                .get(&url)
                .header("Authorization", &self.bearer())
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if status == 429 {
                return Err(SyncError::RateLimited {
                    retry_after_secs: retry_after_from_response(&res, 1),
                });
            }
            if !(200..300).contains(&status) {
                return Err(SyncError::Transport(format!(
                    "onedrive list_paths failed with HTTP {status}"
                )));
            }
            let page: GraphDeltaPage = res
                .body_mut()
                .read_json()
                .map_err(|err| SyncError::Serialization(err.to_string()))?;
            for item in page.value {
                if item.deleted.is_some() {
                    continue;
                }
                let parent_path = item
                    .parent_reference
                    .as_ref()
                    .and_then(|p| p.path.as_deref())
                    .unwrap_or("");
                if let Some(name) = item.name.as_deref()
                    && let Some(rel) = self.strip_root_prefix(parent_path, name)
                    && rel.starts_with(prefix)
                    && let Ok(parsed) = RemotePath::parse(&rel)
                {
                    collected.push(parsed);
                }
            }
            next_url = page.next_link;
        }
        collected.sort();
        collected.dedup();
        Ok(collected)
    }

    fn delta_since(&mut self, cursor: Option<&DeltaCursor>) -> Result<DeltaBatch, SyncError> {
        let mut next_url = Some(self.delta_url(cursor));
        let mut raw_items = Vec::new();
        let mut final_delta_link = None;

        while let Some(url) = next_url.take() {
            let mut res = self
                .agent
                .get(&url)
                .header("Authorization", &self.bearer())
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if status == 410 {
                return Ok(DeltaBatch {
                    changes: Vec::new(),
                    next_cursor: None,
                    mode: DeltaSyncMode::FullReconcileRequired,
                });
            }
            if status == 429 {
                return Err(SyncError::RateLimited {
                    retry_after_secs: retry_after_from_response(&res, 1),
                });
            }
            if !(200..300).contains(&status) {
                return Err(SyncError::Transport(format!(
                    "onedrive delta_since failed with HTTP {status}"
                )));
            }
            let page: GraphDeltaPage = res
                .body_mut()
                .read_json()
                .map_err(|err| SyncError::Serialization(err.to_string()))?;
            for item in page.value {
                let parent_path = item
                    .parent_reference
                    .as_ref()
                    .and_then(|p| p.path.as_deref())
                    .unwrap_or("");
                let relative_path = item
                    .name
                    .as_deref()
                    .and_then(|n| self.strip_root_prefix(parent_path, n));
                raw_items.push(OneDriveDeltaItem {
                    id: item.id,
                    relative_path,
                    is_deleted: item.deleted.is_some(),
                });
            }
            if let Some(delta_link) = page.delta_link {
                final_delta_link = Some(DeltaCursor::new(delta_link));
            }
            next_url = page.next_link;
        }

        Ok(DeltaBatch {
            changes: deduplicate_delta_items(&raw_items),
            next_cursor: final_delta_link,
            mode: DeltaSyncMode::Incremental,
        })
    }

    fn get_bytes(&self, path: &RemotePath) -> Result<Vec<u8>, SyncError> {
        let mut res = self
            .agent
            .get(&self.item_content_url(path))
            .header("Authorization", &self.bearer())
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 404 {
            return Err(SyncError::NotFound(path.as_str().to_owned()));
        }
        if status == 429 {
            return Err(SyncError::RateLimited {
                retry_after_secs: retry_after_from_response(&res, 1),
            });
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "onedrive get_bytes failed with HTTP {status}"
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
            if item.bytes.len() < ONEDRIVE_DIRECT_PUT_MAX_BYTES {
                let res = self
                    .agent
                    .put(&self.item_content_url(&item.path))
                    .header("Authorization", &self.bearer())
                    .header("Content-Type", "application/octet-stream")
                    .send(item.bytes.as_slice())
                    .map_err(|err| SyncError::Transport(err.to_string()))?;
                let status = res.status().as_u16();
                if status == 429 {
                    return Err(SyncError::RateLimited {
                        retry_after_secs: retry_after_from_response(&res, 1),
                    });
                }
                if !(200..300).contains(&status) {
                    return Err(SyncError::Transport(format!(
                        "onedrive direct PUT failed with HTTP {status}"
                    )));
                }
            } else {
                self.upload_resumable(item)?;
            }
        }
        Ok(())
    }

    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError> {
        for path in paths {
            let res = self
                .agent
                .delete(&self.item_resource_url(path))
                .header("Authorization", &self.bearer())
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if status == 404 {
                continue;
            }
            if status == 429 {
                return Err(SyncError::RateLimited {
                    retry_after_secs: retry_after_from_response(&res, 1),
                });
            }
            if !(200..300).contains(&status) {
                return Err(SyncError::Transport(format!(
                    "onedrive delete failed with HTTP {status}"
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
    fn pkce_authorize_url_includes_s256_and_state() {
        let cfg = OneDriveOAuthConfig {
            client_id: String::from("app-client-123"),
            redirect_uri: String::from("http://127.0.0.1:49152/cb"),
            tenant: String::from("consumers"),
            scopes: vec![
                String::from("Files.ReadWrite.AppFolder"),
                String::from("offline_access"),
            ],
        };
        let url = cfg
            .build_pkce_authorize_url("state-xyz", "challenge-abc")
            .unwrap();
        assert!(
            url.starts_with("https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize?")
        );
        assert!(url.contains("code_challenge=challenge-abc"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("state=state-xyz"));
    }

    #[test]
    fn delta_dedup_keeps_last_item_id_occurrence() {
        let hex_a = "1".repeat(64);
        let p_a = RemotePath::head(&hex_a).unwrap();
        let items = vec![
            OneDriveDeltaItem {
                id: String::from("item-1"),
                relative_path: Some(p_a.as_str().to_owned()),
                is_deleted: false,
            },
            OneDriveDeltaItem {
                id: String::from("item-1"),
                relative_path: Some(p_a.as_str().to_owned()),
                is_deleted: true,
            },
        ];
        let deduped = deduplicate_delta_items(&items);
        assert_eq!(deduped, vec![DeltaChange::Deleted(p_a)]);
    }

    #[test]
    fn upload_session_chunks_enforce_320kib_alignment() {
        assert!(plan_upload_session_chunks(1_000_000, 100_000).is_err());
        let ranges =
            plan_upload_session_chunks(700_000, ONEDRIVE_UPLOAD_CHUNK_ALIGN_BYTES).unwrap();
        assert_eq!(ranges.len(), 3);
        assert_eq!(ranges[0].content_range_header(), "bytes 0-327679/700000");
        assert_eq!(
            ranges[1].content_range_header(),
            "bytes 327680-655359/700000"
        );
        assert_eq!(
            ranges[2].content_range_header(),
            "bytes 655360-699999/700000"
        );
    }

    #[test]
    fn retry_after_backoff_respects_header_and_cap() {
        assert_eq!(compute_retry_delay_secs(Some("45"), 1, 300), 45);
        assert_eq!(compute_retry_delay_secs(Some("999"), 1, 300), 300);
        assert_eq!(compute_retry_delay_secs(None, 3, 300), 8);
        assert_eq!(compute_retry_delay_secs(None, 20, 60), 60);
    }
}
