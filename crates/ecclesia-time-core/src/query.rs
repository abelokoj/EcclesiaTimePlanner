//! Smart views, Eisenhower Matrix, Kanban boards, "My Day" suggestions, GTD perspective
//! query parser/evaluator, and the Weekly Review Wizard.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::date::NaiveDay;
use crate::tasks::{
    DomainError, EnergyLevel, ProjectStatus, RichTask, TaskGraph, TaskStatus, is_date_after,
    is_date_before,
};
use crate::{DayBucket, Priority};

/// Number of days ahead a hard deadline is considered urgent for Eisenhower classification.
const URGENT_DEADLINE_HORIZON_DAYS: i64 = 2;

/// Number of days ahead inspected for upcoming deadlines in the Weekly Review.
const WEEKLY_REVIEW_HORIZON_DAYS: i64 = 7;

/// Eisenhower urgency/importance matrix quadrant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EisenhowerQuadrant {
    /// Urgent and important: execute immediately.
    DoFirst,
    /// Important but not urgent: schedule deep work time.
    Schedule,
    /// Urgent but not important: delegate or automate.
    Delegate,
    /// Neither urgent nor important: defer, drop, or eliminate.
    Eliminate,
}

impl EisenhowerQuadrant {
    /// Returns the display label for the quadrant.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::DoFirst => "Do First",
            Self::Schedule => "Schedule",
            Self::Delegate => "Delegate",
            Self::Eliminate => "Eliminate",
        }
    }
}

/// Classifies `task` into an [`EisenhowerQuadrant`], honoring `eisenhower_override` first.
#[must_use]
pub fn classify_eisenhower(task: &RichTask, today: (i32, u8, u8)) -> EisenhowerQuadrant {
    if let Some(explicit) = task.eisenhower_override {
        return explicit;
    }

    let important = matches!(task.priority, Priority::P1 | Priority::P2);

    let deadline_urgent = match (
        task.hard_deadline.and_then(|d| NaiveDay::try_from(d).ok()),
        NaiveDay::try_from(today).ok(),
    ) {
        (Some(deadline), Some(now)) => deadline.days_since(now) <= URGENT_DEADLINE_HORIZON_DAYS,
        (Some(deadline), None) => !is_date_after(deadline.to_tuple(), today),
        _ => false,
    };

    let do_date_urgent = task
        .do_date
        .is_some_and(|do_date| !is_date_after(do_date, today));

    let urgent = task.priority == Priority::P1 || deadline_urgent || do_date_urgent;

    match (urgent, important) {
        (true, true) => EisenhowerQuadrant::DoFirst,
        (false, true) => EisenhowerQuadrant::Schedule,
        (true, false) => EisenhowerQuadrant::Delegate,
        (false, false) => EisenhowerQuadrant::Eliminate,
    }
}

/// Partitioned open task IDs across the four Eisenhower Matrix quadrants.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EisenhowerMatrix {
    /// Urgent & important task IDs.
    pub do_first: Vec<u64>,
    /// Important & not urgent task IDs.
    pub schedule: Vec<u64>,
    /// Urgent & not important task IDs.
    pub delegate: Vec<u64>,
    /// Neither urgent nor important task IDs.
    pub eliminate: Vec<u64>,
}

impl EisenhowerMatrix {
    /// Builds an [`EisenhowerMatrix`] from all open tasks in `graph` on `today`.
    #[must_use]
    pub fn from_graph(graph: &TaskGraph, today: (i32, u8, u8)) -> Self {
        let mut matrix = Self::default();
        for task in graph.tasks() {
            if !task.status.is_open() {
                continue;
            }
            match classify_eisenhower(task, today) {
                EisenhowerQuadrant::DoFirst => matrix.do_first.push(task.id),
                EisenhowerQuadrant::Schedule => matrix.schedule.push(task.id),
                EisenhowerQuadrant::Delegate => matrix.delegate.push(task.id),
                EisenhowerQuadrant::Eliminate => matrix.eliminate.push(task.id),
            }
        }
        matrix
    }
}

/// Grouping axis for a [`KanbanBoard`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KanbanGroupBy {
    /// Group cards by GTD [`TaskStatus`].
    Status,
    /// Group cards by [`Priority`] (`P1`..`P4`).
    Priority,
    /// Group cards by [`Project`](crate::tasks::Project) (plus an unassigned lane).
    Project,
}

/// A single ordered column in a [`KanbanBoard`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanColumn {
    /// Stable machine key for the column.
    pub key: String,
    /// Display heading for the column.
    pub title: String,
    /// Ordered task identifiers in this column.
    pub task_ids: Vec<u64>,
}

/// Deterministic Kanban board view grouped by status, priority, or project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KanbanBoard {
    /// Axis used to partition tasks.
    pub group_by: KanbanGroupBy,
    /// Ordered columns.
    pub columns: Vec<KanbanColumn>,
}

