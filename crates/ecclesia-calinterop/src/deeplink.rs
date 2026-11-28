//! Bidirectional Ecclesia Suite deep-link URI codec (`ecclesia-time://` and
//! `ecclesia-notes://`) with strict threat-model security enforcement.
//!
//! Per `THREAT_MODEL.md`, custom URL schemes must never accept recovery phrases,
//! cryptographic keys, account switches, OAuth tokens, or destructive vault actions.

use std::fmt::Write;
use std::str::FromStr;

use ecclesia_time_core::NaiveDay;
use serde::{Deserialize, Serialize};
use url::Url;

/// Maximum permitted byte length for any Ecclesia deep-link URI.
pub const MAX_DEEPLINK_BYTES: usize = 2_048;

/// Maximum allowed focus session duration via deep link (24 hours).
const MAX_FOCUS_MINUTES: u16 = 1_440;

/// Host/action segments forbidden by `THREAT_MODEL.md`.
const FORBIDDEN_SEGMENTS: &[&str] = &[
    "recovery",
    "recover",
    "mnemonic",
    "seed",
    "passphrase",
    "private-key",
    "private_key",
    "privkey",
    "secret",
    "vault-key",
    "vault_key",
    "bip39",
    "restore",
    "account",
    "switch-account",
    "switch_account",
    "accounts",
    "login",
    "logout",
    "sign-out",
    "signout",
    "impersonate",
    "oauth",
    "token",
    "delete",
    "wipe",
    "reset",
    "purge",
    "drop",
    "destroy",
    "erase",
    "clear-vault",
    "clear_vault",
    "format",
    "revoke",
];

/// Query parameter keys forbidden by `THREAT_MODEL.md`.
const FORBIDDEN_QUERY_KEYS: &[&str] = &[
    "recovery",
    "phrase",
    "recovery_phrase",
    "mnemonic",
    "seed",
    "passphrase",
    "password",
    "secret",
    "key",
    "private_key",
    "vault_key",
    "token",
    "access_token",
    "refresh_token",
    "account",
    "switch_account",
    "user",
    "delete",
    "wipe",
    "reset",
    "purge",
    "destroy",
    "erase",
    "confirm_delete",
    "force",
];

/// Validated cross-app navigation action encoded in an Ecclesia deep-link URI.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DeepLinkAction {
    /// Open a specific task inside Ecclesia Time Planner (`ecclesia-time://task/<id>`).
    OpenTask {
        /// Stable task identifier.
        task_id: u64,
    },
    /// Jump to a specific civil day on the timeline (`ecclesia-time://day/<YYYY-MM-DD>`).
    OpenDay {
        /// Civil calendar date to display.
        date: NaiveDay,
    },
    /// Launch a focus timer session (`ecclesia-time://focus?task=<id>&minutes=<m>`).
    StartFocus {
        /// Optional task to link to the focus session.
        task_id: Option<u64>,
        /// Optional target duration in minutes (`1..=1440`).
        duration_minutes: Option<u16>,
    },
    /// Open a habit detail sheet (`ecclesia-time://habit/<id>`).
    OpenHabit {
        /// Stable habit identifier.
        habit_id: u64,
    },
    /// Open a linked note in EcclesiaNotes (`ecclesia-notes://note/<note_id>`).
    OpenNote {
        /// Safe note identifier (alphanumeric, `-`, `_`, `.`).
        note_id: String,
        /// Optional heading anchor within the note.
        heading: Option<String>,
    },
}

/// Validation or parsing error for Ecclesia deep-link URIs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeepLinkError {
    /// URI exceeded [`MAX_DEEPLINK_BYTES`] or contained ASCII control characters.
    #[error("deep link failed safety check: {0}")]
    UnsafeInput(String),
    /// URI could not be parsed syntactically.
    #[error("invalid deep-link uri: {0}")]
    InvalidUri(String),
    /// URI used a scheme other than `ecclesia-time` or `ecclesia-notes`.
    #[error("unsupported deep-link scheme '{0}'")]
    UnsupportedScheme(String),
    /// URI attempted a recovery-phrase, account-switch, or destructive action forbidden
    /// by `THREAT_MODEL.md`.
    #[error("forbidden security-sensitive deep-link action '{0}'")]
    ForbiddenSecurityAction(String),
    /// URI carried a sensitive or destructive query parameter forbidden by `THREAT_MODEL.md`.
    #[error("forbidden security-sensitive query parameter '{0}'")]
    ForbiddenParameter(String),
    /// Action route is unrecognized for the scheme.
    #[error("unknown deep-link route '{0}'")]
    UnknownRoute(String),
    /// A route segment or query value was missing or invalid.
    #[error("invalid deep-link argument for '{field}': {reason}")]
    InvalidArgument {
        /// Name of the offending field.
        field: &'static str,
        /// Explanation of why the value was rejected.
        reason: String,
    },
}

