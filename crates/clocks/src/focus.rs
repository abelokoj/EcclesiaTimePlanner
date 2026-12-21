//! Drift-free Pomodoro, Deep Focus, and Flowtime session engine.
//!
//! Preserves all Phase 0 [`FocusPreset`], [`FocusPhase`], [`FocusTimer`], and
//! [`format_mm_ss`] APIs while adding customizable [`FocusMode`]s (including
//! proportional-break Flowtime) and offline [`FocusSessionLog`] records for
//! Focus Garden, Cathedral, and Mosaic visualizations.

use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::serde_util;

/// Default number of focus rounds before a long break in preset Pomodoro mode.
const DEFAULT_ROUNDS_BEFORE_LONG: u8 = 4;

/// Validation and state-transition errors for the focus timer engine.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FocusError {
    /// A Pomodoro focus duration was zero.
    #[error("focus duration must be greater than zero")]
    ZeroFocusDuration,
    /// A Pomodoro break duration was zero.
    #[error("break duration must be greater than zero")]
    ZeroBreakDuration,
    /// Pomodoro `rounds_before_long` was zero.
    #[error("rounds before long break must be at least 1")]
    ZeroRoundsBeforeLong,
    /// Flowtime `break_divisor` was zero.
    #[error("flowtime break divisor must be at least 1")]
    ZeroBreakDivisor,
    /// Tried to log a focus session while the timer was in a break phase.
    #[error("cannot complete a focus session during a break phase")]
    NotInFocusPhase,
}

/// Built-in focus cadence presets for [`FocusTimer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FocusPreset {
    /// Classic Pomodoro: 25 min focus / 5 min break.
    Pomodoro,
    /// Deep Work block: 50 min focus / 10 min break.
    DeepWork,
    /// Low-friction Micro-Start: 15 min focus / 3 min break.
    MicroStart,
}

impl FocusPreset {
    /// Returns all standard presets in display order.
    #[must_use]
    pub const fn all() -> [Self; 3] {
        [Self::Pomodoro, Self::DeepWork, Self::MicroStart]
    }

    /// Returns the human-readable preset name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pomodoro => "Pomodoro 25/5",
            Self::DeepWork => "Deep Work 50/10",
            Self::MicroStart => "Micro-Start 15/3",
        }
    }

    /// Returns the short compact chip label.
    #[must_use]
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Pomodoro => "25/5",
            Self::DeepWork => "50/10",
            Self::MicroStart => "15/3",
        }
    }

    /// Returns the focus session duration.
    #[must_use]
    pub const fn focus_duration(self) -> Duration {
        match self {
            Self::Pomodoro => Duration::from_secs(25 * 60),
            Self::DeepWork => Duration::from_secs(50 * 60),
            Self::MicroStart => Duration::from_secs(15 * 60),
        }
    }

    /// Returns the short break duration.
    #[must_use]
    pub const fn break_duration(self) -> Duration {
        match self {
            Self::Pomodoro => Duration::from_secs(5 * 60),
            Self::DeepWork => Duration::from_secs(10 * 60),
            Self::MicroStart => Duration::from_secs(3 * 60),
        }
    }

    /// Returns the long break duration earned after a full Pomodoro cycle.
    #[must_use]
    pub const fn long_break_duration(self) -> Duration {
        match self {
            Self::Pomodoro => Duration::from_secs(15 * 60),
            Self::DeepWork => Duration::from_secs(25 * 60),
            Self::MicroStart => Duration::from_secs(10 * 60),
        }
    }

    /// Converts this preset into its equivalent [`FocusMode::Pomodoro`].
    #[must_use]
    pub const fn to_mode(self) -> FocusMode {
        FocusMode::Pomodoro {
            focus: self.focus_duration(),
            short_break: self.break_duration(),
            long_break: self.long_break_duration(),
            rounds_before_long: DEFAULT_ROUNDS_BEFORE_LONG,
        }
    }
}