impl KanbanBoard {
    /// Builds a [`KanbanBoard`] from `graph` grouped along `group_by`.
    #[must_use]
    pub fn build(graph: &TaskGraph, group_by: KanbanGroupBy) -> Self {
        let mut sorted_tasks: Vec<&RichTask> = graph.tasks().collect();
        sorted_tasks.sort_by_key(|t| (t.sort_order, t.id));

        let columns = match group_by {
            KanbanGroupBy::Status => {
                let mut lanes = vec![
                    KanbanColumn {
                        key: "inbox".to_owned(),
                        title: "Inbox".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "active".to_owned(),
                        title: "Active".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "waiting".to_owned(),
                        title: "Waiting For".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "someday".to_owned(),
                        title: "Someday".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "completed".to_owned(),
                        title: "Completed".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "dropped".to_owned(),
                        title: "Dropped".to_owned(),
                        task_ids: Vec::new(),
                    },
                ];
                for task in sorted_tasks {
                    let idx = match task.status {
                        TaskStatus::Inbox => 0,
                        TaskStatus::Active => 1,
                        TaskStatus::WaitingFor(_) => 2,
                        TaskStatus::Someday => 3,
                        TaskStatus::Completed => 4,
                        TaskStatus::Dropped => 5,
                    };
                    lanes[idx].task_ids.push(task.id);
                }
                lanes
            }
            KanbanGroupBy::Priority => {
                let mut lanes = vec![
                    KanbanColumn {
                        key: "P1".to_owned(),
                        title: "P1 Urgent".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "P2".to_owned(),
                        title: "P2 High".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "P3".to_owned(),
                        title: "P3 Medium".to_owned(),
                        task_ids: Vec::new(),
                    },
                    KanbanColumn {
                        key: "P4".to_owned(),
                        title: "P4 Standard".to_owned(),
                        task_ids: Vec::new(),
                    },
                ];
                for task in sorted_tasks {
                    let idx = match task.priority {
                        Priority::P1 => 0,
                        Priority::P2 => 1,
                        Priority::P3 => 2,
                        Priority::P4 => 3,
                    };
                    lanes[idx].task_ids.push(task.id);
                }
                lanes
            }
            KanbanGroupBy::Project => {
                let mut lanes = Vec::new();
                let mut project_indices: BTreeMap<u64, usize> = BTreeMap::new();
                for project in graph.projects() {
                    let idx = lanes.len();
                    project_indices.insert(project.id, idx);
                    lanes.push(KanbanColumn {
                        key: format!("project:{}", project.id),
                        title: project.title.clone(),
                        task_ids: Vec::new(),
                    });
                }
                let mut unassigned = Vec::new();
                for task in sorted_tasks {
                    if let Some(pid) = task.project_id
                        && let Some(&idx) = project_indices.get(&pid)
                    {
                        lanes[idx].task_ids.push(task.id);
                    } else {
                        unassigned.push(task.id);
                    }
                }
                if !unassigned.is_empty() || lanes.is_empty() {
                    lanes.push(KanbanColumn {
                        key: "unassigned".to_owned(),
                        title: "No Project".to_owned(),
                        task_ids: unassigned,
                    });
                }
                lanes
            }
        };

        Self { group_by, columns }
    }
}

/// Primary deterministic justification for surfacing a task in "My Day".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SuggestionReason {
    /// Task has a hard deadline in the past.
    OverdueDeadline {
        /// Whole calendar days past the hard deadline.
        days_overdue: u32,
    },
    /// Task's hard deadline is today.
    DueToday,
    /// Task had an earlier intended do-date and carried over unfinished.
    StaleCarryover {
        /// Whole calendar days since the original do-date.
        days_past_do_date: u32,
    },
    /// Task is explicitly planned for today.
    ScheduledToday,
    /// Task is marked `Priority::P1` and available now.
    UrgentPriority,
}

/// A single ranked candidate returned by [`suggest_for_today`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MyDaySuggestion {
    /// Suggested task ID.
    pub task_id: u64,
    /// Clear explanation of why this task was recommended.
    pub reason: SuggestionReason,
    /// Deterministic priority ranking score (higher surfaces first).
    pub score: u32,
}

/// Deterministically recommends tasks for the user's "My Day" slate.
///
/// Considers only GTD-available tasks on `today`, ranking overdue hard deadlines,
/// due-today deadlines, stale carryover tasks, scheduled-today tasks, and `P1` urgent tasks.
#[must_use]
pub fn suggest_for_today(
    graph: &TaskGraph,
    today: (i32, u8, u8),
    max_suggestions: usize,
) -> Vec<MyDaySuggestion> {
    if max_suggestions == 0 {
        return Vec::new();
    }
    let today_day = NaiveDay::try_from(today).ok();
    let mut suggestions = Vec::new();

    for task in graph.available_tasks(today) {
        let priority_tiebreak: u32 = match task.priority {
            Priority::P1 => 40,
            Priority::P2 => 30,
            Priority::P3 => 20,
            Priority::P4 => 10,
        };

        let candidate = if let Some(deadline) = task.hard_deadline {
            if is_date_before(deadline, today) {
                let days = match (NaiveDay::try_from(deadline).ok(), today_day) {
                    (Some(d), Some(t)) => u32::try_from(t.days_since(d).max(1)).unwrap_or(u32::MAX),
                    _ => 1,
                };
                Some((
                    1_000_u32
                        .saturating_add(days.min(365))
                        .saturating_add(priority_tiebreak),
                    SuggestionReason::OverdueDeadline { days_overdue: days },
                ))
            } else if deadline == today {
                Some((900 + priority_tiebreak, SuggestionReason::DueToday))
            } else {
                None
            }
        } else {
            None
        };

        let candidate = candidate.or_else(|| {
            if let Some(do_date) = task.do_date {
                if is_date_before(do_date, today) {
                    let days = match (NaiveDay::try_from(do_date).ok(), today_day) {
                        (Some(d), Some(t)) => {
                            u32::try_from(t.days_since(d).max(1)).unwrap_or(u32::MAX)
                        }
                        _ => 1,
                    };
                    return Some((
                        700_u32
                            .saturating_add(days.min(365))
                            .saturating_add(priority_tiebreak),
                        SuggestionReason::StaleCarryover {
                            days_past_do_date: days,
                        },
                    ));
                }
                if do_date == today {
                    return Some((600 + priority_tiebreak, SuggestionReason::ScheduledToday));
                }
            }
            if task.priority == Priority::P1 {
                return Some((500 + priority_tiebreak, SuggestionReason::UrgentPriority));
            }
            None
        });

        if let Some((score, reason)) = candidate {
            suggestions.push(MyDaySuggestion {
                task_id: task.id,
                reason,
                score,
            });
        }
    }

    suggestions.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.task_id.cmp(&b.task_id))
    });
    suggestions.truncate(max_suggestions);
    suggestions
}

