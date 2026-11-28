//! GitLab Cloud & self-hosted repository connector using the atomic multi-action Commits API.
//!
//! Features:
//! - Supports `https://gitlab.com` and arbitrary self-hosted GitLab base URLs.
//! - Single-call atomic commits via `POST /api/v4/projects/:id/repository/commits` with base64 `actions[]`.
//! - Automatic [`PublicHardeningPolicy`] enforcement whenever [`BackendKind::GitLabPublic`] is selected.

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
use crate::public_hardening::{PublicHardeningPolicy, audit_public_payload};

/// Default GitLab SaaS base URL.
pub const DEFAULT_GITLAB_BASE_URL: &str = "https://gitlab.com";

/// Authentication credentials for GitLab API v4 (token redacted in `Debug`).
#[derive(Clone)]
pub enum GitLabAuth {
    /// Personal or Project Access Token passed via `PRIVATE-TOKEN`.
    PrivateToken(String),
    /// OAuth 2.0 Bearer token passed via `Authorization: Bearer ...`.
    OAuthBearer(String),
}

impl GitLabAuth {
    fn header_pair(&self) -> (&'static str, String) {
        match self {
            Self::PrivateToken(tok) => ("PRIVATE-TOKEN", tok.clone()),
            Self::OAuthBearer(tok) => ("Authorization", format!("Bearer {tok}")),
        }
    }
}

impl fmt::Debug for GitLabAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PrivateToken(_) => f.write_str("GitLabAuth::PrivateToken(<redacted>)"),
            Self::OAuthBearer(_) => f.write_str("GitLabAuth::OAuthBearer(<redacted>)"),
        }
    }
}

/// Repository visibility selecting private or hardened-public behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GitLabVisibility {
    /// Private GitLab project (`BackendKind::GitLabPrivate`).
    Private,
    /// Public GitLab project (`BackendKind::GitLabPublic`, enforces Public-Repo Hardening).
    Public,
}

impl GitLabVisibility {
    /// Maps visibility to the crate-level [`BackendKind`].
    #[must_use]
    pub const fn backend_kind(self) -> BackendKind {
        match self {
            Self::Private => BackendKind::GitLabPrivate,
            Self::Public => BackendKind::GitLabPublic,
        }
    }
}

/// Configuration for [`GitLabBackend`].
#[derive(Clone)]
pub struct GitLabConfig {
    /// GitLab base URL (`https://gitlab.com` or self-hosted instance URL).
    pub base_url: String,
    /// Numeric project ID or `"namespace/project"` path (automatically URL-encoded).
    pub project_id: String,
    /// Target branch name (e.g., `"main"`).
    pub branch: String,
    /// Repository visibility (`Private` or `Public`).
    pub visibility: GitLabVisibility,
    /// Authentication credential.
    pub auth: GitLabAuth,
    /// Public-Repo Hardening policy automatically enforced when `visibility == Public`.
    pub hardening: PublicHardeningPolicy,
    /// HTTP timeout in seconds.
    pub timeout_secs: u64,
}

impl GitLabConfig {
    /// Creates a new GitLab configuration targeting `base_url` (cloud or self-hosted).
    #[must_use]
    pub fn new(
        base_url: impl Into<String>,
        project_id: impl Into<String>,
        branch: impl Into<String>,
        visibility: GitLabVisibility,
        auth: GitLabAuth,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            project_id: project_id.into(),
            branch: branch.into(),
            visibility,
            auth,
            hardening: PublicHardeningPolicy::new(),
            timeout_secs: 30,
        }
    }
}

impl fmt::Debug for GitLabConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitLabConfig")
            .field("base_url", &self.base_url)
            .field("project_id", &self.project_id)
            .field("branch", &self.branch)
            .field("visibility", &self.visibility)
            .field("auth", &self.auth)
            .field("hardening", &self.hardening)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

/// Action type inside GitLab's single-call multi-action Commits API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitLabActionKind {
    /// Creates a new repository file.
    Create,
    /// Updates an existing repository file.
    Update,
    /// Deletes an existing repository file.
    Delete,
}

/// Single action entry inside [`GitLabCommitRequest::actions`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLabCommitAction {
    /// GitLab commit action kind (`create`, `update`, or `delete`).
    pub action: GitLabActionKind,
    /// Blinded repository-relative file path.
    pub file_path: String,
    /// Base64-encoded ECSP envelope bytes (omitted for `delete`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Payload encoding (`"base64"` for binary envelopes, omitted for `delete`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
}

