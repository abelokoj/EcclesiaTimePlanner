//! Unified local-first domain model for tasks, GTD projects, 24-hour visual
//! time-blocking, habits, daily rituals, and local productivity analytics.
//!
//! Pure Rust with zero UI or OS dependencies.

use serde::{Deserialize, Serialize};

pub mod analytics;
pub mod date;
pub mod habits;
pub mod query;
pub mod tasks;
pub mod timeline;
pub mod work_time;

pub use analytics::{
    ActivityHeatmapDay, AnalyticsFilter, AnalyticsReport, BreakInterval, DateRangePreset,
    EstimateAccuracy, FocusQualityMetrics, IdleDisposition, IdleRecoveryResult, RoundingDirection,
    RoundingIncrement, RoundingRule, TimeLogEntry, TimeLogSource, export_entries_csv,
    recover_idle_time,
};
pub use date::{NaiveDay, Weekday};
pub use habits::{
    ChallengeProgress, Habit, HabitEntry, HabitEntryKind, HabitKind, HabitSchedule, HabitTracker,
    HeatmapCell, HeatmapCellState, StreakStats, WEEKDAY_FRI, WEEKDAY_MON, WEEKDAY_SAT, WEEKDAY_SUN,
    WEEKDAY_THU, WEEKDAY_TUE, WEEKDAY_WED, WEEKDAY_WEEKENDS, WEEKDAY_WORKDAYS,
};
pub use query::{
    CompareOp, EisenhowerMatrix, EisenhowerQuadrant, GroupBy, KanbanBoard, KanbanColumn,
    KanbanGroupBy, MyDaySuggestion, PerspectiveGroup, PerspectiveQuery, QueryExpr, SortBy,
    SortDirection, StaleProject, StatusFilter, SuggestionReason, WeeklyReviewState,
    classify_eisenhower, suggest_for_today,
};
pub use tasks::{
    Area, ChecklistItem, ChecklistState, DomainError, EnergyLevel, Project, ProjectMode,
    ProjectSection, ProjectStatus, RichTask, TaskGraph, TaskStatus,
};
pub use timeline::{
    CapacityStatus, ConflictKind, ConflictScope, DailyCapacityBudget, EveningShutdownSummary,
    FreeGap, MINUTES_PER_DAY, MorningPlanningSummary, TimeBlock, TimeConflict,
    build_evening_shutdown, build_morning_planning, compute_daily_capacity, detect_conflicts,
    find_free_gaps, format_free_slots, format_minute_hhmm,
};
pub use work_time::{
    ActiveWorkShift, ActivityCategoryKind, ActivityCrumb, ActivityPrivacyPolicy, ActivityRule,
    BillingContext, BreakDeductionRule, BudgetBurnStatus, BudgetKind, CategorizedActivityBlock,
    Client, CurrencyCode, EntryBillingBreakdown, ExpenseEntry, LeaveAllowance, LeaveEntry,
    LeaveKind, MilestoneWorkPace, OvertimeSummary, ProjectBillingConfig, TagModifier,
    TagModifierRule, WorkFavorite, WorkSchedule, classify_activity_crumbs, cluster_activity_blocks,
    compute_budget_burn, compute_entry_billing, compute_focus_quality, compute_overtime_summary,
    export_timesheet_html, lock_entries_for_invoice, milestone_work_pace, month_end_day,
    prune_expired_crumbs, resolve_effective_rate_cents,
};

/// Priority tier modeled after Todoist/GTD (`P1` highest to `P4` normal).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum Priority {
    /// Urgent / critical priority.
    P1,
    /// High priority.
    P2,
    /// Medium priority.
    P3,
    /// Standard priority.
    #[default]
    P4,
}

impl Priority {
    /// Returns the short badge label.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::P1 => "P1",
            Self::P2 => "P2",
            Self::P3 => "P3",
            Self::P4 => "P4",
        }
    }
}

/// Time-of-day bucket inspired by Things 3 (`Morning`, `Afternoon`, `Evening`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DayBucket {
    /// Deep-work morning slate.
    #[default]
    Morning,
    /// Midday / afternoon slate.
    Afternoon,
    /// Calm evening wind-down slate.
    Evening,
}

impl DayBucket {
    /// Returns the display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Morning => "Morning",
            Self::Afternoon => "Afternoon",
            Self::Evening => "This Evening",
        }
    }
}

/// A lightweight planned task item in the unified temporal graph.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TaskItem {
    /// Stable identifier.
    pub id: u64,
    /// Task headline.
    pub title: String,
    /// Optional scheduled window label (e.g., `"09:00–10:30"`).
    pub time_slot: Option<String>,
    /// Planned effort estimate in minutes.
    pub estimate_minutes: u16,
    /// Priority tier.
    pub priority: Priority,
    /// Day bucket.
    pub bucket: DayBucket,
    /// Project tag label.
    pub project: String,
    /// Completion state.
    pub completed: bool,
}

/// Returns curated sample tasks for the Phase 0 Design System Showcase.
#[must_use]
pub fn phase0_sample_tasks() -> Vec<TaskItem> {
    vec![
        TaskItem {
            id: 1,
            title: "Design horological clock dial & 6-theme tokens".to_owned(),
            time_slot: Some("09:00–10:15".to_owned()),
            estimate_minutes: 75,
            priority: Priority::P1,
            bucket: DayBucket::Morning,
            project: "Ecclesia Core".to_owned(),
            completed: true,
        },
        TaskItem {
            id: 2,
            title: "Verify zero-knowledge BIP-39 & HKDF key vectors".to_owned(),
            time_slot: Some("10:30–11:30".to_owned()),
            estimate_minutes: 60,
            priority: Priority::P1,
            bucket: DayBucket::Morning,
            project: "Security".to_owned(),
            completed: false,
        },
        TaskItem {
            id: 3,
            title: "Review RFC 5545 DST spring-forward edge cases".to_owned(),
            time_slot: Some("14:00–14:45".to_owned()),
            estimate_minutes: 45,
            priority: Priority::P2,
            bucket: DayBucket::Afternoon,
            project: "Temporal".to_owned(),
            completed: false,
        },
        TaskItem {
            id: 4,
            title: "Evening shutdown ritual & 40-day reading streak".to_owned(),
            time_slot: Some("20:30–21:00".to_owned()),
            estimate_minutes: 30,
            priority: Priority::P3,
            bucket: DayBucket::Evening,
            project: "Habits".to_owned(),
            completed: false,
        },
    ]
}

/// Summarizes planned and completed effort minutes for a task slice.
#[must_use]
pub fn summarize_minutes(tasks: &[TaskItem]) -> (u32, u32) {
    let mut completed = 0_u32;
    let mut total = 0_u32;
    for task in tasks {
        let mins = u32::from(task.estimate_minutes);
        total = total.saturating_add(mins);
        if task.completed {
            completed = completed.saturating_add(mins);
        }
    }
    (completed, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_phase0_sample_tasks() {
        let tasks = phase0_sample_tasks();
        assert_eq!(tasks.len(), 4);
        assert_eq!(summarize_minutes(&tasks), (75, 210));
    }
}