/// Parses and validates an `ecclesia-time://` or `ecclesia-notes://` deep-link URI.
///
/// Explicitly rejects recovery phrases, cryptographic secrets, account switches,
/// OAuth tokens, and destructive commands per `THREAT_MODEL.md`.
///
/// # Errors
/// Returns [`DeepLinkError`] if the URI is malformed, uses an unsupported scheme,
/// attempts a forbidden security action, or carries invalid parameters.
pub fn parse_deep_link(uri: &str) -> Result<DeepLinkAction, DeepLinkError> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err(DeepLinkError::InvalidUri(
            "uri must not be empty".to_owned(),
        ));
    }
    if trimmed.len() > MAX_DEEPLINK_BYTES {
        return Err(DeepLinkError::UnsafeInput(format!(
            "uri length {} exceeds limit {MAX_DEEPLINK_BYTES}",
            trimmed.len()
        )));
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(DeepLinkError::UnsafeInput(
            "uri must not contain control characters".to_owned(),
        ));
    }

    let parsed = Url::parse(trimmed).map_err(|err| DeepLinkError::InvalidUri(err.to_string()))?;

    let scheme = parsed.scheme().to_ascii_lowercase();
    if scheme != "ecclesia-time" && scheme != "ecclesia-notes" {
        return Err(DeepLinkError::UnsupportedScheme(scheme));
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(DeepLinkError::ForbiddenSecurityAction(
            "embedded credentials".to_owned(),
        ));
    }
    if parsed.port().is_some() {
        return Err(DeepLinkError::UnsafeInput(
            "ports are not permitted in custom deep links".to_owned(),
        ));
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| DeepLinkError::InvalidUri("missing action host".to_owned()))?
        .to_ascii_lowercase();

    check_forbidden_segment(&host)?;

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|iter| iter.filter(|seg| !seg.is_empty()).collect())
        .unwrap_or_default();

    for seg in &segments {
        check_forbidden_segment(seg)?;
    }

    // Inspect every query key and value against the threat-model denylist first.
    for (key, value) in parsed.query_pairs() {
        let lower_key = key.to_ascii_lowercase();
        if is_forbidden_query_key(&lower_key) {
            return Err(DeepLinkError::ForbiddenParameter(key.into_owned()));
        }
        if looks_like_recovery_phrase(&value) {
            return Err(DeepLinkError::ForbiddenParameter(key.into_owned()));
        }
    }

    if let Some(frag) = parsed.fragment() {
        let decoded_frag = percent_decode(frag);
        if looks_like_recovery_phrase(&decoded_frag) {
            return Err(DeepLinkError::ForbiddenSecurityAction(
                "recovery phrase in fragment".to_owned(),
            ));
        }
    }

    match (scheme.as_str(), host.as_str()) {
        ("ecclesia-time", "task") => parse_open_task(&segments, &parsed),
        ("ecclesia-time", "day") => parse_open_day(&segments, &parsed),
        ("ecclesia-time", "focus") => parse_start_focus(&segments, &parsed),
        ("ecclesia-time", "habit") => parse_open_habit(&segments, &parsed),
        ("ecclesia-notes", "note") => parse_open_note(&segments, &parsed),
        _ => Err(DeepLinkError::UnknownRoute(format!("{scheme}://{host}"))),
    }
}

