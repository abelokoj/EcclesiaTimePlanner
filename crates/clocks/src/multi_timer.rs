//! Unlimited concurrent named countdown timers and reusable preset library.

use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::focus::format_mm_ss;

/// Opaque unique identifier for a [`NamedTimer`] inside a [`MultiTimerBoard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(transparent)]
pub struct TimerId(u64);

impl TimerId {
    /// Creates a [`TimerId`] from its raw numeric value.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw numeric identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Semantic color swatch tag assigned to a countdown timer card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TimerColor {
    /// Warm clay / terracotta accent.
    #[default]
    Terracotta,
    /// Golden ochre / brass accent.
    Ochre,
    /// Muted botanical sage accent.
    Sage,
    /// Deep horology cobalt accent.
    Cobalt,
    /// Rich plum / burgundy accent.
    Plum,
    /// Neutral warm slate accent.
    Slate,
}

/// Quick-extension increments offered on multi-timer cards (`+1m`, `+5m`, `+10m`, or custom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TimerExtendStep {
    /// Extend countdown by 1 minute.
    OneMinute,
    /// Extend countdown by 5 minutes.
    FiveMinutes,
    /// Extend countdown by 10 minutes.
    TenMinutes,
    /// Extend countdown by an arbitrary duration.
    Custom(Duration),
}

impl TimerExtendStep {
    /// Returns the concrete [`Duration`] represented by this extension step.
    #[must_use]
    pub const fn duration(self) -> Duration {
        match self {
            Self::OneMinute => Duration::from_secs(60),
            Self::FiveMinutes => Duration::from_secs(5 * 60),
            Self::TenMinutes => Duration::from_secs(10 * 60),
            Self::Custom(d) => d,
        }
    }
}

/// Validation and lookup errors for [`MultiTimerBoard`] and [`TimerPresetLibrary`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TimerError {
    /// Timer or preset label was empty or whitespace-only.
    #[error("timer label must not be empty")]
    EmptyLabel,
    /// Countdown duration was zero.
    #[error("timer duration must be greater than zero")]
    ZeroDuration,
    /// No timer with the requested identifier exists on the board.
    #[error("timer {0:?} not found")]
    NotFound(TimerId),
}

/// A single drift-free named countdown timer backed by [`RunningAnchor`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedTimer {
    id: TimerId,
    label: String,
    color: TimerColor,
    anchor: RunningAnchor,
    ring_acknowledged: bool,
}

impl NamedTimer {
    /// Returns this timer's unique [`TimerId`].
    #[must_use]
    pub const fn id(&self) -> TimerId {
        self.id
    }

    /// Returns this timer's display label.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Updates this timer's display label.
    ///
    /// # Errors
    /// Returns [`TimerError::EmptyLabel`] if `label` is blank.
    pub fn set_label(&mut self, label: impl Into<String>) -> Result<(), TimerError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(TimerError::EmptyLabel);
        }
        self.label = label;
        Ok(())
    }

    /// Returns this timer's color swatch tag.
    #[must_use]
    pub const fn color(&self) -> TimerColor {
        self.color
    }

    /// Updates this timer's color swatch tag.
    pub fn set_color(&mut self, color: TimerColor) {
        self.color = color;
    }

    /// Returns the configured countdown target duration.
    #[must_use]
    pub const fn target_duration(&self) -> Duration {
        match self.anchor.target_duration() {
            Some(d) => d,
            None => Duration::ZERO,
        }
    }

    /// Returns whether this timer is actively running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.anchor.is_running()
    }

    /// Starts or resumes this timer at `now`.
    pub fn start(&mut self, now: AbsoluteInstant) {
        self.anchor.start(now);
    }

    /// Pauses this timer at `now`.
    pub fn pause(&mut self, now: AbsoluteInstant) {
        self.anchor.pause(now);
    }

    /// Starts if paused, or pauses if running, at `now`.
    pub fn toggle(&mut self, now: AbsoluteInstant) {
        if self.anchor.is_running() {
            self.anchor.pause(now);
        } else {
            self.anchor.start(now);
        }
    }

    /// Resets accumulated time back to zero, pauses the timer, and clears any ringing state.
    pub fn reset(&mut self) {
        self.anchor.reset();
        self.ring_acknowledged = false;
    }

    /// Extends the countdown target by `extra`.
    ///
    /// Clears any prior ring acknowledgement so the timer rings again when the extended
    /// target finishes.
    pub fn extend(&mut self, extra: Duration) {
        if !extra.is_zero() {
            self.anchor.extend(extra);
            self.ring_acknowledged = false;
        }
    }

    /// Acknowledges a completed/ringing timer to silence active ringing without resetting
    /// elapsed or overtime counters.
    pub fn acknowledge_ring(&mut self) {
        self.ring_acknowledged = true;
    }

    /// Returns total elapsed duration at `now`.
    #[must_use]
    pub fn elapsed(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.elapsed(now)
    }

    /// Returns remaining countdown duration at `now`.
    #[must_use]
    pub fn remaining(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.remaining(now).unwrap_or(Duration::ZERO)
    }

    /// Returns overtime elapsed past the countdown target at `now`.
    #[must_use]
    pub fn overtime(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.overtime(now)
    }

    /// Returns normalized completion progress in `0.0..=1.0` at `now`.
    #[must_use]
    pub fn progress(&self, now: AbsoluteInstant) -> f32 {
        self.anchor.progress(now)
    }

    /// Returns whether this timer has reached zero and is actively ringing at `now`.
    #[must_use]
    pub fn is_ringing(&self, now: AbsoluteInstant) -> bool {
        if self.ring_acknowledged {
            return false;
        }
        let target = self.target_duration();
        !target.is_zero() && self.anchor.elapsed(now) >= target
    }

    /// Formats the countdown readout at `now` as `MM:SS` (or `+MM:SS` once in overtime).
    #[must_use]
    pub fn format_readout(&self, now: AbsoluteInstant) -> String {
        let overtime = self.overtime(now);
        if !overtime.is_zero() {
            return format!("+{}", format_mm_ss(overtime));
        }
        format_mm_ss(self.remaining(now))
    }
}

