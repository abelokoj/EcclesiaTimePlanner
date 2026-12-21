//! End-to-end integration tests exercising every `ecclesia-time` CLI subcommand in-process.

use std::fs;

use ecclesia_crypto::{RecoveryMnemonic, VaultKeyring, WordCount, open_from_inbox};
use ecclesia_temporal::AbsoluteInstant;
use ecclesia_temporal::civil::CivilDate;
use ecclesia_temporal::nlp::TaskPriority;
use ecclesia_time_cli::{
    CliError, CryptoCheckStatus, SEALED_INBOX_SCHEMA_VERSION, SealedInboxPayload, run_args_at,
    run_crypto_verification,
};
use ecclesia_time_core::analytics::AnalyticsReport;
use tempfile::TempDir;

/// Fixed UTC instant: `2026-03-01 15:00:00 UTC` (7 days before US spring-forward DST).
const FIXED_NOW: AbsoluteInstant = AbsoluteInstant::from_utc_ms(1_772_377_200_000);

fn run_ok(args: &[&str]) -> String {
    let mut buf = Vec::new();
    run_args_at(args, FIXED_NOW, &mut buf)
        .unwrap_or_else(|err| panic!("command {args:?} failed unexpectedly: {err}"));
    String::from_utf8(buf).expect("CLI output must be valid UTF-8")
}

fn run_err(args: &[&str]) -> CliError {
    let mut buf = Vec::new();
    run_args_at(args, FIXED_NOW, &mut buf).expect_err(&format!("expected command {args:?} to fail"))
}

#[test]
fn add_dry_parse_formats_structured_summary() {
    let out = run_ok(&[
        "ecclesia-time",
        "add",
        "Prepare quarterly review tomorrow 9am..11am every week !p1 #work @deep @office ~1h 30m remind 30m before",
    ]);

    assert!(out.contains("Title:     Prepare quarterly review"), "{out}");
    assert!(out.contains("Due:       2026-03-02 (Mon)"), "{out}");
    assert!(out.contains("Time:      09:00-11:00"), "{out}");
    assert!(out.contains("Repeat:    FREQ=WEEKLY"), "{out}");
    assert!(out.contains("Priority:  P1"), "{out}");
    assert!(out.contains("Project:   #work"), "{out}");
    assert!(out.contains("Contexts:  @deep, @office"), "{out}");
    assert!(out.contains("Estimate:  1h 30m"), "{out}");
    assert!(out.contains("Reminders: 30m before"), "{out}");
    assert!(!out.contains("Sealed:"), "{out}");
}

#[test]
fn add_seals_to_inbox_atomically_and_decrypts_with_vault_keyring() {
    let mnemonic = RecoveryMnemonic::generate(WordCount::Words24).expect("generate mnemonic");
    let keyring = VaultKeyring::from_mnemonic(&mnemonic, None).expect("derive keyring");
    let wrong_keyring =
        VaultKeyring::from_mnemonic(&mnemonic, Some("decoy-passphrase")).expect("derive decoy");

    let inbox_dir = TempDir::new().expect("tempdir");
    let dir_arg = inbox_dir.path().to_str().expect("utf8 path");
    let pubkey_hex = keyring.inbox_public_key().to_hex();
    let vault_id_hex = keyring.vault_id().to_hex();

    let raw_input =
        "File confidential tax estimate 2026-04-15 at 14:30 !p1 #finance @desk ~45m nag 10m";
    let out = run_ok(&[
        "ecclesia-time",
        "add",
        raw_input,
        "--inbox-dir",
        dir_arg,
        "--inbox-pubkey",
        &pubkey_hex,
        "--vault-id",
        &vault_id_hex,
    ]);

    assert!(
        out.contains("Title:     File confidential tax estimate"),
        "{out}"
    );
    assert!(out.contains("Sealed:"), "{out}");

    // Verify exactly one finalized `.sealed` file exists and no temporary files remain.
    let entries: Vec<_> = fs::read_dir(inbox_dir.path())
        .expect("read inbox dir")
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    assert_eq!(
        entries.len(),
        1,
        "expected 1 sealed file, found {entries:?}"
    );

    let sealed_path = &entries[0];
    assert_eq!(
        sealed_path.extension().and_then(|ext| ext.to_str()),
        Some("sealed")
    );
    let stem = sealed_path
        .file_stem()
        .and_then(|s| s.to_str())
        .expect("file stem");
    assert_eq!(stem.len(), 64, "object_id hex filename must be 64 chars");

    let mut object_id = [0_u8; 32];
    hex::decode_to_slice(stem, &mut object_id).expect("decode object_id hex");

    let ciphertext = fs::read(sealed_path).expect("read sealed bytes");
    // Plaintext task words must never leak onto disk.
    let raw_lossy = String::from_utf8_lossy(&ciphertext);
    assert!(!raw_lossy.contains("confidential"));
    assert!(!raw_lossy.contains("finance"));

    // Wrong vault keyring cannot decrypt the sealed inbox file.
    assert!(open_from_inbox(&wrong_keyring, object_id, &ciphertext).is_err());

    // Intended vault keyring decrypts and recovers the structured payload identically.
    let plaintext =
        open_from_inbox(&keyring, object_id, &ciphertext).expect("decrypt sealed inbox item");
    let payload: SealedInboxPayload =
        serde_json::from_slice(&plaintext).expect("deserialize sealed JSON payload");

    assert_eq!(payload.schema_version, SEALED_INBOX_SCHEMA_VERSION);
    assert_eq!(payload.captured_at_utc_ms, FIXED_NOW.utc_ms());
    assert_eq!(payload.raw_input, raw_input);
    assert_eq!(payload.parsed.clean_title, "File confidential tax estimate");
    assert_eq!(
        payload.parsed.due_date,
        Some(CivilDate::try_new(2026, 4, 15).expect("date"))
    );
    assert_eq!(payload.parsed.priority, Some(TaskPriority::P1));
    assert_eq!(payload.parsed.project.as_deref(), Some("finance"));
    assert_eq!(payload.parsed.contexts, vec!["desk"]);
    assert_eq!(payload.parsed.estimate_minutes, Some(45));
    assert_eq!(payload.parsed.reminders.len(), 1);
}

