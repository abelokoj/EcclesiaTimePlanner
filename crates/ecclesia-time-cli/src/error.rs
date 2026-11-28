//! Structured error type for `ecclesia-time-cli`.

use std::path::PathBuf;

use thiserror::Error;

/// Errors returned while parsing arguments or executing a CLI command.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum CliError {
    /// Command-line argument parsing failed (excluding `--help` / `--version`).
    #[error("{0}")]
    ArgParse(#[from] clap::Error),

    /// A user-supplied CLI argument failed semantic validation.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    /// Only a subset of sealed-inbox flags was supplied to `add`.
    #[error("sealed inbox requires all three flags: --inbox-dir, --inbox-pubkey, and --vault-id")]
    IncompleteInboxOptions,

    /// The `math` expression was not recognized by the offline evaluator.
    #[error("unrecognized time math expression: '{0}'")]
    UnrecognizedMathExpression(String),

    /// One or more cryptographic self-verification checks failed.
    #[error("cryptographic verification failed ({passed}/{total} checks passed)")]
    CryptoVerificationFailed {
        /// Number of checks that passed.
        passed: usize,
        /// Total number of checks executed.
        total: usize,
    },

    /// Cryptographic operation failed.
    #[error("cryptographic error: {0}")]
    Crypto(#[from] ecclesia_crypto::CryptoError),

    /// Temporal calculation or timezone lookup failed.
    #[error("temporal error: {0}")]
    Temporal(#[from] ecclesia_temporal::TemporalError),

    /// Alarm or sleep-cycle validation failed.
    #[error("clock error: {0}")]
    Alarm(#[from] ecclesia_clocks::alarm::AlarmError),

    /// Core domain analytics error.
    #[error("domain error: {0}")]
    Domain(#[from] ecclesia_time_core::DomainError),

    /// JSON serialization or deserialization failed.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// Filesystem or stream I/O failed.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// Writing a file to a specific path failed.
    #[error("failed to write '{path}': {source}")]
    FileWrite {
        /// Destination path that could not be written.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

const _: () = {
    const fn assert_error_bounds<T: std::error::Error + Send + Sync + 'static>() {}
    assert_error_bounds::<CliError>();
};