/// Comparison operator used in [`QueryExpr`] predicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompareOp {
    /// Equality (`=` or `==`).
    Eq,
    /// Inequality (`!=`).
    Ne,
    /// Strictly less than (`<`).
    Lt,
    /// Less than or equal (`<=`).
    Le,
    /// Strictly greater than (`>`).
    Gt,
    /// Greater than or equal (`>=`).
    Ge,
}

impl CompareOp {
    /// Evaluates this operator against an [`Ordering`].
    #[must_use]
    pub const fn matches_ordering(self, ord: Ordering) -> bool {
        match self {
            Self::Eq => matches!(ord, Ordering::Equal),
            Self::Ne => !matches!(ord, Ordering::Equal),
            Self::Lt => matches!(ord, Ordering::Less),
            Self::Le => matches!(ord, Ordering::Less | Ordering::Equal),
            Self::Gt => matches!(ord, Ordering::Greater),
            Self::Ge => matches!(ord, Ordering::Greater | Ordering::Equal),
        }
    }
}

/// Status selector used inside perspective queries (ignoring `WaitingFor` inner string).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusFilter {
    /// Matches [`TaskStatus::Inbox`].
    Inbox,
    /// Matches [`TaskStatus::Active`].
    Active,
    /// Matches any [`TaskStatus::WaitingFor`].
    WaitingFor,
    /// Matches [`TaskStatus::Someday`].
    Someday,
    /// Matches [`TaskStatus::Completed`].
    Completed,
    /// Matches [`TaskStatus::Dropped`].
    Dropped,
}

impl StatusFilter {
    /// Returns whether `status` matches this filter.
    #[must_use]
    pub const fn matches(self, status: &TaskStatus) -> bool {
        matches!(
            (self, status),
            (Self::Inbox, TaskStatus::Inbox)
                | (Self::Active, TaskStatus::Active)
                | (Self::WaitingFor, TaskStatus::WaitingFor(_))
                | (Self::Someday, TaskStatus::Someday)
                | (Self::Completed, TaskStatus::Completed)
                | (Self::Dropped, TaskStatus::Dropped)
        )
    }
}

/// Abstract syntax tree for a GTD perspective filter expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryExpr {
    /// Matches every task (produced for an empty query string).
    All,
    /// Logical conjunction (`A AND B`).
    And(Box<Self>, Box<Self>),
    /// Logical disjunction (`A OR B`).
    Or(Box<Self>, Box<Self>),
    /// Logical negation (`NOT A`).
    Not(Box<Self>),
    /// Compares task priority (`priority <= P2` matches `P1` and `P2`).
    Priority {
        /// Comparison operator.
        op: CompareOp,
        /// Threshold priority.
        value: Priority,
    },
    /// Compares required energy level (`energy != high`).
    Energy {
        /// Comparison operator.
        op: CompareOp,
        /// Threshold energy level.
        value: EnergyLevel,
    },
    /// Compares GTD task status (`status = active` or `status != completed`).
    Status {
        /// Comparison operator (`Eq` or `Ne`).
        op: CompareOp,
        /// Status category.
        value: StatusFilter,
    },
    /// Compares day bucket (`bucket = morning`).
    Bucket {
        /// Comparison operator (`Eq` or `Ne`).
        op: CompareOp,
        /// Target bucket.
        value: DayBucket,
    },
    /// Compares effort estimate in minutes (`estimate <= 30`).
    EstimateMinutes {
        /// Comparison operator.
        op: CompareOp,
        /// Minute threshold.
        value: u16,
    },
    /// Matches a task carrying the given tag (`tag:#work` or `tag:work`).
    Tag(String),
    /// Matches a task belonging to a project by ID or case-insensitive title.
    Project(String),
    /// Matches a task belonging to an area by ID or case-insensitive name.
    Area(String),
    /// Matches a case-insensitive substring in task title or Markdown notes.
    Text(String),
    /// Matches tasks currently blocked by at least one open dependency.
    Blocked,
    /// Matches tasks currently surfaced by [`TaskGraph::available_tasks`].
    Available,
    /// Matches open tasks whose hard deadline is strictly before `today`.
    Overdue,
    /// Matches tasks deferred past `today`.
    Deferred,
    /// Matches tasks that have a hard deadline set.
    HasDeadline,
}

/// Sort key for [`PerspectiveQuery`] results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SortBy {
    /// Sort by task priority (`P1` first in ascending order).
    #[default]
    Priority,
    /// Sort by hard deadline (earliest first; tasks without deadlines last).
    DueDate,
    /// Sort by intended do-date (earliest first; tasks without do-dates last).
    DoDate,
    /// Sort by effort estimate in minutes.
    EstimateMinutes,
    /// Sort lexicographically by lowercase title.
    Title,
    /// Sort by stable task identifier.
    Id,
}

/// Sort direction for [`PerspectiveQuery`] results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SortDirection {
    /// Smallest / highest-priority / earliest first.
    #[default]
    Ascending,
    /// Largest / lowest-priority / latest first.
    Descending,
}

/// Grouping dimension for [`PerspectiveQuery`] results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum GroupBy {
    /// Single flat result group.
    #[default]
    None,
    /// Group by priority badge (`P1`..`P4`).
    Priority,
    /// Group by GTD status label.
    Status,
    /// Group by project title (or `"No Project"`).
    Project,
    /// Group by area name (or `"No Area"`).
    Area,
    /// Group by day bucket (`Morning`, `Afternoon`, `This Evening`).
    Bucket,
    /// Group by energy level (`Low`, `Medium`, `High`).
    Energy,
}