#[test]
fn add_rejects_incomplete_inbox_flags_and_empty_input() {
    let err = run_err(&["ecclesia-time", "add", "   "]);
    assert!(matches!(err, CliError::InvalidArgument(_)), "{err}");

    let err = run_err(&[
        "ecclesia-time",
        "add",
        "Buy milk",
        "--inbox-dir",
        "some-dir",
    ]);
    assert!(matches!(err, CliError::IncompleteInboxOptions), "{err}");

    let err = run_err(&[
        "ecclesia-time",
        "add",
        "Buy milk",
        "--inbox-dir",
        "some-dir",
        "--inbox-pubkey",
        "not-valid-hex",
        "--vault-id",
        "0000000000000000000000000000000000000000000000000000000000000000",
    ]);
    assert!(matches!(err, CliError::Crypto(_)), "{err}");
}

#[test]
fn math_evaluates_arithmetic_timezones_workdays_and_unix() {
    let arith = run_ok(&["ecclesia-time", "math", "09:15 + 3h 45m"]);
    assert!(arith.contains("Kind:   Time Arithmetic"), "{arith}");
    assert!(arith.contains("Result: 13:00"), "{arith}");

    let diff = run_ok(&["ecclesia-time", "math", "17:00 - 09:15"]);
    assert!(diff.contains("Kind:   Time Difference"), "{diff}");
    assert!(diff.contains("Result: 7h 45m"), "{diff}");

    let tz_conv = run_ok(&[
        "ecclesia-time",
        "math",
        "14:00 America/New_York to Asia/Tokyo",
    ]);
    assert!(tz_conv.contains("Kind:   Timezone Conversion"), "{tz_conv}");
    assert!(tz_conv.contains("04:00"), "{tz_conv}");
    assert!(tz_conv.contains("JST"), "{tz_conv}");

    let workdays = run_ok(&["ecclesia-time", "math", "workdays 2026-11-28..2026-12-31"]);
    assert!(workdays.contains("Kind:   Workday Count"), "{workdays}");
    assert!(workdays.contains("Result: 24 workdays"), "{workdays}");

    let unix = run_ok(&[
        "ecclesia-time",
        "math",
        "unix 1795758000",
        "--tz",
        "America/New_York",
    ]);
    assert!(unix.contains("Kind:   Unix Timestamp"), "{unix}");
    assert!(unix.contains("America/New_York"), "{unix}");
    assert!(unix.contains("UTC-05:00"), "{unix}");

    let bad_expr = run_err(&["ecclesia-time", "math", "not a math expression"]);
    assert!(
        matches!(bad_expr, CliError::UnrecognizedMathExpression(_)),
        "{bad_expr}"
    );

    let bad_tz = run_err(&[
        "ecclesia-time",
        "math",
        "unix 1795758000",
        "--tz",
        "Mars/Olympus_Mons",
    ]);
    assert!(matches!(bad_tz, CliError::Temporal(_)), "{bad_tz}");
}

