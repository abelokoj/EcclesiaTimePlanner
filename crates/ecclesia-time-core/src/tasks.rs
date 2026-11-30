//! Unified task and GTD project graph with DAG dependency cycle detection.
//!
//! Extends the Phase 0 [`TaskItem`] model with areas, parallel/sequential
//! projects, arbitrary subtask hierarchies, checklists, dependency edges, and GTD availability
//! filtering.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::date::NaiveDay;
use crate::query::EisenhowerQuadrant;
use crate::{DayBucket, Priority, TaskItem};

/// Errors produced by pure-Rust domain operations across `ecclesia-time-core`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// Adding a dependency or parent edge would introduce a cycle in the task graph.
    #[error("adding dependency would create a cycle")]
    DependencyCycle,
    /// Referenced task ID does not exist in the graph.
    #[error("task {0} not found")]
    TaskNotFound(u64),
    /// Referenced project ID does not exist in the graph.
    #[error("project {0} not found")]
    ProjectNotFound(u64),
    /// Referenced area ID does not exist in the graph.
    #[error("area {0} not found")]
    AreaNotFound(u64),
    /// Attempted to insert an entity whose identifier already exists.
    #[error("duplicate identifier {0}")]
    DuplicateId(u64),
    /// A calendar date component was outside its valid Gregorian range.
    #[error("invalid date {year:04}-{month:02}-{day:02}")]
    InvalidDate {
        /// Rejected year component.
        year: i32,
        /// Rejected month component.
        month: u8,
        /// Rejected day component.
        day: u8,
    },
    /// A time-of-day range violated `start < end <= 1440`.
    #[error("invalid time range: start {start_minute} and end {end_minute}")]
    InvalidTimeRange {
        /// Start minute from midnight.
        start_minute: u16,
        /// End minute from midnight.
        end_minute: u16,
    },
    /// Referenced habit ID does not exist in the tracker.
    #[error("habit {0} not found")]
    HabitNotFound(u64),
    /// A habit schedule or fixed-period challenge configuration was invalid.
    #[error("invalid habit schedule: {0}")]
    InvalidSchedule(String),
    /// Parsing a GTD perspective query failed.
    #[error("query parse error at position {position}: {message}")]
    QueryParse {
        /// Zero-based byte offset where parsing failed.
        position: usize,
        /// Human-readable reason for failure.
        message: String,
    },
    /// A time log entry had an end timestamp before its start timestamp.
    #[error("invalid time log: end {end_utc_ms} precedes start {start_utc_ms}")]
    InvalidTimeLog {
        /// Start UTC timestamp in milliseconds.
        start_utc_ms: i64,
        /// End UTC timestamp in milliseconds.
        end_utc_ms: i64,
    },
}

/// Cognitive or physical energy required to work on a task.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum EnergyLevel {
    /// Light administrative or low-focus work.
    Low,
    /// Standard day-to-day execution.
    #[default]
    Medium,
    /// Deep analytical or high-intensity creative work.
    High,
}

impl EnergyLevel {
    /// Returns a human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }
}

impl fmt::Display for EnergyLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for EnergyLevel {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" | "l" => Ok(Self::Low),
            "medium" | "med" | "m" => Ok(Self::Medium),
            "high" | "h" => Ok(Self::High),
            _ => Err(DomainError::QueryParse {
                position: 0,
                message: format!("unknown energy level '{s}'"),
            }),
        }
    }
}

/// Execution semantics for tasks belonging to a [`Project`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ProjectMode {
    /// All open, unblocked, non-deferred tasks in the project are available simultaneously.
    #[default]
    Parallel,
    /// Only the first incomplete task in project order is surfaced as available.
    Sequential,
    /// Collection of independent one-off actions with no collective completion milestone.
    SingleActions,
}

/// Lifecycle state of a [`Project`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ProjectStatus {
    /// Actively worked on and included in availability and reviews.
    #[default]
    Active,
    /// Temporarily paused; its tasks do not surface as available.
    OnHold,
    /// Finished project retained for history.
    Completed,
    /// Archived project hidden from active workflows.
    Archived,
}

