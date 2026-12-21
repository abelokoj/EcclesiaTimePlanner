//! Public Git repository hardening for `GitHubPublic` and `GitLabPublic` backends.
//!
//! Enforces zero metadata leakage on publicly visible repositories:
//! - Synthetic Git author/committer identity (`"sync"`, `"sync@ecclesia.invalid"`) and `"sync"` message.
//! - Timestamp quantization (`FixedEpoch` or `UtcMidnight`) to hide local timezone and schedule.
//! - Deterministic sync-window jitter planner keyed from the vault.
//! - Orphan history compaction triggers and repository size guards (warning at 750 MiB).
//! - Payload auditor proving strict blinded paths, `ECSP` magic, and >= 4 KiB PADME floor.

use serde::{Deserialize, Serialize};

use ecclesia_crypto::{
    ECSP_HEADER_LEN, ECSP_MAGIC, EcspEnvelope, ObjectKind, PADME_MIN_LEN, POLY1305_TAG_LEN,
    VaultKeyring,
};

use crate::error::SyncError;
use crate::protocol::RemotePath;

/// Synthetic Git author and committer display name used on public repositories.
pub const SYNTHETIC_AUTHOR_NAME: &str = "sync";

/// Synthetic RFC 2606 non-routable author and committer email used on public repositories.
pub const SYNTHETIC_AUTHOR_EMAIL: &str = "sync@ecclesia.invalid";

/// Synthetic constant commit message used on every public repository commit.
pub const SYNTHETIC_COMMIT_MESSAGE: &str = "sync";

/// Default number of commits before orphan-branch history compaction is recommended.
pub const DEFAULT_COMPACTION_COMMIT_THRESHOLD: u64 = 250;

/// Default repository size in bytes before history compaction is recommended (250 MiB).
pub const DEFAULT_COMPACTION_BYTES_THRESHOLD: u64 = 250 * 1024 * 1024;

/// Repository size guard warning threshold (750 MiB, leaving safe headroom below Git host 1 GiB soft limits).
pub const REPO_SIZE_WARN_BYTES: u64 = 750 * 1024 * 1024;

/// Repository hard size limit (1 GiB).
pub const REPO_SIZE_HARD_LIMIT_BYTES: u64 = 1024 * 1024 * 1024;

/// Seconds in one UTC day (`86_400`).
const SECS_PER_DAY: i64 = 86_400;

/// Domain prefix for deterministic sync-window jitter derivation.
const JITTER_DOMAIN: &[u8] = b"ecsp-v1-public-sync-jitter\0";

/// Commit timestamp quantization strategy for public Git repositories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QuantizePolicy {
    /// Replaces every commit timestamp with Unix epoch `0` (`1970-01-01T00:00:00Z`).
    FixedEpoch,
    /// Rounds commit timestamps down to `00:00:00Z` (UTC midnight) of the current UTC day.
    UtcMidnight,
}

impl QuantizePolicy {
    /// Quantizes a raw Unix timestamp (seconds) according to this policy.
    #[must_use]
    pub const fn quantize_unix_secs(self, raw_unix_secs: i64) -> i64 {
        match self {
            Self::FixedEpoch => 0,
            Self::UtcMidnight => raw_unix_secs - raw_unix_secs.rem_euclid(SECS_PER_DAY),
        }
    }
}

/// Synthetic Git author or committer identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitIdentity {
    /// Display name (always `"sync"` on hardened public repos).
    pub name: String,
    /// Email address (always `"sync@ecclesia.invalid"` on hardened public repos).
    pub email: String,
}

/// Hardened Git commit metadata guaranteed free of timezone, schedule, or identity leaks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardenedCommitMeta {
    /// Synthetic author identity.
    pub author: CommitIdentity,
    /// Synthetic committer identity.
    pub committer: CommitIdentity,
    /// Constant synthetic commit message (`"sync"`).
    pub message: String,
    /// Quantized Unix timestamp in seconds.
    pub timestamp_unix_secs: i64,
    /// ISO-8601 UTC timestamp string (`YYYY-MM-DDTHH:MM:SSZ`).
    pub timestamp_iso8601: String,
}

/// Reason why orphan-branch history compaction is recommended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionReason {
    /// Commit count reached or exceeded the configured threshold.
    CommitCountThreshold,
    /// Repository byte footprint reached or exceeded the compaction byte threshold.
    RepoSizeThreshold,
    /// Both commit count and byte footprint exceeded thresholds.
    CommitCountAndSizeThreshold,
}

/// Result of evaluating whether a public Git sync repository needs orphan history compaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactionDecision {
    /// Current commit count and size are well within bounds.
    NotNeeded,
    /// Orphan-branch snapshot squash + force-push is recommended.
    Recommended {
        /// Trigger that crossed the compaction threshold.
        reason: CompactionReason,
    },
}