/// Active phase of a [`FocusTimer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusPhase {
    /// Focused work block.
    Focus,
    /// Restorative break block.
    Break,
}

/// Classification of the current or upcoming break block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum BreakKind {
    /// Standard short break between Pomodoro focus blocks.
    Short,
    /// Extended break earned after completing `rounds_before_long` Pomodoro blocks.
    Long,
    /// Proportional break computed automatically from elapsed Flowtime work.
    Earned,
}

/// Operating mode of a [`FocusTimer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FocusMode {
    /// Fixed-cadence countdown with short breaks and periodic long breaks.
    Pomodoro {
        /// Focus block duration.
        focus: Duration,
        /// Short break duration between rounds.
        short_break: Duration,
        /// Long break duration every `rounds_before_long` completed focus rounds.
        long_break: Duration,
        /// Number of focus rounds per long break cycle (must be `>= 1`).
        rounds_before_long: u8,
    },
    /// Count-up Flowtime mode that computes an earned break of `elapsed / break_divisor`
    /// when the user stops focusing.
    Flowtime {
        /// Divisor applied to elapsed focus duration to compute earned break (e.g. `5` -> 20%).
        break_divisor: u8,
    },
}

impl FocusMode {
    /// Validates that the mode configuration has non-zero durations and divisors.
    ///
    /// # Errors
    /// Returns [`FocusError`] if any required duration, round count, or divisor is zero.
    pub const fn validate(self) -> Result<(), FocusError> {
        match self {
            Self::Pomodoro {
                focus,
                short_break,
                long_break,
                rounds_before_long,
            } => {
                if focus.is_zero() {
                    return Err(FocusError::ZeroFocusDuration);
                }
                if short_break.is_zero() || long_break.is_zero() {
                    return Err(FocusError::ZeroBreakDuration);
                }
                if rounds_before_long == 0 {
                    return Err(FocusError::ZeroRoundsBeforeLong);
                }
                Ok(())
            }
            Self::Flowtime { break_divisor } => {
                if break_divisor == 0 {
                    return Err(FocusError::ZeroBreakDivisor);
                }
                Ok(())
            }
        }
    }

    /// Computes the proportional earned break for `elapsed` focus time in Flowtime mode.
    ///
    /// For [`FocusMode::Pomodoro`], returns `short_break`.
    #[must_use]
    pub fn earned_break_for(self, elapsed: Duration) -> Duration {
        match self {
            Self::Pomodoro { short_break, .. } => short_break,
            Self::Flowtime { break_divisor } => {
                let divisor = u32::from(break_divisor.max(1));
                elapsed / divisor
            }
        }
    }
}

/// Offline visual motif grown from a completed focus session in the Focus Garden,
/// Cathedral, or Mosaic view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum GardenSpecies {
    /// Small botanical sprout / mosaic tessera for sessions under 15 minutes.
    Seedling,
    /// Olive or cypress tree for standard 15–39 minute sessions.
    OliveTree,
    /// Carved stone cathedral arch for 40–74 minute deep-work sessions.
    CathedralArch,
    /// Illuminated dome / ancient cedar for 75+ minute marathon flow sessions.
    IlluminatedDome,
}

impl GardenSpecies {
    /// Selects a default visual specimen from the actual completed focus duration.
    #[must_use]
    pub const fn for_duration(actual: Duration) -> Self {
        let mins = actual.as_secs() / 60;
        if mins < 15 {
            Self::Seedling
        } else if mins < 40 {
            Self::OliveTree
        } else if mins < 75 {
            Self::CathedralArch
        } else {
            Self::IlluminatedDome
        }
    }

    /// Returns the human-readable specimen name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Seedling => "Seedling",
            Self::OliveTree => "Olive Tree",
            Self::CathedralArch => "Cathedral Arch",
            Self::IlluminatedDome => "Illuminated Dome",
        }
    }
}