/// A named section or heading inside a [`Project`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProjectSection {
    /// Unique section identifier within the project.
    pub id: u64,
    /// Heading label.
    pub title: String,
    /// Deterministic display ordering within the project.
    pub sort_order: u32,
}

/// A high-level Area of Responsibility (e.g., Work, Personal, Ministry, Health).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Area {
    /// Stable area identifier.
    pub id: u64,
    /// Area display name.
    pub name: String,
    /// Accent color hex string (e.g., `"#3B7A57"`).
    pub color_hex: String,
    /// Deterministic sidebar sort order.
    pub sort_order: u32,
}

/// A GTD project grouping related tasks with review cadence and execution mode.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Project {
    /// Stable project identifier.
    pub id: u64,
    /// Optional owning [`Area`] identifier.
    pub area_id: Option<u64>,
    /// Project title.
    pub title: String,
    /// Parallel, sequential, or single-actions execution mode.
    pub mode: ProjectMode,
    /// Current lifecycle state.
    pub status: ProjectStatus,
    /// Number of days between GTD reviews (`0` disables staleness checks).
    pub review_interval_days: u16,
    /// Civil date `(year, month, day)` when the project was last reviewed.
    pub last_reviewed_date: Option<(i32, u8, u8)>,
    /// Accent color hex string.
    pub color_hex: String,
    /// Ordered headings/sections within this project.
    pub sections: Vec<ProjectSection>,
}

impl Project {
    /// Creates an active project with sensible defaults (7-day weekly review interval).
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>, mode: ProjectMode) -> Self {
        Self {
            id,
            area_id: None,
            title: title.into(),
            mode,
            status: ProjectStatus::Active,
            review_interval_days: 7,
            last_reviewed_date: None,
            color_hex: "#4A6FA5".to_owned(),
            sections: Vec::new(),
        }
    }

    /// Returns whether this project is due for a GTD review on `today`.
    #[must_use]
    pub fn is_stale_for_review(&self, today: NaiveDay) -> bool {
        if self.status != ProjectStatus::Active || self.review_interval_days == 0 {
            return false;
        }
        match self
            .last_reviewed_date
            .and_then(|d| NaiveDay::try_from(d).ok())
        {
            None => true,
            Some(last) => today.days_since(last) >= i64::from(self.review_interval_days),
        }
    }
}

/// Completion state for toggling a [`ChecklistItem`] without a `bool` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChecklistState {
    /// Item is incomplete.
    Open,
    /// Item has been checked off.
    Done,
}

/// A lightweight checklist sub-step embedded directly inside a [`RichTask`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChecklistItem {
    /// Checklist item identifier within the parent task.
    pub id: u64,
    /// Step label.
    pub title: String,
    /// Completion state.
    pub completed: bool,
}

impl ChecklistItem {
    /// Updates this item's completion state using [`ChecklistState`].
    pub const fn set_state(&mut self, state: ChecklistState) {
        self.completed = matches!(state, ChecklistState::Done);
    }
}

/// GTD lifecycle status of a [`RichTask`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TaskStatus {
    /// Newly captured item awaiting clarification.
    #[default]
    Inbox,
    /// Clarified and eligible to become a next action.
    Active,
    /// Delegated or blocked on an external party or event.
    WaitingFor(String),
    /// Deferred indefinitely to the Someday/Maybe list.
    Someday,
    /// Completed task.
    Completed,
    /// Intentionally cancelled or dropped task.
    Dropped,
}

impl TaskStatus {
    /// Returns `true` when the task has neither been completed nor dropped.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        !matches!(self, Self::Completed | Self::Dropped)
    }

    /// Returns `true` when the task's status permits it to appear as an available action.
    #[must_use]
    pub const fn is_actionable(&self) -> bool {
        matches!(self, Self::Inbox | Self::Active)
    }
}