#[test]
fn clocks_displays_offline_world_table_and_dst_alerts() {
    let out = run_ok(&["ecclesia-time", "clocks"]);

    assert!(
        out.contains("World Clocks (UTC: 2026-03-01 15:00:00)"),
        "{out}"
    );
    assert!(out.contains("America/New_York"), "{out}");
    assert!(out.contains("UTC-05:00"), "{out}");
    assert!(out.contains("Europe/London"), "{out}");
    assert!(out.contains("UTC+00:00"), "{out}");
    assert!(out.contains("Asia/Tokyo"), "{out}");
    assert!(out.contains("UTC+09:00"), "{out}");
    assert!(out.contains("Business"), "{out}");
    assert!(out.contains("Sleep"), "{out}");
    // 2026-03-01 is 7 days before 2026-03-08 US spring-forward -> ALERT.
    assert!(out.contains("Upcoming DST Alerts:"), "{out}");
    assert!(
        out.contains("[ALERT] America/New_York: Spring Forward (+60m -> EDT)"),
        "{out}"
    );

    let custom = run_ok(&[
        "ecclesia-time",
        "clocks",
        "--zones",
        "UTC,Africa/Lagos,Australia/Sydney",
    ]);
    assert!(custom.contains("Africa/Lagos"), "{custom}");
    assert!(custom.contains("UTC+01:00"), "{custom}");
    assert!(custom.contains("Australia/Sydney"), "{custom}");

    let bad = run_err(&["ecclesia-time", "clocks", "--zones", "Invalid/Zone"]);
    assert!(matches!(bad, CliError::Temporal(_)), "{bad}");
}

#[test]
fn solar_computes_noaa_ephemeris_and_handles_polar_and_negative_coords() {
    let nyc = run_ok(&[
        "ecclesia-time",
        "solar",
        "--lat",
        "40.7128",
        "--lon",
        "-74.0060",
        "--date",
        "2026-06-21",
        "--tz",
        "America/New_York",
    ]);
    assert!(nyc.contains("Date:       2026-06-21 (Sun)"), "{nyc}");
    assert!(nyc.contains("Timezone:   America/New_York"), "{nyc}");
    assert!(nyc.contains("Civil Dawn: 2026-06-21 04:"), "{nyc}");
    assert!(nyc.contains("Sunrise:    2026-06-21 05:"), "{nyc}");
    assert!(nyc.contains("Solar Noon: 2026-06-21 12:"), "{nyc}");
    assert!(nyc.contains("Sunset:     2026-06-21 20:"), "{nyc}");
    assert!(nyc.contains("Civil Dusk: 2026-06-21 21:"), "{nyc}");
    assert!(nyc.contains("Daylight:   15h"), "{nyc}");

    let sydney = run_ok(&[
        "ecclesia-time",
        "solar",
        "--lat",
        "-33.8688",
        "--lon",
        "151.2093",
        "--date",
        "2026-12-21",
        "--tz",
        "Australia/Sydney",
    ]);
    assert!(sydney.contains("Timezone:   Australia/Sydney"), "{sydney}");
    assert!(sydney.contains("Daylight:   14h"), "{sydney}");

    // Svalbard summer solstice: midnight sun (no sunrise/sunset).
    let polar = run_ok(&[
        "ecclesia-time",
        "solar",
        "--lat",
        "78.2232",
        "--lon",
        "15.6267",
        "--date",
        "2026-06-21",
        "--tz",
        "UTC",
    ]);
    assert!(
        polar.contains("Sunrise:    N/A (polar day/night)"),
        "{polar}"
    );
    assert!(
        polar.contains("Sunset:     N/A (polar day/night)"),
        "{polar}"
    );

    let bad = run_err(&["ecclesia-time", "solar", "--lat", "95.0", "--lon", "0.0"]);
    assert!(matches!(bad, CliError::Temporal(_)), "{bad}");
}

