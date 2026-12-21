//! 24-hour visual time-blocking, conflict detection, open-gap finding, capacity budgeting,
//! and Morning Planning / Evening Shutdown daily ritual summaries.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::date::NaiveDay;
use crate::query::suggest_for_today;
use crate::tasks::{DomainError, TaskGraph, TaskStatus};

/// Total minutes in a 24-hour civil day (`24 * 60`).
pub const MINUTES_PER_DAY: u16 = 1_440;

/// A scheduled block on the 24-hour visual timeline.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeBlock {
    /// Stable block identifier.
    pub id: u64,
    /// Display title shown on the timeline.
    pub title: String,
    /// Start minute from midnight (`0..1440`).
    pub start_minute: u16,
    /// End minute from midnight (`1..=1440`, strictly greater than `start_minute`).
    pub end_minute: u16,
    /// Optional linked [`RichTask`](crate::tasks::RichTask) identifier.
    pub task_id: Option<u64>,
    /// Calendar set / layer name (e.g., `"Work"`, `"Personal"`, `"Deep Work"`).
    pub calendar_set: String,
    /// Optional travel or context-switch buffer before `start_minute` in minutes.
    pub buffer_before_min: u16,
    /// Optional decompression or wrap-up buffer after `end_minute` in minutes.
    pub buffer_after_min: u16,
    /// Accent color hex string.
    pub color_hex: String,
}

impl TimeBlock {
    /// Validates and constructs a [`TimeBlock`].
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeRange`] if `start_minute >= end_minute` or
    /// `end_minute > MINUTES_PER_DAY`.
    pub fn try_new(
        id: u64,
        title: impl Into<String>,
        start_minute: u16,
        end_minute: u16,
        calendar_set: impl Into<String>,
        color_hex: impl Into<String>,
    ) -> Result<Self, DomainError> {
        let block = Self {
            id,
            title: title.into(),
            start_minute,
            end_minute,
            task_id: None,
            calendar_set: calendar_set.into(),
            buffer_before_min: 0,
            buffer_after_min: 0,
            color_hex: color_hex.into(),
        };
        block.validate()?;
        Ok(block)
    }

    /// Validates that `start_minute < end_minute <= MINUTES_PER_DAY`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeRange`] when the span is empty or overflows 24 hours.
    pub const fn validate(&self) -> Result<(), DomainError> {
        if self.start_minute >= self.end_minute || self.end_minute > MINUTES_PER_DAY {
            return Err(DomainError::InvalidTimeRange {
                start_minute: self.start_minute,
                end_minute: self.end_minute,
            });
        }
        Ok(())
    }

    /// Returns the core scheduled duration in minutes (excluding buffers).
    #[must_use]
    pub const fn duration_minutes(&self) -> u16 {
        self.end_minute.saturating_sub(self.start_minute)
    }

    /// Returns the start minute including `buffer_before_min`, clamped to `0`.
    #[must_use]
    pub const fn effective_start_minute(&self) -> u16 {
        self.start_minute.saturating_sub(self.buffer_before_min)
    }

    /// Returns the end minute including `buffer_after_min`, clamped to [`MINUTES_PER_DAY`].
    #[must_use]
    pub const fn effective_end_minute(&self) -> u16 {
        let end = self.end_minute.saturating_add(self.buffer_after_min);
        if end > MINUTES_PER_DAY {
            MINUTES_PER_DAY
        } else {
            end
        }
    }
}

/// Controls whether conflict and free-gap checks include before/after block buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ConflictScope {
    /// Inspect only `[start_minute, end_minute)`.
    #[default]
    CoreBlocksOnly,
    /// Inspect buffered intervals `[effective_start_minute, effective_end_minute)`.
    IncludeBuffers,
}

/// Severity classification for an overlap between two [`TimeBlock`] items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConflictKind {
    /// Core scheduled times overlap directly.
    DirectOverlap,
    /// Core blocks are disjoint, but at least one block's buffer intrudes on the other.
    BufferOverlap,
}

