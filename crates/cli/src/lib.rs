//! Companion CLI library for Ecclesia Time Planner (`ecclesia-time`).
//!
//! Exposes a clean command runner so integration tests exercise every subcommand
//! directly in-process with deterministic clocks while `main.rs` delegates cleanly
//! to [`run_from_env`].

mod add;
mod cli;
mod clocks;
mod demo_report;
mod error;
mod math;
mod sleep;
mod solar;
mod verify_crypto;

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::Parser;
use ecclesia_temporal::AbsoluteInstant;

pub use add::{SEALED_INBOX_SCHEMA_VERSION, SealedInboxPayload};
pub use cli::{
    AddArgs, Cli, ClocksArgs, Command, DemoReportArgs, MathArgs, ReportFormat, SleepArgs, SolarArgs,
};
pub use error::CliError;
pub use verify_crypto::{
    CryptoCheckResult, CryptoCheckStatus, CryptoVerificationReport, run_crypto_verification,
};

/// Returns the current system wall-clock time as an [`AbsoluteInstant`].
#[must_use]
pub fn system_now() -> AbsoluteInstant {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
        });
    AbsoluteInstant::from_utc_ms(millis)
}

/// Parses CLI arguments using the current system clock and executes the selected command.
///
/// # Errors
/// Returns [`CliError`] if argument parsing, validation, cryptography, temporal lookup,
/// or I/O fails.
pub fn run_args<I, T, W>(args: I, out: &mut W) -> Result<(), CliError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
    W: Write,
{
    run_args_at(args, system_now(), out)
}

/// Parses CLI arguments using an explicit deterministic `now` instant and writes output to `out`.
///
/// # Errors
/// Returns [`CliError`] if argument parsing, validation, cryptography, temporal lookup,
/// or I/O fails.
pub fn run_args_at<I, T, W>(args: I, now: AbsoluteInstant, out: &mut W) -> Result<(), CliError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
    W: Write,
{
    let cli = Cli::try_parse_from(args)?;
    execute(&cli, now, out)
}

/// Executes a parsed [`Cli`] command at the given `now` instant, writing output to `out`.
///
/// # Errors
/// Returns [`CliError`] if command validation, computation, or I/O fails.
pub fn execute<W: Write>(cli: &Cli, now: AbsoluteInstant, out: &mut W) -> Result<(), CliError> {
    match &cli.command {
        Command::Add(args) => add::run(args, now, out),
        Command::Math(args) => math::run(args, now, out),
        Command::Clocks(args) => clocks::run(args, now, out),
        Command::Solar(args) => solar::run(args, now, out),
        Command::Sleep(args) => sleep::run(args, out),
        Command::VerifyCrypto => verify_crypto::run(out),
        Command::DemoReport(args) => demo_report::run(args, now, out),
    }
}

/// Runs the CLI against `std::env::args_os()`, printing output to stdout and errors to stderr.
pub fn run_from_env() -> ExitCode {
    let mut stdout = io::stdout().lock();
    match run_args(std::env::args_os(), &mut stdout) {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::ArgParse(err)) => {
            let _ = err.print();
            if err.use_stderr() {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(err) => {
            let _ = writeln!(io::stderr(), "error: {err}");
            ExitCode::FAILURE
        }
    }
}
