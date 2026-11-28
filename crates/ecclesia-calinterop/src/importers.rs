//! Migration importers for Todoist CSV, TickTick backup CSV, TaskPaper/Things/OmniFocus,
//! and Streakpaper/Loop Habit Tracker JSON, plus lossless JSON & ICS workspace exporters.

use std::collections::BTreeMap;
use std::str::FromStr;

use ecclesia_time_core::{
    ChecklistItem, Habit, HabitEntry, HabitEntryKind, HabitKind, HabitSchedule, HabitTracker,
    NaiveDay, Priority, Project, ProjectMode, ProjectSection, RichTask, TaskGraph, TaskStatus,
    TimeBlock, WEEKDAY_FRI, WEEKDAY_MON, WEEKDAY_SAT, WEEKDAY_SUN, WEEKDAY_THU, WEEKDAY_TUE,
    WEEKDAY_WED,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ics::{IcsCalendar, generate_ics, rich_task_to_ics_todo, time_block_to_ics_event};

/// Current schema version written to lossless [`WorkspaceExportBundle`] JSON files.
const BUNDLE_SCHEMA_VERSION: u32 = 1;

/// Errors returned by migration importers and lossless exporters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    /// CSV input was empty or lacked expected column headers.
    #[error("invalid csv header: {0}")]
    InvalidCsvHeader(String),
    /// CSV input contained malformed quotes or truncated records.
    #[error("malformed csv payload: {0}")]
    MalformedCsv(String),
    /// JSON input failed deserialization or schema validation.
    #[error("invalid json payload: {0}")]
    InvalidJson(String),
    /// A habit, task, or schedule failed domain validation.
    #[error("domain validation error: {0}")]
    Domain(String),
    /// Unsupported bundle schema version during lossless import.
    #[error("unsupported export bundle schema version {0}")]
    UnsupportedSchemaVersion(u32),
}

/// Output of importing a Todoist CSV export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoistImportResult {
    /// Imported sections encountered in the CSV.
    pub sections: Vec<ProjectSection>,
    /// Imported tasks preserving indentation hierarchy, priorities, descriptions, and dates.
    pub tasks: Vec<RichTask>,
    /// Count of blank or unrecognized separator rows skipped cleanly.
    pub skipped_rows: usize,
}

/// Output of importing a TickTick backup CSV export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TickTickImportResult {
    /// Projects synthesized from unique TickTick `Folder Name` / `List Name` pairs.
    pub projects: Vec<Project>,
    /// Imported tasks with checklists, tags, priority, status, and due/start dates.
    pub tasks: Vec<RichTask>,
    /// Count of metadata banner or empty rows skipped cleanly.
    pub skipped_rows: usize,
}

/// Output of importing a TaskPaper / Things / OmniFocus outline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPaperImportResult {
    /// Projects parsed from `Project:` headings.
    pub projects: Vec<Project>,
    /// Tasks parsed from `- Task` lines with nested subtasks, `@due`/`@defer` dates, tags, and notes.
    pub tasks: Vec<RichTask>,
}

/// Output of importing a Streakpaper or Loop Habit Tracker JSON archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitImportResult {
    /// Imported habits in deterministic ID order.
    pub habits: Vec<Habit>,
    /// Imported `(habit_id, HabitEntry)` check-off and grace-day records.
    pub entries: Vec<(u64, HabitEntry)>,
    /// Ready-to-use [`HabitTracker`] preloaded with all imported habits and entries.
    pub tracker: HabitTracker,
}

/// A [`TimeBlock`] anchored to its calendar date and optional IANA timezone for
/// lossless JSON and RFC 5545 ICS export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedTimeBlock {
    /// Calendar day on which the block occurs.
    pub date: NaiveDay,
    /// Optional IANA timezone identifier (e.g. `"America/New_York"`).
    pub tz_id: Option<String>,
    /// Underlying timeline block.
    pub block: TimeBlock,
}

/// Complete, lossless portability snapshot of tasks, projects, timeline blocks, and habits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceExportBundle {
    /// Schema format version (`1`).
    pub schema_version: u32,
    /// Optional UTC export timestamp in milliseconds since Unix epoch.
    pub exported_at_utc_ms: Option<i64>,
    /// Full GTD task, area, project, and dependency graph.
    pub task_graph: TaskGraph,
    /// Scheduled timeline blocks with date and optional timezone metadata.
    pub time_blocks: Vec<ExportedTimeBlock>,
    /// Full habit definitions and historical check-off entries.
    pub habit_tracker: HabitTracker,
}

impl Default for WorkspaceExportBundle {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceExportBundle {
    /// Creates an empty v1 [`WorkspaceExportBundle`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            schema_version: BUNDLE_SCHEMA_VERSION,
            exported_at_utc_ms: None,
            task_graph: TaskGraph::new(),
            time_blocks: Vec::new(),
            habit_tracker: HabitTracker::new(),
        }
    }
}