/// Request payload for `POST /api/v4/projects/:id/repository/commits`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLabCommitRequest {
    /// Target branch name.
    pub branch: String,
    /// Commit message (`"sync"` on public repositories).
    pub commit_message: String,
    /// Author name (`"sync"` on public repositories).
    pub author_name: String,
    /// Author email (`"sync@ecclesia.invalid"` on public repositories).
    pub author_email: String,
    /// Atomic list of file creates, updates, and deletes applied in a single commit.
    pub actions: Vec<GitLabCommitAction>,
}

/// GitLab Cloud & self-hosted [`SyncBackend`] client.
pub struct GitLabBackend {
    config: GitLabConfig,
    agent: ureq::Agent,
}

impl fmt::Debug for GitLabBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitLabBackend")
            .field("config", &self.config)
            .finish()
    }
}

impl GitLabBackend {
    /// Creates a new [`GitLabBackend`] after validating base URL, project ID, and branch.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if required parameters are empty or URL is invalid.
    pub fn new(config: GitLabConfig) -> Result<Self, SyncError> {
        if config.project_id.trim().is_empty() || config.branch.trim().is_empty() {
            return Err(SyncError::InvalidConfig(String::from(
                "gitlab project_id and branch must be non-empty",
            )));
        }
        Url::parse(&config.base_url)
            .map_err(|err| SyncError::InvalidConfig(format!("invalid gitlab base_url: {err}")))?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(config.timeout_secs.max(1))))
            .build()
            .into();
        Ok(Self { config, agent })
    }

    /// Returns the URL-encoded project endpoint prefix (`/api/v4/projects/:encoded_id`).
    #[must_use]
    pub fn project_api_base(&self) -> String {
        let encoded_id = encode_path_component(&self.config.project_id);
        format!(
            "{}/api/v4/projects/{encoded_id}",
            self.config.base_url.trim_end_matches('/')
        )
    }

    /// Returns the atomic multi-action Commits API URL (`POST /api/v4/projects/:id/repository/commits`).
    #[must_use]
    pub fn commits_api_url(&self) -> String {
        format!("{}/repository/commits", self.project_api_base())
    }

    /// Builds a single-call atomic [`GitLabCommitRequest`] with base64-encoded `actions[]`.
    ///
    /// Automatically enforces [`PublicHardeningPolicy`] (payload audit + synthetic `"sync"`
    /// identity/message) whenever `visibility == GitLabVisibility::Public`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::PublicHardeningViolation`] if any item fails public audit.
    pub fn build_atomic_commit_request(
        &self,
        creates_or_updates: &[(GitLabActionKind, PutItem)],
        deletes: &[RemotePath],
        commit_meta: &CommitMeta,
    ) -> Result<GitLabCommitRequest, SyncError> {
        if self.config.visibility == GitLabVisibility::Public {
            for (_, item) in creates_or_updates {
                audit_public_payload(item.path.as_str(), &item.bytes)?;
            }
        }

        let mut actions = Vec::with_capacity(creates_or_updates.len() + deletes.len());
        for (action_kind, item) in creates_or_updates {
            actions.push(GitLabCommitAction {
                action: *action_kind,
                file_path: item.path.as_str().to_owned(),
                content: Some(BASE64_STANDARD.encode(&item.bytes)),
                encoding: Some(String::from("base64")),
            });
        }
        for path in deletes {
            actions.push(GitLabCommitAction {
                action: GitLabActionKind::Delete,
                file_path: path.as_str().to_owned(),
                content: None,
                encoding: None,
            });
        }

        let (commit_message, author_name, author_email) =
            if self.config.visibility == GitLabVisibility::Public {
                let hardened = self
                    .config
                    .hardening
                    .harden_commit(commit_meta.timestamp_unix_secs);
                (
                    hardened.message,
                    hardened.author.name,
                    hardened.author.email,
                )
            } else {
                (
                    commit_meta.message.clone(),
                    commit_meta.author_name.clone(),
                    commit_meta.author_email.clone(),
                )
            };

        Ok(GitLabCommitRequest {
            branch: self.config.branch.clone(),
            commit_message,
            author_name,
            author_email,
            actions,
        })
    }

    fn get_branch_head_sha(&self) -> Result<String, SyncError> {
        let encoded_branch = encode_path_component(&self.config.branch);
        let url = format!(
            "{}/repository/branches/{encoded_branch}",
            self.project_api_base()
        );
        let (hdr_name, hdr_val) = self.config.auth.header_pair();
        let mut res = self
            .agent
            .get(&url)
            .header(hdr_name, &hdr_val)
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "gitlab branch check failed with HTTP {status}"
            )));
        }
        let branch: GitLabBranchResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        Ok(branch.commit.id)
    }

    fn submit_commit(&self, request: &GitLabCommitRequest) -> Result<(), SyncError> {
        let (hdr_name, hdr_val) = self.config.auth.header_pair();
        let res = self
            .agent
            .post(&self.commits_api_url())
            .header(hdr_name, &hdr_val)
            .send_json(request)
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 409 {
            return Err(SyncError::Conflict(String::from(
                "gitlab commit conflict on branch",
            )));
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "gitlab atomic commit failed with HTTP {status}"
            )));
        }
        Ok(())
    }
}

