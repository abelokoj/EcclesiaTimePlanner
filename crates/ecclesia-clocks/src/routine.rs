//! Chained routine and loopable HIIT / Tabata interval runner.
//!
//! Supports ordered [`RoutineStep`]s, repeatable [`StepGroup`] loops, automatic
//! and manual step transitions, live projected finish timestamps, and drift-free
//! multi-step catch-up across OS sleep.

use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Transition policy when a [`RoutineStep`] reaches `00:00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AdvanceMode {
    /// Immediately advance into the next step with zero drift carryover.
    Auto,
    /// Hold at `00:00` and emit [`RoutineEvent::AwaitingManualAdvance`] until confirmed.
    Manual,
}

/// Audio/haptic cue kind emitted when a step begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CueKind {
    /// Warm acoustic chime (default for calm routines).
    #[default]
    Chime,
    /// Crisp bell tone (e.g., meditation or prayer transitions).
    Bell,
    /// High-energy interval whistle (e.g., HIIT work/rest cues).
    Whistle,
    /// Spoken step announcement.
    VoicePrompt,
    /// Visual-only transition with no audio cue.
    Silent,
}

/// Errors produced when validating or expanding a [`RoutineChain`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RoutineError {
    /// Routine expanded to zero executable steps.
    #[error("routine must contain at least one step")]
    EmptyRoutine,
    /// A step had an empty or whitespace-only label.
    #[error("routine step label must not be empty")]
    EmptyStepLabel,
    /// A step had a zero duration.
    #[error("routine step '{0}' must have a non-zero duration")]
    ZeroStepDuration(String),
    /// A [`StepGroup`] had a repeat count of zero.
    #[error("step group '{0}' must repeat at least once")]
    ZeroRepeatCount(String),
    /// A [`StepGroup`] contained zero steps.
    #[error("step group '{0}' must contain at least one step")]
    EmptyGroup(String),
}

/// A single step in a routine or interval block.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoutineStep {
    /// Display name of the step (e.g., `"Warm-up"`, `"Work"`, `"Rest"`).
    pub label: String,
    /// Planned step duration.
    pub duration: Duration,
    /// Whether the step auto-advances or waits for user confirmation.
    pub advance_mode: AdvanceMode,
    /// Cue triggered when this step starts.
    pub cue_kind: CueKind,
}

impl RoutineStep {
    /// Creates a new [`RoutineStep`].
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        duration: Duration,
        advance_mode: AdvanceMode,
        cue_kind: CueKind,
    ) -> Self {
        Self {
            label: label.into(),
            duration,
            advance_mode,
            cue_kind,
        }
    }
}

/// A repeatable sequence of [`RoutineStep`]s (e.g., `[Work 40s / Rest 20s] x 8`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StepGroup {
    /// Group display name (e.g., `"HIIT Rounds"`).
    pub label: String,
    /// Ordered steps executed in each round.
    pub steps: Vec<RoutineStep>,
    /// Number of times to repeat `steps` (must be `>= 1`).
    pub repeat_count: u32,
}

impl StepGroup {
    /// Creates a repeatable [`StepGroup`].
    #[must_use]
    pub fn new(label: impl Into<String>, steps: Vec<RoutineStep>, repeat_count: u32) -> Self {
        Self {
            label: label.into(),
            steps,
            repeat_count,
        }
    }
}

/// An element inside a [`RoutineChain`]: either a standalone step or a loopable group.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoutineItem {
    /// A single step executed once.
    Single(RoutineStep),
    /// A repeatable group of steps.
    Group(StepGroup),
}

/// A flattened executable step produced by [`RoutineChain::expand`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExpandedStep {
    /// Step display name.
    pub label: String,
    /// Planned step duration.
    pub duration: Duration,
    /// Transition policy when the step reaches zero.
    pub advance_mode: AdvanceMode,
    /// Cue emitted when this step starts.
    pub cue_kind: CueKind,
    /// Parent group name if expanded from a [`StepGroup`].
    pub group_label: Option<String>,
    /// 1-based round index if expanded from a [`StepGroup`].
    pub round_index: Option<u32>,
    /// Total repeat count if expanded from a [`StepGroup`].
    pub round_total: Option<u32>,
}

/// Definition of a chained routine or HIIT/Tabata interval workout.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoutineChain {
    /// Routine display title.
    pub name: String,
    /// Optional linked habit identifier credited upon routine completion.
    pub linked_habit_id: Option<u64>,
    /// Ordered single steps and loopable groups.
    pub items: Vec<RoutineItem>,
}

impl RoutineChain {
    /// Creates a new empty [`RoutineChain`] with `name`.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            linked_habit_id: None,
            items: Vec::new(),
        }
    }

    /// Associates a habit identifier that will be emitted in [`RoutineEvent::Completed`].
    #[must_use]
    pub const fn with_linked_habit(mut self, habit_id: u64) -> Self {
        self.linked_habit_id = Some(habit_id);
        self
    }

    /// Appends a standalone [`RoutineStep`].
    #[must_use]
    pub fn with_step(mut self, step: RoutineStep) -> Self {
        self.items.push(RoutineItem::Single(step));
        self
    }

    /// Appends a loopable [`StepGroup`].
    #[must_use]
    pub fn with_group(mut self, group: StepGroup) -> Self {
        self.items.push(RoutineItem::Group(group));
        self
    }

    /// Appends a standalone [`RoutineStep`] in place.
    pub fn push_step(&mut self, step: RoutineStep) {
        self.items.push(RoutineItem::Single(step));
    }

    /// Appends a loopable [`StepGroup`] in place.
    pub fn push_group(&mut self, group: StepGroup) {
        self.items.push(RoutineItem::Group(group));
    }

    /// Builds a classic HIIT / Tabata chain:
    /// `Warmup -> [Work / Rest] x rounds -> Cooldown`.
    #[must_use]
    pub fn hiit(
        name: impl Into<String>,
        warmup: Duration,
        work: Duration,
        rest: Duration,
        rounds: u32,
        cooldown: Duration,
    ) -> Self {
        let mut chain = Self::new(name);
        if !warmup.is_zero() {
            chain.push_step(RoutineStep::new(
                "Warm-up",
                warmup,
                AdvanceMode::Auto,
                CueKind::Chime,
            ));
        }
        chain.push_group(StepGroup::new(
            "Intervals",
            vec![
                RoutineStep::new("Work", work, AdvanceMode::Auto, CueKind::Whistle),
                RoutineStep::new("Rest", rest, AdvanceMode::Auto, CueKind::Bell),
            ],
            rounds,
        ));
        if !cooldown.is_zero() {
            chain.push_step(RoutineStep::new(
                "Cool-down",
                cooldown,
                AdvanceMode::Auto,
                CueKind::Chime,
            ));
        }
        chain
    }

    /// Validates and expands all single steps and loopable groups into a flat execution plan.
    ///
    /// # Errors
    /// Returns [`RoutineError`] if the chain is empty, any group has `repeat_count == 0` or
    /// no steps, or any step has a blank label or zero duration.
    pub fn expand(&self) -> Result<Vec<ExpandedStep>, RoutineError> {
        let mut expanded = Vec::new();
        for item in &self.items {
            match item {
                RoutineItem::Single(step) => {
                    validate_step(step)?;
                    expanded.push(ExpandedStep {
                        label: step.label.clone(),
                        duration: step.duration,
                        advance_mode: step.advance_mode,
                        cue_kind: step.cue_kind,
                        group_label: None,
                        round_index: None,
                        round_total: None,
                    });
                }
                RoutineItem::Group(group) => {
                    if group.repeat_count == 0 {
                        return Err(RoutineError::ZeroRepeatCount(group.label.clone()));
                    }
                    if group.steps.is_empty() {
                        return Err(RoutineError::EmptyGroup(group.label.clone()));
                    }
                    for step in &group.steps {
                        validate_step(step)?;
                    }
                    for round in 1..=group.repeat_count {
                        for step in &group.steps {
                            expanded.push(ExpandedStep {
                                label: step.label.clone(),
                                duration: step.duration,
                                advance_mode: step.advance_mode,
                                cue_kind: step.cue_kind,
                                group_label: Some(group.label.clone()),
                                round_index: Some(round),
                                round_total: Some(group.repeat_count),
                            });
                        }
                    }
                }
            }
        }
        if expanded.is_empty() {
            return Err(RoutineError::EmptyRoutine);
        }
        Ok(expanded)
    }

    /// Computes the total planned duration of the expanded chain.
    ///
    /// # Errors
    /// Returns [`RoutineError`] if the chain is invalid.
    pub fn total_duration(&self) -> Result<Duration, RoutineError> {
        let steps = self.expand()?;
        Ok(steps.iter().fold(Duration::ZERO, |acc, step| {
            acc.saturating_add(step.duration)
        }))
    }
}

fn validate_step(step: &RoutineStep) -> Result<(), RoutineError> {
    if step.label.trim().is_empty() {
        return Err(RoutineError::EmptyStepLabel);
    }
    if step.duration.is_zero() {
        return Err(RoutineError::ZeroStepDuration(step.label.clone()));
    }
    Ok(())
}

/// Lifecycle state of a [`RoutineRunner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoutineStatus {
    /// Initialized at step 0, not yet started.
    NotStarted,
    /// Actively executing the current step.
    Running,
    /// Paused mid-step.
    Paused,
    /// Current [`AdvanceMode::Manual`] step reached `00:00` and awaits user confirmation.
    AwaitingManualAdvance,
    /// Every step has finished or been skipped.
    Completed,
}