/// A detected overlap between two [`TimeBlock`] items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeConflict {
    /// Identifier of the earlier (or lower-ID) conflicting block.
    pub first_block_id: u64,
    /// Identifier of the second conflicting block.
    pub second_block_id: u64,
    /// Start minute of the overlap window.
    pub overlap_start_minute: u16,
    /// End minute of the overlap window.
    pub overlap_end_minute: u16,
    /// Length of the overlap in minutes.
    pub overlap_minutes: u16,
    /// Whether the overlap is direct or buffer-only.
    pub kind: ConflictKind,
}

/// Formats a minute-of-day (`0..=1440`) as `HH:MM`.
#[must_use]
pub fn format_minute_hhmm(minute: u16) -> String {
    let clamped = minute.min(MINUTES_PER_DAY);
    let hours = clamped / 60;
    let mins = clamped % 60;
    format!("{hours:02}:{mins:02}")
}

/// Detects all pairwise overlapping blocks under `scope`, returned in deterministic order.
#[must_use]
pub fn detect_conflicts(blocks: &[TimeBlock], scope: ConflictScope) -> Vec<TimeConflict> {
    let mut ordered: Vec<&TimeBlock> = blocks
        .iter()
        .filter(|b| b.start_minute < b.end_minute && b.end_minute <= MINUTES_PER_DAY)
        .collect();
    ordered.sort_by_key(|b| (interval_for_scope(b, scope).0, b.start_minute, b.id));

    let mut conflicts = Vec::new();
    for (idx, first) in ordered.iter().enumerate() {
        let (a_start, a_end) = interval_for_scope(first, scope);
        for second in ordered.iter().skip(idx + 1) {
            let (b_start, b_end) = interval_for_scope(second, scope);
            if b_start >= a_end {
                break;
            }
            let overlap_start = a_start.max(b_start);
            let overlap_end = a_end.min(b_end);
            if overlap_start < overlap_end {
                let direct_start = first.start_minute.max(second.start_minute);
                let direct_end = first.end_minute.min(second.end_minute);
                let kind = if direct_start < direct_end {
                    ConflictKind::DirectOverlap
                } else {
                    ConflictKind::BufferOverlap
                };
                conflicts.push(TimeConflict {
                    first_block_id: first.id,
                    second_block_id: second.id,
                    overlap_start_minute: overlap_start,
                    overlap_end_minute: overlap_end,
                    overlap_minutes: overlap_end - overlap_start,
                    kind,
                });
            }
        }
    }
    conflicts
}

/// An unscheduled free window between time blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FreeGap {
    /// Start minute of the free slot (`0..1440`).
    pub start_minute: u16,
    /// End minute of the free slot (`1..=1440`).
    pub end_minute: u16,
    /// Duration of the free slot in minutes.
    pub duration_minutes: u16,
}

impl FreeGap {
    /// Formats this gap in human-readable form (e.g., `"09:00\u{2013}10:15 (75m free)"`).
    #[must_use]
    pub fn format_label(self) -> String {
        format!(
            "{}\u{2013}{} ({}m free)",
            format_minute_hhmm(self.start_minute),
            format_minute_hhmm(self.end_minute),
            self.duration_minutes
        )
    }
}

impl fmt::Display for FreeGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_label())
    }
}

/// Finds all free time gaps of at least `min_gap_minutes` within `[window_start_minute, window_end_minute]`.
#[must_use]
pub fn find_free_gaps(
    blocks: &[TimeBlock],
    window_start_minute: u16,
    window_end_minute: u16,
    min_gap_minutes: u16,
    scope: ConflictScope,
) -> Vec<FreeGap> {
    let win_start = window_start_minute.min(MINUTES_PER_DAY);
    let win_end = window_end_minute.min(MINUTES_PER_DAY);
    if win_start >= win_end {
        return Vec::new();
    }

    let mut busy: Vec<(u16, u16)> = blocks
        .iter()
        .filter(|b| b.start_minute < b.end_minute && b.end_minute <= MINUTES_PER_DAY)
        .filter_map(|b| {
            let (s, e) = interval_for_scope(b, scope);
            let cs = s.max(win_start);
            let ce = e.min(win_end);
            (cs < ce).then_some((cs, ce))
        })
        .collect();

    busy.sort_unstable();

    let mut merged: Vec<(u16, u16)> = Vec::with_capacity(busy.len());
    for (start, end) in busy {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            if end > last.1 {
                last.1 = end;
            }
            continue;
        }
        merged.push((start, end));
    }

    let mut gaps = Vec::new();
    let mut cursor = win_start;
    for (busy_start, busy_end) in merged {
        if busy_start > cursor {
            let duration = busy_start - cursor;
            if duration >= min_gap_minutes {
                gaps.push(FreeGap {
                    start_minute: cursor,
                    end_minute: busy_start,
                    duration_minutes: duration,
                });
            }
        }
        cursor = cursor.max(busy_end);
    }

    if win_end > cursor {
        let duration = win_end - cursor;
        if duration >= min_gap_minutes {
            gaps.push(FreeGap {
                start_minute: cursor,
                end_minute: win_end,
                duration_minutes: duration,
            });
        }
    }

    gaps
}

