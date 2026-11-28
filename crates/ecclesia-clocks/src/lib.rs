//! Pure-Rust clock, Pomodoro, multi-timer, routine, stopwatch, and alarm models.
//!
//! Contains zero UI or OS types so every state machine is deterministically
//! testable under simulated clocks.

use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};

/// Built-in focus cadence presets for [`FocusTimer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
}

/// Active phase of a [`FocusTimer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusPhase {
    /// Focused work block.
    Focus,
    /// Restorative break block.
    Break,
}

/// Pure-Rust drift-free Pomodoro / Deep Focus timer state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FocusTimer {
    preset: FocusPreset,
    phase: FocusPhase,
    anchor: RunningAnchor,
    completed_sessions: u32,
}

impl FocusTimer {
    /// Creates a new paused [`FocusTimer`] using `preset`.
    #[must_use]
    pub const fn new(preset: FocusPreset) -> Self {
        Self {
            preset,
            phase: FocusPhase::Focus,
            anchor: RunningAnchor::countdown(preset.focus_duration()),
            completed_sessions: 0,
        }
    }

    /// Returns the active [`FocusPreset`].
    #[must_use]
    pub const fn preset(&self) -> FocusPreset {
        self.preset
    }

    /// Returns the current [`FocusPhase`].
    #[must_use]
    pub const fn phase(&self) -> FocusPhase {
        self.phase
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

    /// Switches to a new `preset` and resets to a paused focus block.
    pub fn select_preset(&mut self, preset: FocusPreset) {
        self.preset = preset;
        self.phase = FocusPhase::Focus;
        self.anchor = RunningAnchor::countdown(preset.focus_duration());
    }

    /// Starts or pauses the timer at `now`.
    pub fn toggle(&mut self, now: AbsoluteInstant) {
        if self.anchor.is_running() {
            self.anchor.pause(now);
        } else {
            self.anchor.start(now);
        }
    }

    /// Extends the current session by `extra`.
    pub fn extend(&mut self, extra: Duration) {
        self.anchor.extend(extra);
    }

    /// Resets the current phase timer to its preset duration and pauses.
    pub fn reset(&mut self) {
        let duration = match self.phase {
            FocusPhase::Focus => self.preset.focus_duration(),
            FocusPhase::Break => self.preset.break_duration(),
        };
        self.anchor = RunningAnchor::countdown(duration);
    }

    /// Completes the current phase and advances to the next phase (paused).
    pub fn advance_phase(&mut self) {
        match self.phase {
            FocusPhase::Focus => {
                self.completed_sessions = self.completed_sessions.saturating_add(1);
                self.phase = FocusPhase::Break;
                self.anchor = RunningAnchor::countdown(self.preset.break_duration());
            }
            FocusPhase::Break => {
                self.phase = FocusPhase::Focus;
                self.anchor = RunningAnchor::countdown(self.preset.focus_duration());
            }
        }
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
    #[must_use]
    pub fn format_readout(&self, now: AbsoluteInstant) -> String {
        let overtime = self.anchor.overtime(now);
        if !overtime.is_zero() {
            return format!("+{}", format_mm_ss(overtime));
        }
        let remaining = self.anchor.remaining(now).unwrap_or(Duration::ZERO);
        format_mm_ss(remaining)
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
        assert_eq!(timer.format_readout(t2), "05:00");
    }
}