/// User-supplied context recorded when finalizing a focus block into a [`FocusSessionLog`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FocusSessionDraft {
    /// Optional task identifier associated with the focus session.
    pub task_id: Option<u64>,
    /// Pre-session intention statement.
    pub intention: String,
    /// Post-session reflection note.
    pub reflection: String,
    /// Distraction tags noted during or after the block.
    pub distraction_tags: Vec<String>,
    /// Optional override for the visual garden/cathedral specimen.
    pub garden_species: Option<GardenSpecies>,
}

/// Completed focus session record persisted for history and Focus Garden rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusSessionLog {
    /// Linked task identifier, if the session was started against a task.
    pub task_id: Option<u64>,
    /// Stated intention for the focus block.
    pub intention: String,
    /// Post-session reflection or outcome summary.
    pub reflection: String,
    /// Free-form distraction tags captured during the session.
    pub distraction_tags: Vec<String>,
    /// Planned duration in milliseconds (`0` for open-ended Flowtime blocks).
    pub planned_ms: u64,
    /// Actual elapsed focus duration in milliseconds (including any overtime).
    pub actual_ms: u64,
    /// Overtime elapsed past `planned_ms` in milliseconds (`0` for Flowtime).
    pub overtime_ms: u64,
    /// UTC completion timestamp.
    #[serde(with = "serde_util::instant")]
    pub completed_at: AbsoluteInstant,
    /// Specimen grown in the offline Focus Garden / Cathedral / Mosaic view.
    pub garden_species: GardenSpecies,
}

/// Pure-Rust drift-free Pomodoro, Deep Focus, and Flowtime timer state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FocusTimer {
    preset: FocusPreset,
    mode: FocusMode,
    phase: FocusPhase,
    break_kind: BreakKind,
    anchor: RunningAnchor,
    completed_sessions: u32,
    earned_break: Duration,
}

impl FocusTimer {
    /// Creates a new paused [`FocusTimer`] using `preset`.
    #[must_use]
    pub const fn new(preset: FocusPreset) -> Self {
        Self {
            preset,
            mode: preset.to_mode(),
            phase: FocusPhase::Focus,
            break_kind: BreakKind::Short,
            anchor: RunningAnchor::countdown(preset.focus_duration()),
            completed_sessions: 0,
            earned_break: Duration::ZERO,
        }
    }

    /// Creates a new paused [`FocusTimer`] configured for a custom [`FocusMode`].
    ///
    /// # Errors
    /// Returns [`FocusError`] if `mode` fails validation.
    pub const fn try_with_mode(mode: FocusMode) -> Result<Self, FocusError> {
        if let Err(err) = mode.validate() {
            return Err(err);
        }
        let anchor = match mode {
            FocusMode::Pomodoro { focus, .. } => RunningAnchor::countdown(focus),
            FocusMode::Flowtime { .. } => RunningAnchor::stopwatch(),
        };
        Ok(Self {
            preset: FocusPreset::Pomodoro,
            mode,
            phase: FocusPhase::Focus,
            break_kind: BreakKind::Short,
            anchor,
            completed_sessions: 0,
            earned_break: Duration::ZERO,
        })
    }

    /// Returns the active [`FocusPreset`].
    #[must_use]
    pub const fn preset(&self) -> FocusPreset {
        self.preset
    }

    /// Returns the active [`FocusMode`].
    #[must_use]
    pub const fn mode(&self) -> FocusMode {
        self.mode
    }

    /// Returns the current [`FocusPhase`].
    #[must_use]
    pub const fn phase(&self) -> FocusPhase {
        self.phase
    }

    /// Returns the classification of the active (or most recent) break.
    #[must_use]
    pub const fn break_kind(&self) -> BreakKind {
        self.break_kind
    }

    /// Returns the number of completed focus sessions.
    #[must_use]
    pub const fn completed_sessions(&self) -> u32 {
        self.completed_sessions
    }