/// Formats free slots as shareable plain text (one slot per line).
#[must_use]
pub fn format_free_slots(gaps: &[FreeGap]) -> String {
    if gaps.is_empty() {
        return "No free slots available".to_owned();
    }
    gaps.iter()
        .map(|gap| gap.format_label())
        .collect::<Vec<String>>()
        .join("\n")
}

/// Daily workload capacity status against a target minute budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CapacityStatus {
    /// Planned workload is below the daily capacity budget.
    UnderCapacity,
    /// Planned workload matches the daily capacity budget exactly.
    AtCapacity,
    /// Planned workload exceeds the daily capacity budget.
    Overbooked,
}

/// Comparison of scheduled daily minutes against the user's realistic capacity budget.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyCapacityBudget {
    /// Total planned core block minutes for the day.
    pub planned_minutes: u32,
    /// User's target daily capacity budget in minutes.
    pub capacity_minutes: u32,
    /// Remaining unallocated budget (`0` when overbooked).
    pub remaining_minutes: u32,
    /// Minutes scheduled beyond `capacity_minutes` (`0` when within capacity).
    pub overbooked_minutes: u32,
    /// Classification of current load.
    pub status: CapacityStatus,
    /// Explicit human-readable warning when overbooked.
    pub warning: Option<String>,
}

/// Evaluates `blocks` against `capacity_minutes`, surfacing an overbooked warning if exceeded.
#[must_use]
pub fn compute_daily_capacity(blocks: &[TimeBlock], capacity_minutes: u32) -> DailyCapacityBudget {
    let planned_minutes: u32 = blocks
        .iter()
        .map(|b| u32::from(b.duration_minutes()))
        .fold(0_u32, u32::saturating_add);

    if planned_minutes > capacity_minutes {
        let overbooked_minutes = planned_minutes - capacity_minutes;
        DailyCapacityBudget {
            planned_minutes,
            capacity_minutes,
            remaining_minutes: 0,
            overbooked_minutes,
            status: CapacityStatus::Overbooked,
            warning: Some(format!(
                "Overbooked by {overbooked_minutes}m ({planned_minutes}m planned vs {capacity_minutes}m capacity)"
            )),
        }
    } else if planned_minutes == capacity_minutes {
        DailyCapacityBudget {
            planned_minutes,
            capacity_minutes,
            remaining_minutes: 0,
            overbooked_minutes: 0,
            status: CapacityStatus::AtCapacity,
            warning: None,
        }
    } else {
        DailyCapacityBudget {
            planned_minutes,
            capacity_minutes,
            remaining_minutes: capacity_minutes - planned_minutes,
            overbooked_minutes: 0,
            status: CapacityStatus::UnderCapacity,
            warning: None,
        }
    }
}

/// Structured summary guiding the Morning Planning daily ritual.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MorningPlanningSummary {
    /// Date being planned.
    pub date: NaiveDay,
    /// Count of GTD-available tasks on `date`.
    pub available_task_count: usize,
    /// Top deterministic task recommendations for today.
    pub suggested_top_task_ids: Vec<u64>,
    /// Number of time blocks already placed on today's timeline.
    pub scheduled_blocks: usize,
    /// Daily capacity budget assessment.
    pub capacity: DailyCapacityBudget,
    /// Detected timeline conflicts (including buffers).
    pub conflicts: Vec<TimeConflict>,
    /// Open free gaps during the core planning window.
    pub free_gaps: Vec<FreeGap>,
}

