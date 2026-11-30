//! Integrated habit tracker and fixed-period challenges (Streakpaper-grade).
//!
//! Supports boolean check habits, count targets, timed habits, weekday bitmasks,
//! times-per-week schedules, retroactive backfill, weekly grace/freeze days,
//! Loop Habit Tracker exponential strength scoring, and monthly heatmap matrices.

use std::collections::BTreeMap;

use ecclesia_temporal::days_in_month;
use serde::{Deserialize, Serialize};

use crate::date::{NaiveDay, Weekday};
use crate::tasks::DomainError;

/// Monday weekday bitmask constant (`1 << 0`).
pub const WEEKDAY_MON: u8 = 1 << 0;
/// Tuesday weekday bitmask constant (`1 << 1`).
pub const WEEKDAY_TUE: u8 = 1 << 1;
/// Wednesday weekday bitmask constant (`1 << 2`).
pub const WEEKDAY_WED: u8 = 1 << 2;
/// Thursday weekday bitmask constant (`1 << 3`).
pub const WEEKDAY_THU: u8 = 1 << 3;
/// Friday weekday bitmask constant (`1 << 4`).
pub const WEEKDAY_FRI: u8 = 1 << 4;
/// Saturday weekday bitmask constant (`1 << 5`).
pub const WEEKDAY_SAT: u8 = 1 << 5;
/// Sunday weekday bitmask constant (`1 << 6`).
pub const WEEKDAY_SUN: u8 = 1 << 6;
/// Standard Monday-through-Friday bitmask.
pub const WEEKDAY_WORKDAYS: u8 =
    WEEKDAY_MON | WEEKDAY_TUE | WEEKDAY_WED | WEEKDAY_THU | WEEKDAY_FRI;
/// Saturday and Sunday bitmask.
pub const WEEKDAY_WEEKENDS: u8 = WEEKDAY_SAT | WEEKDAY_SUN;
/// Valid 7-bit weekday mask (`0b0111_1111`).
const ALL_WEEKDAYS_MASK: u8 = 0b0111_1111;

/// Half-life constant from Loop Habit Tracker (`0.5^(sqrt(freq) / 13.0)`).
const LOOP_STRENGTH_HALF_LIFE_DAYS: f64 = 13.0;

/// Measurement model for a [`Habit`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HabitKind {
    /// Simple done/not-done check habit (`value >= 1`).
    Check,
    /// Quantified repetition target (e.g., 8 glasses, 20 pages).
    Count {
        /// Minimum count required to complete a day.
        target: u32,
        /// Display unit label (e.g., `"pages"`, `"glasses"`).
        unit: String,
    },
    /// Duration-based habit (e.g., 30 minutes of deep reading).
    Timed {
        /// Minimum minutes required to complete a day.
        target_minutes: u16,
    },
}

/// Cadence rule determining when a [`Habit`] is expected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HabitSchedule {
    /// Expected every calendar day.
    Daily,
    /// Expected on specific days encoded in bits `0..7` (`Mon = 1 << 0 .. Sun = 1 << 6`).
    Weekdays(u8),
    /// Flexible target of `N` completions per ISO week (Monday through Sunday, `1..=7`).
    TimesPerWeek(u8),
}

impl HabitSchedule {
    /// Validates the schedule configuration.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidSchedule`] if a weekday mask is empty/out-of-range
    /// or `TimesPerWeek` is outside `1..=7`.
    pub fn validate(self) -> Result<(), DomainError> {
        match self {
            Self::Daily => Ok(()),
            Self::Weekdays(mask) => {
                if mask == 0 || (mask & !ALL_WEEKDAYS_MASK) != 0 {
                    Err(DomainError::InvalidSchedule(format!(
                        "weekday mask {mask:#010b} must set at least one bit in 0..7"
                    )))
                } else {
                    Ok(())
                }
            }
            Self::TimesPerWeek(n) => {
                if (1..=7).contains(&n) {
                    Ok(())
                } else {
                    Err(DomainError::InvalidSchedule(format!(
                        "times_per_week must be in 1..=7, got {n}"
                    )))
                }
            }
        }
    }

    /// Returns whether `day` is a scheduled day for `Daily` or `Weekdays` habits.
    ///
    /// For `TimesPerWeek`, every day of the week is eligible to receive a completion.
    #[must_use]
    pub const fn is_scheduled_on(self, day: NaiveDay) -> bool {
        match self {
            Self::Daily | Self::TimesPerWeek(_) => true,
            Self::Weekdays(mask) => (mask & day.weekday().bit()) != 0,
        }
    }