    /// Returns whether the timer is currently running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.anchor.is_running()
    }

    /// Returns total elapsed duration in the active phase at `now`.
    #[must_use]
    pub fn elapsed(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.elapsed(now)
    }

    /// Returns remaining countdown duration at `now`, or `None` during open-ended Flowtime focus.
    #[must_use]
    pub fn remaining(&self, now: AbsoluteInstant) -> Option<Duration> {
        self.anchor.remaining(now)
    }

    /// Returns overtime duration past a countdown target at `now`.
    #[must_use]
    pub fn overtime(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.overtime(now)
    }

    /// Computes the proportional earned break duration if a Flowtime focus block were
    /// stopped at `now`.
    ///
    /// In Pomodoro mode, returns the next scheduled break duration (`short_break` or
    /// `long_break`). During a break phase, returns the current break's target duration.
    #[must_use]
    pub fn earned_break_at(&self, now: AbsoluteInstant) -> Duration {
        match (self.phase, self.mode) {
            (FocusPhase::Focus, FocusMode::Flowtime { .. }) => {
                self.mode.earned_break_for(self.anchor.elapsed(now))
            }
            (
                FocusPhase::Focus,
                FocusMode::Pomodoro {
                    short_break,
                    long_break,
                    rounds_before_long,
                    ..
                },
            ) => {
                let next_completed = self.completed_sessions.saturating_add(1);
                let cycle = u32::from(rounds_before_long.max(1));
                if next_completed.is_multiple_of(cycle) {
                    long_break
                } else {
                    short_break
                }
            }
            (FocusPhase::Break, _) => self.anchor.target_duration().unwrap_or(self.earned_break),
        }
    }

    /// Switches to a new `preset` and resets to a paused focus block.
    pub fn select_preset(&mut self, preset: FocusPreset) {
        self.preset = preset;
        self.mode = preset.to_mode();
        self.phase = FocusPhase::Focus;
        self.break_kind = BreakKind::Short;
        self.earned_break = Duration::ZERO;
        self.anchor = RunningAnchor::countdown(preset.focus_duration());
    }

    /// Switches to a custom [`FocusMode`] and resets to a paused focus block.
    ///
    /// # Errors
    /// Returns [`FocusError`] if `mode` fails validation.
    pub fn select_mode(&mut self, mode: FocusMode) -> Result<(), FocusError> {
        mode.validate()?;
        self.mode = mode;
        self.phase = FocusPhase::Focus;
        self.break_kind = BreakKind::Short;
        self.earned_break = Duration::ZERO;
        self.anchor = match mode {
            FocusMode::Pomodoro { focus, .. } => RunningAnchor::countdown(focus),
            FocusMode::Flowtime { .. } => RunningAnchor::stopwatch(),
        };
        Ok(())
    }

    /// Starts or pauses the timer at `now`.
    pub fn toggle(&mut self, now: AbsoluteInstant) {
        if self.anchor.is_running() {
            self.anchor.pause(now);
        } else {
            self.anchor.start(now);
        }
    }

    /// Starts or resumes the timer at `now`.
    pub fn start(&mut self, now: AbsoluteInstant) {
        self.anchor.start(now);
    }

    /// Pauses the timer at `now`.
    pub fn pause(&mut self, now: AbsoluteInstant) {
        self.anchor.pause(now);
    }

    /// Extends the current countdown session by `extra` (no-op during open-ended Flowtime focus).
    pub fn extend(&mut self, extra: Duration) {
        self.anchor.extend(extra);
    }

    /// Resets the current phase timer to its configured duration and pauses.
    pub fn reset(&mut self) {
        self.anchor = match (self.phase, self.mode) {
            (FocusPhase::Focus, FocusMode::Pomodoro { focus, .. }) => {
                RunningAnchor::countdown(focus)
            }
            (FocusPhase::Focus, FocusMode::Flowtime { .. }) => RunningAnchor::stopwatch(),
            (
                FocusPhase::Break,
                FocusMode::Pomodoro {
                    short_break,
                    long_break,
                    ..
                },
            ) => {
                let dur = match self.break_kind {
                    BreakKind::Long => long_break,
                    BreakKind::Short | BreakKind::Earned => short_break,
                };
                RunningAnchor::countdown(dur)
            }
            (FocusPhase::Break, FocusMode::Flowtime { .. }) => {
                RunningAnchor::countdown(self.earned_break)
            }
        };
    }

    /// Completes the current phase and advances to the next phase (paused).
    ///
    /// For running Flowtime sessions, prefer [`Self::finish_phase_at`] or
    /// [`Self::complete_focus_session`] so the live elapsed duration at `now` is captured.
    pub fn advance_phase(&mut self) {
        self.advance_phase_with_elapsed(self.anchor.elapsed(AbsoluteInstant::from_utc_ms(0)));
    }

    /// Completes the current phase at `now` and advances to the next phase (paused).
    ///
    /// In Flowtime focus mode, stops the flow stopwatch at `now`, computes the proportional
    /// earned break (`elapsed / break_divisor`), and configures the break countdown.
    pub fn finish_phase_at(&mut self, now: AbsoluteInstant) {
        let elapsed = self.anchor.elapsed(now);
        self.advance_phase_with_elapsed(elapsed);
    }

    /// Finalizes the active focus session at `now`, produces a [`FocusSessionLog`], and
    /// transitions the timer into its next break phase (paused).
    ///
    /// # Errors
    /// Returns [`FocusError::NotInFocusPhase`] if the timer is currently in [`FocusPhase::Break`].
    pub fn complete_focus_session(
        &mut self,
        now: AbsoluteInstant,
        draft: FocusSessionDraft,
    ) -> Result<FocusSessionLog, FocusError> {
        if self.phase != FocusPhase::Focus {
            return Err(FocusError::NotInFocusPhase);
        }
        let actual = self.anchor.elapsed(now);
        let planned = self.anchor.target_duration().unwrap_or(Duration::ZERO);
        let overtime = self.anchor.overtime(now);
        let garden_species = draft
            .garden_species
            .unwrap_or_else(|| GardenSpecies::for_duration(actual));

        let log = FocusSessionLog {
            task_id: draft.task_id,
            intention: draft.intention,
            reflection: draft.reflection,
            distraction_tags: draft.distraction_tags,
            planned_ms: duration_to_u64_ms(planned),
            actual_ms: duration_to_u64_ms(actual),
            overtime_ms: duration_to_u64_ms(overtime),
            completed_at: now,
            garden_species,
        };

        self.advance_phase_with_elapsed(actual);
        Ok(log)
    }

    /// Returns normalized completion progress in `0.0..=1.0` at `now`.
    #[must_use]
    pub fn progress(&self, now: AbsoluteInstant) -> f32 {
        self.anchor.progress(now)
    }

    /// Returns whether the timer has entered overtime past `00:00` at `now`.
    #[must_use]
    pub fn is_overtime(&self, now: AbsoluteInstant) -> bool {
        !self.anchor.overtime(now).is_zero()
    }

    /// Formats the current readout at `now` as `MM:SS` (or `+MM:SS` in overtime).
    ///
    /// During open-ended Flowtime focus, formats the elapsed time counting upward.
    #[must_use]
    pub fn format_readout(&self, now: AbsoluteInstant) -> String {
        if self.phase == FocusPhase::Focus && matches!(self.mode, FocusMode::Flowtime { .. }) {
            return format_elapsed_mm_ss(self.anchor.elapsed(now));
        }
        let overtime = self.anchor.overtime(now);
        if !overtime.is_zero() {
            return format!("+{}", format_mm_ss(overtime));
        }
        let remaining = self.anchor.remaining(now).unwrap_or(Duration::ZERO);
        format_mm_ss(remaining)
    }

    fn advance_phase_with_elapsed(&mut self, elapsed: Duration) {
        match self.phase {
            FocusPhase::Focus => {
                self.completed_sessions = self.completed_sessions.saturating_add(1);
                self.phase = FocusPhase::Break;
                match self.mode {
                    FocusMode::Pomodoro {
                        short_break,
                        long_break,
                        rounds_before_long,
                        ..
                    } => {
                        let cycle = u32::from(rounds_before_long.max(1));
                        let (kind, dur) = if self.completed_sessions.is_multiple_of(cycle) {
                            (BreakKind::Long, long_break)
                        } else {
                            (BreakKind::Short, short_break)
                        };
                        self.break_kind = kind;
                        self.earned_break = dur;
                        self.anchor = RunningAnchor::countdown(dur);
                    }
                    FocusMode::Flowtime { .. } => {
                        let earned = self.mode.earned_break_for(elapsed);
                        self.break_kind = BreakKind::Earned;
                        self.earned_break = earned;
                        self.anchor = RunningAnchor::countdown(earned);
                    }
                }
            }
            FocusPhase::Break => {
                self.phase = FocusPhase::Focus;
                self.earned_break = Duration::ZERO;
                self.anchor = match self.mode {
                    FocusMode::Pomodoro { focus, .. } => RunningAnchor::countdown(focus),
                    FocusMode::Flowtime { .. } => RunningAnchor::stopwatch(),
                };
            }
        }
    }
}

