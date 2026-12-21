//! Clap CLI definitions for the `ecclesia-time` companion binary.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Companion CLI for Ecclesia Time Planner.
///
/// Works 100% offline: parses natural language tasks, seals items directly to a
/// locked vault's X25519 capture inbox, evaluates time math, displays world
/// clocks with DST alerts, computes NOAA solar ephemeris, advises 90-minute
/// sleep cycles, audits cryptographic primitives, and exports analytics reports.
#[derive(Debug, Clone, PartialEq, Parser)]
#[command(
    name = "ecclesia-time",
    version,
    about = "Private, offline-first companion CLI for Ecclesia Time Planner"
)]
pub struct Cli {
    /// Subcommand to execute.
    #[command(subcommand)]
    pub command: Command,
}

/// Supported subcommands of `ecclesia-time`.
#[derive(Debug, Clone, PartialEq, Subcommand)]
pub enum Command {
    /// Parse a natural language task and optionally seal it to a locked vault's X25519 inbox.
    Add(AddArgs),

    /// Evaluate offline time arithmetic, timezone conversions, workdays, and Unix timestamps.
    Math(MathArgs),

    /// Display an offline World Clock table with UTC offsets, working bands, and DST alerts.
    Clocks(ClocksArgs),

    /// Compute offline NOAA sunrise, sunset, solar noon, civil dawn, and civil dusk times.
    Solar(SolarArgs),

    /// Compute 90-minute sleep cycle recommendations from a wake-up time or bedtime.
    Sleep(SleepArgs),

    /// Run independent cryptographic self-verification and print a pass/fail audit report.
    VerifyCrypto,

    /// Export a formatted demo analytics report in Markdown, CSV, or JSON.
    DemoReport(DemoReportArgs),
}

/// Arguments for `ecclesia-time add`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct AddArgs {
    /// Natural language task description (e.g., `"Pay rent every 1st !p1 #finance @home ~15m"`).
    pub input: String,

    /// Target directory for writing `<object_id_hex>.sealed` encrypted inbox items.
    #[arg(long)]
    pub inbox_dir: Option<PathBuf>,

    /// Recipient vault's 64-character hex X25519 capture inbox public key.
    #[arg(long)]
    pub inbox_pubkey: Option<String>,

    /// Recipient vault's 64-character hex Ed25519 vault identifier.
    #[arg(long)]
    pub vault_id: Option<String>,
}

/// Arguments for `ecclesia-time math`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct MathArgs {
    /// Time math expression (e.g., `"09:15 + 3h 45m"`, `"14:00 America/New_York to Asia/Tokyo"`).
    pub expression: String,

    /// Local IANA timezone or city alias used for relative conversions and Unix timestamps.
    #[arg(long, default_value = "UTC")]
    pub tz: String,
}

/// Arguments for `ecclesia-time clocks`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct ClocksArgs {
    /// Comma-separated list of IANA timezone identifiers or city aliases.
    #[arg(
        long,
        default_value = "America/New_York,Europe/London,Asia/Tokyo",
        value_delimiter = ','
    )]
    pub zones: Vec<String>,
}

/// Arguments for `ecclesia-time solar`.
#[derive(Debug, Clone, PartialEq, Args)]
pub struct SolarArgs {
    /// Latitude in decimal degrees (`-90.0..=90.0`, positive North).
    #[arg(long, allow_hyphen_values = true)]
    pub lat: f64,

    /// Longitude in decimal degrees (`-180.0..=180.0`, positive East).
    #[arg(long, allow_hyphen_values = true)]
    pub lon: f64,

    /// Civil date in `YYYY-MM-DD` format (defaults to current date in `--tz`).
    #[arg(long)]
    pub date: Option<String>,

    /// IANA timezone or alias for displaying local solar times (defaults to `UTC`).
    #[arg(long, default_value = "UTC")]
    pub tz: String,
}

/// Arguments for `ecclesia-time sleep`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct SleepArgs {
    /// Desired wake-up time (`HH:MM`, 24-hour) to calculate optimal bedtimes.
    #[arg(long, conflicts_with = "bed", required_unless_present = "bed")]
    pub wake: Option<String>,

    /// Planned bedtime (`HH:MM`, 24-hour) to calculate optimal wake-up times.
    #[arg(long, conflicts_with = "wake", required_unless_present = "wake")]
    pub bed: Option<String>,
}

/// Output format for `ecclesia-time demo-report`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, ValueEnum)]
pub enum ReportFormat {
    /// GitHub-Flavored Markdown weekly summary report.
    #[default]
    Markdown,
    /// RFC 4180 CSV time-log export.
    Csv,
    /// Pretty-printed JSON analytics report.
    Json,
}

/// Arguments for `ecclesia-time demo-report`.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct DemoReportArgs {
    /// Output format (`markdown`, `csv`, or `json`).
    #[arg(long, value_enum, default_value_t = ReportFormat::Markdown)]
    pub format: ReportFormat,

    /// Optional destination file path (writes to stdout when omitted).
    #[arg(long)]
    pub output: Option<PathBuf>,
}