/// Imports tasks, sections, subtask indents, priorities (1–4), descriptions, and dates
/// from a Todoist CSV export.
///
/// Expects standard Todoist columns:
/// `TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,AUTHOR,RESPONSIBLE,DATE,DATE_LANG,TIMEZONE`.
///
/// # Errors
/// Returns [`ImportError`] if the CSV is malformed or lacks required `TYPE` and `CONTENT` columns.
pub fn import_todoist_csv(csv: &str) -> Result<TodoistImportResult, ImportError> {
    let rows = parse_csv_rows(csv)?;
    let Some((header_idx, headers)) = find_header_row(&rows, &["TYPE", "CONTENT"]) else {
        return Err(ImportError::InvalidCsvHeader(
            "missing Todoist TYPE and CONTENT columns".to_owned(),
        ));
    };

    let col = HeaderMap::new(headers);
    let mut sections: Vec<ProjectSection> = Vec::new();
    let mut tasks: Vec<RichTask> = Vec::new();
    let mut skipped_rows = 0_usize;

    let mut next_section_id = 1_u64;
    let mut current_section_id: Option<u64> = None;
    let mut next_task_id = 1_u64;
    // Stack of `(indent_level, task_id)` for reconstructing subtask trees.
    let mut indent_stack: Vec<(u32, u64)> = Vec::new();

    for row in rows.iter().skip(header_idx + 1) {
        if row.iter().all(|cell| cell.trim().is_empty()) {
            skipped_rows += 1;
            continue;
        }
        let row_type = col.get(row, "TYPE").trim().to_ascii_lowercase();
        let content = col.get(row, "CONTENT").trim();

        match row_type.as_str() {
            "section" => {
                if content.is_empty() {
                    skipped_rows += 1;
                    continue;
                }
                let section = ProjectSection {
                    id: next_section_id,
                    title: content.to_owned(),
                    sort_order: u32::try_from(sections.len()).unwrap_or(u32::MAX),
                };
                current_section_id = Some(section.id);
                next_section_id += 1;
                sections.push(section);
                indent_stack.clear();
            }
            "note" => {
                if !content.is_empty()
                    && let Some(last_task) = tasks.last_mut()
                {
                    append_markdown_line(&mut last_task.notes_markdown, content);
                } else {
                    skipped_rows += 1;
                }
            }
            "task" => {
                if content.is_empty() {
                    skipped_rows += 1;
                    continue;
                }
                let id = next_task_id;
                next_task_id += 1;

                let (clean_title, inline_tags) = extract_at_tags(content);
                let mut task = RichTask::new(id, clean_title);
                task.status = TaskStatus::Active;
                task.section_id = current_section_id;
                task.tags = inline_tags;
                task.sort_order = u32::try_from(tasks.len()).unwrap_or(u32::MAX);

                let desc = col.get(row, "DESCRIPTION").trim();
                if !desc.is_empty() {
                    task.notes_markdown = desc.to_owned();
                }

                task.priority = match col.get(row, "PRIORITY").trim() {
                    "1" => Priority::P1,
                    "2" => Priority::P2,
                    "3" => Priority::P3,
                    _ => Priority::P4,
                };

                let indent = col
                    .get(row, "INDENT")
                    .trim()
                    .parse::<u32>()
                    .unwrap_or(1)
                    .max(1);
                while indent_stack.last().is_some_and(|(lvl, _)| *lvl >= indent) {
                    indent_stack.pop();
                }
                task.parent_id = indent_stack.last().map(|(_, pid)| *pid);
                indent_stack.push((indent, id));

                let raw_date = col.get(row, "DATE").trim();
                if let Some(day) = parse_flexible_date(raw_date) {
                    task.do_date = Some(day.to_tuple());
                    task.hard_deadline = Some(day.to_tuple());
                }

                let responsible = col.get(row, "RESPONSIBLE").trim();
                if !responsible.is_empty() {
                    task.status = TaskStatus::WaitingFor(responsible.to_owned());
                }

                tasks.push(task);
            }
            _ => {
                skipped_rows += 1;
            }
        }
    }

    Ok(TodoistImportResult {
        sections,
        tasks,
        skipped_rows,
    })
}

