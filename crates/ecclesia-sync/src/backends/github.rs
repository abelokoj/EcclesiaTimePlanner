//! GitHub Private & Public repository connector using the atomic Git Data API.
//!
//! Features:
//! - Supports Fine-Grained PAT and OAuth Device Flow token authentication.
//! - Atomic multi-file commit pipeline (`blobs -> tree -> commit -> ref`).
//! - Automatic [`PublicHardeningPolicy`] enforcement whenever [`BackendKind::GitHubPublic`] is selected.
//! - Write-debounce coalescer ([`GitHubWriteCoalescer`]) batching rapid edits into one commit.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::BackendKind;
use crate::backends::{
    BackendCapabilities, CommitMeta, DeltaBatch, DeltaChange, DeltaCursor, DeltaSyncMode, PutItem,
    SyncBackend,
};
use crate::error::SyncError;
use crate::protocol::{MAX_CHUNK_BYTES, RemotePath};
use crate::public_hardening::{PublicHardeningPolicy, audit_public_payload, format_iso8601_utc};

/// Default GitHub REST API base URL.
pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";

/// Authentication credentials for GitHub API requests (token redacted in `Debug`).
#[derive(Clone)]
pub enum GitHubAuth {
    /// GitHub Fine-Grained Personal Access Token scoped to a single sync repository.
    FineGrainedPat(String),
    /// Access token obtained via GitHub OAuth Device Flow.
    DeviceFlowToken(String),
}

impl GitHubAuth {
    fn bearer_header(&self) -> String {
        match self {
            Self::FineGrainedPat(tok) | Self::DeviceFlowToken(tok) => format!("Bearer {tok}"),
        }
    }
}

impl fmt::Debug for GitHubAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FineGrainedPat(_) => f.write_str("GitHubAuth::FineGrainedPat(<redacted>)"),
            Self::DeviceFlowToken(_) => f.write_str("GitHubAuth::DeviceFlowToken(<redacted>)"),
        }
    }
}

/// Repository visibility selecting private or hardened-public behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitHubVisibility {
    /// Private repository (`BackendKind::GitHubPrivate`).
    Private,
    /// Public repository (`BackendKind::GitHubPublic`, enforces Public-Repo Hardening).
    Public,
}

impl GitHubVisibility {
    /// Maps visibility to the crate-level [`BackendKind`].
    #[must_use]
    pub const fn backend_kind(self) -> BackendKind {
        match self {
            Self::Private => BackendKind::GitHubPrivate,
            Self::Public => BackendKind::GitHubPublic,
        }
    }
}

/// Configuration for [`GitHubBackend`].
#[derive(Clone)]
pub struct GitHubConfig {
    /// Repository owner (username or organization).
    pub owner: String,
    /// Repository name.
    pub repo: String,
    /// Target branch name (e.g., `"main"`).
    pub branch: String,
    /// Repository visibility (`Private` or `Public`).
    pub visibility: GitHubVisibility,
    /// Authentication credential.
    pub auth: GitHubAuth,
    /// REST API base URL (defaults to `https://api.github.com`).
    pub api_base_url: String,
    /// Public-Repo Hardening policy automatically applied when `visibility == Public`.
    pub hardening: PublicHardeningPolicy,
    /// HTTP timeout in seconds.
    pub timeout_secs: u64,
}

impl GitHubConfig {
    /// Creates a new GitHub backend configuration with default API endpoint and strict hardening.
    #[must_use]
    pub fn new(
        owner: impl Into<String>,
        repo: impl Into<String>,
        branch: impl Into<String>,
        visibility: GitHubVisibility,
        auth: GitHubAuth,
    ) -> Self {
        Self {
            owner: owner.into(),
            repo: repo.into(),
            branch: branch.into(),
            visibility,
            auth,
            api_base_url: String::from(DEFAULT_GITHUB_API_BASE),
            hardening: PublicHardeningPolicy::new(),
            timeout_secs: 30,
        }
    }
}

impl fmt::Debug for GitHubConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubConfig")
            .field("owner", &self.owner)
            .field("repo", &self.repo)
            .field("branch", &self.branch)
            .field("visibility", &self.visibility)
            .field("auth", &self.auth)
            .field("api_base_url", &self.api_base_url)
            .field("hardening", &self.hardening)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

/// Builds the JSON payload for initiating GitHub OAuth Device Flow (`POST /login/device/code`).
#[must_use]
pub fn device_code_request_body(client_id: &str, scope: &str) -> serde_json::Value {
    serde_json::json!({
        "client_id": client_id,
        "scope": scope,
    })
}