/// Full-featured GTD task node in the unified temporal graph.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RichTask {
    /// Stable task identifier.
    pub id: u64,
    /// Concise task headline.
    pub title: String,
    /// Rich Markdown notes body.
    pub notes_markdown: String,
    /// Optional parent task identifier forming an arbitrary subtask tree.
    pub parent_id: Option<u64>,
    /// Embedded checklist steps.
    pub checklist: Vec<ChecklistItem>,
    /// Optional [`Area`] identifier.
    pub area_id: Option<u64>,
    /// Optional [`Project`] identifier.
    pub project_id: Option<u64>,
    /// Optional [`ProjectSection`] identifier inside the project.
    pub section_id: Option<u64>,
    /// Intended work date `(year, month, day)`.
    pub do_date: Option<(i32, u8, u8)>,
    /// Time-of-day slate (`Morning`, `Afternoon`, `Evening`).
    pub bucket: DayBucket,
    /// Non-negotiable external deadline `(year, month, day)`.
    pub hard_deadline: Option<(i32, u8, u8)>,
    /// Earliest date `(year, month, day)` when the task becomes available.
    pub defer_until: Option<(i32, u8, u8)>,
    /// Priority tier (`P1` highest to `P4` standard).
    pub priority: Priority,
    /// Cognitive/physical energy level required.
    pub energy: EnergyLevel,
    /// Optional effort estimate in minutes.
    pub estimate_minutes: Option<u16>,
    /// Free-form labels/contexts (e.g., `"work"`, `"errands"`).
    pub tags: Vec<String>,
    /// Identifiers of tasks that must finish before this task can start.
    pub blocked_by: Vec<u64>,
    /// Current GTD lifecycle status.
    pub status: TaskStatus,
    /// Optional repeating reminder nag interval in seconds.
    pub nag_interval_secs: Option<u32>,
    /// Optional deep link URI to an EcclesiaNotes document or external note.
    pub linked_note_uri: Option<String>,
    /// Deterministic ordering weight within a project or parent task.
    pub sort_order: u32,
    /// Optional manual override for the Eisenhower Matrix quadrant.
    #[serde(default)]
    pub eisenhower_override: Option<EisenhowerQuadrant>,
}

impl RichTask {
    /// Constructs a new [`RichTask`] in [`TaskStatus::Inbox`] with default metadata.
    #[must_use]
    pub fn new(id: u64, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            notes_markdown: String::new(),
            parent_id: None,
            checklist: Vec::new(),
            area_id: None,
            project_id: None,
            section_id: None,
            do_date: None,
            bucket: DayBucket::Morning,
            hard_deadline: None,
            defer_until: None,
            priority: Priority::P4,
            energy: EnergyLevel::Medium,
            estimate_minutes: None,
            tags: Vec::new(),
            blocked_by: Vec::new(),
            status: TaskStatus::Inbox,
            nag_interval_secs: None,
            linked_note_uri: None,
            sort_order: 0,
            eisenhower_override: None,
        }
    }

    /// Converts a lightweight Phase 0 [`TaskItem`] into a [`RichTask`].
    #[must_use]
    pub fn from_task_item(item: &TaskItem) -> Self {
        let mut task = Self::new(item.id, item.title.clone());
        task.estimate_minutes = Some(item.estimate_minutes);
        task.priority = item.priority;
        task.bucket = item.bucket;
        task.status = if item.completed {
            TaskStatus::Completed
        } else {
            TaskStatus::Active
        };
        if !item.project.is_empty() {
            task.tags.push(item.project.clone());
        }
        task
    }

    /// Returns whether `tag` is present (case-insensitive, ignoring any leading `#`).
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        let needle = tag.trim().trim_start_matches('#');
        self.tags.iter().any(|t| {
            t.trim()
                .trim_start_matches('#')
                .eq_ignore_ascii_case(needle)
        })
    }

    /// Returns whether the task is deferred beyond `today`.
    #[must_use]
    pub const fn is_deferred_on(&self, today: (i32, u8, u8)) -> bool {
        match self.defer_until {
            Some(defer) => is_date_after(defer, today),
            None => false,
        }
    }

    /// Returns whether the task has an open hard deadline strictly before `today`.
    #[must_use]
    pub const fn is_overdue_on(&self, today: (i32, u8, u8)) -> bool {
        if !self.status.is_open() {
            return false;
        }
        match self.hard_deadline {
            Some(deadline) => is_date_before(deadline, today),
            None => false,
        }
    }
}