fn encode_path_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            other => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{other:02X}");
            }
        }
    }
    out
}

#[derive(Deserialize)]
struct GitLabBranchResponse {
    commit: GitLabCommitRef,
}

#[derive(Deserialize)]
struct GitLabCommitRef {
    id: String,
}

#[derive(Deserialize)]
struct GitLabTreeItem {
    path: String,
    #[serde(rename = "type")]
    item_type: String,
}

#[derive(Deserialize)]
struct GitLabCompareResponse {
    #[serde(default)]
    diffs: Vec<GitLabDiffEntry>,
}

#[derive(Deserialize)]
struct GitLabDiffEntry {
    new_path: String,
    #[serde(default)]
    deleted_file: bool,
}

impl SyncBackend for GitLabBackend {
    fn kind(&self) -> BackendKind {
        self.config.visibility.backend_kind()
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            max_single_put_bytes: MAX_CHUNK_BYTES,
            chunk_alignment_bytes: 1,
            supports_atomic_batch: true,
            supports_delta_cursor: true,
            enforces_public_hardening: self.config.visibility == GitLabVisibility::Public,
        }
    }

    fn init_or_verify_root(&mut self) -> Result<(), SyncError> {
        let _ = self.get_branch_head_sha()?;
        Ok(())
    }

    fn list_paths(&self, prefix: &str) -> Result<Vec<RemotePath>, SyncError> {
        let mut page = 1u32;
        let mut out = Vec::new();
        let (hdr_name, hdr_val) = self.config.auth.header_pair();

        loop {
            let mut url = Url::parse(&format!("{}/repository/tree", self.project_api_base()))
                .map_err(|err| SyncError::InvalidConfig(err.to_string()))?;
            url.query_pairs_mut()
                .append_pair("ref", &self.config.branch)
                .append_pair("recursive", "true")
                .append_pair("per_page", "100")
                .append_pair("page", &page.to_string());
            let mut res = self
                .agent
                .get(url.as_str())
                .header(hdr_name, &hdr_val)
                .call()
                .map_err(|err| SyncError::Transport(err.to_string()))?;
            let status = res.status().as_u16();
            if !(200..300).contains(&status) {
                return Err(SyncError::Transport(format!(
                    "gitlab repository tree failed with HTTP {status}"
                )));
            }
            let next_page = res
                .headers()
                .get("x-next-page")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u32>().ok());
            let items: Vec<GitLabTreeItem> = res
                .body_mut()
                .read_json()
                .map_err(|err| SyncError::Serialization(err.to_string()))?;
            for item in items {
                if item.item_type == "blob"
                    && item.path.starts_with(prefix)
                    && let Ok(parsed) = RemotePath::parse(&item.path)
                {
                    out.push(parsed);
                }
            }
            match next_page {
                Some(n) if n > page => page = n,
                _ => break,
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

        let mut url = Url::parse(&format!("{}/repository/compare", self.project_api_base()))
            .map_err(|err| SyncError::InvalidConfig(err.to_string()))?;
        url.query_pairs_mut()
            .append_pair("from", prev_cursor.as_str())
            .append_pair("to", &head_sha);

        let (hdr_name, hdr_val) = self.config.auth.header_pair();
        let mut res = self
            .agent
            .get(url.as_str())
            .header(hdr_name, &hdr_val)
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
                "gitlab compare failed with HTTP {status}"
            )));
        }
        let cmp: GitLabCompareResponse = res
            .body_mut()
            .read_json()
            .map_err(|err| SyncError::Serialization(err.to_string()))?;
        let mut changes = Vec::new();
        for diff in cmp.diffs {
            if let Ok(path) = RemotePath::parse(&diff.new_path) {
                if diff.deleted_file {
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
        let encoded_path = encode_path_component(path.as_str());
        let mut url = Url::parse(&format!(
            "{}/repository/files/{encoded_path}/raw",
            self.project_api_base()
        ))
        .map_err(|err| SyncError::InvalidConfig(err.to_string()))?;
        url.query_pairs_mut()
            .append_pair("ref", &self.config.branch);

        let (hdr_name, hdr_val) = self.config.auth.header_pair();
        let mut res = self
            .agent
            .get(url.as_str())
            .header(hdr_name, &hdr_val)
            .call()
            .map_err(|err| SyncError::Transport(err.to_string()))?;
        let status = res.status().as_u16();
        if status == 404 {
            return Err(SyncError::NotFound(path.as_str().to_owned()));
        }
        if !(200..300).contains(&status) {
            return Err(SyncError::Transport(format!(
                "gitlab raw file fetch failed with HTTP {status}"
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
        let existing: std::collections::BTreeSet<RemotePath> =
            self.list_paths("")?.into_iter().collect();
        let actions: Vec<(GitLabActionKind, PutItem)> = items
            .iter()
            .map(|item| {
                let kind = if existing.contains(&item.path) {
                    GitLabActionKind::Update
                } else {
                    GitLabActionKind::Create
                };
                (kind, item.clone())
            })
            .collect();
        let req = self.build_atomic_commit_request(&actions, &[], commit_meta)?;
        self.submit_commit(&req)
    }

    fn delete_batch(&mut self, paths: &[RemotePath]) -> Result<(), SyncError> {
        if paths.is_empty() {
            return Ok(());
        }
        let req = self.build_atomic_commit_request(&[], paths, &CommitMeta::synthetic(0))?;
        self.submit_commit(&req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::seal_delta_pack;
    use ecclesia_crypto::{RecoveryMnemonic, VaultKeyring, WordCount};

    #[test]
    fn self_hosted_public_gitlab_builds_hardened_base64_commit() {
        let cfg = GitLabConfig::new(
            "https://git.parish.example",
            "team/ecclesia-vault",
            "main",
            GitLabVisibility::Public,
            GitLabAuth::PrivateToken(String::from("glpat-secret")),
        );
        let backend = GitLabBackend::new(cfg).unwrap();
        assert_eq!(backend.kind(), BackendKind::GitLabPublic);
        assert_eq!(
            backend.commits_api_url(),
            "https://git.parish.example/api/v4/projects/team%2Fecclesia-vault/repository/commits"
        );

        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
        let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).unwrap();
        let (path, _, wire) = seal_delta_pack(&keyring, 1, b"encrypted pack").unwrap();

        let raw_meta = CommitMeta {
            message: String::from("Real personal message"),
            author_name: String::from("Pastor John"),
            author_email: String::from("john@parish.example"),
            timestamp_unix_secs: 1_735_700_000,
        };
        let req = backend
            .build_atomic_commit_request(
                &[(
                    GitLabActionKind::Create,
                    PutItem::new(path.clone(), wire.clone()),
                )],
                &[],
                &raw_meta,
            )
            .unwrap();
        assert_eq!(req.commit_message, "sync");
        assert_eq!(req.author_name, "sync");
        assert_eq!(req.author_email, "sync@ecclesia.invalid");
        assert_eq!(req.actions.len(), 1);
        assert_eq!(req.actions[0].file_path, path.as_str());
        assert_eq!(req.actions[0].encoding.as_deref(), Some("base64"));
        assert_eq!(
            req.actions[0].content.as_deref(),
            Some(BASE64_STANDARD.encode(&wire).as_str())
        );

        // Plaintext payload rejected before network call.
        let bad = PutItem::new(RemotePath::manifest(), b"not encrypted".to_vec());
        assert!(matches!(
            backend.build_atomic_commit_request(&[(GitLabActionKind::Create, bad)], &[], &raw_meta),
            Err(SyncError::PublicHardeningViolation { .. })
        ));
    }
}