/// A single group produced by [`PerspectiveQuery::evaluate_grouped`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerspectiveGroup<'a> {
    /// Group display heading.
    pub label: String,
    /// Tasks belonging to this group in sorted order.
    pub tasks: Vec<&'a RichTask>,
}

/// Parsed GTD perspective query with AST filter, sort order, and grouping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerspectiveQuery {
    /// Root filter expression AST.
    pub expr: QueryExpr,
    /// Primary sort key.
    pub sort_by: SortBy,
    /// Sort direction.
    pub sort_direction: SortDirection,
    /// Output grouping dimension.
    pub group_by: GroupBy,
}

impl Default for PerspectiveQuery {
    fn default() -> Self {
        Self {
            expr: QueryExpr::All,
            sort_by: SortBy::Priority,
            sort_direction: SortDirection::Ascending,
            group_by: GroupBy::None,
        }
    }
}

impl PerspectiveQuery {
    /// Parses a perspective query string such as
    /// `"priority <= P2 AND energy != high AND NOT blocked AND tag:#work"`.
    ///
    /// Supports boolean operators `AND`, `OR`, `NOT`, parentheses, comparisons
    /// (`=`, `==`, `!=`, `<`, `<=`, `>`, `>=`, `:`), and optional trailing
    /// `SORT BY <field> [ASC|DESC]` and `GROUP BY <field>` clauses.
    ///
    /// # Errors
    /// Returns [`DomainError::QueryParse`] on syntax errors or invalid field values.
    pub fn parse(input: &str) -> Result<Self, DomainError> {
        let tokens = tokenize(input)?;
        if tokens.is_empty() {
            return Ok(Self::default());
        }
        let mut parser = QueryParser::new(tokens);
        let expr = if parser.peek_is_clause_start() {
            QueryExpr::All
        } else {
            parser.parse_or()?
        };

        let mut sort_by = SortBy::Priority;
        let mut sort_direction = SortDirection::Ascending;
        let mut group_by = GroupBy::None;

        while !parser.is_eof() {
            if parser.consume_keyword("SORT") {
                parser.expect_keyword("BY")?;
                sort_by = parser.parse_sort_by()?;
                if parser.consume_keyword("ASC") {
                    sort_direction = SortDirection::Ascending;
                } else if parser.consume_keyword("DESC") {
                    sort_direction = SortDirection::Descending;
                }
            } else if parser.consume_keyword("GROUP") {
                parser.expect_keyword("BY")?;
                group_by = parser.parse_group_by()?;
            } else {
                let (pos, tok) = parser.current_pos_and_desc();
                return Err(DomainError::QueryParse {
                    position: pos,
                    message: format!("unexpected token {tok}"),
                });
            }
        }

        Ok(Self {
            expr,
            sort_by,
            sort_direction,
            group_by,
        })
    }

    /// Returns a copy configured with `sort_by` and `sort_direction`.
    #[must_use]
    pub const fn with_sort(mut self, sort_by: SortBy, sort_direction: SortDirection) -> Self {
        self.sort_by = sort_by;
        self.sort_direction = sort_direction;
        self
    }

    /// Returns a copy configured with `group_by`.
    #[must_use]
    pub const fn with_group_by(mut self, group_by: GroupBy) -> Self {
        self.group_by = group_by;
        self
    }

    /// Evaluates this perspective against `graph` on `today` and returns matching tasks
    /// in sorted order.
    #[must_use]
    pub fn evaluate<'a>(&self, graph: &'a TaskGraph, today: (i32, u8, u8)) -> Vec<&'a RichTask> {
        let available_ids: BTreeSet<u64> = graph
            .available_tasks(today)
            .into_iter()
            .map(|t| t.id)
            .collect();

        let mut matched: Vec<&RichTask> = graph
            .tasks()
            .filter(|task| eval_expr(&self.expr, task, graph, today, &available_ids))
            .collect();

        matched.sort_by(|a, b| {
            let ord = compare_tasks(a, b, self.sort_by);
            let directed = match self.sort_direction {
                SortDirection::Ascending => ord,
                SortDirection::Descending => ord.reverse(),
            };
            directed.then_with(|| a.id.cmp(&b.id))
        });

        matched
    }

    /// Evaluates and partitions matching tasks according to [`Self::group_by`].
    #[must_use]
    pub fn evaluate_grouped<'a>(
        &self,
        graph: &'a TaskGraph,
        today: (i32, u8, u8),
    ) -> Vec<PerspectiveGroup<'a>> {
        let tasks = self.evaluate(graph, today);
        if self.group_by == GroupBy::None {
            return vec![PerspectiveGroup {
                label: "All".to_owned(),
                tasks,
            }];
        }

        let mut groups: BTreeMap<(u8, String), Vec<&'a RichTask>> = BTreeMap::new();
        for task in tasks {
            let key = group_key(task, graph, self.group_by);
            groups.entry(key).or_default().push(task);
        }

        groups
            .into_iter()
            .map(|((_, label), group_tasks)| PerspectiveGroup {
                label,
                tasks: group_tasks,
            })
            .collect()
    }
}