    /// Returns the expected daily frequency in `(0.0, 1.0]` used by Loop strength math.
    #[must_use]
    pub fn daily_frequency(self) -> f64 {
        match self {
            Self::Daily => 1.0,
            Self::Weekdays(mask) => {
                let days = f64::from((mask & ALL_WEEKDAYS_MASK).count_ones().max(1));
                (days / 7.0).clamp(1.0 / 7.0, 1.0)
            }
            Self::TimesPerWeek(n) => (f64::from(n.clamp(1, 7)) / 7.0).clamp(1.0 / 7.0, 1.0),
        }
    }
}

/// A recurring habit or fixed-period challenge (e.g., 40-day reading sprint).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Habit {
    /// Stable habit identifier.
    pub id: u64,
    /// Display title.
    pub title: String,
    /// Measurement kind (`Check`, `Count`, or `Timed`).
    pub kind: HabitKind,
    /// Cadence rule (`Daily`, `Weekdays`, or `TimesPerWeek`).
    pub schedule: HabitSchedule,
    /// First active day of the habit or challenge.
    pub start_date: NaiveDay,
    /// Optional finish-line date making this a fixed-period challenge.
    pub end_date: Option<NaiveDay>,
    /// Allowed streak-preserving freeze/grace days per ISO week.
    pub grace_days_per_week: u8,
    /// Swatch color hex string (e.g., `"#2E7D32"`).
    pub color_hex: String,
    /// Optional linked routine identifier.
    pub linked_routine_id: Option<u64>,
}

impl Habit {
    /// Validates the habit's schedule, target values, and challenge date bounds.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidSchedule`] if any invariant is violated.
    pub fn validate(&self) -> Result<(), DomainError> {
        self.schedule.validate()?;
        if let Some(end) = self.end_date
            && end < self.start_date
        {
            return Err(DomainError::InvalidSchedule(format!(
                "challenge end_date {end} precedes start_date {}",
                self.start_date
            )));
        }
        match &self.kind {
            HabitKind::Check => {}
            HabitKind::Count { target, .. } if *target == 0 => {
                return Err(DomainError::InvalidSchedule(
                    "count habit target must be >= 1".to_owned(),
                ));
            }
            HabitKind::Timed { target_minutes } if *target_minutes == 0 => {
                return Err(DomainError::InvalidSchedule(
                    "timed habit target_minutes must be >= 1".to_owned(),
                ));
            }
            _ => {}
        }
        Ok(())
    }

    /// Returns whether this habit has a fixed finish line (`end_date.is_some()`).
    #[must_use]
    pub const fn is_fixed_challenge(&self) -> bool {
        self.end_date.is_some()
    }

    /// Returns the total inclusive calendar days of a fixed-period challenge.
    #[must_use]
    pub fn total_challenge_days(&self) -> Option<u32> {
        let end = self.end_date?;
        if end < self.start_date {
            return Some(0);
        }
        u32::try_from(end.days_since(self.start_date).saturating_add(1)).ok()
    }

    /// Returns remaining inclusive challenge days from `today` through `end_date`.
    ///
    /// Returns `Some(0)` once `today > end_date`, or `None` for open-ended habits.
    #[must_use]
    pub fn remaining_challenge_days(&self, today: NaiveDay) -> Option<u32> {
        let end = self.end_date?;
        if today > end {
            return Some(0);
        }
        let anchor = if today < self.start_date {
            self.start_date
        } else {
            today
        };
        u32::try_from(end.days_since(anchor).saturating_add(1)).ok()
    }

    /// Returns whether a logged numeric `value` satisfies this habit's daily target.
    #[must_use]
    pub const fn is_value_complete(&self, value: u32) -> bool {
        match &self.kind {
            HabitKind::Check => value >= 1,
            HabitKind::Count { target, .. } => value >= *target,
            HabitKind::Timed { target_minutes } => value >= (*target_minutes as u32),
        }
    }

    /// Returns normalized completion intensity in `0.0..=1.0` for `value`.
    #[must_use]
    pub fn completion_ratio(&self, value: u32) -> f64 {
        let target = match &self.kind {
            HabitKind::Check => 1.0,
            HabitKind::Count { target, .. } => f64::from((*target).max(1)),
            HabitKind::Timed { target_minutes } => f64::from((*target_minutes).max(1)),
        };
        (f64::from(value) / target).clamp(0.0, 1.0)
    }
}