/// Encodes a [`DeepLinkAction`] into its canonical `ecclesia-time://` or
/// `ecclesia-notes://` URI string.
///
/// # Errors
/// Returns [`DeepLinkError`] if the action contains invalid values (such as a zero
/// focus duration, an unsafe note identifier, or a forbidden security token).
pub fn build_deep_link(action: &DeepLinkAction) -> Result<String, DeepLinkError> {
    let uri = match action {
        DeepLinkAction::OpenTask { task_id } => format!("ecclesia-time://task/{task_id}"),
        DeepLinkAction::OpenDay { date } => format!("ecclesia-time://day/{date}"),
        DeepLinkAction::StartFocus {
            task_id,
            duration_minutes,
        } => {
            if let Some(mins) = duration_minutes
                && (*mins == 0 || *mins > MAX_FOCUS_MINUTES)
            {
                return Err(DeepLinkError::InvalidArgument {
                    field: "duration_minutes",
                    reason: format!("must be in 1..={MAX_FOCUS_MINUTES}, got {mins}"),
                });
            }
            let mut out = "ecclesia-time://focus".to_owned();
            let mut sep = '?';
            if let Some(id) = task_id {
                let _ = write!(out, "{sep}task={id}");
                sep = '&';
            }
            if let Some(mins) = duration_minutes {
                let _ = write!(out, "{sep}minutes={mins}");
            }
            out
        }
        DeepLinkAction::OpenHabit { habit_id } => format!("ecclesia-time://habit/{habit_id}"),
        DeepLinkAction::OpenNote { note_id, heading } => {
            validate_note_id(note_id)?;
            check_forbidden_segment(note_id)?;
            let mut out = format!("ecclesia-notes://note/{note_id}");
            if let Some(raw_heading) = heading {
                let trimmed = raw_heading.trim();
                if !trimmed.is_empty() {
                    if looks_like_recovery_phrase(trimmed) {
                        return Err(DeepLinkError::ForbiddenSecurityAction(
                            "heading resembles a recovery phrase".to_owned(),
                        ));
                    }
                    out.push('#');
                    out.push_str(&percent_encode_component(trimmed));
                }
            }
            out
        }
    };

    // Round-trip validation guarantees emitted URIs always satisfy parser invariants.
    let _ = parse_deep_link(&uri)?;
    Ok(uri)
}

fn parse_open_task(segments: &[&str], parsed: &Url) -> Result<DeepLinkAction, DeepLinkError> {
    reject_unexpected_query(parsed, &["id"])?;
    let raw_id = match segments {
        [id] => (*id).to_owned(),
        [] => query_param(parsed, "id").ok_or_else(|| DeepLinkError::InvalidArgument {
            field: "task_id",
            reason: "missing task identifier".to_owned(),
        })?,
        _ => {
            return Err(DeepLinkError::InvalidArgument {
                field: "task_id",
                reason: "too many path segments".to_owned(),
            });
        }
    };
    let task_id = raw_id
        .parse::<u64>()
        .map_err(|_| DeepLinkError::InvalidArgument {
            field: "task_id",
            reason: format!("expected unsigned integer, got '{raw_id}'"),
        })?;
    Ok(DeepLinkAction::OpenTask { task_id })
}

fn parse_open_day(segments: &[&str], parsed: &Url) -> Result<DeepLinkAction, DeepLinkError> {
    reject_unexpected_query(parsed, &["date"])?;
    let raw_date = match segments {
        [date] => (*date).to_owned(),
        [] => query_param(parsed, "date").ok_or_else(|| DeepLinkError::InvalidArgument {
            field: "date",
            reason: "missing YYYY-MM-DD date".to_owned(),
        })?,
        _ => {
            return Err(DeepLinkError::InvalidArgument {
                field: "date",
                reason: "too many path segments".to_owned(),
            });
        }
    };
    let date = NaiveDay::from_str(&raw_date).map_err(|_| DeepLinkError::InvalidArgument {
        field: "date",
        reason: format!("expected YYYY-MM-DD date, got '{raw_date}'"),
    })?;
    Ok(DeepLinkAction::OpenDay { date })
}

fn parse_start_focus(segments: &[&str], parsed: &Url) -> Result<DeepLinkAction, DeepLinkError> {
    if !segments.is_empty() {
        return Err(DeepLinkError::InvalidArgument {
            field: "focus",
            reason: "unexpected path segments on focus route".to_owned(),
        });
    }
    reject_unexpected_query(parsed, &["task", "minutes"])?;

    let task_id = match query_param(parsed, "task") {
        Some(raw) => Some(
            raw.parse::<u64>()
                .map_err(|_| DeepLinkError::InvalidArgument {
                    field: "task",
                    reason: format!("expected unsigned integer, got '{raw}'"),
                })?,
        ),
        None => None,
    };

    let duration_minutes = match query_param(parsed, "minutes") {
        Some(raw) => {
            let mins = raw
                .parse::<u16>()
                .map_err(|_| DeepLinkError::InvalidArgument {
                    field: "minutes",
                    reason: format!("expected positive integer, got '{raw}'"),
                })?;
            if mins == 0 || mins > MAX_FOCUS_MINUTES {
                return Err(DeepLinkError::InvalidArgument {
                    field: "minutes",
                    reason: format!("must be in 1..={MAX_FOCUS_MINUTES}, got {mins}"),
                });
            }
            Some(mins)
        }
        None => None,
    };

    Ok(DeepLinkAction::StartFocus {
        task_id,
        duration_minutes,
    })
}