/// Builds the JSON payload for polling GitHub OAuth Device Flow (`POST /login/oauth/access_token`).
#[must_use]
pub fn device_token_poll_body(client_id: &str, device_code: &str) -> serde_json::Value {
    serde_json::json!({
        "client_id": client_id,
        "device_code": device_code,
        "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
    })
}

/// Entry in a GitHub Git Data API tree creation request (`POST /git/trees`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubTreeEntry {
    /// Blinded repository-relative file path.
    pub path: String,
    /// Git file mode (`"100644"` for regular encrypted blob).
    pub mode: String,
    /// Git object type (`"blob"`).
    #[serde(rename = "type")]
    pub object_type: String,
    /// Blob SHA (`None` deletes `path` from the tree in GitHub's Git Trees API).
    pub sha: Option<String>,
}

/// GitHub Git Data API commit signature block (`author` / `committer`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubCommitActor {
    /// Actor display name.
    pub name: String,
    /// Actor email.
    pub email: String,
    /// ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
    pub date: String,
}

/// Payload for GitHub's `POST /repos/{owner}/{repo}/git/commits` endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitHubCommitPayload {
    /// Commit message (`"sync"` on public repositories).
    pub message: String,
    /// Root tree SHA created by `POST /git/trees`.
    pub tree: String,
    /// Parent commit SHAs.
    pub parents: Vec<String>,
    /// Commit author metadata.
    pub author: GitHubCommitActor,
    /// Committer metadata.
    pub committer: GitHubCommitActor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CoalescedOp {
    Put(Vec<u8>),
    Delete,
}

/// Debounce coalescer that batches rapid encrypted edits/deletes into one atomic GitHub commit.
#[derive(Debug, Clone)]
pub struct GitHubWriteCoalescer {
    debounce_window_ms: i64,
    first_dirty_ms: Option<i64>,
    last_dirty_ms: Option<i64>,
    pending: BTreeMap<RemotePath, CoalescedOp>,
}

/// Result of flushing [`GitHubWriteCoalescer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoalescedBatch {
    /// Deduplicated final uploads to include in the atomic tree.
    pub puts: Vec<PutItem>,
    /// Deduplicated final deletions to include in the atomic tree.
    pub deletes: Vec<RemotePath>,
}

impl GitHubWriteCoalescer {
    /// Creates a coalescer with a debounce window in milliseconds.
    #[must_use]
    pub const fn new(debounce_window_ms: i64) -> Self {
        Self {
            debounce_window_ms,
            first_dirty_ms: None,
            last_dirty_ms: None,
            pending: BTreeMap::new(),
        }
    }

    /// Queues an encrypted upsert, superseding any earlier pending op for the same path.
    pub fn queue_put(&mut self, item: PutItem, now_ms: i64) {
        self.first_dirty_ms.get_or_insert(now_ms);
        self.last_dirty_ms = Some(now_ms);
        self.pending.insert(item.path, CoalescedOp::Put(item.bytes));
    }

    /// Queues a remote deletion, superseding any earlier pending put for the same path.
    pub fn queue_delete(&mut self, path: RemotePath, now_ms: i64) {
        self.first_dirty_ms.get_or_insert(now_ms);
        self.last_dirty_ms = Some(now_ms);
        self.pending.insert(path, CoalescedOp::Delete);
    }

    /// Returns the number of unique pending paths.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Returns `true` if no writes are queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Returns `true` when queued writes are ready to flush based on `debounce_window_ms`.
    #[must_use]
    pub fn is_ready(&self, now_ms: i64) -> bool {
        let Some(last) = self.last_dirty_ms else {
            return false;
        };
        now_ms.saturating_sub(last) >= self.debounce_window_ms
    }

    /// Drains all pending operations into a single [`CoalescedBatch`].
    pub fn drain_batch(&mut self) -> CoalescedBatch {
        self.first_dirty_ms = None;
        self.last_dirty_ms = None;
        let pending = std::mem::take(&mut self.pending);
        let mut puts = Vec::new();
        let mut deletes = Vec::new();
        for (path, op) in pending {
            match op {
                CoalescedOp::Put(bytes) => puts.push(PutItem::new(path, bytes)),
                CoalescedOp::Delete => deletes.push(path),
            }
        }
        CoalescedBatch { puts, deletes }
    }
}

/// GitHub Private & Public [`SyncBackend`] client using the atomic Git Data API.
pub struct GitHubBackend {
    config: GitHubConfig,
    agent: ureq::Agent,
}