impl FromStr for PerspectiveQuery {
    type Err = DomainError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

fn eval_expr(
    expr: &QueryExpr,
    task: &RichTask,
    graph: &TaskGraph,
    today: (i32, u8, u8),
    available_ids: &BTreeSet<u64>,
) -> bool {
    match expr {
        QueryExpr::All => true,
        QueryExpr::And(lhs, rhs) => {
            eval_expr(lhs, task, graph, today, available_ids)
                && eval_expr(rhs, task, graph, today, available_ids)
        }
        QueryExpr::Or(lhs, rhs) => {
            eval_expr(lhs, task, graph, today, available_ids)
                || eval_expr(rhs, task, graph, today, available_ids)
        }
        QueryExpr::Not(inner) => !eval_expr(inner, task, graph, today, available_ids),
        QueryExpr::Priority { op, value } => op.matches_ordering(task.priority.cmp(value)),
        QueryExpr::Energy { op, value } => op.matches_ordering(task.energy.cmp(value)),
        QueryExpr::Status { op, value } => {
            let matches = value.matches(&task.status);
            match op {
                CompareOp::Eq => matches,
                CompareOp::Ne => !matches,
                _ => false,
            }
        }
        QueryExpr::Bucket { op, value } => {
            let matches = task.bucket == *value;
            match op {
                CompareOp::Eq => matches,
                CompareOp::Ne => !matches,
                _ => false,
            }
        }
        QueryExpr::EstimateMinutes { op, value } => task
            .estimate_minutes
            .is_some_and(|est| op.matches_ordering(est.cmp(value))),
        QueryExpr::Tag(tag) => task.has_tag(tag),
        QueryExpr::Project(needle) => {
            let Some(pid) = task.project_id else {
                return false;
            };
            if needle.parse::<u64>().ok() == Some(pid) {
                return true;
            }
            graph
                .project(pid)
                .is_some_and(|p| p.title.eq_ignore_ascii_case(needle))
        }
        QueryExpr::Area(needle) => {
            let Some(aid) = task.area_id else {
                return false;
            };
            if needle.parse::<u64>().ok() == Some(aid) {
                return true;
            }
            graph
                .area(aid)
                .is_some_and(|a| a.name.eq_ignore_ascii_case(needle))
        }
        QueryExpr::Text(needle) => {
            let lower = needle.to_ascii_lowercase();
            task.title.to_ascii_lowercase().contains(&lower)
                || task.notes_markdown.to_ascii_lowercase().contains(&lower)
        }
        QueryExpr::Blocked => graph.is_task_blocked(task.id),
        QueryExpr::Available => available_ids.contains(&task.id),
        QueryExpr::Overdue => task.is_overdue_on(today),
        QueryExpr::Deferred => task.is_deferred_on(today),
        QueryExpr::HasDeadline => task.hard_deadline.is_some(),
    }
}

fn compare_tasks(a: &RichTask, b: &RichTask, sort_by: SortBy) -> Ordering {
    match sort_by {
        SortBy::Priority => a.priority.cmp(&b.priority),
        SortBy::DueDate => compare_optional_dates(a.hard_deadline, b.hard_deadline),
        SortBy::DoDate => compare_optional_dates(a.do_date, b.do_date),
        SortBy::EstimateMinutes => compare_optional_u16(a.estimate_minutes, b.estimate_minutes),
        SortBy::Title => a
            .title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase()),
        SortBy::Id => a.id.cmp(&b.id),
    }
}

fn compare_optional_dates(a: Option<(i32, u8, u8)>, b: Option<(i32, u8, u8)>) -> Ordering {
    match (a, b) {
        (Some(da), Some(db)) => da.cmp(&db),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_optional_u16(a: Option<u16>, b: Option<u16>) -> Ordering {
    match (a, b) {
        (Some(va), Some(vb)) => va.cmp(&vb),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn group_key(task: &RichTask, graph: &TaskGraph, group_by: GroupBy) -> (u8, String) {
    match group_by {
        GroupBy::None => (0, "All".to_owned()),
        GroupBy::Priority => {
            let ord = match task.priority {
                Priority::P1 => 0,
                Priority::P2 => 1,
                Priority::P3 => 2,
                Priority::P4 => 3,
            };
            (ord, task.priority.badge().to_owned())
        }
        GroupBy::Status => match &task.status {
            TaskStatus::Inbox => (0, "Inbox".to_owned()),
            TaskStatus::Active => (1, "Active".to_owned()),
            TaskStatus::WaitingFor(_) => (2, "Waiting For".to_owned()),
            TaskStatus::Someday => (3, "Someday".to_owned()),
            TaskStatus::Completed => (4, "Completed".to_owned()),
            TaskStatus::Dropped => (5, "Dropped".to_owned()),
        },
        GroupBy::Project => match task.project_id.and_then(|id| graph.project(id)) {
            Some(project) => (0, project.title.clone()),
            None => (1, "No Project".to_owned()),
        },
        GroupBy::Area => match task.area_id.and_then(|id| graph.area(id)) {
            Some(area) => (0, area.name.clone()),
            None => (1, "No Area".to_owned()),
        },
        GroupBy::Bucket => {
            let ord = match task.bucket {
                DayBucket::Morning => 0,
                DayBucket::Afternoon => 1,
                DayBucket::Evening => 2,
            };
            (ord, task.bucket.label().to_owned())
        }
        GroupBy::Energy => {
            let ord = match task.energy {
                EnergyLevel::High => 0,
                EnergyLevel::Medium => 1,
                EnergyLevel::Low => 2,
            };
            (ord, task.energy.label().to_owned())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    LParen,
    RParen,
    Colon,
    Op(CompareOp),
    Ident(String),
    Quoted(String),
}

#[derive(Debug, Clone)]
struct Token {
    pos: usize,
    kind: TokenKind,
}

fn tokenize(input: &str) -> Result<Vec<Token>, DomainError> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0_usize;

    while i < bytes.len() {
        let ch = bytes[i];
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        match ch {
            b'(' => {
                tokens.push(Token {
                    pos: start,
                    kind: TokenKind::LParen,
                });
                i += 1;
            }
            b')' => {
                tokens.push(Token {
                    pos: start,
                    kind: TokenKind::RParen,
                });
                i += 1;
            }
            b':' => {
                tokens.push(Token {
                    pos: start,
                    kind: TokenKind::Colon,
                });
                i += 1;
            }
            b'=' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    i += 2;
                } else {
                    i += 1;
                }
                tokens.push(Token {
                    pos: start,
                    kind: TokenKind::Op(CompareOp::Eq),
                });
            }
            b'!' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    tokens.push(Token {
                        pos: start,
                        kind: TokenKind::Op(CompareOp::Ne),
                    });
                    i += 2;
                } else {
                    return Err(DomainError::QueryParse {
                        position: start,
                        message: "expected '=' after '!'".to_owned(),
                    });
                }
            }
            b'<' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    tokens.push(Token {
                        pos: start,
                        kind: TokenKind::Op(CompareOp::Le),
                    });
                    i += 2;
                } else {
                    tokens.push(Token {
                        pos: start,
                        kind: TokenKind::Op(CompareOp::Lt),
                    });
                    i += 1;
                }
            }
            b'>' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    tokens.push(Token {
                        pos: start,
                        kind: TokenKind::Op(CompareOp::Ge),
                    });
                    i += 2;
                } else {
                    tokens.push(Token {
                        pos: start,
                        kind: TokenKind::Op(CompareOp::Gt),
                    });
                    i += 1;
                }
            }
            b'"' | b'\'' => {
                let quote = ch;
                i += 1;
                let content_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                if i >= bytes.len() {
                    return Err(DomainError::QueryParse {
                        position: start,
                        message: "unterminated quoted string".to_owned(),
                    });
                }
                let text = input[content_start..i].to_owned();
                i += 1;
                tokens.push(Token {
                    pos: start,
                    kind: TokenKind::Quoted(text),
                });
            }
            _ => {
                while i < bytes.len() {
                    let b = bytes[i];
                    if b.is_ascii_whitespace()
                        || matches!(b, b'(' | b')' | b':' | b'=' | b'!' | b'<' | b'>')
                    {
                        break;
                    }
                    i += 1;
                }
                let ident = input[start..i].to_owned();
                tokens.push(Token {
                    pos: start,
                    kind: TokenKind::Ident(ident),
                });
            }
        }
    }

    Ok(tokens)
}