/// Lexicographical chronological comparison (`a > b`) for `(year, month, day)` tuples.
#[must_use]
pub(crate) const fn is_date_after(a: (i32, u8, u8), b: (i32, u8, u8)) -> bool {
    if a.0 != b.0 {
        return a.0 > b.0;
    }
    if a.1 != b.1 {
        return a.1 > b.1;
    }
    a.2 > b.2
}

/// Lexicographical chronological comparison (`a < b`) for `(year, month, day)` tuples.
#[must_use]
pub(crate) const fn is_date_before(a: (i32, u8, u8), b: (i32, u8, u8)) -> bool {
    if a.0 != b.0 {
        return a.0 < b.0;
    }
    if a.1 != b.1 {
        return a.1 < b.1;
    }
    a.2 < b.2
}

/// Unified in-memory GTD task, project, area, and dependency graph.
///
/// Backed by `BTreeMap` collections so every traversal, filter, and topological
/// sort produces 100% deterministic output.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskGraph {
    areas: BTreeMap<u64, Area>,
    projects: BTreeMap<u64, Project>,
    tasks: BTreeMap<u64, RichTask>,
}

impl TaskGraph {
    /// Creates an empty [`TaskGraph`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an [`Area`] into the graph.
    ///
    /// # Errors
    /// Returns [`DomainError::DuplicateId`] if an area with the same ID already exists.
    pub fn add_area(&mut self, area: Area) -> Result<(), DomainError> {
        if self.areas.contains_key(&area.id) {
            return Err(DomainError::DuplicateId(area.id));
        }
        self.areas.insert(area.id, area);
        Ok(())
    }

    /// Inserts a [`Project`] into the graph.
    ///
    /// # Errors
    /// Returns [`DomainError::DuplicateId`] if the project ID already exists, or
    /// [`DomainError::AreaNotFound`] if `area_id` references an unknown area.
    pub fn add_project(&mut self, project: Project) -> Result<(), DomainError> {
        if self.projects.contains_key(&project.id) {
            return Err(DomainError::DuplicateId(project.id));
        }
        if let Some(area_id) = project.area_id
            && !self.areas.contains_key(&area_id)
        {
            return Err(DomainError::AreaNotFound(area_id));
        }
        self.projects.insert(project.id, project);
        Ok(())
    }

    /// Inserts a [`RichTask`] into the graph.
    ///
    /// If `task.blocked_by` is pre-populated, all referenced blockers must exist
    /// and must not form a cycle.
    ///
    /// # Errors
    /// Returns [`DomainError::DuplicateId`], [`DomainError::AreaNotFound`],
    /// [`DomainError::ProjectNotFound`], [`DomainError::TaskNotFound`], or
    /// [`DomainError::DependencyCycle`].
    pub fn add_task(&mut self, mut task: RichTask) -> Result<(), DomainError> {
        if self.tasks.contains_key(&task.id) {
            return Err(DomainError::DuplicateId(task.id));
        }
        if let Some(area_id) = task.area_id
            && !self.areas.contains_key(&area_id)
        {
            return Err(DomainError::AreaNotFound(area_id));
        }
        if let Some(project_id) = task.project_id
            && !self.projects.contains_key(&project_id)
        {
            return Err(DomainError::ProjectNotFound(project_id));
        }
        if let Some(parent_id) = task.parent_id {
            if parent_id == task.id {
                return Err(DomainError::DependencyCycle);
            }
            if !self.tasks.contains_key(&parent_id) {
                return Err(DomainError::TaskNotFound(parent_id));
            }
        }

        let initial_blockers = std::mem::take(&mut task.blocked_by);
        let task_id = task.id;
        self.tasks.insert(task_id, task);

        for blocker_id in initial_blockers {
            if let Err(err) = self.add_dependency(task_id, blocker_id) {
                self.tasks.remove(&task_id);
                return Err(err);
            }
        }
        Ok(())
    }