impl fmt::Debug for GitHubBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitHubBackend")
            .field("config", &self.config)
            .finish()
    }
}

impl GitHubBackend {
    /// Creates a new [`GitHubBackend`] after validating owner, repo, branch, and API base URL.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if required parameters are empty or URL is invalid.
    pub fn new(config: GitHubConfig) -> Result<Self, SyncError> {
        if config.owner.trim().is_empty()
            || config.repo.trim().is_empty()
            || config.branch.trim().is_empty()
        {
            return Err(SyncError::InvalidConfig(String::from(
                "github owner, repo, and branch must be non-empty",
            )));
        }
        Url::parse(&config.api_base_url)
            .map_err(|err| SyncError::InvalidConfig(format!("invalid api_base_url: {err}")))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(config.timeout_secs.max(1))))
            .build()
            .into();
        Ok(Self { config, agent })
    }

    /// Builds a Git Data API commit payload, enforcing [`PublicHardeningPolicy`] when public.
    #[must_use]
    pub fn build_commit_payload(
        &self,
        parent_commit_sha: &str,
        tree_sha: &str,
        commit_meta: &CommitMeta,
    ) -> GitHubCommitPayload {
        if self.config.visibility == GitHubVisibility::Public {
            let hardened = self
                .config
                .hardening
                .harden_commit(commit_meta.timestamp_unix_secs);
            let actor = GitHubCommitActor {
                name: hardened.author.name,
                email: hardened.author.email,
                date: hardened.timestamp_iso8601,
            };
            GitHubCommitPayload {
                message: hardened.message,
                tree: tree_sha.to_owned(),
                parents: vec![parent_commit_sha.to_owned()],
                author: actor.clone(),
                committer: actor,
            }
        } else {
            let actor = GitHubCommitActor {
                name: commit_meta.author_name.clone(),
                email: commit_meta.author_email.clone(),
                date: format_iso8601_utc(commit_meta.timestamp_unix_secs),
            };
            GitHubCommitPayload {
                message: commit_meta.message.clone(),
                tree: tree_sha.to_owned(),
                parents: vec![parent_commit_sha.to_owned()],
                author: actor.clone(),
                committer: actor,
            }
        }
    }

    /// Validates all items against Public-Repo Hardening when `visibility == Public`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::PublicHardeningViolation`] if any item fails public audit.
    pub fn verify_outgoing_items(&self, items: &[PutItem]) -> Result<(), SyncError> {
        if self.config.visibility == GitHubVisibility::Public {
            for item in items {
                audit_public_payload(item.path.as_str(), &item.bytes)?;
            }
        }
        Ok(())
    }

    fn repo_base(&self) -> String {
        format!(
            "{}/repos/{}/{}",
            self.config.api_base_url.trim_end_matches('/'),
            self.config.owner,
            self.config.repo
        )
    }

    fn get_branch_head_sha(&self) -> Result<String, SyncError> {
        let url = format!("{}/git/ref/heads/{}", self.repo_base(), self.config.branch);
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "github get ref failed with HTTP {status}"
            )));
        }
        let parsed: GitRefResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        Ok(parsed.object.sha)
    }

    fn get_commit_tree_sha(&self, commit_sha: &str) -> Result<String, SyncError> {
        let url = format!("{}/git/commits/{commit_sha}", self.repo_base());
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "github get commit failed with HTTP {status}"
            )));
        }
        let parsed: GitCommitResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        Ok(parsed.tree.sha)
    }

    fn create_blob(&self, bytes: &[u8]) -> Result<String, SyncError> {
        let url = format!("{}/git/blobs", self.repo_base());
        let body = serde_json::json!({
            "content": BASE64_STANDARD.encode(bytes),
            "encoding": "base64",
        });
        let mut res = self
            .agent
            .post(&url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .send_json(&body)
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "github create blob failed with HTTP {status}"
            )));
        }
        let parsed: ShaResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        Ok(parsed.sha)
    }

    fn commit_tree_entries(
        &self,
        entries: &[GitHubTreeEntry],
        commit_meta: &CommitMeta,
    ) -> Result<(), SyncError> {
        let head_sha = self.get_branch_head_sha()?;
        let base_tree_sha = self.get_commit_tree_sha(&head_sha)?;

        let tree_url = format!("{}/git/trees", self.repo_base());
        let tree_body = serde_json::json!({
            "base_tree": base_tree_sha,
            "tree": entries,
        });
        let mut tree_res = self
            .agent
            .post(&tree_url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .send_json(&tree_body)
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        if !(200..300).contains(&tree_res.status().as_u16()) {
            return Err(SyncError::Transport(format!(
                "github create tree failed with HTTP {}",
                tree_res.status().as_u16()
            )));
        }
        let new_tree: ShaResponse = tree_res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;

        let commit_payload = self.build_commit_payload(&head_sha, &new_tree.sha, commit_meta);
        let commit_url = format!("{}/git/commits", self.repo_base());
        let mut commit_res = self
            .agent
            .post(&commit_url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .send_json(&commit_payload)
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        if !(200..300).contains(&commit_res.status().as_u16()) {
            return Err(SyncError::Transport(format!(
                "github create commit failed with HTTP {}",
                commit_res.status().as_u16()
            )));
        }
        let new_commit: ShaResponse = commit_res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;

        let ref_url = format!("{}/git/refs/heads/{}", self.repo_base(), self.config.branch);
        let ref_body = serde_json::json!({
            "sha": new_commit.sha,
            "force": false,
        });
        let ref_res = self
            .agent
            .patch(&ref_url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .send_json(&ref_body)
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let ref_status = ref_res.status().as_u16();
        if ref_status == 422 || ref_status == 409 {
            return Err(SyncError::Conflict(String::from(
                "github branch head moved concurrently",
            )));
        }
        if !(200..300).contains(&ref_status) {
            return Err(SyncError::Transport(format!(
                "github update ref failed with HTTP {ref_status}"
            )));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct GitRefResponse {
    object: ShaResponse,
}

#[derive(Deserialize)]
struct GitCommitResponse {
    tree: ShaResponse,
}

#[derive(Deserialize)]
struct ShaResponse {
    sha: String,
}

#[derive(Deserialize)]
struct RecursiveTreeResponse {
    #[serde(default)]
    tree: Vec<RecursiveTreeItem>,
}

#[derive(Deserialize)]
struct RecursiveTreeItem {
    path: String,
    #[serde(rename = "type")]
    object_type: String,
}

#[derive(Deserialize)]
struct CompareCommitsResponse {
    #[serde(default)]
    files: Vec<CompareFileItem>,
}

#[derive(Deserialize)]
struct CompareFileItem {
    filename: String,
    status: String,
}

impl SyncBackend for GitHubBackend {
    fn kind(&self) -> BackendKind {
        self.config.visibility.backend_kind()
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            max_single_put_bytes: MAX_CHUNK_BYTES,
            chunk_alignment_bytes: 1,
            supports_atomic_batch: true,
            supports_delta_cursor: true,
            enforces_public_hardening: self.config.visibility == GitHubVisibility::Public,
        }
    }

    fn init_or_verify_root(&mut self) -> Result<(), SyncError> {
        let _ = self.get_branch_head_sha()?;
        Ok(())
    }

    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError> {
        let head_sha = self.get_branch_head_sha()?;
        let url = format!("{}/git/trees/{head_sha}?recursive=1", self.repo_base());
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "github list tree failed with HTTP {status}"
            )));
        }
        let parsed: RecursiveTreeResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        let mut out = Vec::new();
        for item in parsed.tree {
            if item.object_type == "blob"
                && item.path.starts_with(prefix)
                && let Ok(p) = RemotePath::parse(&item.path)
            {
                out.push(p);
            }
        }
        out.sort();
        Ok(out)
    }

    fn delta_since(&mut self, cursor: Option<&DeltaCursor>) -> Result<DeltaBatch, SyncError> {
        let head_sha = self.get_branch_head_sha()?;
        let Some(prev_cursor) = cursor else {
            let paths = self.list_paths("")?;
            return Ok(DeltaBatch {
                changes: paths.into_iter().map(DeltaChange::Upserted).collect(),
                next_cursor: Some(DeltaCursor::new(head_sha)),
                mode: DeltaSyncMode::Incremental,
            });
        };

        if prev_cursor.as_str() == head_sha {
            return Ok(DeltaBatch {
                changes: Vec::new(),
                next_cursor: Some(DeltaCursor::new(head_sha)),
                mode: DeltaSyncMode::Incremental,
            });
        }

        let url = format!(
            "{}/compare/{}...{head_sha}",
            self.repo_base(),
            prev_cursor.as_str()
        );
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 404 || status == 410 {
            return Ok(DeltaBatch {
                changes: Vec::new(),
                next_cursor: None,
                mode: DeltaSyncMode::FullReconcileRequired,
            });
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "github compare failed with HTTP {status}"
            )));
        }
        let cmp: CompareCommitsResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        let mut changes = Vec::new();
        for file in cmp.files {
            if let Ok(path) = RemotePath::parse(&file.filename) {
                if file.status == "removed" {
                    changes.push(DeltaChange::Deleted(path));
                } else {
                    changes.push(DeltaChange::Upserted(path));
                }
            }
        }
        Ok(DeltaBatch {
            changes,
            next_cursor: Some(DeltaCursor::new(head_sha)),
            mode: DeltaSyncMode::Incremental,
        })
    }

    fn get_bytes(&self, path: &RemotePath) -> Result<Vec<u8>, SyncError> {
        let url = format!(
            "{}/contents/{}?ref={}",
            self.repo_base(),
            path.as_str(),
            self.config.branch
        );
        let mut res = self
            .agent
            .get(&url)
            .header("Authorization", &self.config.auth.bearer_header())
            .header("Accept", "application/vnd.github.raw+json")
            .header("User-Agent", "ecclesia-sync/0.1")
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 404 {
            return Err(SyncError::NotFound(path.as_str().to_owned()));
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "github get_bytes failed with HTTP {status}"
            )));
        }
        res.body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map_err(|err| SyncError::Transport(err.to_string()))
    }

    fn put_batch(&mut self, items: &[PutItem], commit_meta: &CommitMeta) -> Result<(), SyncError> {
        if items.is_empty() {
            return Ok(());
        }
        self.verify_outgoing_items(items)?;

        let mut entries = Vec::with_capacity(items.len());
        for item in items {
            let blob_sha = self.create_blob(&item.bytes)?;
            entries.push(GitHubTreeEntry {
                path: item.path.as_str().to_owned(),
                mode: String::from("100644"),
                object_type: String::from("blob"),
                sha: Some(blob_sha),
            });
        }
        self.commit_tree_entries(&entries, commit_meta)
    }

    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError> {
        if paths.is_empty() {
            return Ok(());
        }
        let entries: Vec<GitHubTreeEntry> = paths
            .iter()
            .map(|p| GitHubTreeEntry {
                path: p.as_str().to_owned(),
                mode: String::from("100644"),
                object_type: String::from("blob"),
                sha: None,
            })
            .collect();
        self.commit_tree_entries(&entries, &CommitMeta::synthetic(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_github_auto_enforces_hardened_commit_and_payload_audit() {
        let cfg = GitHubConfig::new(
            "alice",
            "public-vault",
            "main",
            GitHubVisibility::Public,
            GitHubAuth::FineGrainedPat(String::from("ghp_secret")),
        );
        let backend = GitHubBackend::new(cfg).unwrap();
        assert_eq!(backend.kind(), BackendKind::GitHubPublic);
        assert!(backend.capabilities().enforces_public_hardening);

        let raw_meta = CommitMeta {
            message: String::from("Finished sermon notes at 2am"),
            author_name: String::from("Alice RealName"),
            author_email: String::from("alice@realdomain.org"),
            timestamp_unix_secs: 1_735_695_000,
        };
        let payload = backend.build_commit_payload("parent1", "tree1", &raw_meta);
        assert_eq!(payload.message, "sync");
        assert_eq!(payload.author.name, "sync");
        assert_eq!(payload.author.email, "sync@ecclesia.invalid");
        assert_eq!(payload.author.date, "1970-01-01T00:00:00Z");

        // Plaintext bytes fail hardening audit before any network call.
        let bad_item = PutItem::new(RemotePath::manifest(), b"plaintext leak".to_vec());
        assert!(matches!(
            backend.verify_outgoing_items(&[bad_item]),
            Err(SyncError::PublicHardeningViolation { .. })
        ));
    }

    #[test]
    fn write_coalescer_batches_and_deduplicates_paths() {
        let mut coalescer = GitHubWriteCoalescer::new(5_000);
        let p = RemotePath::manifest();
        coalescer.queue_put(PutItem::new(p.clone(), vec![1, 2, 3]), 10_000);
        coalescer.queue_put(PutItem::new(p.clone(), vec![4, 5, 6]), 12_000);
        assert!(!coalescer.is_ready(15_000));
        assert!(coalescer.is_ready(17_000));

        let batch = coalescer.drain_batch();
        assert_eq!(batch.puts.len(), 1);
        assert_eq!(batch.puts[0].bytes, vec![4, 5, 6]);
        assert!(batch.deletes.is_empty());
    }
}