/// Result of checking a public Git repository's total byte size against host guardrails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeGuardStatus {
    /// Repository size is safely below the 750 MiB warning mark.
    WithinBudget {
        /// Observed repository size in bytes.
        bytes: u64,
    },
    /// Repository size reached or exceeded the 750 MiB warning mark.
    Warning {
        /// Observed repository size in bytes.
        bytes: u64,
        /// Configured warning threshold in bytes.
        warn_threshold_bytes: u64,
    },
    /// Repository size reached or exceeded the hard limit (default 1 GiB).
    Exceeded {
        /// Observed repository size in bytes.
        bytes: u64,
        /// Configured hard limit in bytes.
        hard_limit_bytes: u64,
    },
}

/// Deterministic public-repo sync window and jitter offset plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncJitterPlan {
    /// Zero-based UTC window index (`unix_secs / window_secs`).
    pub window_index: u64,
    /// Deterministic jitter offset within `0..window_secs` in seconds.
    pub delay_secs: u64,
    /// Target scheduled UTC Unix timestamp in seconds for the push.
    pub scheduled_unix_secs: i64,
}

/// Public-Repo Hardening policy automatically enforced on `GitHubPublic` and `GitLabPublic`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicHardeningPolicy {
    /// Timestamp quantization mode (`FixedEpoch` by default for maximum privacy).
    pub quantize_policy: QuantizePolicy,
    /// Commit count threshold triggering orphan-history compaction.
    pub compaction_commit_threshold: u64,
    /// Byte threshold triggering orphan-history compaction.
    pub compaction_bytes_threshold: u64,
    /// Warning threshold for total repository size (750 MiB).
    pub warn_repo_bytes: u64,
    /// Hard ceiling for total repository size (1 GiB).
    pub hard_limit_repo_bytes: u64,
    /// Sync-window bucket duration in seconds used to smear push timing (default 15 minutes).
    pub jitter_window_secs: u64,
}

impl Default for PublicHardeningPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl PublicHardeningPolicy {
    /// Creates the default strict Public-Repo Hardening policy (`FixedEpoch`, 750 MiB warn).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            quantize_policy: QuantizePolicy::FixedEpoch,
            compaction_commit_threshold: DEFAULT_COMPACTION_COMMIT_THRESHOLD,
            compaction_bytes_threshold: DEFAULT_COMPACTION_BYTES_THRESHOLD,
            warn_repo_bytes: REPO_SIZE_WARN_BYTES,
            hard_limit_repo_bytes: REPO_SIZE_HARD_LIMIT_BYTES,
            jitter_window_secs: 900,
        }
    }

    /// Creates a Public-Repo Hardening policy using a chosen [`QuantizePolicy`].
    #[must_use]
    pub const fn with_quantize_policy(quantize_policy: QuantizePolicy) -> Self {
        Self {
            quantize_policy,
            ..Self::new()
        }
    }

    /// Produces synthetic commit metadata with quantized UTC timestamp.
    #[must_use]
    pub fn harden_commit(&self, raw_timestamp_unix_secs: i64) -> HardenedCommitMeta {
        let quantized = self
            .quantize_policy
            .quantize_unix_secs(raw_timestamp_unix_secs);
        let identity = CommitIdentity {
            name: String::from(SYNTHETIC_AUTHOR_NAME),
            email: String::from(SYNTHETIC_AUTHOR_EMAIL),
        };
        HardenedCommitMeta {
            author: identity.clone(),
            committer: identity,
            message: String::from(SYNTHETIC_COMMIT_MESSAGE),
            timestamp_unix_secs: quantized,
            timestamp_iso8601: format_iso8601_utc(quantized),
        }
    }

    /// Evaluates whether the repository has accumulated enough commits or bytes for orphan compaction.
    #[must_use]
    pub const fn needs_compaction(&self, commit_count: u64, repo_bytes: u64) -> CompactionDecision {
        let over_commits = commit_count >= self.compaction_commit_threshold;
        let over_bytes = repo_bytes >= self.compaction_bytes_threshold;
        match (over_commits, over_bytes) {
            (false, false) => CompactionDecision::NotNeeded,
            (true, false) => CompactionDecision::Recommended {
                reason: CompactionReason::CommitCountThreshold,
            },
            (false, true) => CompactionDecision::Recommended {
                reason: CompactionReason::RepoSizeThreshold,
            },
            (true, true) => CompactionDecision::Recommended {
                reason: CompactionReason::CommitCountAndSizeThreshold,
            },
        }
    }

    /// Checks `repo_bytes` against the 750 MiB warning and 1 GiB hard limit guards.
    #[must_use]
    pub const fn check_repo_size(&self, repo_bytes: u64) -> SizeGuardStatus {
        if repo_bytes >= self.hard_limit_repo_bytes {
            SizeGuardStatus::Exceeded {
                bytes: repo_bytes,
                hard_limit_bytes: self.hard_limit_repo_bytes,
            }
        } else if repo_bytes >= self.warn_repo_bytes {
            SizeGuardStatus::Warning {
                bytes: repo_bytes,
                warn_threshold_bytes: self.warn_repo_bytes,
            }
        } else {
            SizeGuardStatus::WithinBudget { bytes: repo_bytes }
        }
    }

    /// Plans a deterministic sync-window jitter offset keyed by the vault's PRF key.
    ///
    /// Using a vault-keyed BLAKE3 derivation per UTC window avoids leaking local wall-clock
    /// typing rhythm while remaining deterministic across restarts and testable offline.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::InvalidConfig`] if `jitter_window_secs == 0` or `now_unix_secs < 0`.
    pub fn plan_jitter_window(
        &self,
        keyring: &VaultKeyring,
        now_unix_secs: i64,
    ) -> Result<SyncJitterPlan, SyncError> {
        if self.jitter_window_secs == 0 {
            return Err(SyncError::InvalidConfig(String::from(
                "jitter_window_secs must be greater than zero",
            )));
        }
        let now_u64 = u64::try_from(now_unix_secs).map_err(|_| {
            SyncError::InvalidConfig(String::from("now_unix_secs must be non-negative"))
        })?;
        let window_index = now_u64 / self.jitter_window_secs;
        let window_start = window_index.saturating_mul(self.jitter_window_secs);

        let mut input = Vec::with_capacity(JITTER_DOMAIN.len() + 8);
        input.extend_from_slice(JITTER_DOMAIN);
        input.extend_from_slice(&window_index.to_be_bytes());
        let digest = blake3::keyed_hash(keyring.remote_path_prf().as_bytes(), &input);
        let raw_u64 = u64::from_be_bytes([
            digest.as_bytes()[0],
            digest.as_bytes()[1],
            digest.as_bytes()[2],
            digest.as_bytes()[3],
            digest.as_bytes()[4],
            digest.as_bytes()[5],
            digest.as_bytes()[6],
            digest.as_bytes()[7],
        ]);
        let delay_secs = raw_u64 % self.jitter_window_secs;
        let scheduled_u64 = window_start.saturating_add(delay_secs);
        let scheduled_unix_secs = i64::try_from(scheduled_u64).unwrap_or(i64::MAX);

        Ok(SyncJitterPlan {
            window_index,
            delay_secs,
            scheduled_unix_secs,
        })
    }
}

