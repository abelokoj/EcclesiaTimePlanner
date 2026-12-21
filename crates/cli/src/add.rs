//! Natural language task quick-add and write-only X25519 sealed inbox writer.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use ecclesia_crypto::{InboxPublicKey, SymmetricKey, VaultId, seal_to_inbox};
use ecclesia_temporal::AbsoluteInstant;
use ecclesia_temporal::nlp::{ParsedTaskInput, ReminderSpec, TaskPriority, parse_task_input};
use ecclesia_temporal::rrule::{QuotaPeriod, RecurrenceRule, RecurrenceUnit};
use ecclesia_temporal::solar::SolarEvent;
use ecclesia_temporal::timezone::convert_instant;
use serde::{Deserialize, Serialize};

use crate::cli::AddArgs;
use crate::error::CliError;

/// Current JSON schema version stored inside `.sealed` capture inbox payloads.
pub const SEALED_INBOX_SCHEMA_VERSION: u16 = 1;

/// Plaintext payload serialized to JSON and encrypted with `ecclesia_crypto::seal_to_inbox`.
///
/// Only ciphertext is ever written to disk; this struct exists solely in memory
/// prior to sealing and after vault-side decryption.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedInboxPayload {
    /// Wire payload schema version (`1`).
    pub schema_version: u16,
    /// Capture timestamp in UTC milliseconds since the Unix epoch.
    pub captured_at_utc_ms: i64,
    /// Original natural language input string supplied by the user.
    pub raw_input: String,
    /// Structured NLP parse output extracted at capture time.
    pub parsed: ParsedTaskInput,
}

/// Validated sealed-inbox destination configuration.
struct InboxDestination {
    dir: PathBuf,
    pubkey: InboxPublicKey,
    vault_id: VaultId,
}

/// Executes `ecclesia-time add`.
pub(crate) fn run<W: Write>(
    args: &AddArgs,
    now: AbsoluteInstant,
    out: &mut W,
) -> Result<(), CliError> {
    if args.input.trim().is_empty() {
        return Err(CliError::InvalidArgument(
            "task input must not be empty".to_owned(),
        ));
    }

    let destination = resolve_inbox_destination(args)?;
    let reference_date = convert_instant(now, "UTC")?.local.date();
    let parsed = parse_task_input(&args.input, reference_date);

    write_parsed_summary(&parsed, out)?;

    if let Some(dest) = destination {
        let object_key = SymmetricKey::random()?;
        let object_id = *object_key.as_bytes();
        let object_id_hex = hex::encode(object_id);

        let payload = SealedInboxPayload {
            schema_version: SEALED_INBOX_SCHEMA_VERSION,
            captured_at_utc_ms: now.utc_ms(),
            raw_input: args.input.clone(),
            parsed,
        };
        let plaintext = serde_json::to_vec(&payload)?;
        let sealed = seal_to_inbox(&dest.pubkey, dest.vault_id, object_id, &plaintext)?;

        let final_path = write_sealed_atomic(&dest.dir, &object_id_hex, &sealed)?;
        writeln!(
            out,
            "Sealed:    {} ({} bytes, object {})",
            final_path.display(),
            sealed.len(),
            object_id_hex
        )?;
    }

    Ok(())
}

fn resolve_inbox_destination(args: &AddArgs) -> Result<Option<InboxDestination>, CliError> {
    match (&args.inbox_dir, &args.inbox_pubkey, &args.vault_id) {
        (None, None, None) => Ok(None),
        (Some(dir), Some(pubkey_hex), Some(vault_id_hex)) => {
            let pubkey = InboxPublicKey::from_hex(pubkey_hex.trim())?;
            let vault_id = VaultId::from_hex(vault_id_hex.trim())?;
            Ok(Some(InboxDestination {
                dir: dir.clone(),
                pubkey,
                vault_id,
            }))
        }
        _ => Err(CliError::IncompleteInboxOptions),
    }
}