/// Progress snapshot for a fixed-period challenge habit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeProgress {
    /// Total inclusive days from `start_date` to `end_date`.
    pub total_days: u32,
    /// Calendar days elapsed up to `today` (clamped to `0..=total_days`).
    pub elapsed_days: u32,
    /// Calendar days remaining from `today` through `end_date` (`0` once finished).
    pub remaining_days: u32,
    /// Number of completed days logged within the challenge window.
    pub completed_days: u32,
    /// Whether `today` has passed the finish line (`end_date`).
    pub reached_finish_line: bool,
    /// Completion ratio (`completed_days / total_days`, clamped `0.0..=1.0`).
    pub completion_ratio: f64,
}

/// Distinguishes a normal logged measurement from an explicit grace/freeze day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HabitEntryKind {
    /// Numeric measurement logged for the day (`>= 1` completes a `Check` habit).
    Logged {
        /// Recorded count, minutes, or check value.
        value: u32,
    },
    /// Explicit streak-preserving grace/freeze day.
    GraceDay,
}

/// A single day's log record for a [`Habit`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HabitEntry {
    /// Civil day the entry applies to (supports retroactive backfill).
    pub day: NaiveDay,
    /// Measurement or explicit grace marker.
    pub kind: HabitEntryKind,
    /// Optional journal note attached to the check-in.
    pub note: Option<String>,
}

/// Computed streak and completion metrics for a [`Habit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StreakStats {
    /// Active streak ending at `as_of` (preserving ongoing streak if today is not yet logged).
    pub current_streak: u32,
    /// All-time longest streak achieved up to `as_of`.
    pub longest_streak: u32,
    /// Total completed days from `start_date` through `as_of`.
    pub total_completions: u32,
    /// Total grace/freeze days applied to preserve streaks up to `as_of`.
    pub grace_days_used: u32,
}

/// Visual state for a single cell in a monthly habit heatmap matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HeatmapCellState {
    /// Calendar day precedes `habit.start_date`.
    BeforeStart,
    /// Calendar day falls after a fixed-period challenge `end_date`.
    AfterEnd,
    /// Calendar day is not required by the habit's schedule and has no log.
    Unscheduled,
    /// Scheduled day with no recorded progress.
    Missed,
    /// Day marked as a grace/freeze day.
    Grace,
    /// Partial progress recorded below the daily target.
    Partial,
    /// Target met or exceeded.
    Completed,
}

/// A single day cell in a monthly habit heatmap matrix.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeatmapCell {
    /// Civil date of the cell.
    pub day: NaiveDay,
    /// ISO weekday of the cell.
    pub weekday: Weekday,
    /// Recorded value (`0` when unlogged or grace).
    pub value: u32,
    /// Normalized intensity in `0.0..=1.0` for rendering paper swatch shades.
    pub intensity: f64,
    /// Semantic cell state.
    pub state: HeatmapCellState,
}

/// In-memory habit and challenge engine with retroactive logging, streaks, strength, and heatmaps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitTracker {
    habits: BTreeMap<u64, Habit>,
    entries: BTreeMap<(u64, NaiveDay), HabitEntry>,
}

impl HabitTracker {
    /// Creates an empty [`HabitTracker`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a validated [`Habit`].
    ///
    /// # Errors
    /// Returns [`DomainError::DuplicateId`] if `habit.id` exists, or
    /// [`DomainError::InvalidSchedule`] if the habit configuration is invalid.
    pub fn add_habit(&mut self, habit: Habit) -> Result<(), DomainError> {
        habit.validate()?;
        if self.habits.contains_key(&habit.id) {
            return Err(DomainError::DuplicateId(habit.id));
        }
        self.habits.insert(habit.id, habit);
        Ok(())
    }

    /// Removes a habit and all of its historical log/grace entries.
    ///
    /// Returns `true` if a habit with `habit_id` existed and was removed.
    pub fn remove_habit(&mut self, habit_id: u64) -> bool {
        if self.habits.remove(&habit_id).is_none() {
            return false;
        }
        self.entries.retain(|&(hid, _), _| hid != habit_id);
        true
    }

    /// Looks up a habit by ID.
    #[must_use]
    pub fn habit(&self, habit_id: u64) -> Option<&Habit> {
        self.habits.get(&habit_id)
    }

    /// Iterates over all registered habits in deterministic ID order.
    pub fn habits(&self) -> impl Iterator<Item = &Habit> {
        self.habits.values()
    }