/// Imports folders/lists, tasks, checklists, tags, priorities, statuses, and dates from
/// a TickTick backup CSV file.
///
/// Automatically skips leading TickTick backup metadata banner lines (`"Date: ..."`,
/// `"Version: ..."`) before locating the header row.
///
/// # Errors
/// Returns [`ImportError`] if the CSV is malformed or lacks a `Title` column.
pub fn import_ticktick_csv(csv: &str) -> Result<TickTickImportResult, ImportError> {
    let rows = parse_csv_rows(csv)?;
    let Some((header_idx, headers)) = find_header_row(&rows, &["Title"]) else {
        return Err(ImportError::InvalidCsvHeader(
            "missing TickTick Title column".to_owned(),
        ));
    };

    let col = HeaderMap::new(headers);
    let mut projects: Vec<Project> = Vec::new();
    let mut project_ids: BTreeMap<String, u64> = BTreeMap::new();
    let mut tasks: Vec<RichTask> = Vec::new();
    let mut external_id_map: BTreeMap<String, u64> = BTreeMap::new();
    let mut pending_parents: Vec<(usize, String)> = Vec::new();
    let mut skipped_rows = header_idx;

    let mut next_project_id = 1_u64;
    let mut next_task_id = 1_u64;

    for row in rows.iter().skip(header_idx + 1) {
        if row.iter().all(|cell| cell.trim().is_empty()) {
            skipped_rows += 1;
            continue;
        }
        let title = col.get(row, "Title").trim();
        if title.is_empty() {
            skipped_rows += 1;
            continue;
        }

        let folder = col.get(row, "Folder Name").trim();
        let list = col.get(row, "List Name").trim();
        let project_key = match (folder.is_empty(), list.is_empty()) {
            (false, false) => Some(format!("{folder} / {list}")),
            (false, true) => Some(folder.to_owned()),
            (true, false) => Some(list.to_owned()),
            (true, true) => None,
        };

        let project_id = project_key.map(|name| {
            *project_ids.entry(name.clone()).or_insert_with(|| {
                let id = next_project_id;
                next_project_id += 1;
                projects.push(Project::new(id, name, ProjectMode::Parallel));
                id
            })
        });

        let id = next_task_id;
        next_task_id += 1;

        let mut task = RichTask::new(id, title);
        task.project_id = project_id;
        task.sort_order = u32::try_from(tasks.len()).unwrap_or(u32::MAX);

        let content = col.get(row, "Content");
        let is_checklist = matches!(
            col.get(row, "Is Check list")
                .trim()
                .to_ascii_lowercase()
                .as_str(),
            "y" | "yes" | "true" | "1"
        );
        if is_checklist && !content.trim().is_empty() {
            for (idx, line) in content.lines().enumerate() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let (completed, label) = parse_checklist_prefix(trimmed);
                task.checklist.push(ChecklistItem {
                    id: (idx as u64) + 1,
                    title: label.to_owned(),
                    completed,
                });
            }
        } else if !content.trim().is_empty() {
            task.notes_markdown = content.trim().to_owned();
        }

        task.priority = match col
            .get(row, "Priority")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "5" | "high" | "p1" => Priority::P1,
            "3" | "medium" | "p2" => Priority::P2,
            "1" | "low" | "p3" => Priority::P3,
            _ => Priority::P4,
        };

        task.status = match col.get(row, "Status").trim().to_ascii_lowercase().as_str() {
            "1" | "2" | "completed" | "done" => TaskStatus::Completed,
            "-1" | "abandoned" | "dropped" | "cancelled" => TaskStatus::Dropped,
            _ => TaskStatus::Active,
        };

        if let Some(start) = parse_flexible_date(col.get(row, "Start Date")) {
            task.do_date = Some(start.to_tuple());
        }
        if let Some(due) = parse_flexible_date(col.get(row, "Due Date")) {
            task.hard_deadline = Some(due.to_tuple());
        }

        let raw_tags = col.get(row, "Tags");
        for tag in raw_tags
            .split([',', ';'])
            .map(|t| t.trim().trim_start_matches('#'))
            .filter(|t| !t.is_empty())
        {
            task.tags.push(tag.to_owned());
        }

        let ext_id = col.get(row, "taskId").trim();
        if !ext_id.is_empty() {
            external_id_map.insert(ext_id.to_owned(), id);
        }
        let parent_ext = col.get(row, "parentId").trim();
        if !parent_ext.is_empty() {
            pending_parents.push((tasks.len(), parent_ext.to_owned()));
        }

        tasks.push(task);
    }

    for (task_idx, parent_ext) in pending_parents {
        if let Some(&parent_id) = external_id_map.get(&parent_ext)
            && let Some(task) = tasks.get_mut(task_idx)
            && task.id != parent_id
        {
            task.parent_id = Some(parent_id);
        }
    }

    Ok(TickTickImportResult {
        projects,
        tasks,
        skipped_rows,
    })
}