/// Events emitted by [`RoutineRunner`] transitions.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum RoutineEvent {
    /// Execution entered a step and should play its cue.
    StepStarted {
        /// Zero-based index into the expanded step list.
        step_index: usize,
        /// Display name of the started step.
        label: String,
        /// Audio/haptic cue kind for the step.
        cue_kind: CueKind,
    },
    /// A manual-advance step reached `00:00` and is waiting for user confirmation.
    AwaitingManualAdvance {
        /// Zero-based index of the completed manual step.
        step_index: usize,
        /// Display name of the completed manual step.
        label: String,
    },
    /// The entire routine finished.
    Completed {
        /// Linked habit identifier from the source [`RoutineChain`], if any.
        linked_habit_id: Option<u64>,
        /// Total elapsed time spent across all executed steps.
        total_elapsed: Duration,
    },
}

/// Drift-free state machine executing an expanded [`RoutineChain`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutineRunner {
    name: String,
    linked_habit_id: Option<u64>,
    steps: Vec<ExpandedStep>,
    current_index: usize,
    active_anchor: RunningAnchor,
    completed_elapsed: Duration,
    status: RoutineStatus,
}

impl RoutineRunner {
    /// Creates a new [`RoutineRunner`] from a [`RoutineChain`].
    ///
    /// # Errors
    /// Returns [`RoutineError`] if expanding `chain` fails.
    pub fn try_new(chain: &RoutineChain) -> Result<Self, RoutineError> {
        let steps = chain.expand()?;
        let first_duration = steps[0].duration;
        Ok(Self {
            name: chain.name.clone(),
            linked_habit_id: chain.linked_habit_id,
            steps,
            current_index: 0,
            active_anchor: RunningAnchor::countdown(first_duration),
            completed_elapsed: Duration::ZERO,
            status: RoutineStatus::NotStarted,
        })
    }