    /// Removes a task by ID and clears any dependency/parent links referencing it.
    ///
    /// Returns `true` if a task with `id` existed and was removed.
    pub fn remove_task(&mut self, id: u64) -> bool {
        if self.tasks.remove(&id).is_none() {
            return false;
        }
        for other in self.tasks.values_mut() {
            other.blocked_by.retain(|&blocker| blocker != id);
            if other.parent_id == Some(id) {
                other.parent_id = None;
            }
        }
        true
    }

    /// Looks up an area by ID.
    #[must_use]
    pub fn area(&self, id: u64) -> Option<&Area> {
        self.areas.get(&id)
    }

    /// Looks up a project by ID.
    #[must_use]
    pub fn project(&self, id: u64) -> Option<&Project> {
        self.projects.get(&id)
    }

    /// Looks up a mutable project by ID.
    #[must_use]
    pub fn project_mut(&mut self, id: u64) -> Option<&mut Project> {
        self.projects.get_mut(&id)
    }

    /// Looks up a task by ID.
    #[must_use]
    pub fn task(&self, id: u64) -> Option<&RichTask> {
        self.tasks.get(&id)
    }

    /// Looks up a mutable task by ID.
    #[must_use]
    pub fn task_mut(&mut self, id: u64) -> Option<&mut RichTask> {
        self.tasks.get_mut(&id)
    }

    /// Iterates over all areas in deterministic ID order.
    pub fn areas(&self) -> impl Iterator<Item = &Area> {
        self.areas.values()
    }

