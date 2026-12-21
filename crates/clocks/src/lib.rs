//! Pure-Rust clock, Pomodoro/Flowtime, multi-timer, routine, stopwatch, milestone,
//! and alarm engines.
//!
//! Contains zero UI or OS types so every state machine is deterministically
//! testable under simulated clocks.

pub mod alarm;
pub mod focus;
pub mod milestone;
pub mod multi_timer;
pub mod routine;
pub mod stopwatch;

mod date_util;
mod serde_util;

// Preserve Phase 0 root exports and expose primary focus types at the crate root.
pub use focus::{
    BreakKind, FocusError, FocusMode, FocusPhase, FocusPreset, FocusSessionDraft, FocusSessionLog,
    FocusTimer, GardenSpecies, format_mm_ss,
};