    /// Returns the routine's display title.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the linked habit identifier, if any.
    #[must_use]
    pub const fn linked_habit_id(&self) -> Option<u64> {
        self.linked_habit_id
    }

    /// Returns the flattened list of expanded steps.
    #[must_use]
    pub fn steps(&self) -> &[ExpandedStep] {
        &self.steps
    }

    /// Returns the current lifecycle [`RoutineStatus`].
    #[must_use]
    pub const fn status(&self) -> RoutineStatus {
        self.status
    }

    /// Returns the zero-based index of the active step (or `steps.len()` once completed).
    #[must_use]
    pub const fn current_index(&self) -> usize {
        self.current_index
    }

    /// Returns the currently active [`ExpandedStep`], or `None` once completed.
    #[must_use]
    pub fn current_step(&self) -> Option<&ExpandedStep> {
        self.steps.get(self.current_index)
    }

    /// Starts the routine from step 0 (or resumes if paused) at `now`.
    pub fn start(&mut self, now: AbsoluteInstant) -> Option<RoutineEvent> {
        match self.status {
            RoutineStatus::NotStarted => {
                self.active_anchor.start(now);
                self.status = RoutineStatus::Running;
                let step = &self.steps[self.current_index];
                Some(RoutineEvent::StepStarted {
                    step_index: self.current_index,
                    label: step.label.clone(),
                    cue_kind: step.cue_kind,
                })
            }
            RoutineStatus::Paused => {
                self.resume(now);
                None
            }
            RoutineStatus::Running
            | RoutineStatus::AwaitingManualAdvance
            | RoutineStatus::Completed => None,
        }
    }

