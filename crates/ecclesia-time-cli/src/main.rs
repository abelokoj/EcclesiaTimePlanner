//! Companion CLI entry point for Ecclesia Time Planner (`ecclesia-time`).

use std::process::ExitCode;

fn main() -> ExitCode {
    ecclesia_time_cli::run_from_env()
}