fn write_sealed_atomic(
    inbox_dir: &Path,
    object_id_hex: &str,
    sealed_bytes: &[u8],
) -> Result<PathBuf, CliError> {
    fs::create_dir_all(inbox_dir).map_err(|source| CliError::FileWrite {
        path: inbox_dir.to_path_buf(),
        source,
    })?;

    let tmp_path = inbox_dir.join(format!(".{object_id_hex}.sealed.tmp"));
    let final_path = inbox_dir.join(format!("{object_id_hex}.sealed"));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(sealed_bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(CliError::FileWrite {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = fs::rename(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(CliError::FileWrite {
            path: final_path,
            source,
        });
    }

    Ok(final_path)
}

fn write_parsed_summary<W: Write>(parsed: &ParsedTaskInput, out: &mut W) -> Result<(), CliError> {
    writeln!(out, "Parsed Task")?;
    writeln!(out, "-----------")?;
    writeln!(out, "Title:     {}", parsed.clean_title)?;

    if let Some(due) = parsed.due_date {
        writeln!(out, "Due:       {due} ({})", due.weekday().short_name())?;
    }
    if let Some(range) = parsed.time_range {
        match range.end {
            Some(end) => writeln!(
                out,
                "Time:      {}-{}",
                range.start.format_hh_mm(),
                end.format_hh_mm()
            )?,
            None => writeln!(out, "Time:      {}", range.start.format_hh_mm())?,
        }
    }
    if let Some(ref recurrence) = parsed.recurrence {
        writeln!(out, "Repeat:    {}", format_recurrence(recurrence))?;
    }
    if let Some(priority) = parsed.priority {
        writeln!(out, "Priority:  {}", format_priority(priority))?;
    }
    if let Some(ref project) = parsed.project {
        writeln!(out, "Project:   #{project}")?;
    }
    if !parsed.contexts.is_empty() {
        let formatted: Vec<String> = parsed.contexts.iter().map(|c| format!("@{c}")).collect();
        writeln!(out, "Contexts:  {}", formatted.join(", "))?;
    }
    if let Some(minutes) = parsed.estimate_minutes {
        writeln!(out, "Estimate:  {}", format_duration_minutes(minutes))?;
    }
    if !parsed.reminders.is_empty() {
        let formatted: Vec<String> = parsed.reminders.iter().map(format_reminder).collect();
        writeln!(out, "Reminders: {}", formatted.join(", "))?;
    }

    Ok(())
}

fn format_priority(priority: TaskPriority) -> &'static str {
    match priority {
        TaskPriority::P1 => "P1",
        TaskPriority::P2 => "P2",
        TaskPriority::P3 => "P3",
        TaskPriority::P4 => "P4",
    }
}

fn format_duration_minutes(minutes: u32) -> String {
    let hours = minutes / 60;
    let rem = minutes % 60;
    match (hours, rem) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

fn format_reminder(spec: &ReminderSpec) -> String {
    match spec {
        ReminderSpec::Before { minutes } => {
            format!("{} before", format_duration_minutes(*minutes))
        }
        ReminderSpec::Nag { interval_minutes } => {
            format!("nag every {}", format_duration_minutes(*interval_minutes))
        }
    }
}

fn format_recurrence(rule: &RecurrenceRule) -> String {
    match rule {
        RecurrenceRule::RRule(spec) => spec.to_rfc5545(),
        RecurrenceRule::AfterCompletion { amount, unit } => {
            let unit_label = match unit {
                RecurrenceUnit::Days => "days",
                RecurrenceUnit::Weeks => "weeks",
                RecurrenceUnit::Months => "months",
                RecurrenceUnit::Years => "years",
            };
            format!("every! {amount} {unit_label} after completion")
        }
        RecurrenceRule::TimesPerPeriod { count, period } => {
            let period_label = match period {
                QuotaPeriod::Week => "week",
                QuotaPeriod::Month => "month",
            };
            format!("{count} times per {period_label}")
        }
        RecurrenceRule::SolarAnchor {
            event,
            offset_minutes,
        } => {
            let event_label = match event {
                SolarEvent::CivilDawn => "civil dawn",
                SolarEvent::Sunrise => "sunrise",
                SolarEvent::SolarNoon => "solar noon",
                SolarEvent::Sunset => "sunset",
                SolarEvent::CivilDusk => "civil dusk",
            };
            if *offset_minutes == 0 {
                format!("daily at {event_label}")
            } else if *offset_minutes > 0 {
                format!("daily at {event_label} +{offset_minutes}m")
            } else {
                format!("daily at {event_label} {offset_minutes}m")
            }
        }
    }
}