    /// Pauses the active step at `now`.
    pub fn pause(&mut self, now: AbsoluteInstant) {
        if self.status == RoutineStatus::Running {
            self.active_anchor.pause(now);
            self.status = RoutineStatus::Paused;
        }
    }

    /// Resumes a paused step at `now`.
    pub fn resume(&mut self, now: AbsoluteInstant) {
        if self.status == RoutineStatus::Paused {
            self.active_anchor.start(now);
            self.status = RoutineStatus::Running;
        }
    }

    /// Extends the active step's countdown target by `extra`.
    ///
    /// If the runner was waiting for manual advance and `extra` is non-zero, transitions
    /// back into [`RoutineStatus::Running`].
    pub fn extend_current_step(&mut self, extra: Duration) {
        if extra.is_zero() || self.status == RoutineStatus::Completed {
            return;
        }
        self.active_anchor.extend(extra);
        if let Some(step) = self.steps.get_mut(self.current_index) {
            step.duration = step.duration.saturating_add(extra);
        }
        if self.status == RoutineStatus::AwaitingManualAdvance {
            self.status = RoutineStatus::Running;
        }
    }

    /// Returns remaining duration of the active step at `now`.
    #[must_use]
    pub fn remaining_current_step(&self, now: AbsoluteInstant) -> Duration {
        if self.status == RoutineStatus::Completed {
            return Duration::ZERO;
        }
        self.active_anchor.remaining(now).unwrap_or(Duration::ZERO)
    }

    /// Returns overtime elapsed past the active step's target at `now`.
    #[must_use]
    pub fn overtime_current_step(&self, now: AbsoluteInstant) -> Duration {
        if self.status == RoutineStatus::Completed {
            return Duration::ZERO;
        }
        self.active_anchor.overtime(now)
    }

    /// Returns total remaining duration across the active step and all future steps at `now`.
    #[must_use]
    pub fn remaining_total(&self, now: AbsoluteInstant) -> Duration {
        if self.status == RoutineStatus::Completed {
            return Duration::ZERO;
        }
        let current_rem = self.remaining_current_step(now);
        let future_rem = self
            .steps
            .get(self.current_index.saturating_add(1)..)
            .unwrap_or(&[])
            .iter()
            .fold(Duration::ZERO, |acc, s| acc.saturating_add(s.duration));
        current_rem.saturating_add(future_rem)
    }

    /// Computes the live projected finish instant at `now`, or `None` if already completed.
    #[must_use]
    pub fn projected_finish_at(&self, now: AbsoluteInstant) -> Option<AbsoluteInstant> {
        if self.status == RoutineStatus::Completed {
            return None;
        }
        Some(now.saturating_add(self.remaining_total(now)))
    }

    /// Advances through any completed [`AdvanceMode::Auto`] steps due by `now`, carrying
    /// over exact elapsed time so OS sleep introduces zero drift.
    ///
    /// Stops and emits [`RoutineEvent::AwaitingManualAdvance`] if a completed step uses
    /// [`AdvanceMode::Manual`], or emits [`RoutineEvent::Completed`] when the final step ends.
    pub fn advance_if_due(&mut self, now: AbsoluteInstant) -> Vec<RoutineEvent> {
        let mut events = Vec::new();
        while self.status == RoutineStatus::Running {
            let Some(step) = self.steps.get(self.current_index) else {
                self.status = RoutineStatus::Completed;
                break;
            };
            let target = self
                .active_anchor
                .target_duration()
                .unwrap_or(step.duration);
            let elapsed = self.active_anchor.elapsed(now);
            if elapsed < target {
                break;
            }

            match step.advance_mode {
                AdvanceMode::Manual => {
                    self.status = RoutineStatus::AwaitingManualAdvance;
                    events.push(RoutineEvent::AwaitingManualAdvance {
                        step_index: self.current_index,
                        label: step.label.clone(),
                    });
                    break;
                }
                AdvanceMode::Auto => {
                    let overtime = elapsed.saturating_sub(target);
                    let boundary_ms = now
                        .utc_ms()
                        .saturating_sub(i64::try_from(overtime.as_millis()).unwrap_or(i64::MAX));
                    let boundary = AbsoluteInstant::from_utc_ms(boundary_ms);

                    self.completed_elapsed = self.completed_elapsed.saturating_add(target);
                    self.current_index += 1;

                    if let Some(next_step) = self.steps.get(self.current_index) {
                        let mut next_anchor = RunningAnchor::countdown(next_step.duration);
                        next_anchor.start(boundary);
                        self.active_anchor = next_anchor;
                        events.push(RoutineEvent::StepStarted {
                            step_index: self.current_index,
                            label: next_step.label.clone(),
                            cue_kind: next_step.cue_kind,
                        });
                    } else {
                        self.status = RoutineStatus::Completed;
                        self.active_anchor = RunningAnchor::countdown(Duration::ZERO);
                        events.push(RoutineEvent::Completed {
                            linked_habit_id: self.linked_habit_id,
                            total_elapsed: self.completed_elapsed,
                        });
                        break;
                    }
                }
            }
        }
        events
    }