/// Imports an indented TaskPaper / Things / OmniFocus outline into projects and tasks.
///
/// Recognizes `Project:` headings, `- Task` items, nested subtask indentation,
/// inline tags (`@due(...)`, `@defer(...)`, `@start(...)`, `@done`, `@dropped`,
/// `@flagged`, `@priority(1..4)`, `@estimate(30m)`, `@tags(...)`, `@context`),
/// and attached note lines.
///
/// # Errors
/// Currently infallible for arbitrary UTF-8 outlines, returning `Result` for API
/// symmetry with other importers.
pub fn import_taskpaper(input: &str) -> Result<TaskPaperImportResult, ImportError> {
    let mut projects: Vec<Project> = Vec::new();
    let mut tasks: Vec<RichTask> = Vec::new();

    let mut next_project_id = 1_u64;
    let mut next_task_id = 1_u64;
    let mut current_project: Option<(usize, u64)> = None;
    let mut task_stack: Vec<(usize, u64)> = Vec::new();

    let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
    for raw_line in stripped.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = leading_indent_level(raw_line);

        if let Some(task_body) = trimmed.strip_prefix("- ") {
            // If we un-indented back to or above the current project level without a new project, keep project if indent > project_indent.
            if let Some((proj_indent, _)) = current_project
                && indent < proj_indent
            {
                current_project = None;
            }
            while task_stack.last().is_some_and(|(lvl, _)| *lvl >= indent) {
                task_stack.pop();
            }

            let id = next_task_id;
            next_task_id += 1;

            let parsed = parse_taskpaper_tags(task_body);
            let mut task = RichTask::new(id, parsed.title);
            task.project_id = current_project.map(|(_, pid)| pid);
            task.parent_id = task_stack.last().map(|(_, pid)| *pid);
            task.hard_deadline = parsed.due.map(NaiveDay::to_tuple);
            task.defer_until = parsed.defer.map(NaiveDay::to_tuple);
            task.do_date = parsed.do_date.map(NaiveDay::to_tuple);
            task.priority = parsed.priority;
            task.status = parsed.status;
            task.estimate_minutes = parsed.estimate_minutes;
            task.tags = parsed.tags;
            task.sort_order = u32::try_from(tasks.len()).unwrap_or(u32::MAX);

            task_stack.push((indent, id));
            tasks.push(task);
        } else if is_taskpaper_project_line(trimmed) {
            let (proj_title, proj_tags) = split_project_header(trimmed);
            let id = next_project_id;
            next_project_id += 1;

            let mode = if proj_tags
                .iter()
                .any(|t| t.eq_ignore_ascii_case("sequential"))
            {
                ProjectMode::Sequential
            } else {
                ProjectMode::Parallel
            };
            projects.push(Project::new(id, proj_title, mode));
            current_project = Some((indent, id));
            task_stack.clear();
        } else if let Some(last_task) = tasks.last_mut() {
            append_markdown_line(&mut last_task.notes_markdown, trimmed);
        }
    }

    Ok(TaskPaperImportResult { projects, tasks })
}

/// Imports habits and check-off logs from Streakpaper or Loop Habit Tracker JSON.
///
/// Matches the Streakpaper schema `{ "habits": [...], "log": ... }` with habit fields
/// `id, name, type, target, unit, color, kind, days, start, end`, supporting both
/// habit-keyed (`{ habit_id: { date: val } }`), date-keyed (`{ date: { habit_id: val } }`),
/// and array-based (`[ { habit_id, date, value, note } ]`) log formats.
///
/// # Errors
/// Returns [`ImportError::InvalidJson`] if the JSON is malformed or missing `habits`,
/// or [`ImportError::Domain`] if a habit violates [`HabitTracker`] invariants.
pub fn import_habit_json(json: &str) -> Result<HabitImportResult, ImportError> {
    let root: Value =
        serde_json::from_str(json).map_err(|err| ImportError::InvalidJson(err.to_string()))?;
    let Some(habits_arr) = root.get("habits").and_then(Value::as_array) else {
        return Err(ImportError::InvalidJson(
            "expected top-level 'habits' array".to_owned(),
        ));
    };

    let mut raw_id_to_numeric: BTreeMap<String, u64> = BTreeMap::new();
    let mut parsed_habits: Vec<Habit> = Vec::with_capacity(habits_arr.len());
    let mut next_id = 1_u64;

    // Pre-scan log to find earliest dates for habits without an explicit `start`.
    let raw_logs = extract_raw_habit_logs(root.get("log"));
    let mut earliest_date_by_key: BTreeMap<String, NaiveDay> = BTreeMap::new();
    for rec in &raw_logs {
        earliest_date_by_key
            .entry(rec.habit_key.clone())
            .and_modify(|existing| {
                if rec.day < *existing {
                    *existing = rec.day;
                }
            })
            .or_insert(rec.day);
    }

    for item in habits_arr {
        let Some(obj) = item.as_object() else {
            return Err(ImportError::InvalidJson(
                "each entry in 'habits' must be a JSON object".to_owned(),
            ));
        };

        let raw_id_str = match obj.get("id") {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_owned(),
            Some(Value::Number(n)) => n.to_string(),
            _ => format!("habit-{next_id}"),
        };

        let numeric_id = obj
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id > 0 && !raw_id_to_numeric.values().any(|&v| v == *id))
            .unwrap_or_else(|| {
                let assigned = next_id;
                next_id += 1;
                assigned
            });
        while next_id <= numeric_id {
            next_id = numeric_id.saturating_add(1);
        }
        raw_id_to_numeric.insert(raw_id_str.clone(), numeric_id);

        let title = obj
            .get("name")
            .or_else(|| obj.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ImportError::InvalidJson(format!("habit '{raw_id_str}' is missing 'name'"))
            })?
            .to_owned();

        let target = obj
            .get("target")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(1)
            .max(1);
        let unit = obj
            .get("unit")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let type_str = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("check")
            .trim()
            .to_ascii_lowercase();

        let habit_kind = match type_str.as_str() {
            "count" | "number" | "numerical" | "quantified" => HabitKind::Count { target, unit },
            "timed" | "timer" | "duration" | "minutes" => HabitKind::Timed {
                target_minutes: u16::try_from(target).unwrap_or(u16::MAX).max(1),
            },
            _ => HabitKind::Check,
        };

        let kind_str = obj
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("daily")
            .trim()
            .to_ascii_lowercase();
        let schedule = parse_habit_schedule(&kind_str, obj.get("days"), obj.get("times_per_week"))?;

        let start_date = obj
            .get("start")
            .and_then(Value::as_str)
            .and_then(parse_flexible_date)
            .or_else(|| earliest_date_by_key.get(&raw_id_str).copied())
            .unwrap_or(NaiveDay {
                year: 2026,
                month: 1,
                day: 1,
            });
        let end_date = obj
            .get("end")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .and_then(parse_flexible_date);

        let color_hex = obj
            .get("color")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("#2E7D32")
            .to_owned();

        let grace_days_per_week = obj
            .get("grace_days_per_week")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(0);

        let habit = Habit {
            id: numeric_id,
            title,
            kind: habit_kind,
            schedule,
            start_date,
            end_date,
            grace_days_per_week,
            color_hex,
            linked_routine_id: None,
        };
        habit
            .validate()
            .map_err(|err| ImportError::Domain(err.to_string()))?;
        parsed_habits.push(habit);
    }

    let mut tracker = HabitTracker::new();
    for habit in &parsed_habits {
        tracker
            .add_habit(habit.clone())
            .map_err(|err| ImportError::Domain(err.to_string()))?;
    }

    let mut entries = Vec::new();
    for rec in raw_logs {
        let Some(&habit_id) = raw_id_to_numeric.get(&rec.habit_key) else {
            continue;
        };
        match rec.kind {
            HabitEntryKind::Logged { value } => {
                tracker
                    .log_entry(habit_id, rec.day, value, rec.note.clone())
                    .map_err(|err| ImportError::Domain(err.to_string()))?;
            }
            HabitEntryKind::GraceDay => {
                tracker
                    .log_grace_day(habit_id, rec.day, rec.note.clone())
                    .map_err(|err| ImportError::Domain(err.to_string()))?;
            }
        }
        entries.push((
            habit_id,
            HabitEntry {
                day: rec.day,
                kind: rec.kind,
                note: rec.note,
            },
        ));
    }

    Ok(HabitImportResult {
        habits: parsed_habits,
        entries,
        tracker,
    })
}