    /// Iterates over all projects in deterministic ID order.
    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        self.projects.values()
    }

    /// Iterates over all tasks in deterministic ID order.
    pub fn tasks(&self) -> impl Iterator<Item = &RichTask> {
        self.tasks.values()
    }

    /// Returns the number of tasks stored in the graph.
    #[must_use]
    pub fn task_count(&self) -> usize {
        self.tasks.len()
    }

    /// Marks `task_id` as [`TaskStatus::Completed`].
    ///
    /// # Errors
    /// Returns [`DomainError::TaskNotFound`] if `task_id` does not exist.
    pub fn complete_task(&mut self, task_id: u64) -> Result<(), DomainError> {
        self.set_task_status(task_id, TaskStatus::Completed)
    }

    /// Updates a task's [`TaskStatus`].
    ///
    /// # Errors
    /// Returns [`DomainError::TaskNotFound`] if `task_id` does not exist.
    pub fn set_task_status(&mut self, task_id: u64, status: TaskStatus) -> Result<(), DomainError> {
        let task = self
            .tasks
            .get_mut(&task_id)
            .ok_or(DomainError::TaskNotFound(task_id))?;
        task.status = status;
        Ok(())
    }

    /// Re-parents `child_id` under `parent_id`, preventing hierarchy cycles.
    ///
    /// # Errors
    /// Returns [`DomainError::TaskNotFound`] if either task does not exist, or
    /// [`DomainError::DependencyCycle`] if `parent_id` is `child_id` or a descendant of `child_id`.
    pub fn set_parent(&mut self, child_id: u64, parent_id: Option<u64>) -> Result<(), DomainError> {
        if !self.tasks.contains_key(&child_id) {
            return Err(DomainError::TaskNotFound(child_id));
        }
        if let Some(pid) = parent_id {
            if pid == child_id {
                return Err(DomainError::DependencyCycle);
            }
            if !self.tasks.contains_key(&pid) {
                return Err(DomainError::TaskNotFound(pid));
            }
            let mut cursor = Some(pid);
            let mut visited = BTreeSet::new();
            while let Some(curr) = cursor {
                if curr == child_id {
                    return Err(DomainError::DependencyCycle);
                }
                if !visited.insert(curr) {
                    break;
                }
                cursor = self.tasks.get(&curr).and_then(|t| t.parent_id);
            }
        }
        if let Some(task) = self.tasks.get_mut(&child_id) {
            task.parent_id = parent_id;
        }
        Ok(())
    }

    /// Returns direct children of `parent_id`, sorted by `(sort_order, id)`.
    #[must_use]
    pub fn subtasks_of(&self, parent_id: u64) -> Vec<&RichTask> {
        let mut children: Vec<&RichTask> = self
            .tasks
            .values()
            .filter(|t| t.parent_id == Some(parent_id))
            .collect();
        children.sort_by_key(|t| (t.sort_order, t.id));
        children
    }

    /// Returns all descendants in the subtask tree rooted at `parent_id` in BFS order.
    #[must_use]
    pub fn descendants_of(&self, parent_id: u64) -> Vec<&RichTask> {
        let mut result = Vec::new();
        let mut queue = VecDeque::new();
        let mut visited = BTreeSet::new();
        visited.insert(parent_id);
        queue.push_back(parent_id);

        while let Some(curr) = queue.pop_front() {
            for child in self.subtasks_of(curr) {
                if visited.insert(child.id) {
                    result.push(child);
                    queue.push_back(child.id);
                }
            }
        }
        result
    }

    /// Adds a directed dependency edge meaning `task_id` is blocked by `blocked_by_id`.
    ///
    /// Enforces the DAG invariant: if `task_id` is already an ancestor blocker of
    /// `blocked_by_id` (or `task_id == blocked_by_id`), the edge is rejected with
    /// [`DomainError::DependencyCycle`].
    ///
    /// # Errors
    /// Returns [`DomainError::TaskNotFound`] if either task does not exist, or
    /// [`DomainError::DependencyCycle`] if adding the edge would form a cycle.
    pub fn add_dependency(&mut self, task_id: u64, blocked_by_id: u64) -> Result<(), DomainError> {
        if !self.tasks.contains_key(&task_id) {
            return Err(DomainError::TaskNotFound(task_id));
        }
        if !self.tasks.contains_key(&blocked_by_id) {
            return Err(DomainError::TaskNotFound(blocked_by_id));
        }
        if task_id == blocked_by_id {
            return Err(DomainError::DependencyCycle);
        }

        // If `task_id` is reachable from `blocked_by_id` via existing `blocked_by` edges,
        // adding `task_id -> blocked_by_id` closes a cycle.
        if self.can_reach_blocker(blocked_by_id, task_id) {
            return Err(DomainError::DependencyCycle);
        }

        if let Some(task) = self.tasks.get_mut(&task_id)
            && !task.blocked_by.contains(&blocked_by_id)
        {
            task.blocked_by.push(blocked_by_id);
        }
        Ok(())
    }

    /// Removes the dependency edge `task_id -> blocked_by_id` if present.
    ///
    /// # Errors
    /// Returns [`DomainError::TaskNotFound`] if `task_id` does not exist.
    pub fn remove_dependency(
        &mut self,
        task_id: u64,
        blocked_by_id: u64,
    ) -> Result<(), DomainError> {
        let task = self
            .tasks
            .get_mut(&task_id)
            .ok_or(DomainError::TaskNotFound(task_id))?;
        task.blocked_by.retain(|&id| id != blocked_by_id);
        Ok(())
    }

    /// Returns `true` if `task_id` has at least one open (`!Completed && !Dropped`) blocker.
    #[must_use]
    pub fn is_task_blocked(&self, task_id: u64) -> bool {
        let Some(task) = self.tasks.get(&task_id) else {
            return false;
        };
        task.blocked_by.iter().any(|blocker_id| {
            self.tasks
                .get(blocker_id)
                .is_some_and(|blocker| blocker.status.is_open())
        })
    }

    /// Returns all task IDs in deterministic topological order (blockers before dependents).
    ///
    /// # Errors
    /// Returns [`DomainError::DependencyCycle`] if the graph contains a dependency cycle.
    pub fn topological_order(&self) -> Result<Vec<u64>, DomainError> {
        let mut in_degree: BTreeMap<u64, usize> = BTreeMap::new();
        let mut dependents: BTreeMap<u64, Vec<u64>> = BTreeMap::new();

        for (&id, task) in &self.tasks {
            let mut deg = 0_usize;
            for &blocker in &task.blocked_by {
                if self.tasks.contains_key(&blocker) {
                    deg += 1;
                    dependents.entry(blocker).or_default().push(id);
                }
            }
            in_degree.insert(id, deg);
        }

        let mut ready: BTreeSet<u64> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();

        let mut order = Vec::with_capacity(self.tasks.len());
        while let Some(id) = ready.pop_first() {
            order.push(id);
            if let Some(children) = dependents.get(&id) {
                for &child in children {
                    if let Some(deg) = in_degree.get_mut(&child) {
                        *deg = deg.saturating_sub(1);
                        if *deg == 0 {
                            ready.insert(child);
                        }
                    }
                }
            }
        }

        if order.len() != self.tasks.len() {
            return Err(DomainError::DependencyCycle);
        }
        Ok(order)
    }

    /// Returns all GTD-available tasks on `today`.
    ///
    /// A task is available when:
    /// - its status is actionable (`Inbox` or `Active`),
    /// - its owning project (if any) is `ProjectStatus::Active`,
    /// - it is not deferred (`defer_until <= today` or `None`),
    /// - it is not blocked by any incomplete task in `blocked_by`, and
    /// - if its owning project uses [`ProjectMode::Sequential`], it is the **first**
    ///   incomplete task in `(sort_order, id)` order for that project.
    #[must_use]
    pub fn available_tasks(&self, today: (i32, u8, u8)) -> Vec<&RichTask> {
        // Precompute the single eligible next-action ID for each Sequential project.
        let mut sequential_head: BTreeMap<u64, u64> = BTreeMap::new();
        for project in self.projects.values() {
            if project.mode == ProjectMode::Sequential && project.status == ProjectStatus::Active {
                let first_open = self
                    .tasks
                    .values()
                    .filter(|t| t.project_id == Some(project.id) && t.status.is_open())
                    .min_by_key(|t| (t.sort_order, t.id))
                    .map(|t| t.id);
                if let Some(head_id) = first_open {
                    sequential_head.insert(project.id, head_id);
                }
            }
        }

        let mut available: Vec<&RichTask> = self
            .tasks
            .values()
            .filter(|task| {
                if !task.status.is_actionable() {
                    return false;
                }
                if task.is_deferred_on(today) || self.is_task_blocked(task.id) {
                    return false;
                }
                if let Some(project_id) = task.project_id {
                    let Some(project) = self.projects.get(&project_id) else {
                        return false;
                    };
                    if project.status != ProjectStatus::Active {
                        return false;
                    }
                    if project.mode == ProjectMode::Sequential
                        && sequential_head.get(&project_id) != Some(&task.id)
                    {
                        return false;
                    }
                }
                true
            })
            .collect();

        available.sort_by_key(|t| (t.sort_order, t.id));
        available
    }

    fn can_reach_blocker(&self, start_id: u64, target_id: u64) -> bool {
        let mut stack = vec![start_id];
        let mut visited = BTreeSet::new();
        while let Some(curr) = stack.pop() {
            if curr == target_id {
                return true;
            }
            if !visited.insert(curr) {
                continue;
            }
            if let Some(task) = self.tasks.get(&curr) {
                for &next_blocker in &task.blocked_by {
                    if !visited.contains(&next_blocker) {
                        stack.push(next_blocker);
                    }
                }
            }
        }
        false
    }
}