/// Builds a [`MorningPlanningSummary`] for `date`.
#[must_use]
pub fn build_morning_planning(
    date: NaiveDay,
    graph: &TaskGraph,
    blocks: &[TimeBlock],
    capacity_minutes: u32,
    workday_start_minute: u16,
    workday_end_minute: u16,
) -> MorningPlanningSummary {
    let today = date.to_tuple();
    let available_task_count = graph.available_tasks(today).len();
    let suggested_top_task_ids = suggest_for_today(graph, today, 5)
        .into_iter()
        .map(|s| s.task_id)
        .collect();
    let capacity = compute_daily_capacity(blocks, capacity_minutes);
    let conflicts = detect_conflicts(blocks, ConflictScope::IncludeBuffers);
    let free_gaps = find_free_gaps(
        blocks,
        workday_start_minute,
        workday_end_minute,
        15,
        ConflictScope::IncludeBuffers,
    );

    MorningPlanningSummary {
        date,
        available_task_count,
        suggested_top_task_ids,
        scheduled_blocks: blocks.len(),
        capacity,
        conflicts,
        free_gaps,
    }
}

/// Structured summary guiding the Evening Shutdown daily ritual.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EveningShutdownSummary {
    /// Date being closed out.
    pub date: NaiveDay,
    /// Tasks planned for today (or linked to today's blocks) that finished.
    pub completed_task_ids: Vec<u64>,
    /// Tasks planned for today that remain open and should be rescheduled or rolled over.
    pub unfinished_today_task_ids: Vec<u64>,
    /// Sum of estimated minutes for completed today tasks.
    pub completed_minutes: u32,
    /// Sum of estimated minutes for all tasks planned for today.
    pub planned_minutes: u32,
    /// Fraction of today's tasks completed (`0.0..=1.0`).
    pub completion_rate: f64,
    /// Concise reflection prompt tailored to the day's closeout.
    pub reflection_prompt: String,
}

/// Builds an [`EveningShutdownSummary`] for `date`.
#[must_use]
pub fn build_evening_shutdown(
    date: NaiveDay,
    graph: &TaskGraph,
    blocks: &[TimeBlock],
) -> EveningShutdownSummary {
    let today = date.to_tuple();
    let block_task_ids: std::collections::BTreeSet<u64> =
        blocks.iter().filter_map(|b| b.task_id).collect();

    let mut completed_task_ids = Vec::new();
    let mut unfinished_today_task_ids = Vec::new();
    let mut completed_minutes = 0_u32;
    let mut planned_minutes = 0_u32;

    for task in graph.tasks() {
        let is_for_today = task.do_date == Some(today)
            || task.hard_deadline == Some(today)
            || block_task_ids.contains(&task.id);
        if !is_for_today {
            continue;
        }
        let est = u32::from(task.estimate_minutes.unwrap_or(0));
        planned_minutes = planned_minutes.saturating_add(est);
        match task.status {
            TaskStatus::Completed => {
                completed_task_ids.push(task.id);
                completed_minutes = completed_minutes.saturating_add(est);
            }
            TaskStatus::Dropped => {}
            _ => unfinished_today_task_ids.push(task.id),
        }
    }

    let total_tasks = completed_task_ids.len() + unfinished_today_task_ids.len();
    let completion_rate = if total_tasks == 0 {
        1.0
    } else {
        (completed_task_ids.len() as f64) / (total_tasks as f64)
    };

    let reflection_prompt = if unfinished_today_task_ids.is_empty() {
        "All planned tasks for today are complete. What helped you stay in flow?".to_owned()
    } else {
        format!(
            "{} task(s) remain unfinished. Which should move to tomorrow and which can wait?",
            unfinished_today_task_ids.len()
        )
    };

    EveningShutdownSummary {
        date,
        completed_task_ids,
        unfinished_today_task_ids,
        completed_minutes,
        planned_minutes,
        completion_rate,
        reflection_prompt,
    }
}

const fn interval_for_scope(block: &TimeBlock, scope: ConflictScope) -> (u16, u16) {
    match scope {
        ConflictScope::CoreBlocksOnly => (block.start_minute, block.end_minute),
        ConflictScope::IncludeBuffers => {
            (block.effective_start_minute(), block.effective_end_minute())
        }
    }
}