/// Serializes a [`WorkspaceExportBundle`] to pretty-printed lossless JSON.
///
/// # Errors
/// Returns [`ImportError::InvalidJson`] if serialization fails.
pub fn export_bundle_json(bundle: &WorkspaceExportBundle) -> Result<String, ImportError> {
    serde_json::to_string_pretty(bundle).map_err(|err| ImportError::InvalidJson(err.to_string()))
}

/// Deserializes a lossless [`WorkspaceExportBundle`] from JSON.
///
/// # Errors
/// Returns [`ImportError::InvalidJson`] on syntax/schema errors or
/// [`ImportError::UnsupportedSchemaVersion`] if `schema_version != 1`.
pub fn import_bundle_json(json: &str) -> Result<WorkspaceExportBundle, ImportError> {
    let bundle: WorkspaceExportBundle =
        serde_json::from_str(json).map_err(|err| ImportError::InvalidJson(err.to_string()))?;
    if bundle.schema_version != BUNDLE_SCHEMA_VERSION {
        return Err(ImportError::UnsupportedSchemaVersion(bundle.schema_version));
    }
    Ok(bundle)
}

/// Exports all timeline blocks (`VEVENT`) and tasks (`VTODO`) from a
/// [`WorkspaceExportBundle`] as an RFC 5545 `.ics` document.
///
/// # Errors
/// Returns [`ImportError::Domain`] if any exported time block has an invalid range or
/// timezone identifier.
pub fn export_bundle_ics(
    bundle: &WorkspaceExportBundle,
    calendar_name: &str,
) -> Result<String, ImportError> {
    let mut cal = IcsCalendar::new();
    if !calendar_name.trim().is_empty() {
        cal.name = Some(calendar_name.trim().to_owned());
    }

    for item in &bundle.time_blocks {
        let event = time_block_to_ics_event(&item.block, item.date, item.tz_id.as_deref())
            .map_err(|err| ImportError::Domain(err.to_string()))?;
        cal.events.push(event);
    }

    for task in bundle.task_graph.tasks() {
        cal.todos.push(rich_task_to_ics_todo(task));
    }

    Ok(generate_ics(&cal))
}

struct HeaderMap {
    indices: BTreeMap<String, usize>,
}

impl HeaderMap {
    fn new(headers: &[String]) -> Self {
        let mut indices = BTreeMap::new();
        for (idx, h) in headers.iter().enumerate() {
            indices.insert(h.trim().to_ascii_lowercase(), idx);
        }
        Self { indices }
    }

    fn get<'a>(&self, row: &'a [String], name: &str) -> &'a str {
        self.indices
            .get(&name.to_ascii_lowercase())
            .and_then(|&idx| row.get(idx))
            .map(String::as_str)
            .unwrap_or("")
    }
}

fn find_header_row<'a>(
    rows: &'a [Vec<String>],
    required: &[&str],
) -> Option<(usize, &'a [String])> {
    for (idx, row) in rows.iter().enumerate() {
        let matched = required
            .iter()
            .all(|req| row.iter().any(|cell| cell.trim().eq_ignore_ascii_case(req)));
        if matched {
            return Some((idx, row.as_slice()));
        }
    }
    None
}