    /// Confirms a manual advance (or manually completes the active step) at `now`.
    pub fn confirm_manual_advance(&mut self, now: AbsoluteInstant) -> Option<RoutineEvent> {
        if self.status != RoutineStatus::AwaitingManualAdvance {
            return None;
        }
        self.advance_immediately(now, true)
    }

    /// Skips the current step at `now` and moves to the next step (or completes the routine).
    pub fn skip_step(&mut self, now: AbsoluteInstant) -> Option<RoutineEvent> {
        if self.status == RoutineStatus::Completed {
            return None;
        }
        let should_run = matches!(
            self.status,
            RoutineStatus::Running | RoutineStatus::AwaitingManualAdvance
        );
        self.advance_immediately(now, should_run)
    }

    fn advance_immediately(
        &mut self,
        now: AbsoluteInstant,
        auto_start_next: bool,
    ) -> Option<RoutineEvent> {
        let spent = self.active_anchor.elapsed(now);
        self.completed_elapsed = self.completed_elapsed.saturating_add(spent);
        self.current_index += 1;

        if let Some(next_step) = self.steps.get(self.current_index) {
            let mut next_anchor = RunningAnchor::countdown(next_step.duration);
            if auto_start_next {
                next_anchor.start(now);
                self.status = RoutineStatus::Running;
            } else if self.status != RoutineStatus::NotStarted {
                self.status = RoutineStatus::Paused;
            }
            self.active_anchor = next_anchor;
            Some(RoutineEvent::StepStarted {
                step_index: self.current_index,
                label: next_step.label.clone(),
                cue_kind: next_step.cue_kind,
            })
        } else {
            self.status = RoutineStatus::Completed;
            self.active_anchor = RunningAnchor::countdown(Duration::ZERO);
            Some(RoutineEvent::Completed {
                linked_habit_id: self.linked_habit_id,
                total_elapsed: self.completed_elapsed,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiit_tabata_chain_expands_and_projects_finish_without_drift() {
        let chain = RoutineChain::hiit(
            "Morning HIIT",
            Duration::from_secs(3 * 60),
            Duration::from_secs(40),
            Duration::from_secs(20),
            8,
            Duration::from_secs(3 * 60),
        )
        .with_linked_habit(77);

        let expanded = chain.expand().unwrap();
        // 1 warmup + 8*(work + rest) + 1 cooldown = 18 steps.
        assert_eq!(expanded.len(), 18);
        assert_eq!(expanded[0].label, "Warm-up");
        assert_eq!(expanded[1].label, "Work");
        assert_eq!(expanded[1].round_index, Some(1));
        assert_eq!(expanded[1].round_total, Some(8));
        assert_eq!(expanded[16].label, "Rest");
        assert_eq!(expanded[16].round_index, Some(8));
        assert_eq!(expanded[17].label, "Cool-down");

        // Total = 180 + 8*60 + 180 = 840s (14 minutes).
        assert_eq!(chain.total_duration().unwrap(), Duration::from_secs(840));

        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut runner = RoutineRunner::try_new(&chain).unwrap();
        assert_eq!(
            runner.projected_finish_at(t0),
            Some(t0.saturating_add(Duration::from_secs(840)))
        );

        let start_ev = runner.start(t0).unwrap();
        assert!(matches!(
            start_ev,
            RoutineEvent::StepStarted { step_index: 0, .. }
        ));

        // Simulate OS sleep of 3m50s (230s): warmup (180s) + work round 1 (40s) done, 10s into rest round 1 (20s).
        let t1 = t0.saturating_add(Duration::from_secs(230));
        let events = runner.advance_if_due(t1);
        assert_eq!(events.len(), 2);
        assert_eq!(runner.current_index(), 2);
        assert_eq!(runner.current_step().unwrap().label, "Rest");
        assert_eq!(runner.remaining_current_step(t1), Duration::from_secs(10));
        // Projected finish stays anchored at t0 + 840s with zero drift.
        assert_eq!(
            runner.projected_finish_at(t1),
            Some(t0.saturating_add(Duration::from_secs(840)))
        );

        // Extend current rest by +15s -> projected finish shifts by +15s.
        runner.extend_current_step(Duration::from_secs(15));
        assert_eq!(runner.remaining_current_step(t1), Duration::from_secs(25));
        assert_eq!(
            runner.projected_finish_at(t1),
            Some(t0.saturating_add(Duration::from_secs(855)))
        );

        // Jump past the entire routine -> emits Completed with linked_habit_id = Some(77).
        let t_end = t0.saturating_add(Duration::from_secs(900));
        let end_events = runner.advance_if_due(t_end);
        let last = end_events.last().unwrap();
        assert_eq!(
            *last,
            RoutineEvent::Completed {
                linked_habit_id: Some(77),
                total_elapsed: Duration::from_secs(855),
            }
        );
        assert_eq!(runner.status(), RoutineStatus::Completed);
        assert_eq!(runner.projected_finish_at(t_end), None);
    }

    #[test]
    fn manual_advance_holds_and_skip_completes_cleanly() {
        let chain = RoutineChain::new("Morning Routine")
            .with_linked_habit(9)
            .with_step(RoutineStep::new(
                "Stretch",
                Duration::from_secs(60),
                AdvanceMode::Manual,
                CueKind::Bell,
            ))
            .with_step(RoutineStep::new(
                "Journal",
                Duration::from_secs(120),
                AdvanceMode::Auto,
                CueKind::Chime,
            ));

        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut runner = RoutineRunner::try_new(&chain).unwrap();
        runner.start(t0);

        let t1 = t0.saturating_add(Duration::from_secs(75));
        let events = runner.advance_if_due(t1);
        assert_eq!(
            events,
            vec![RoutineEvent::AwaitingManualAdvance {
                step_index: 0,
                label: "Stretch".into(),
            }]
        );
        assert_eq!(runner.status(), RoutineStatus::AwaitingManualAdvance);
        assert_eq!(runner.overtime_current_step(t1), Duration::from_secs(15));

        // Confirm manual advance -> starts Journal at t1.
        let next_ev = runner.confirm_manual_advance(t1).unwrap();
        assert!(matches!(
            next_ev,
            RoutineEvent::StepStarted { step_index: 1, .. }
        ));
        assert_eq!(runner.status(), RoutineStatus::Running);

        // Pause for 30s, then skip final step.
        let t2 = t1.saturating_add(Duration::from_secs(20));
        runner.pause(t2);
        let t3 = t2.saturating_add(Duration::from_secs(30));
        let done = runner.skip_step(t3).unwrap();
        assert_eq!(
            done,
            RoutineEvent::Completed {
                linked_habit_id: Some(9),
                total_elapsed: Duration::from_secs(75 + 20),
            }
        );
    }

    #[test]
    fn routine_validation_rejects_empty_and_zero_repeat_chains() {
        assert_eq!(
            RoutineRunner::try_new(&RoutineChain::new("Empty")),
            Err(RoutineError::EmptyRoutine)
        );
        let bad_group = RoutineChain::new("Bad").with_group(StepGroup::new(
            "Zero",
            vec![RoutineStep::new(
                "Work",
                Duration::from_secs(10),
                AdvanceMode::Auto,
                CueKind::Chime,
            )],
            0,
        ));
        assert!(matches!(
            RoutineRunner::try_new(&bad_group),
            Err(RoutineError::ZeroRepeatCount(_))
        ));
    }
}