    /// Logs or backfills a numeric entry for `habit_id` on `day`.
    ///
    /// Overwrites any prior record on `(habit_id, day)`, supporting retroactive backfill
    /// and edits.
    ///
    /// # Errors
    /// Returns [`DomainError::HabitNotFound`] if `habit_id` is unknown.
    pub fn log_entry(
        &mut self,
        habit_id: u64,
        day: NaiveDay,
        value: u32,
        note: Option<String>,
    ) -> Result<(), DomainError> {
        if !self.habits.contains_key(&habit_id) {
            return Err(DomainError::HabitNotFound(habit_id));
        }
        self.entries.insert(
            (habit_id, day),
            HabitEntry {
                day,
                kind: HabitEntryKind::Logged { value },
                note,
            },
        );
        Ok(())
    }

    /// Explicitly marks `day` as a streak-preserving grace/freeze day for `habit_id`.
    ///
    /// # Errors
    /// Returns [`DomainError::HabitNotFound`] if `habit_id` is unknown.
    pub fn log_grace_day(
        &mut self,
        habit_id: u64,
        day: NaiveDay,
        note: Option<String>,
    ) -> Result<(), DomainError> {
        if !self.habits.contains_key(&habit_id) {
            return Err(DomainError::HabitNotFound(habit_id));
        }
        self.entries.insert(
            (habit_id, day),
            HabitEntry {
                day,
                kind: HabitEntryKind::GraceDay,
                note,
            },
        );
        Ok(())
    }

    /// Retrieves the entry for `(habit_id, day)`, if logged.
    #[must_use]
    pub fn entry(&self, habit_id: u64, day: NaiveDay) -> Option<&HabitEntry> {
        self.entries.get(&(habit_id, day))
    }

    /// Computes fixed-period challenge progress as of `today`.
    ///
    /// Returns `Ok(None)` when the habit has no `end_date`.
    ///
    /// # Errors
    /// Returns [`DomainError::HabitNotFound`] if `habit_id` is unknown.
    pub fn challenge_progress(
        &self,
        habit_id: u64,
        today: NaiveDay,
    ) -> Result<Option<ChallengeProgress>, DomainError> {
        let habit = self
            .habits
            .get(&habit_id)
            .ok_or(DomainError::HabitNotFound(habit_id))?;
        let Some(end_date) = habit.end_date else {
            return Ok(None);
        };

        let total_days = habit.total_challenge_days().unwrap_or(0);
        let remaining_days = habit.remaining_challenge_days(today).unwrap_or(0);
        let elapsed_days = if today < habit.start_date {
            0
        } else {
            let clamped = if today > end_date { end_date } else { today };
            u32::try_from(clamped.days_since(habit.start_date).saturating_add(1))
                .unwrap_or(total_days)
                .min(total_days)
        };

        let mut completed_days = 0_u32;
        let mut cursor = habit.start_date;
        while cursor <= end_date {
            if self.is_completed_on(habit, cursor) {
                completed_days = completed_days.saturating_add(1);
            }
            cursor = cursor.add_days(1);
        }

        let completion_ratio = if total_days == 0 {
            1.0
        } else {
            (f64::from(completed_days) / f64::from(total_days)).clamp(0.0, 1.0)
        };

        Ok(Some(ChallengeProgress {
            total_days,
            elapsed_days,
            remaining_days,
            completed_days,
            reached_finish_line: today >= end_date,
            completion_ratio,
        }))
    }

    /// Computes current streak, longest streak, total completions, and grace days used
    /// up to `as_of`, honoring the habit's schedule and weekly grace-day allowance.
    ///
    /// # Errors
    /// Returns [`DomainError::HabitNotFound`] if `habit_id` is unknown.
    pub fn streak_stats(&self, habit_id: u64, as_of: NaiveDay) -> Result<StreakStats, DomainError> {
        let habit = self
            .habits
            .get(&habit_id)
            .ok_or(DomainError::HabitNotFound(habit_id))?;

        let eval_end = match habit.end_date {
            Some(end) if end < as_of => end,
            _ => as_of,
        };
        if eval_end < habit.start_date {
            return Ok(StreakStats::default());
        }

        match habit.schedule {
            HabitSchedule::Daily | HabitSchedule::Weekdays(_) => {
                Ok(self.compute_daily_or_weekday_streaks(habit, eval_end, as_of))
            }
            HabitSchedule::TimesPerWeek(target) => {
                Ok(self.compute_times_per_week_streaks(habit, target, eval_end, as_of))
            }
        }
    }