/// Pure-Rust RFC 4180 CSV parser supporting quoted fields, embedded commas/newlines,
/// doubled quotes (`""`), and UTF-8 BOM stripping.
fn parse_csv_rows(input: &str) -> Result<Vec<Vec<String>>, ImportError> {
    let src = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut chars = src.chars().peekable();
    let mut in_quotes = false;
    let mut field_started = false;

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
            continue;
        }

        match ch {
            '"' if !field_started => {
                in_quotes = true;
                field_started = true;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                field_started = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                field_started = false;
            }
            other => {
                field.push(other);
                field_started = true;
            }
        }
    }

    if in_quotes {
        return Err(ImportError::MalformedCsv(
            "unterminated quoted CSV field".to_owned(),
        ));
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }

    Ok(rows)
}

fn parse_flexible_date(raw: &str) -> Option<NaiveDay> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Try leading YYYY-MM-DD or YYYY/MM/DD (including ISO timestamps like 2026-11-28T09:00:00+0000).
    let token = trimmed
        .split(['T', 't', ' '])
        .next()
        .unwrap_or(trimmed)
        .replace('/', "-");
    if let Ok(day) = NaiveDay::from_str(&token) {
        return Some(day);
    }

    // Compact YYYYMMDD.
    if token.len() == 8 && token.bytes().all(|b| b.is_ascii_digit()) {
        let y = token[0..4].parse::<i32>().ok()?;
        let m = token[4..6].parse::<u8>().ok()?;
        let d = token[6..8].parse::<u8>().ok()?;
        return NaiveDay::try_new(y, m, d).ok();
    }

    // English month formats such as "Nov 28 2026" or "28 Nov 2026".
    let parts: Vec<&str> = trimmed
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() >= 3 {
        if let (Some(month), Ok(day), Ok(year)) = (
            parse_english_month(parts[0]),
            parts[1].parse::<u8>(),
            parts[2].parse::<i32>(),
        ) {
            return NaiveDay::try_new(year, month, day).ok();
        }
        if let (Ok(day), Some(month), Ok(year)) = (
            parts[0].parse::<u8>(),
            parse_english_month(parts[1]),
            parts[2].parse::<i32>(),
        ) {
            return NaiveDay::try_new(year, month, day).ok();
        }
    }

    None
}