/// Verified audit report for a single object destined for a public Git repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicAuditReport {
    /// Validated blinded remote path.
    pub path: RemotePath,
    /// Envelope object classification.
    pub kind: ObjectKind,
    /// Total wire byte size of the envelope.
    pub wire_bytes: usize,
    /// Padded plaintext bucket size inferred from ciphertext length minus Poly1305 tag.
    pub padded_bucket_bytes: usize,
    /// Whether an Ed25519 signature trailer is present.
    pub is_signed: bool,
}

/// Audits a `(path, bytes)` pair before upload to a public Git repository.
///
/// Proves:
/// 1. `path` strictly conforms to the ECSP v1 blinded-path grammar (zero unblinded names).
/// 2. `bytes` starts with the 4-byte `ECSP` wire magic and parses as a valid v1 [`EcspEnvelope`].
/// 3. The envelope's [`ObjectKind`] matches the path's expected classification.
/// 4. The padded plaintext satisfies the >= 4 KiB [`PADME_MIN_LEN`] size floor and 256-byte bucket alignment.
/// 5. Mandatory Ed25519 signatures are present on `Head`, `ClockFastLane`, and `Tombstone` objects.
///
/// # Errors
///
/// Returns [`SyncError::PublicHardeningViolation`] if any check fails.
pub fn audit_public_payload(path: &str, bytes: &[u8]) -> Result<PublicAuditReport, SyncError> {
    let validated_path =
        RemotePath::parse(path).map_err(|err| SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: format!("unblinded or invalid path: {err}"),
        })?;

    if bytes.len() < ECSP_HEADER_LEN + PADME_MIN_LEN + POLY1305_TAG_LEN {
        return Err(SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: format!(
                "wire size {} is below minimum hardened ECSP+PADME floor {}",
                bytes.len(),
                ECSP_HEADER_LEN + PADME_MIN_LEN + POLY1305_TAG_LEN
            ),
        });
    }

    if &bytes[..4] != ECSP_MAGIC {
        return Err(SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: String::from("missing ECSP wire magic header"),
        });
    }

    let envelope =
        EcspEnvelope::decode(bytes).map_err(|err| SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: format!("invalid ECSP envelope: {err}"),
        })?;

    let expected_kind = validated_path.kind().expected_object_kind();
    if envelope.kind() != expected_kind {
        return Err(SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: format!(
                "envelope kind {:?} does not match path kind {:?}",
                envelope.kind(),
                expected_kind
            ),
        });
    }

    if envelope.kind().requires_signature() && envelope.signature().is_none() {
        return Err(SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: String::from("mandatory Ed25519 signature absent"),
        });
    }

    let ct_len = envelope.ciphertext().len();
    if ct_len < PADME_MIN_LEN + POLY1305_TAG_LEN {
        return Err(SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: format!("ciphertext length {ct_len} is below 4 KiB PADME floor + 16B tag"),
        });
    }

    let padded_bucket_bytes = ct_len - POLY1305_TAG_LEN;
    if !padded_bucket_bytes.is_multiple_of(256) {
        return Err(SyncError::PublicHardeningViolation {
            path: path.to_owned(),
            reason: format!(
                "padded bucket size {padded_bucket_bytes} is not 256-byte PADME aligned"
            ),
        });
    }

    Ok(PublicAuditReport {
        path: validated_path,
        kind: envelope.kind(),
        wire_bytes: bytes.len(),
        padded_bucket_bytes,
        is_signed: envelope.signature().is_some(),
    })
}