    /// Computes the Loop Habit Tracker exponential habit strength score in `0.0..=1.0`.
    ///
    /// Uses `multiplier = 0.5_f64.powf(frequency.sqrt() / 13.0)` iterated from `start_date`
    /// through `min(as_of, end_date)`. Explicit grace days freeze the score without decay.
    ///
    /// # Errors
    /// Returns [`DomainError::HabitNotFound`] if `habit_id` is unknown.
    pub fn habit_strength(&self, habit_id: u64, as_of: NaiveDay) -> Result<f64, DomainError> {
        let habit = self
            .habits
            .get(&habit_id)
            .ok_or(DomainError::HabitNotFound(habit_id))?;

        let eval_end = match habit.end_date {
            Some(end) if end < as_of => end,
            _ => as_of,
        };
        if eval_end < habit.start_date {
            return Ok(0.0);
        }

        let freq = habit.schedule.daily_frequency();
        let multiplier = 0.5_f64.powf(freq.sqrt() / LOOP_STRENGTH_HALF_LIFE_DAYS);

        let mut score = 0.0_f64;
        let mut cursor = habit.start_date;
        while cursor <= eval_end {
            let entry = self.entries.get(&(habit.id, cursor));
            let is_grace = matches!(entry.map(|e| e.kind), Some(HabitEntryKind::GraceDay));
            if is_grace {
                cursor = cursor.add_days(1);
                continue;
            }

            let ratio = match entry.map(|e| e.kind) {
                Some(HabitEntryKind::Logged { value }) => habit.completion_ratio(value),
                _ => 0.0,
            };

            let scheduled = match habit.schedule {
                HabitSchedule::Daily => true,
                HabitSchedule::Weekdays(_) => habit.schedule.is_scheduled_on(cursor),
                HabitSchedule::TimesPerWeek(_) => true,
            };

            if scheduled || ratio > 0.0 {
                score = score * multiplier + ratio * (1.0 - multiplier);
            }
            cursor = cursor.add_days(1);
        }

        Ok(score.clamp(0.0, 1.0))
    }

    /// Builds a full-month heatmap matrix (`1..=days_in_month`) for `(year, month)`.
    ///
    /// # Errors
    /// Returns [`DomainError::HabitNotFound`] if `habit_id` is unknown, or
    /// [`DomainError::InvalidDate`] if `month` is outside `1..=12`.
    pub fn month_heatmap(
        &self,
        habit_id: u64,
        year: i32,
        month: u8,
    ) -> Result<Vec<HeatmapCell>, DomainError> {
        let habit = self
            .habits
            .get(&habit_id)
            .ok_or(DomainError::HabitNotFound(habit_id))?;
        let total_days = days_in_month(year, month);
        if total_days == 0 {
            return Err(DomainError::InvalidDate {
                year,
                month,
                day: 1,
            });
        }

        let mut cells = Vec::with_capacity(usize::from(total_days));
        for day_num in 1..=total_days {
            let day = NaiveDay::try_new(year, month, day_num)?;
            let weekday = day.weekday();
            let entry = self.entries.get(&(habit.id, day));

            let (value, intensity, state) = if day < habit.start_date {
                (0, 0.0, HeatmapCellState::BeforeStart)
            } else if habit.end_date.is_some_and(|end| day > end) {
                (0, 0.0, HeatmapCellState::AfterEnd)
            } else {
                match entry.map(|e| e.kind) {
                    Some(HabitEntryKind::GraceDay) => (0, 0.5, HeatmapCellState::Grace),
                    Some(HabitEntryKind::Logged { value }) if habit.is_value_complete(value) => {
                        (value, 1.0, HeatmapCellState::Completed)
                    }
                    Some(HabitEntryKind::Logged { value }) if value > 0 => (
                        value,
                        habit.completion_ratio(value),
                        HeatmapCellState::Partial,
                    ),
                    _ => {
                        if habit.schedule.is_scheduled_on(day) {
                            (0, 0.0, HeatmapCellState::Missed)
                        } else {
                            (0, 0.0, HeatmapCellState::Unscheduled)
                        }
                    }
                }
            };

            cells.push(HeatmapCell {
                day,
                weekday,
                value,
                intensity,
                state,
            });
        }
        Ok(cells)
    }

    fn is_completed_on(&self, habit: &Habit, day: NaiveDay) -> bool {
        matches!(
            self.entries.get(&(habit.id, day)).map(|e| e.kind),
            Some(HabitEntryKind::Logged { value }) if habit.is_value_complete(value)
        )
    }