struct QueryParser {
    tokens: Vec<Token>,
    cursor: usize,
}

impl QueryParser {
    const fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, cursor: 0 }
    }

    fn is_eof(&self) -> bool {
        self.cursor >= self.tokens.len()
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor)
    }

    fn peek_is_clause_start(&self) -> bool {
        matches!(
            self.peek().map(|t| &t.kind),
            Some(TokenKind::Ident(s))
                if s.eq_ignore_ascii_case("SORT") || s.eq_ignore_ascii_case("GROUP")
        )
    }

    fn current_pos_and_desc(&self) -> (usize, String) {
        match self.peek() {
            Some(tok) => (tok.pos, format!("{:?}", tok.kind)),
            None => (
                self.tokens.last().map_or(0, |t| t.pos),
                "end of input".to_owned(),
            ),
        }
    }

    fn consume_keyword(&mut self, kw: &str) -> bool {
        if let Some(Token {
            kind: TokenKind::Ident(s),
            ..
        }) = self.peek()
            && s.eq_ignore_ascii_case(kw)
        {
            self.cursor += 1;
            return true;
        }
        false
    }

    fn expect_keyword(&mut self, kw: &str) -> Result<(), DomainError> {
        if self.consume_keyword(kw) {
            Ok(())
        } else {
            let (pos, desc) = self.current_pos_and_desc();
            Err(DomainError::QueryParse {
                position: pos,
                message: format!("expected '{kw}', found {desc}"),
            })
        }
    }

    fn parse_or(&mut self) -> Result<QueryExpr, DomainError> {
        let mut lhs = self.parse_and()?;
        while self.consume_keyword("OR") {
            let rhs = self.parse_and()?;
            lhs = QueryExpr::Or(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<QueryExpr, DomainError> {
        let mut lhs = self.parse_not()?;
        while self.consume_keyword("AND") {
            let rhs = self.parse_not()?;
            lhs = QueryExpr::And(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> Result<QueryExpr, DomainError> {
        if self.consume_keyword("NOT") {
            let inner = self.parse_not()?;
            return Ok(QueryExpr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<QueryExpr, DomainError> {
        let Some(tok) = self.peek().cloned() else {
            let (pos, _) = self.current_pos_and_desc();
            return Err(DomainError::QueryParse {
                position: pos,
                message: "unexpected end of query expression".to_owned(),
            });
        };

        match tok.kind {
            TokenKind::LParen => {
                self.cursor += 1;
                let inner = self.parse_or()?;
                match self.peek() {
                    Some(Token {
                        kind: TokenKind::RParen,
                        ..
                    }) => {
                        self.cursor += 1;
                        Ok(inner)
                    }
                    _ => {
                        let (pos, desc) = self.current_pos_and_desc();
                        Err(DomainError::QueryParse {
                            position: pos,
                            message: format!("expected ')', found {desc}"),
                        })
                    }
                }
            }
            TokenKind::Ident(ident) => {
                self.cursor += 1;
                self.parse_predicate(tok.pos, &ident)
            }
            other => Err(DomainError::QueryParse {
                position: tok.pos,
                message: format!("expected predicate or '(', found {other:?}"),
            }),
        }
    }

    fn parse_predicate(&mut self, pos: usize, field: &str) -> Result<QueryExpr, DomainError> {
        match field.to_ascii_lowercase().as_str() {
            "blocked" => Ok(QueryExpr::Blocked),
            "available" => Ok(QueryExpr::Available),
            "overdue" => Ok(QueryExpr::Overdue),
            "deferred" => Ok(QueryExpr::Deferred),
            "priority" => {
                let op = self.expect_op_or_colon()?;
                let (vpos, raw) = self.expect_value()?;
                let value = parse_priority(&raw, vpos)?;
                Ok(QueryExpr::Priority { op, value })
            }
            "energy" => {
                let op = self.expect_op_or_colon()?;
                let (vpos, raw) = self.expect_value()?;
                let value = EnergyLevel::from_str(&raw).map_err(|_| DomainError::QueryParse {
                    position: vpos,
                    message: format!("invalid energy value '{raw}'"),
                })?;
                Ok(QueryExpr::Energy { op, value })
            }
            "status" => {
                let op = self.expect_equality_op_or_colon()?;
                let (vpos, raw) = self.expect_value()?;
                let value = parse_status_filter(&raw, vpos)?;
                Ok(QueryExpr::Status { op, value })
            }
            "bucket" => {
                let op = self.expect_equality_op_or_colon()?;
                let (vpos, raw) = self.expect_value()?;
                let value = parse_bucket(&raw, vpos)?;
                Ok(QueryExpr::Bucket { op, value })
            }
            "estimate" | "estimate_minutes" => {
                let op = self.expect_op_or_colon()?;
                let (vpos, raw) = self.expect_value()?;
                let value = raw.parse::<u16>().map_err(|_| DomainError::QueryParse {
                    position: vpos,
                    message: format!("invalid minute estimate '{raw}'"),
                })?;
                Ok(QueryExpr::EstimateMinutes { op, value })
            }
            "tag" => {
                self.expect_colon_or_eq()?;
                let (_, raw) = self.expect_value()?;
                let cleaned = raw.trim_start_matches('#').to_owned();
                Ok(QueryExpr::Tag(cleaned))
            }
            "project" => {
                self.expect_colon_or_eq()?;
                let (_, raw) = self.expect_value()?;
                Ok(QueryExpr::Project(raw))
            }
            "area" => {
                self.expect_colon_or_eq()?;
                let (_, raw) = self.expect_value()?;
                Ok(QueryExpr::Area(raw))
            }
            "text" => {
                self.expect_colon_or_eq()?;
                let (_, raw) = self.expect_value()?;
                Ok(QueryExpr::Text(raw))
            }
            "has" => {
                self.expect_colon_or_eq()?;
                let (vpos, raw) = self.expect_value()?;
                if raw.eq_ignore_ascii_case("deadline") {
                    Ok(QueryExpr::HasDeadline)
                } else {
                    Err(DomainError::QueryParse {
                        position: vpos,
                        message: format!("unsupported has:{raw} predicate"),
                    })
                }
            }
            _ => Err(DomainError::QueryParse {
                position: pos,
                message: format!("unknown query predicate '{field}'"),
            }),
        }
    }

    fn expect_op_or_colon(&mut self) -> Result<CompareOp, DomainError> {
        match self.peek().cloned() {
            Some(Token {
                kind: TokenKind::Op(op),
                ..
            }) => {
                self.cursor += 1;
                Ok(op)
            }
            Some(Token {
                kind: TokenKind::Colon,
                ..
            }) => {
                self.cursor += 1;
                Ok(CompareOp::Eq)
            }
            _ => {
                let (pos, desc) = self.current_pos_and_desc();
                Err(DomainError::QueryParse {
                    position: pos,
                    message: format!("expected comparison operator or ':', found {desc}"),
                })
            }
        }
    }

    fn expect_equality_op_or_colon(&mut self) -> Result<CompareOp, DomainError> {
        let pos = self.peek().map_or(0, |t| t.pos);
        let op = self.expect_op_or_colon()?;
        if matches!(op, CompareOp::Eq | CompareOp::Ne) {
            Ok(op)
        } else {
            Err(DomainError::QueryParse {
                position: pos,
                message: "only '=' and '!=' are valid for this field".to_owned(),
            })
        }
    }

    fn expect_colon_or_eq(&mut self) -> Result<(), DomainError> {
        match self.peek() {
            Some(Token {
                kind: TokenKind::Colon | TokenKind::Op(CompareOp::Eq),
                ..
            }) => {
                self.cursor += 1;
                Ok(())
            }
            _ => {
                let (pos, desc) = self.current_pos_and_desc();
                Err(DomainError::QueryParse {
                    position: pos,
                    message: format!("expected ':' or '=', found {desc}"),
                })
            }
        }
    }

    fn expect_value(&mut self) -> Result<(usize, String), DomainError> {
        match self.peek().cloned() {
            Some(Token {
                pos,
                kind: TokenKind::Ident(s) | TokenKind::Quoted(s),
            }) => {
                self.cursor += 1;
                Ok((pos, s))
            }
            _ => {
                let (pos, desc) = self.current_pos_and_desc();
                Err(DomainError::QueryParse {
                    position: pos,
                    message: format!("expected value, found {desc}"),
                })
            }
        }
    }

    fn parse_sort_by(&mut self) -> Result<SortBy, DomainError> {
        let (pos, raw) = self.expect_value()?;
        match raw.to_ascii_lowercase().as_str() {
            "priority" => Ok(SortBy::Priority),
            "due" | "duedate" | "due_date" | "deadline" => Ok(SortBy::DueDate),
            "do" | "dodate" | "do_date" => Ok(SortBy::DoDate),
            "estimate" | "estimate_minutes" => Ok(SortBy::EstimateMinutes),
            "title" => Ok(SortBy::Title),
            "id" => Ok(SortBy::Id),
            _ => Err(DomainError::QueryParse {
                position: pos,
                message: format!("unknown SORT BY field '{raw}'"),
            }),
        }
    }

    fn parse_group_by(&mut self) -> Result<GroupBy, DomainError> {
        let (pos, raw) = self.expect_value()?;
        match raw.to_ascii_lowercase().as_str() {
            "none" => Ok(GroupBy::None),
            "priority" => Ok(GroupBy::Priority),
            "status" => Ok(GroupBy::Status),
            "project" => Ok(GroupBy::Project),
            "area" => Ok(GroupBy::Area),
            "bucket" => Ok(GroupBy::Bucket),
            "energy" => Ok(GroupBy::Energy),
            _ => Err(DomainError::QueryParse {
                position: pos,
                message: format!("unknown GROUP BY field '{raw}'"),
            }),
        }
    }
}

fn parse_priority(raw: &str, pos: usize) -> Result<Priority, DomainError> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "P1" | "1" => Ok(Priority::P1),
        "P2" | "2" => Ok(Priority::P2),
        "P3" | "3" => Ok(Priority::P3),
        "P4" | "4" => Ok(Priority::P4),
        _ => Err(DomainError::QueryParse {
            position: pos,
            message: format!("invalid priority '{raw}' (expected P1..P4)"),
        }),
    }
}

fn parse_status_filter(raw: &str, pos: usize) -> Result<StatusFilter, DomainError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "inbox" => Ok(StatusFilter::Inbox),
        "active" => Ok(StatusFilter::Active),
        "waiting" | "waiting_for" | "waitingfor" => Ok(StatusFilter::WaitingFor),
        "someday" => Ok(StatusFilter::Someday),
        "completed" | "done" => Ok(StatusFilter::Completed),
        "dropped" | "cancelled" => Ok(StatusFilter::Dropped),
        _ => Err(DomainError::QueryParse {
            position: pos,
            message: format!("invalid status '{raw}'"),
        }),
    }
}

fn parse_bucket(raw: &str, pos: usize) -> Result<DayBucket, DomainError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "morning" => Ok(DayBucket::Morning),
        "afternoon" => Ok(DayBucket::Afternoon),
        "evening" | "this_evening" => Ok(DayBucket::Evening),
        _ => Err(DomainError::QueryParse {
            position: pos,
            message: format!("invalid bucket '{raw}'"),
        }),
    }
}

/// Summary of an active project that has passed its GTD review interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaleProject {
    /// Project identifier.
    pub project_id: u64,
    /// Project title.
    pub title: String,
    /// Whole days since `last_reviewed_date`, or `None` if never reviewed.
    pub days_since_review: Option<u32>,
    /// Configured review interval in days.
    pub review_interval_days: u16,
}

/// Snapshot powering the GTD Weekly Review Wizard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyReviewState {
    /// Reference date for computing staleness, overdue status, and upcoming deadlines.
    pub as_of: NaiveDay,
    /// Active projects past their configured `review_interval_days`.
    pub stale_projects: Vec<StaleProject>,
    /// Unprocessed tasks still sitting in [`TaskStatus::Inbox`].
    pub inbox_task_ids: Vec<u64>,
    /// Count of inbox tasks awaiting clarification.
    pub inbox_count: usize,
    /// Open tasks whose hard deadline is strictly before `as_of`.
    pub overdue_task_ids: Vec<u64>,
    /// Open tasks whose hard deadline falls within `as_of..=as_of+7 days`.
    pub upcoming_7day_deadline_ids: Vec<u64>,
    /// Open tasks currently delegated or in [`TaskStatus::WaitingFor`].
    pub waiting_for_task_ids: Vec<u64>,
}