#[test]
fn sleep_advises_90_minute_cycles_for_wake_and_bed_modes() {
    let wake_out = run_ok(&["ecclesia-time", "sleep", "--wake", "07:00"]);
    assert!(wake_out.contains("Target wake-up: 07:00"), "{wake_out}");
    assert!(
        wake_out.contains("21:46  (6 cycles, 9h 00m sleep, previous day, optimal)"),
        "{wake_out}"
    );
    assert!(
        wake_out.contains("23:16  (5 cycles, 7h 30m sleep, previous day, optimal)"),
        "{wake_out}"
    );
    assert!(
        wake_out.contains("00:46  (4 cycles, 6h 00m sleep, same day, minimum)"),
        "{wake_out}"
    );

    let bed_out = run_ok(&["ecclesia-time", "sleep", "--bed", "22:30"]);
    assert!(bed_out.contains("Target bedtime: 22:30"), "{bed_out}");
    assert!(
        bed_out.contains("04:44  (4 cycles, 6h 00m sleep, next day, minimum)"),
        "{bed_out}"
    );
    assert!(
        bed_out.contains("06:14  (5 cycles, 7h 30m sleep, next day, optimal)"),
        "{bed_out}"
    );
    assert!(
        bed_out.contains("07:44  (6 cycles, 9h 00m sleep, next day, optimal)"),
        "{bed_out}"
    );

    let bad_time = run_err(&["ecclesia-time", "sleep", "--wake", "25:00"]);
    assert!(matches!(bad_time, CliError::Alarm(_)), "{bad_time}");

    let conflict = run_err(&[
        "ecclesia-time",
        "sleep",
        "--wake",
        "07:00",
        "--bed",
        "22:30",
    ]);
    assert!(matches!(conflict, CliError::ArgParse(_)), "{conflict}");
}

#[test]
fn verify_crypto_passes_all_five_independent_audit_checks() {
    let report = run_crypto_verification();
    assert_eq!(report.total_count(), 5);
    assert_eq!(report.passed_count(), 5);
    assert!(report.all_passed());
    for check in &report.checks {
        assert_eq!(
            check.status,
            CryptoCheckStatus::Passed,
            "check '{}' failed: {}",
            check.name,
            check.detail
        );
    }

    let out = run_ok(&["ecclesia-time", "verify-crypto"]);
    assert!(out.contains("[PASS] BIP-39 KAT & HKDF derivation"), "{out}");
    assert!(
        out.contains("[PASS] XChaCha20-Poly1305 + CBOR AAD tamper"),
        "{out}"
    );
    assert!(
        out.contains("[PASS] Ed25519 signature & ECSP envelope"),
        "{out}"
    );
    assert!(
        out.contains("[PASS] PADME logarithmic padding buckets"),
        "{out}"
    );
    assert!(
        out.contains("[PASS] X25519 sealed inbox round-trip"),
        "{out}"
    );
    assert!(out.contains("Summary: 5/5 checks passed"), "{out}");
}

#[test]
fn demo_report_exports_markdown_csv_json_and_writes_output_file() {
    let md = run_ok(&["ecclesia-time", "demo-report", "--format", "markdown"]);
    assert!(
        md.contains("# Weekly Productivity Report (2026-03-01)"),
        "{md}"
    );
    assert!(md.contains("- **Daily Total:** 90 min"), "{md}");
    assert!(md.contains("- **Weekly Total (7d):** 255 min"), "{md}");
    assert!(md.contains("Ecclesia Core"), "{md}");
    assert!(md.contains("Security Audit"), "{md}");
    assert!(md.contains("Temporal Engine"), "{md}");
    assert!(md.contains("#deep-work"), "{md}");

    let csv = run_ok(&["ecclesia-time", "demo-report", "--format", "csv"]);
    let csv_lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        csv_lines[0],
        "id,task_id,project_id,tags,start_utc_ms,end_utc_ms,duration_minutes,billable_cents,source,client_id,billable,invoiced_ref,notes"
    );
    assert_eq!(csv_lines.len(), 5, "header + 4 demo time log entries");
    assert!(csv.contains("pomodoro"), "{csv}");
    assert!(csv.contains("flowtime"), "{csv}");

    let json = run_ok(&["ecclesia-time", "demo-report", "--format", "json"]);
    let parsed: AnalyticsReport =
        serde_json::from_str(&json).expect("demo-report JSON must deserialize cleanly");
    assert_eq!(parsed.daily_total_minutes, 90);
    assert_eq!(parsed.weekly_total_minutes, 255);
    assert_eq!(parsed.total_logged_minutes, 255);
    assert_eq!(parsed.heatmap_365.len(), 365);

    // Verify `--output <path>` writes cleanly to disk.
    let dir = TempDir::new().expect("tempdir");
    let out_file = dir.path().join("nested").join("weekly.md");
    let out_file_str = out_file.to_str().expect("utf8 path");
    let confirmation = run_ok(&[
        "ecclesia-time",
        "demo-report",
        "--format",
        "markdown",
        "--output",
        out_file_str,
    ]);
    assert!(
        confirmation.contains("Wrote Markdown demo report"),
        "{confirmation}"
    );
    let disk_content = fs::read_to_string(&out_file).expect("read written report");
    assert_eq!(disk_content, md);
}