    fn compute_daily_or_weekday_streaks(
        &self,
        habit: &Habit,
        eval_end: NaiveDay,
        as_of: NaiveDay,
    ) -> StreakStats {
        let mut current = 0_u32;
        let mut longest = 0_u32;
        let mut total_completions = 0_u32;
        let mut total_grace_used = 0_u32;

        let mut week_key = habit.start_date.week_start_monday();
        let mut grace_used_in_week = 0_u8;

        let mut cursor = habit.start_date;
        while cursor <= eval_end {
            let curr_week = cursor.week_start_monday();
            if curr_week != week_key {
                week_key = curr_week;
                grace_used_in_week = 0;
            }

            let entry_kind = self.entries.get(&(habit.id, cursor)).map(|e| e.kind);
            let completed = matches!(
                entry_kind,
                Some(HabitEntryKind::Logged { value }) if habit.is_value_complete(value)
            );
            let explicit_grace = matches!(entry_kind, Some(HabitEntryKind::GraceDay));

            if completed {
                current = current.saturating_add(1);
                longest = longest.max(current);
                total_completions = total_completions.saturating_add(1);
            } else if !habit.schedule.is_scheduled_on(cursor) {
                // Rest day: streak neither increments nor breaks.
            } else if cursor == as_of && !explicit_grace {
                // Today is still in progress: preserve ongoing streak through yesterday.
            } else if explicit_grace {
                if grace_used_in_week < habit.grace_days_per_week || habit.grace_days_per_week == 0
                {
                    grace_used_in_week = grace_used_in_week.saturating_add(1);
                    total_grace_used = total_grace_used.saturating_add(1);
                } else {
                    current = 0;
                }
            } else if current > 0 && grace_used_in_week < habit.grace_days_per_week {
                // Automatic weekly freeze preserves an active streak.
                grace_used_in_week = grace_used_in_week.saturating_add(1);
                total_grace_used = total_grace_used.saturating_add(1);
            } else {
                current = 0;
            }

            cursor = cursor.add_days(1);
        }

        StreakStats {
            current_streak: current,
            longest_streak: longest,
            total_completions,
            grace_days_used: total_grace_used,
        }
    }

    fn compute_times_per_week_streaks(
        &self,
        habit: &Habit,
        target_per_week: u8,
        eval_end: NaiveDay,
        as_of: NaiveDay,
    ) -> StreakStats {
        let mut current = 0_u32;
        let mut longest = 0_u32;
        let mut total_completions = 0_u32;
        let mut total_grace_used = 0_u32;

        let as_of_week = as_of.week_start_monday();
        let mut week_start = habit.start_date.week_start_monday();

        while week_start <= eval_end {
            let week_end = week_start.add_days(6);
            let span_start = if week_start < habit.start_date {
                habit.start_date
            } else {
                week_start
            };
            let span_end = if week_end > eval_end {
                eval_end
            } else {
                week_end
            };

            let mut week_done = 0_u32;
            let mut explicit_grace = 0_u32;
            let mut cursor = span_start;
            while cursor <= span_end {
                match self.entries.get(&(habit.id, cursor)).map(|e| e.kind) {
                    Some(HabitEntryKind::Logged { value }) if habit.is_value_complete(value) => {
                        week_done = week_done.saturating_add(1);
                    }
                    Some(HabitEntryKind::GraceDay) => {
                        explicit_grace = explicit_grace.saturating_add(1);
                    }
                    _ => {}
                }
                cursor = cursor.add_days(1);
            }

            total_completions = total_completions.saturating_add(week_done);

            let is_current_open_week = week_start == as_of_week && as_of < week_end;
            let target = u32::from(target_per_week);
            let grace_budget = u32::from(habit.grace_days_per_week).max(explicit_grace);

            if is_current_open_week {
                // Current week is still open: credit completions without prematurely breaking.
                current = current.saturating_add(week_done);
                longest = longest.max(current);
            } else if week_done >= target {
                current = current.saturating_add(week_done);
                longest = longest.max(current);
            } else if current > 0 && week_done.saturating_add(grace_budget) >= target {
                let needed = target - week_done;
                total_grace_used = total_grace_used.saturating_add(needed);
                current = current.saturating_add(week_done);
                longest = longest.max(current);
            } else {
                current = 0;
            }

            week_start = week_start.add_days(7);
        }

        StreakStats {
            current_streak: current,
            longest_streak: longest,
            total_completions,
            grace_days_used: total_grace_used,
        }
    }
}