impl WeeklyReviewState {
    /// Computes the Weekly Review checklist snapshot from `graph` as of `today`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidDate`] if `today` is not a valid Gregorian date.
    pub fn compute(graph: &TaskGraph, today: (i32, u8, u8)) -> Result<Self, DomainError> {
        let as_of = NaiveDay::try_from(today)?;
        let horizon = as_of.add_days(WEEKLY_REVIEW_HORIZON_DAYS);

        let mut stale_projects = Vec::new();
        for project in graph.projects() {
            if project.status == ProjectStatus::Active && project.is_stale_for_review(as_of) {
                let days_since_review = project
                    .last_reviewed_date
                    .and_then(|d| NaiveDay::try_from(d).ok())
                    .map(|last| u32::try_from(as_of.days_since(last).max(0)).unwrap_or(u32::MAX));
                stale_projects.push(StaleProject {
                    project_id: project.id,
                    title: project.title.clone(),
                    days_since_review,
                    review_interval_days: project.review_interval_days,
                });
            }
        }

        let mut inbox_task_ids = Vec::new();
        let mut overdue_task_ids = Vec::new();
        let mut upcoming_7day_deadline_ids = Vec::new();
        let mut waiting_for_task_ids = Vec::new();

        for task in graph.tasks() {
            if matches!(task.status, TaskStatus::Inbox) {
                inbox_task_ids.push(task.id);
            }
            if matches!(task.status, TaskStatus::WaitingFor(_)) {
                waiting_for_task_ids.push(task.id);
            }
            if task.status.is_open()
                && let Some(deadline_tuple) = task.hard_deadline
                && let Ok(deadline) = NaiveDay::try_from(deadline_tuple)
            {
                if deadline < as_of {
                    overdue_task_ids.push(task.id);
                } else if deadline <= horizon {
                    upcoming_7day_deadline_ids.push(task.id);
                }
            }
        }

        let inbox_count = inbox_task_ids.len();
        Ok(Self {
            as_of,
            stale_projects,
            inbox_task_ids,
            inbox_count,
            overdue_task_ids,
            upcoming_7day_deadline_ids,
            waiting_for_task_ids,
        })
    }
}