fn parse_english_month(token: &str) -> Option<u8> {
    match token.to_ascii_lowercase().as_str() {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn extract_at_tags(input: &str) -> (String, Vec<String>) {
    let mut words = Vec::new();
    let mut tags = Vec::new();
    for token in input.split_whitespace() {
        if let Some(tag) = token.strip_prefix('@')
            && !tag.is_empty()
            && !tag.contains('@')
        {
            tags.push(tag.to_owned());
        } else {
            words.push(token);
        }
    }
    if words.is_empty() {
        (input.trim().to_owned(), tags)
    } else {
        (words.join(" "), tags)
    }
}

fn parse_checklist_prefix(line: &str) -> (bool, &str) {
    if let Some(rest) = line
        .strip_prefix("[x] ")
        .or_else(|| line.strip_prefix("[X] "))
        .or_else(|| line.strip_prefix("- [x] "))
        .or_else(|| line.strip_prefix("- [X] "))
        .or_else(|| line.strip_prefix("▪ "))
    {
        return (true, rest.trim());
    }
    if let Some(rest) = line
        .strip_prefix("[ ] ")
        .or_else(|| line.strip_prefix("- [ ] "))
        .or_else(|| line.strip_prefix("▫ "))
    {
        return (false, rest.trim());
    }
    (false, line)
}

fn append_markdown_line(target: &mut String, line: &str) {
    if !target.is_empty() {
        target.push('\n');
    }
    target.push_str(line);
}

fn leading_indent_level(line: &str) -> usize {
    let mut spaces = 0_usize;
    for ch in line.chars() {
        match ch {
            '\t' => spaces += 4,
            ' ' => spaces += 1,
            _ => break,
        }
    }
    spaces
}

fn is_taskpaper_project_line(trimmed: &str) -> bool {
    if trimmed.starts_with("- ") {
        return false;
    }
    let before_tags = trimmed.split(" @").next().unwrap_or(trimmed).trim();
    before_tags.ends_with(':') && before_tags.len() > 1
}

fn split_project_header(trimmed: &str) -> (String, Vec<String>) {
    let parsed = parse_taskpaper_tags(trimmed);
    let title = parsed.title.trim_end_matches(':').trim().to_owned();
    (title, parsed.tags)
}

struct ParsedTaskPaperLine {
    title: String,
    due: Option<NaiveDay>,
    defer: Option<NaiveDay>,
    do_date: Option<NaiveDay>,
    priority: Priority,
    status: TaskStatus,
    estimate_minutes: Option<u16>,
    tags: Vec<String>,
}

fn parse_taskpaper_tags(body: &str) -> ParsedTaskPaperLine {
    let mut title_parts = String::new();
    let mut due = None;
    let mut defer = None;
    let mut do_date = None;
    let mut priority = Priority::P4;
    let mut status = TaskStatus::Active;
    let mut estimate_minutes = None;
    let mut tags = Vec::new();

    let bytes = body.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes[i] == b'@' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let name_start = i + 1;
            let mut cursor = name_start;
            while cursor < bytes.len()
                && (bytes[cursor].is_ascii_alphanumeric()
                    || matches!(bytes[cursor], b'-' | b'_' | b'.'))
            {
                cursor += 1;
            }
            if cursor > name_start {
                let tag_name = &body[name_start..cursor];
                let mut tag_val: Option<&str> = None;
                if cursor < bytes.len()
                    && bytes[cursor] == b'('
                    && let Some(rel_close) = body[cursor + 1..].find(')')
                {
                    tag_val = Some(&body[cursor + 1..cursor + 1 + rel_close]);
                    cursor = cursor + 1 + rel_close + 1;
                }

                match tag_name.to_ascii_lowercase().as_str() {
                    "due" => {
                        if let Some(v) = tag_val {
                            due = parse_flexible_date(v);
                        }
                    }
                    "defer" | "start" => {
                        if let Some(v) = tag_val {
                            defer = parse_flexible_date(v);
                        }
                    }
                    "do" | "scheduled" => {
                        if let Some(v) = tag_val {
                            do_date = parse_flexible_date(v);
                        }
                    }
                    "done" | "completed" => {
                        status = TaskStatus::Completed;
                    }
                    "dropped" | "cancelled" => {
                        status = TaskStatus::Dropped;
                    }
                    "flagged" => {
                        if priority == Priority::P4 {
                            priority = Priority::P1;
                        }
                    }
                    "priority" => {
                        if let Some(v) = tag_val {
                            priority = match v.trim().to_ascii_lowercase().as_str() {
                                "1" | "p1" | "high" => Priority::P1,
                                "2" | "p2" => Priority::P2,
                                "3" | "p3" => Priority::P3,
                                _ => Priority::P4,
                            };
                        }
                    }
                    "estimate" | "est" => {
                        if let Some(v) = tag_val {
                            estimate_minutes = parse_duration_minutes(v);
                        }
                    }
                    "tags" => {
                        if let Some(v) = tag_val {
                            for item in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                                tags.push(item.to_owned());
                            }
                        }
                    }
                    "parallel" | "sequential" | "autodone" | "context" => {
                        if let Some(v) = tag_val
                            && tag_name.eq_ignore_ascii_case("context")
                            && !v.trim().is_empty()
                        {
                            tags.push(v.trim().to_owned());
                        } else if tag_name.eq_ignore_ascii_case("sequential") {
                            tags.push("sequential".to_owned());
                        }
                    }
                    _ => {
                        tags.push(tag_name.to_owned());
                    }
                }
                i = cursor;
                continue;
            }
        }

        if let Some(ch) = body[i..].chars().next() {
            title_parts.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    let cleaned_title = title_parts.split_whitespace().collect::<Vec<_>>().join(" ");

    ParsedTaskPaperLine {
        title: cleaned_title,
        due,
        defer,
        do_date,
        priority,
        status,
        estimate_minutes,
        tags,
    }
}

fn parse_duration_minutes(raw: &str) -> Option<u16> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if let Some(h) = trimmed.strip_suffix('h') {
        let hours = h.trim().parse::<u16>().ok()?;
        return hours.checked_mul(60);
    }
    if let Some(m) = trimmed.strip_suffix('m') {
        return m.trim().parse::<u16>().ok();
    }
    trimmed.parse::<u16>().ok()
}

struct RawHabitLog {
    habit_key: String,
    day: NaiveDay,
    kind: HabitEntryKind,
    note: Option<String>,
}