impl Default for FocusTimer {
    fn default() -> Self {
        Self::new(FocusPreset::Pomodoro)
    }
}

/// Formats `duration` as `MM:SS` (rounding partial seconds up for countdown legibility).
#[must_use]
pub fn format_mm_ss(duration: Duration) -> String {
    let whole_secs = duration.as_secs() + u64::from(duration.subsec_millis() > 0);
    let minutes = whole_secs / 60;
    let seconds = whole_secs % 60;
    format!("{minutes:02}:{seconds:02}")
}

fn format_elapsed_mm_ss(duration: Duration) -> String {
    let whole_secs = duration.as_secs();
    let minutes = whole_secs / 60;
    let seconds = whole_secs % 60;
    format!("{minutes:02}:{seconds:02}")
}

fn duration_to_u64_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_timer_transitions_and_formats_overtime() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut timer = FocusTimer::new(FocusPreset::Pomodoro);
        assert_eq!(timer.format_readout(t0), "25:00");
        assert!(!timer.is_running());

        timer.toggle(t0);
        assert!(timer.is_running());

        let t1 = t0.saturating_add(Duration::from_secs(60 * 5 + 30));
        assert_eq!(timer.format_readout(t1), "19:30");

        let t2 = t0.saturating_add(Duration::from_secs(26 * 60 + 5));
        assert!(timer.is_overtime(t2));
        assert_eq!(timer.format_readout(t2), "+01:05");

        timer.advance_phase();
        assert_eq!(timer.completed_sessions(), 1);
        assert_eq!(timer.phase(), FocusPhase::Break);
        assert_eq!(timer.break_kind(), BreakKind::Short);
        assert_eq!(timer.format_readout(t2), "05:00");
    }

    #[test]
    fn pomodoro_triggers_long_break_after_configured_rounds() {
        let mode = FocusMode::Pomodoro {
            focus: Duration::from_secs(25 * 60),
            short_break: Duration::from_secs(5 * 60),
            long_break: Duration::from_secs(15 * 60),
            rounds_before_long: 3,
        };
        let mut timer = FocusTimer::try_with_mode(mode).unwrap();
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);

        for round in 1..=3 {
            assert_eq!(timer.phase(), FocusPhase::Focus);
            timer.advance_phase();
            assert_eq!(timer.phase(), FocusPhase::Break);
            assert_eq!(timer.completed_sessions(), round);
            if round == 3 {
                assert_eq!(timer.break_kind(), BreakKind::Long);
                assert_eq!(timer.format_readout(t0), "15:00");
            } else {
                assert_eq!(timer.break_kind(), BreakKind::Short);
                assert_eq!(timer.format_readout(t0), "05:00");
            }
            timer.advance_phase();
        }
    }

    #[test]
    fn flowtime_counts_up_and_earns_proportional_break() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut timer = FocusTimer::try_with_mode(FocusMode::Flowtime { break_divisor: 5 })
            .expect("valid flowtime mode");

        assert_eq!(timer.format_readout(t0), "00:00");
        assert_eq!(timer.remaining(t0), None);

        timer.start(t0);
        let t1 = t0.saturating_add(Duration::from_secs(50 * 60));
        assert_eq!(timer.format_readout(t1), "50:00");
        assert_eq!(timer.earned_break_at(t1), Duration::from_secs(10 * 60));

        let log = timer
            .complete_focus_session(
                t1,
                FocusSessionDraft {
                    task_id: Some(42),
                    intention: "Draft architecture RFC".into(),
                    reflection: "Flowed smoothly after warm-up".into(),
                    distraction_tags: vec!["chat".into()],
                    garden_species: None,
                },
            )
            .unwrap();

        assert_eq!(log.task_id, Some(42));
        assert_eq!(log.planned_ms, 0);
        assert_eq!(log.actual_ms, 50 * 60 * 1_000);
        assert_eq!(log.overtime_ms, 0);
        assert_eq!(log.completed_at, t1);
        assert_eq!(log.garden_species, GardenSpecies::CathedralArch);

        assert_eq!(timer.phase(), FocusPhase::Break);
        assert_eq!(timer.break_kind(), BreakKind::Earned);
        assert_eq!(timer.format_readout(t1), "10:00");
        assert_eq!(timer.completed_sessions(), 1);

        // Returning to Focus resets back to open-ended Flowtime count-up.
        timer.finish_phase_at(t1);
        assert_eq!(timer.phase(), FocusPhase::Focus);
        assert_eq!(timer.format_readout(t1), "00:00");
    }

    #[test]
    fn focus_mode_validation_rejects_invalid_configs() {
        assert_eq!(
            FocusTimer::try_with_mode(FocusMode::Flowtime { break_divisor: 0 }),
            Err(FocusError::ZeroBreakDivisor)
        );
        assert_eq!(
            FocusTimer::try_with_mode(FocusMode::Pomodoro {
                focus: Duration::ZERO,
                short_break: Duration::from_secs(60),
                long_break: Duration::from_secs(300),
                rounds_before_long: 4,
            }),
            Err(FocusError::ZeroFocusDuration)
        );
        assert_eq!(
            FocusTimer::try_with_mode(FocusMode::Pomodoro {
                focus: Duration::from_secs(60),
                short_break: Duration::from_secs(60),
                long_break: Duration::from_secs(300),
                rounds_before_long: 0,
            }),
            Err(FocusError::ZeroRoundsBeforeLong)
        );
    }

    #[test]
    fn focus_session_log_captures_overtime_and_roundtrips_json() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut timer = FocusTimer::new(FocusPreset::MicroStart);
        timer.start(t0);
        let t_done = t0.saturating_add(Duration::from_secs(17 * 60));

        let log = timer
            .complete_focus_session(
                t_done,
                FocusSessionDraft {
                    task_id: None,
                    intention: "Triage inbox".into(),
                    reflection: "Cleared everything".into(),
                    distraction_tags: vec![],
                    garden_species: None,
                },
            )
            .unwrap();

        assert_eq!(log.planned_ms, 15 * 60 * 1_000);
        assert_eq!(log.actual_ms, 17 * 60 * 1_000);
        assert_eq!(log.overtime_ms, 2 * 60 * 1_000);
        assert_eq!(log.garden_species, GardenSpecies::OliveTree);

        let json = serde_json::to_string(&log).unwrap();
        let parsed: FocusSessionLog = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, log);

        // Cannot complete another focus session while already in break.
        assert_eq!(
            timer.complete_focus_session(t_done, FocusSessionDraft::default()),
            Err(FocusError::NotInFocusPhase)
        );
    }
}