/// Built-in and custom preset categories for [`TimerPresetLibrary`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TimerPresetKind {
    /// Tea steep timer (3 minutes).
    Tea,
    /// Soft-boiled egg timer (6 minutes).
    SoftEgg,
    /// Laundry cycle timer (45 minutes).
    Laundry,
    /// Restorative power nap timer (20 minutes).
    PowerNap,
    /// User-defined custom timer preset.
    Custom,
}

/// Reusable countdown template stored in a [`TimerPresetLibrary`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimerPreset {
    /// Preset category.
    pub kind: TimerPresetKind,
    /// Display label applied when spawned onto a [`MultiTimerBoard`].
    pub label: String,
    /// Countdown target duration.
    pub duration: Duration,
    /// Visual color swatch tag.
    pub color: TimerColor,
}

/// Curated library of built-in and user-defined countdown timer presets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerPresetLibrary {
    presets: Vec<TimerPreset>,
}

impl TimerPresetLibrary {
    /// Creates the library populated with the built-in presets:
    /// Tea (3m), Soft Egg (6m), Laundry (45m), and Power Nap (20m).
    #[must_use]
    pub fn built_in() -> Self {
        Self {
            presets: vec![
                TimerPreset {
                    kind: TimerPresetKind::Tea,
                    label: "Tea".to_owned(),
                    duration: Duration::from_secs(3 * 60),
                    color: TimerColor::Sage,
                },
                TimerPreset {
                    kind: TimerPresetKind::SoftEgg,
                    label: "Soft Egg".to_owned(),
                    duration: Duration::from_secs(6 * 60),
                    color: TimerColor::Ochre,
                },
                TimerPreset {
                    kind: TimerPresetKind::Laundry,
                    label: "Laundry".to_owned(),
                    duration: Duration::from_secs(45 * 60),
                    color: TimerColor::Cobalt,
                },
                TimerPreset {
                    kind: TimerPresetKind::PowerNap,
                    label: "Power Nap".to_owned(),
                    duration: Duration::from_secs(20 * 60),
                    color: TimerColor::Plum,
                },
            ],
        }
    }

    /// Returns all presets in display order.
    #[must_use]
    pub fn presets(&self) -> &[TimerPreset] {
        &self.presets
    }

    /// Finds the first preset matching `kind`.
    #[must_use]
    pub fn find_by_kind(&self, kind: TimerPresetKind) -> Option<&TimerPreset> {
        self.presets.iter().find(|p| p.kind == kind)
    }

    /// Adds a custom user preset to the library.
    ///
    /// # Errors
    /// Returns [`TimerError::EmptyLabel`] or [`TimerError::ZeroDuration`] on invalid inputs.
    pub fn add_custom(
        &mut self,
        label: impl Into<String>,
        duration: Duration,
        color: TimerColor,
    ) -> Result<&TimerPreset, TimerError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(TimerError::EmptyLabel);
        }
        if duration.is_zero() {
            return Err(TimerError::ZeroDuration);
        }
        self.presets.push(TimerPreset {
            kind: TimerPresetKind::Custom,
            label,
            duration,
            color,
        });
        Ok(self
            .presets
            .last()
            .expect("preset was just pushed onto non-empty Vec"))
    }
}