/// Formats a Unix timestamp (seconds) into an ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
#[must_use]
pub fn format_iso8601_utc(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(SECS_PER_DAY);
    let secs_of_day = unix_secs.rem_euclid(SECS_PER_DAY);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::seal_delta_pack;
    use ecclesia_crypto::{RecoveryMnemonic, WordCount};

    #[test]
    fn quantize_policy_fixed_epoch_and_utc_midnight() {
        let sample_ts = 1_735_689_600 + 3600 * 13 + 42 * 60 + 19; // 2025-01-01T13:42:19Z
        let fixed = PublicHardeningPolicy::with_quantize_policy(QuantizePolicy::FixedEpoch)
            .harden_commit(sample_ts);
        assert_eq!(fixed.author.name, "sync");
        assert_eq!(fixed.author.email, "sync@ecclesia.invalid");
        assert_eq!(fixed.message, "sync");
        assert_eq!(fixed.timestamp_unix_secs, 0);
        assert_eq!(fixed.timestamp_iso8601, "1970-01-01T00:00:00Z");

        let midnight = PublicHardeningPolicy::with_quantize_policy(QuantizePolicy::UtcMidnight)
            .harden_commit(sample_ts);
        assert_eq!(midnight.timestamp_unix_secs, 1_735_689_600);
        assert_eq!(midnight.timestamp_iso8601, "2025-01-01T00:00:00Z");
    }

    #[test]
    fn compaction_and_size_guards_trigger_at_thresholds() {
        let policy = PublicHardeningPolicy::new();
        assert_eq!(
            policy.needs_compaction(10, 1024),
            CompactionDecision::NotNeeded
        );
        assert_eq!(
            policy.needs_compaction(DEFAULT_COMPACTION_COMMIT_THRESHOLD, 1024),
            CompactionDecision::Recommended {
                reason: CompactionReason::CommitCountThreshold
            }
        );
        assert_eq!(
            policy.check_repo_size(700 * 1024 * 1024),
            SizeGuardStatus::WithinBudget {
                bytes: 700 * 1024 * 1024
            }
        );
        assert!(matches!(
            policy.check_repo_size(REPO_SIZE_WARN_BYTES),
            SizeGuardStatus::Warning { .. }
        ));
        assert!(matches!(
            policy.check_repo_size(REPO_SIZE_HARD_LIMIT_BYTES),
            SizeGuardStatus::Exceeded { .. }
        ));
    }

    #[test]
    fn audit_public_payload_accepts_hardened_and_rejects_plaintext() {
        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
        let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).unwrap();

        let (path, _, wire) = seal_delta_pack(&keyring, 1, b"tiny task").unwrap();
        let report = audit_public_payload(path.as_str(), &wire).unwrap();
        assert!(report.padded_bucket_bytes >= PADME_MIN_LEN);

        // Unblinded path rejected.
        assert!(audit_public_payload("tasks/secret.json", &wire).is_err());

        // Plaintext bytes rejected.
        assert!(audit_public_payload(path.as_str(), b"buy milk at 5pm").is_err());
    }

    #[test]
    fn jitter_planner_is_deterministic_per_window() {
        let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).unwrap();
        let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).unwrap();
        let policy = PublicHardeningPolicy::new();

        let a = policy.plan_jitter_window(&keyring, 1_735_689_610).unwrap();
        let b = policy.plan_jitter_window(&keyring, 1_735_689_790).unwrap();
        assert_eq!(a, b);
        assert!(a.delay_secs < policy.jitter_window_secs);
    }
}