fn extract_raw_habit_logs(log_val: Option<&Value>) -> Vec<RawHabitLog> {
    let Some(val) = log_val else {
        return Vec::new();
    };
    let mut records = Vec::new();

    match val {
        Value::Object(map) => {
            for (outer_key, inner_val) in map {
                if let Some(day) = parse_flexible_date(outer_key) {
                    // Date-keyed layout: { "2026-11-01": { "h1": 1, ... } }
                    if let Some(inner_map) = inner_val.as_object() {
                        for (habit_key, entry_val) in inner_map {
                            if let Some((kind, note)) = parse_log_entry_value(entry_val) {
                                records.push(RawHabitLog {
                                    habit_key: habit_key.clone(),
                                    day,
                                    kind,
                                    note,
                                });
                            }
                        }
                    }
                } else if let Some(inner_map) = inner_val.as_object() {
                    // Habit-keyed layout: { "h1": { "2026-11-01": 1, ... } }
                    for (date_key, entry_val) in inner_map {
                        if let Some(day) = parse_flexible_date(date_key)
                            && let Some((kind, note)) = parse_log_entry_value(entry_val)
                        {
                            records.push(RawHabitLog {
                                habit_key: outer_key.clone(),
                                day,
                                kind,
                                note,
                            });
                        }
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let habit_key = match obj.get("habit_id").or_else(|| obj.get("id")) {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Number(n)) => n.to_string(),
                    _ => continue,
                };
                let Some(day) = obj
                    .get("date")
                    .or_else(|| obj.get("day"))
                    .and_then(Value::as_str)
                    .and_then(parse_flexible_date)
                else {
                    continue;
                };
                if let Some((kind, note)) = parse_log_entry_value(item) {
                    records.push(RawHabitLog {
                        habit_key,
                        day,
                        kind,
                        note,
                    });
                }
            }
        }
        _ => {}
    }

    records
}

fn parse_log_entry_value(val: &Value) -> Option<(HabitEntryKind, Option<String>)> {
    match val {
        Value::Bool(true) => Some((HabitEntryKind::Logged { value: 1 }, None)),
        Value::Bool(false) | Value::Null => None,
        Value::Number(n) => {
            let v = n
                .as_u64()
                .and_then(|u| u32::try_from(u).ok())
                .or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u32))?;
            Some((HabitEntryKind::Logged { value: v }, None))
        }
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "grace" | "freeze" | "skip" => Some((HabitEntryKind::GraceDay, None)),
            "done" | "true" | "yes" => Some((HabitEntryKind::Logged { value: 1 }, None)),
            other => other
                .parse::<u32>()
                .ok()
                .map(|v| (HabitEntryKind::Logged { value: v }, None)),
        },
        Value::Object(obj) => {
            let note = obj
                .get("note")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if obj.get("grace").and_then(Value::as_bool).unwrap_or(false)
                || obj
                    .get("kind")
                    .and_then(Value::as_str)
                    .is_some_and(|k| k.eq_ignore_ascii_case("grace"))
            {
                return Some((HabitEntryKind::GraceDay, note));
            }
            let value = obj
                .get("value")
                .and_then(|v| match v {
                    Value::Bool(true) => Some(1),
                    Value::Bool(false) => Some(0),
                    Value::Number(n) => n
                        .as_u64()
                        .and_then(|u| u32::try_from(u).ok())
                        .or_else(|| n.as_f64().map(|f| f.max(0.0).round() as u32)),
                    _ => None,
                })
                .unwrap_or(1);
            Some((HabitEntryKind::Logged { value }, note))
        }
        Value::Array(_) => None,
    }
}

fn parse_habit_schedule(
    kind: &str,
    days_val: Option<&Value>,
    times_per_week_val: Option<&Value>,
) -> Result<HabitSchedule, ImportError> {
    if kind == "times_per_week" || kind == "weekly" {
        let count = times_per_week_val
            .and_then(Value::as_u64)
            .or_else(|| {
                days_val
                    .and_then(Value::as_u64)
                    .filter(|&v| (1..=7).contains(&v))
            })
            .unwrap_or(3)
            .clamp(1, 7) as u8;
        return Ok(HabitSchedule::TimesPerWeek(count));
    }

    if let Some(days) = days_val {
        let mask = parse_weekday_mask(days)?;
        if mask == 0b0111_1111 && (kind == "daily" || kind == "challenge" || kind == "habit") {
            return Ok(HabitSchedule::Daily);
        }
        if mask != 0 {
            return Ok(HabitSchedule::Weekdays(mask));
        }
    }

    Ok(HabitSchedule::Daily)
}

fn parse_weekday_mask(val: &Value) -> Result<u8, ImportError> {
    match val {
        Value::Null => Ok(0),
        Value::Number(n) => {
            let bits = n
                .as_u64()
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| ImportError::InvalidJson(format!("invalid weekday mask {n}")))?;
            Ok(bits & 0b0111_1111)
        }
        Value::Array(items) => {
            let mut mask = 0_u8;
            for item in items {
                match item {
                    Value::Number(n) => {
                        let idx = n.as_u64().ok_or_else(|| {
                            ImportError::InvalidJson(format!("invalid weekday index {n}"))
                        })?;
                        let bit = match idx {
                            0 => WEEKDAY_MON,
                            1 => WEEKDAY_TUE,
                            2 => WEEKDAY_WED,
                            3 => WEEKDAY_THU,
                            4 => WEEKDAY_FRI,
                            5 => WEEKDAY_SAT,
                            6 => WEEKDAY_SUN,
                            other => {
                                return Err(ImportError::InvalidJson(format!(
                                    "weekday index {other} out of 0..=6 range"
                                )));
                            }
                        };
                        mask |= bit;
                    }
                    Value::String(s) => {
                        let bit = match s.trim().to_ascii_lowercase().as_str() {
                            "mon" | "mo" | "monday" => WEEKDAY_MON,
                            "tue" | "tu" | "tuesday" => WEEKDAY_TUE,
                            "wed" | "we" | "wednesday" => WEEKDAY_WED,
                            "thu" | "th" | "thursday" => WEEKDAY_THU,
                            "fri" | "fr" | "friday" => WEEKDAY_FRI,
                            "sat" | "sa" | "saturday" => WEEKDAY_SAT,
                            "sun" | "su" | "sunday" => WEEKDAY_SUN,
                            other => {
                                return Err(ImportError::InvalidJson(format!(
                                    "unknown weekday name '{other}'"
                                )));
                            }
                        };
                        mask |= bit;
                    }
                    other => {
                        return Err(ImportError::InvalidJson(format!(
                            "unexpected weekday entry {other}"
                        )));
                    }
                }
            }
            Ok(mask)
        }
        other => Err(ImportError::InvalidJson(format!(
            "expected 'days' array or bitmask, got {other}"
        ))),
    }
}