impl Default for TimerPresetLibrary {
    fn default() -> Self {
        Self::built_in()
    }
}

/// Multi-timer grid coordinating unlimited concurrent named countdown timers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MultiTimerBoard {
    next_id: u64,
    timers: Vec<NamedTimer>,
}

impl MultiTimerBoard {
    /// Creates an empty [`MultiTimerBoard`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_id: 1,
            timers: Vec::new(),
        }
    }

    /// Returns the number of timers currently on the board.
    #[must_use]
    pub fn len(&self) -> usize {
        self.timers.len()
    }

    /// Returns whether the board contains zero timers.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.timers.is_empty()
    }

    /// Returns all timers in insertion order.
    #[must_use]
    pub fn timers(&self) -> &[NamedTimer] {
        &self.timers
    }

    /// Looks up a timer by `id`.
    #[must_use]
    pub fn get(&self, id: TimerId) -> Option<&NamedTimer> {
        self.timers.iter().find(|t| t.id == id)
    }

    /// Looks up a mutable reference to a timer by `id`.
    #[must_use]
    pub fn get_mut(&mut self, id: TimerId) -> Option<&mut NamedTimer> {
        self.timers.iter_mut().find(|t| t.id == id)
    }

    /// Adds a new paused countdown timer to the board and returns its [`TimerId`].
    ///
    /// # Errors
    /// Returns [`TimerError::EmptyLabel`] or [`TimerError::ZeroDuration`] on invalid inputs.
    pub fn add_timer(
        &mut self,
        label: impl Into<String>,
        duration: Duration,
        color: TimerColor,
    ) -> Result<TimerId, TimerError> {
        let label = label.into();
        if label.trim().is_empty() {
            return Err(TimerError::EmptyLabel);
        }
        if duration.is_zero() {
            return Err(TimerError::ZeroDuration);
        }
        let id = TimerId::new(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        self.timers.push(NamedTimer {
            id,
            label,
            color,
            anchor: RunningAnchor::countdown(duration),
            ring_acknowledged: false,
        });
        Ok(id)
    }

    /// Spawns a new paused timer from a [`TimerPreset`].
    ///
    /// # Errors
    /// Returns [`TimerError`] if the preset has an invalid label or zero duration.
    pub fn add_from_preset(&mut self, preset: &TimerPreset) -> Result<TimerId, TimerError> {
        self.add_timer(preset.label.clone(), preset.duration, preset.color)
    }

    /// Starts or resumes the timer identified by `id` at `now`.
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn start(&mut self, id: TimerId, now: AbsoluteInstant) -> Result<(), TimerError> {
        self.get_mut(id).ok_or(TimerError::NotFound(id))?.start(now);
        Ok(())
    }

    /// Pauses the timer identified by `id` at `now`.
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn pause(&mut self, id: TimerId, now: AbsoluteInstant) -> Result<(), TimerError> {
        self.get_mut(id).ok_or(TimerError::NotFound(id))?.pause(now);
        Ok(())
    }

    /// Toggles the running state of the timer identified by `id` at `now`.
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn toggle(&mut self, id: TimerId, now: AbsoluteInstant) -> Result<(), TimerError> {
        self.get_mut(id)
            .ok_or(TimerError::NotFound(id))?
            .toggle(now);
        Ok(())
    }

    /// Resets the timer identified by `id` back to its full duration and pauses it.
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn reset(&mut self, id: TimerId) -> Result<(), TimerError> {
        self.get_mut(id).ok_or(TimerError::NotFound(id))?.reset();
        Ok(())
    }

    /// Extends the target duration of the timer identified by `id` by `extra`.
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn extend(&mut self, id: TimerId, extra: Duration) -> Result<(), TimerError> {
        self.get_mut(id)
            .ok_or(TimerError::NotFound(id))?
            .extend(extra);
        Ok(())
    }

    /// Extends the target duration of the timer identified by `id` using a [`TimerExtendStep`].
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn extend_by_step(&mut self, id: TimerId, step: TimerExtendStep) -> Result<(), TimerError> {
        self.extend(id, step.duration())
    }

    /// Acknowledges ringing for the timer identified by `id`.
    ///
    /// # Errors
    /// Returns [`TimerError::NotFound`] if `id` does not exist.
    pub fn acknowledge_ring(&mut self, id: TimerId) -> Result<(), TimerError> {
        self.get_mut(id)
            .ok_or(TimerError::NotFound(id))?
            .acknowledge_ring();
        Ok(())
    }

    /// Removes and returns the timer identified by `id`, if present.
    pub fn remove(&mut self, id: TimerId) -> Option<NamedTimer> {
        let pos = self.timers.iter().position(|t| t.id == id)?;
        Some(self.timers.remove(pos))
    }

    /// Pauses every running timer on the board at `now`.
    pub fn pause_all(&mut self, now: AbsoluteInstant) {
        for timer in &mut self.timers {
            timer.pause(now);
        }
    }

    /// Returns the IDs of all timers currently ringing at `now`.
    #[must_use]
    pub fn ringing_timers(&self, now: AbsoluteInstant) -> Vec<TimerId> {
        self.timers
            .iter()
            .filter(|t| t.is_ringing(now))
            .map(NamedTimer::id)
            .collect()
    }

    /// Returns whether at least one timer on the board is actively ringing at `now`.
    #[must_use]
    pub fn any_ringing(&self, now: AbsoluteInstant) -> bool {
        self.timers.iter().any(|t| t.is_ringing(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_timers_run_extend_ring_and_remove() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let library = TimerPresetLibrary::built_in();
        let tea = library.find_by_kind(TimerPresetKind::Tea).unwrap();
        let egg = library.find_by_kind(TimerPresetKind::SoftEgg).unwrap();

        let mut board = MultiTimerBoard::new();
        let tea_id = board.add_from_preset(tea).unwrap();
        let egg_id = board.add_from_preset(egg).unwrap();
        assert_eq!(board.len(), 2);

        board.start(tea_id, t0).unwrap();
        board.start(egg_id, t0).unwrap();

        // After 3m10s, tea is ringing (+00:10), soft egg still has 02:50 remaining.
        let t1 = t0.saturating_add(Duration::from_secs(3 * 60 + 10));
        assert_eq!(board.ringing_timers(t1), vec![tea_id]);
        assert!(board.any_ringing(t1));
        assert_eq!(board.get(tea_id).unwrap().format_readout(t1), "+00:10");
        assert_eq!(board.get(egg_id).unwrap().format_readout(t1), "02:50");

        // Extending tea by +1m clears ringing immediately because remaining becomes 50s.
        board
            .extend_by_step(tea_id, TimerExtendStep::OneMinute)
            .unwrap();
        assert!(!board.any_ringing(t1));
        assert_eq!(board.get(tea_id).unwrap().format_readout(t1), "00:50");

        // At 6m00s, both tea (4m target) and egg (6m target) are ringing.
        let t2 = t0.saturating_add(Duration::from_secs(6 * 60));
        assert_eq!(board.ringing_timers(t2), vec![tea_id, egg_id]);

        // Acknowledge tea and reset egg.
        board.acknowledge_ring(tea_id).unwrap();
        board.reset(egg_id).unwrap();
        assert!(!board.any_ringing(t2));
        assert_eq!(board.get(egg_id).unwrap().format_readout(t2), "06:00");

        // Remove tea.
        let removed = board.remove(tea_id).unwrap();
        assert_eq!(removed.label(), "Tea");
        assert_eq!(board.len(), 1);
    }

    #[test]
    fn preset_library_contains_builtin_and_custom_presets() {
        let mut library = TimerPresetLibrary::built_in();
        assert_eq!(library.presets().len(), 4);
        assert_eq!(
            library
                .find_by_kind(TimerPresetKind::Laundry)
                .unwrap()
                .duration,
            Duration::from_secs(45 * 60)
        );
        assert_eq!(
            library
                .find_by_kind(TimerPresetKind::PowerNap)
                .unwrap()
                .duration,
            Duration::from_secs(20 * 60)
        );

        let custom = library
            .add_custom(
                "Sourdough Fold",
                Duration::from_secs(30 * 60),
                TimerColor::Terracotta,
            )
            .unwrap();
        assert_eq!(custom.kind, TimerPresetKind::Custom);
        assert_eq!(library.presets().len(), 5);
        assert_eq!(
            library.add_custom("   ", Duration::from_secs(60), TimerColor::Slate),
            Err(TimerError::EmptyLabel)
        );
        assert_eq!(
            library.add_custom("Bad", Duration::ZERO, TimerColor::Slate),
            Err(TimerError::ZeroDuration)
        );
    }
}