fn parse_open_habit(segments: &[&str], parsed: &Url) -> Result<DeepLinkAction, DeepLinkError> {
    reject_unexpected_query(parsed, &["id"])?;
    let raw_id = match segments {
        [id] => (*id).to_owned(),
        [] => query_param(parsed, "id").ok_or_else(|| DeepLinkError::InvalidArgument {
            field: "habit_id",
            reason: "missing habit identifier".to_owned(),
        })?,
        _ => {
            return Err(DeepLinkError::InvalidArgument {
                field: "habit_id",
                reason: "too many path segments".to_owned(),
            });
        }
    };
    let habit_id = raw_id
        .parse::<u64>()
        .map_err(|_| DeepLinkError::InvalidArgument {
            field: "habit_id",
            reason: format!("expected unsigned integer, got '{raw_id}'"),
        })?;
    Ok(DeepLinkAction::OpenHabit { habit_id })
}

fn parse_open_note(segments: &[&str], parsed: &Url) -> Result<DeepLinkAction, DeepLinkError> {
    reject_unexpected_query(parsed, &["id", "heading"])?;
    let raw_id = match segments {
        [id] => (*id).to_owned(),
        [] => query_param(parsed, "id").ok_or_else(|| DeepLinkError::InvalidArgument {
            field: "note_id",
            reason: "missing note identifier".to_owned(),
        })?,
        _ => {
            return Err(DeepLinkError::InvalidArgument {
                field: "note_id",
                reason: "nested path segments are not allowed in note_id".to_owned(),
            });
        }
    };
    validate_note_id(&raw_id)?;
    let heading = query_param(parsed, "heading")
        .or_else(|| parsed.fragment().map(percent_decode))
        .filter(|h| !h.trim().is_empty());

    Ok(DeepLinkAction::OpenNote {
        note_id: raw_id,
        heading,
    })
}

fn validate_note_id(note_id: &str) -> Result<(), DeepLinkError> {
    if note_id.is_empty() || note_id.len() > 128 {
        return Err(DeepLinkError::InvalidArgument {
            field: "note_id",
            reason: "note_id length must be in 1..=128".to_owned(),
        });
    }
    if note_id.contains("..") {
        return Err(DeepLinkError::InvalidArgument {
            field: "note_id",
            reason: "path traversal is forbidden".to_owned(),
        });
    }
    let valid = note_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if !valid {
        return Err(DeepLinkError::InvalidArgument {
            field: "note_id",
            reason: format!("note_id '{note_id}' contains disallowed characters"),
        });
    }
    Ok(())
}

fn check_forbidden_segment(segment: &str) -> Result<(), DeepLinkError> {
    let lower = segment.to_ascii_lowercase();
    if FORBIDDEN_SEGMENTS.contains(&lower.as_str())
        || lower.contains("recovery")
        || lower.contains("mnemonic")
        || lower.contains("passphrase")
        || lower.contains("delete")
        || lower.contains("wipe")
        || lower.contains("switch-account")
        || lower.contains("switch_account")
    {
        return Err(DeepLinkError::ForbiddenSecurityAction(segment.to_owned()));
    }
    Ok(())
}

fn is_forbidden_query_key(lower_key: &str) -> bool {
    FORBIDDEN_QUERY_KEYS.contains(&lower_key)
        || lower_key.contains("recovery")
        || lower_key.contains("mnemonic")
        || lower_key.contains("seed")
        || lower_key.contains("passphrase")
        || lower_key.contains("secret")
        || lower_key.contains("token")
        || lower_key.contains("delete")
        || lower_key.contains("wipe")
        || lower_key.contains("account")
}

/// Heuristic detector blocking 12-word or 24-word BIP-39 recovery phrases passed in
/// arbitrary parameters or fragments.
fn looks_like_recovery_phrase(value: &str) -> bool {
    let words: Vec<&str> = value.split_whitespace().collect();
    matches!(words.len(), 12 | 15 | 18 | 21 | 24)
        && words
            .iter()
            .all(|w| w.len() >= 3 && w.bytes().all(|b| b.is_ascii_lowercase()))
}

fn query_param(parsed: &Url, name: &str) -> Option<String> {
    parsed
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.into_owned())
}

fn reject_unexpected_query(parsed: &Url, allowed: &[&str]) -> Result<(), DeepLinkError> {
    for (k, _) in parsed.query_pairs() {
        let ok = allowed.iter().any(|a| k.eq_ignore_ascii_case(a));
        if !ok {
            return Err(DeepLinkError::InvalidArgument {
                field: "query",
                reason: format!("unexpected query parameter '{k}'"),
            });
        }
    }
    Ok(())
}

fn percent_encode_component(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
