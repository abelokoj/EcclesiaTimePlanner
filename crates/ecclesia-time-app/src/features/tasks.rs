//! Microsoft To Do–style Tasks workspace with Smart Folders (`Today`, `Important`,
//! `Planned`, `Tasks`, `Completed`), user-created Folders (`Area`) and Lists (`Project`),
//! per-task Subtasks/Steps (`ChecklistItem`), plus full GTD power views: Available GTD,
//! Eisenhower 2x2 Matrix, Priority Kanban Board, Live Perspective Query Engine, and
//! GTD Weekly Review Wizard.

use std::collections::BTreeSet;
use std::str::FromStr;

use ecclesia_temporal::nlp::{TaskPriority, parse_task_input};
use ecclesia_time_core::{
    Area, ChecklistItem, DayBucket, EisenhowerMatrix, EisenhowerQuadrant, KanbanBoard,
    KanbanColumn, KanbanGroupBy, NaiveDay, PerspectiveQuery, Priority, Project, ProjectMode,
    ProjectStatus, RichTask, StaleProject, TaskGraph, TaskStatus, WeeklyReviewState,
};
use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{AppStore, to_civil_date};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, TaskRowSpec, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab,
        ec_progress_bar, ec_task_row,
    },
    current_tickmark_shape, fpx,
    icons::{IconKind, icon, tickmark_indicator},
    theme::radius,
};

/// Active sub-view inside the Tasks workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum TasksSubView {
    #[default]
    ListsAndFolders,
    AvailableGtd,
    Eisenhower,
    Kanban,
    Perspectives,
    WeeklyReview,
}

impl TasksSubView {
    const fn all() -> [Self; 6] {
        [
            Self::ListsAndFolders,
            Self::AvailableGtd,
            Self::Eisenhower,
            Self::Kanban,
            Self::Perspectives,
            Self::WeeklyReview,
        ]
    }

    const fn label(self) -> &'static str {
        match self {
            Self::ListsAndFolders => "Lists & Folders",
            Self::AvailableGtd => "Available GTD",
            Self::Eisenhower => "Eisenhower 2x2",
            Self::Kanban => "Kanban",
            Self::Perspectives => "Perspectives",
            Self::WeeklyReview => "Weekly Review",
        }
    }
}

/// Active smart folder, custom folder (`Area`), or list (`Project`) in the Microsoft To Do view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum TaskFolderSelection {
    /// Smart folder: tasks scheduled for Today (`My Day`).
    Today,
    /// Smart folder: high-priority (`P1`) tasks.
    Important,
    /// Smart folder: tasks with a scheduled `do_date` or `hard_deadline`.
    Planned,
    /// Smart folder: all open tasks across folders & inbox.
    #[default]
    AllTasks,
    /// Smart folder: completed tasks archive.
    Completed,
    /// User-defined or built-in folder (`Area` ID) grouping lists and tasks.
    Folder(u64),
    /// User-defined or built-in list (`Project` ID).
    List(u64),
}

/// Curated one-click Perspective query presets.
const PERSPECTIVE_PRESETS: [(&str, &str); 4] = [
    ("High Priority Unblocked", "priority <= P2 AND NOT blocked"),
    ("Available High Energy", "available AND energy = high"),
    ("Security & UI Tags", "tag:#security OR tag:#ui"),
    (
        "Open by Estimate",
        "status != completed SORT BY estimate DESC",
    ),
];

/// Formats a `(year, month, day)` deadline tuple as ISO `YYYY-MM-DD`.
pub(crate) fn format_deadline_tuple((y, m, d): (i32, u8, u8)) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// Parses a user-entered task deadline string (`YYYY-MM-DD`, `MM/DD/YYYY`, `today`,
/// `tomorrow`, `+3d`, `+1w`, or natural language dates like `next fri` / `dec 20`).
pub(crate) fn parse_deadline_input(raw: &str, today: NaiveDay) -> Option<(i32, u8, u8)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "today" | "tod" => return Some(today.to_tuple()),
        "tomorrow" | "tom" | "tmrw" => return Some(today.add_days(1).to_tuple()),
        _ => {}
    }
    if let Some(rest) = lower.strip_prefix('+') {
        if let Some(days_str) = rest.strip_suffix('d')
            && let Ok(days) = days_str.trim().parse::<i64>()
        {
            return Some(today.add_days(days.clamp(0, 3_650)).to_tuple());
        }
        if let Some(weeks_str) = rest.strip_suffix('w')
            && let Ok(weeks) = weeks_str.trim().parse::<i64>()
        {
            return Some(today.add_days(weeks.clamp(0, 520) * 7).to_tuple());
        }
    }
    if let Ok(day) = NaiveDay::from_str(trimmed) {
        return Some(day.to_tuple());
    }
    // Support YYYY/MM/DD or MM/DD/YYYY
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() == 3 {
        if parts[0].len() == 4
            && let (Ok(y), Ok(m), Ok(d)) = (
                parts[0].parse::<i32>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
            )
            && let Ok(day) = NaiveDay::try_new(y, m, d)
        {
            return Some(day.to_tuple());
        }
        if parts[2].len() == 4
            && let (Ok(m), Ok(d), Ok(y)) = (
                parts[0].parse::<u8>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<i32>(),
            )
            && let Ok(day) = NaiveDay::try_new(y, m, d)
        {
            return Some(day.to_tuple());
        }
    }
    // Fallback to natural-language date parser (e.g. "next fri", "dec 18")
    parse_task_input(trimmed, to_civil_date(today))
        .due_date
        .map(|d| (d.year, d.month, d.day))
}

/// Renders the Microsoft To Do–style & GTD Tasks workspace screen.
pub(crate) fn tasks_view(store: AppStore) -> impl IntoElement {
    let active_tab = signal(TasksSubView::ListsAndFolders);
    let active_folder = signal(TaskFolderSelection::AllTasks);
    let selected_task_id = signal(Option::<u64>::None);
    let collapsed_folders = signal(BTreeSet::<u64>::new());
    let new_folder_name = signal(String::new());
    let new_list_name = signal(String::new());
    let new_step_text = signal(String::new());
    let detail_deadline_text = signal(String::new());
    let query_text = signal("priority <= P2 AND NOT blocked".to_owned());
    let new_task_text = signal(String::new());
    let new_task_deadline = signal(String::new());

    view()
        .w_full()
        .gap(px(20.0))
        .child(tasks_header(store, active_tab))
        .child(tasks_quick_add_bar(
            store,
            new_task_text,
            new_task_deadline,
            active_folder,
            selected_task_id,
        ))
        .child(dynamic(move || match active_tab.get() {
            TasksSubView::ListsAndFolders => lists_and_folders_view(
                store,
                active_folder,
                selected_task_id,
                collapsed_folders,
                new_folder_name,
                new_list_name,
                new_step_text,
                detail_deadline_text,
            ),
            TasksSubView::AvailableGtd => available_gtd_view(store),
            TasksSubView::Eisenhower => eisenhower_matrix_view(store),
            TasksSubView::Kanban => kanban_board_view(store),
            TasksSubView::Perspectives => perspectives_view(store, query_text),
            TasksSubView::WeeklyReview => weekly_review_view(store),
        }))
}

fn tasks_header(store: AppStore, active_tab: Signal<TasksSubView>) -> impl IntoElement {
    view()
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .gap(px(4.0))
                        .child(
                            text("Tasks")
                                .text_size(crate::ui::fpx(28.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let today = store.today.get().to_tuple();
                                store.task_graph.with(|graph| {
                                    let avail = graph.available_tasks(today).len();
                                    let open = graph.tasks().filter(|t| t.status.is_open()).count();
                                    format!(
                                        "{avail} available now | {open} open across {} projects",
                                        graph.projects().count()
                                    )
                                })
                            })
                            .text_size(crate::ui::fpx(13.5))
                            .tabular_nums()
                            .text_color(move || store.theme.get().palette().ink_55),
                        ),
                )
                .child(dynamic(move || {
                    let total = store.task_graph.with(TaskGraph::task_count);
                    view().child(ec_badge(
                        store.theme,
                        BadgeTone::Neutral,
                        format!("{total} total tasks"),
                    ))
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(TasksSubView::all().into_iter().map(move |tab| {
                    ec_pill_tab(
                        store.theme,
                        tab.label(),
                        move || active_tab.get() == tab,
                        move || active_tab.set(tab),
                    )
                })),
        )
}

fn tasks_quick_add_bar(
    store: AppStore,
    draft: Signal<String>,
    deadline_draft: Signal<String>,
    active_folder: Signal<TaskFolderSelection>,
    selected_task_id: Signal<Option<u64>>,
) -> impl IntoElement {
    let theme = store.theme;
    let submit = move |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let today = store.today.get_untracked();
        let parsed = parse_task_input(trimmed, to_civil_date(today));
        let title = if parsed.clean_title.trim().is_empty() {
            trimmed.to_owned()
        } else {
            parsed.clean_title.clone()
        };
        let explicit_deadline = parse_deadline_input(&deadline_draft.get_untracked(), today);
        let id = store.alloc_id();
        let mut task = RichTask::new(id, title);
        task.status = TaskStatus::Active;
        task.priority = match parsed.priority {
            Some(TaskPriority::P1) => Priority::P1,
            Some(TaskPriority::P2) => Priority::P2,
            Some(TaskPriority::P3) => Priority::P3,
            _ => Priority::P4,
        };
        task.estimate_minutes = parsed
            .estimate_minutes
            .map(|m| u16::try_from(m).unwrap_or(u16::MAX))
            .or(Some(30));
        task.hard_deadline = explicit_deadline;
        task.do_date = parsed
            .due_date
            .map(|d| (d.year, d.month, d.day))
            .or(explicit_deadline)
            .or_else(|| Some(today.to_tuple()));
        task.bucket = DayBucket::Morning;
        for ctx in &parsed.contexts {
            if !task.has_tag(ctx) {
                task.tags.push(ctx.clone());
            }
        }
        match active_folder.get_untracked() {
            TaskFolderSelection::Today | TaskFolderSelection::Planned => {
                if task.do_date.is_none() {
                    task.do_date = Some(today.to_tuple());
                }
            }
            TaskFolderSelection::Important => {
                task.priority = Priority::P1;
            }
            TaskFolderSelection::Folder(area_id) => {
                task.area_id = Some(area_id);
            }
            TaskFolderSelection::List(project_id) => {
                task.project_id = Some(project_id);
                let owning_area = store
                    .task_graph
                    .with_untracked(|g| g.project(project_id).and_then(|p| p.area_id));
                task.area_id = owning_area;
            }
            TaskFolderSelection::AllTasks | TaskFolderSelection::Completed => {}
        }
        let _ = draft.try_set(String::new());
        let _ = deadline_draft.try_set(String::new());
        store.task_graph.update(|graph| {
            let _ = graph.add_task(task);
        });
        let _ = selected_task_id.try_set(Some(id));
    };

    ec_card(theme)
        .w_full()
        .gap(px(10.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(view().flex_1().min_w(px(240.0)).child(ec_input(
                    theme,
                    "Add task to GTD inbox (e.g. Draft release notes !p2 ~45m @work)",
                    draft,
                    submit,
                )))
                .child(view().w(px(188.0)).child(ec_input(
                    theme,
                    "Deadline (YYYY-MM-DD)",
                    deadline_draft,
                    move |_| {
                        let raw = draft.get_untracked();
                        submit(&raw);
                    },
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Task",
                    move || {
                        let raw = draft.get_untracked();
                        submit(&raw);
                    },
                )),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Deadline quick-pick:")
                                .text_size(fpx(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(ec_pill_tab(
                            theme,
                            "Today",
                            move || {
                                let t = store.today.get();
                                parse_deadline_input(&deadline_draft.get(), t) == Some(t.to_tuple())
                            },
                            move || {
                                let d = store.today.get_untracked();
                                deadline_draft.set(format_deadline_tuple(d.to_tuple()));
                            },
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Tomorrow",
                            move || {
                                let t = store.today.get();
                                parse_deadline_input(&deadline_draft.get(), t)
                                    == Some(t.add_days(1).to_tuple())
                            },
                            move || {
                                let d = store.today.get_untracked().add_days(1);
                                deadline_draft.set(format_deadline_tuple(d.to_tuple()));
                            },
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "+3 Days",
                            move || {
                                let t = store.today.get();
                                parse_deadline_input(&deadline_draft.get(), t)
                                    == Some(t.add_days(3).to_tuple())
                            },
                            move || {
                                let d = store.today.get_untracked().add_days(3);
                                deadline_draft.set(format_deadline_tuple(d.to_tuple()));
                            },
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "+1 Week",
                            move || {
                                let t = store.today.get();
                                parse_deadline_input(&deadline_draft.get(), t)
                                    == Some(t.add_days(7).to_tuple())
                            },
                            move || {
                                let d = store.today.get_untracked().add_days(7);
                                deadline_draft.set(format_deadline_tuple(d.to_tuple()));
                            },
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "No Deadline",
                            move || deadline_draft.with(|s| s.trim().is_empty()),
                            move || deadline_draft.set(String::new()),
                        )),
                )
                .child(dynamic(move || {
                    let raw = deadline_draft.get();
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return view().into_element();
                    }
                    let today = store.today.get();
                    match parse_deadline_input(trimmed, today) {
                        Some(dl) => ec_badge(
                            theme,
                            if dl <= today.to_tuple() {
                                BadgeTone::Danger
                            } else {
                                BadgeTone::Accent
                            },
                            format!("Deadline: {}", format_deadline_tuple(dl)),
                        )
                        .into_element(),
                        None => ec_badge(
                            theme,
                            BadgeTone::Danger,
                            "Use YYYY-MM-DD, MM/DD/YYYY, tomorrow, or +3d",
                        )
                        .into_element(),
                    }
                })),
        )
}

/// Returns whether `task` belongs to the selected Microsoft To Do smart folder, custom folder, or list.
fn task_matches_folder(
    graph: &TaskGraph,
    task: &RichTask,
    folder: TaskFolderSelection,
    today: (i32, u8, u8),
) -> bool {
    match folder {
        TaskFolderSelection::Today => task.status.is_open() && task.do_date == Some(today),
        TaskFolderSelection::Important => task.status.is_open() && task.priority == Priority::P1,
        TaskFolderSelection::Planned => {
            task.status.is_open() && (task.do_date.is_some() || task.hard_deadline.is_some())
        }
        TaskFolderSelection::AllTasks => task.status.is_open(),
        TaskFolderSelection::Completed => task.status == TaskStatus::Completed,
        TaskFolderSelection::Folder(area_id) => {
            if !task.status.is_open() {
                return false;
            }
            if task.area_id == Some(area_id) {
                return true;
            }
            task.project_id
                .and_then(|pid| graph.project(pid))
                .is_some_and(|p| p.area_id == Some(area_id))
        }
        TaskFolderSelection::List(project_id) => {
            task.status.is_open() && task.project_id == Some(project_id)
        }
    }
}

/// Microsoft To Do–style 3-pane Tasks view: Smart & Custom Folders/Lists (left),
/// Task Stream with Subtask progress (center), and Task Detail & Subtasks drawer (right).
#[allow(clippy::too_many_arguments)]
fn lists_and_folders_view(
    store: AppStore,
    active_folder: Signal<TaskFolderSelection>,
    selected_task_id: Signal<Option<u64>>,
    collapsed_folders: Signal<BTreeSet<u64>>,
    new_folder_name: Signal<String>,
    new_list_name: Signal<String>,
    new_step_text: Signal<String>,
    detail_deadline_text: Signal<String>,
) -> View {
    let theme = store.theme;
    let today = store.today.get().to_tuple();
    let graph = store.task_graph.get();
    let current_folder = active_folder.get();
    let collapsed = collapsed_folders.get();

    let count_for = |sel: TaskFolderSelection| -> usize {
        graph
            .tasks()
            .filter(|t| task_matches_folder(&graph, t, sel, today))
            .count()
    };

    let mut visible_tasks: Vec<&RichTask> = graph
        .tasks()
        .filter(|t| task_matches_folder(&graph, t, current_folder, today))
        .collect();
    visible_tasks.sort_by_key(|t| (t.status == TaskStatus::Completed, t.priority, t.id));

    let chosen_task: Option<&RichTask> = selected_task_id
        .get()
        .and_then(|id| graph.task(id))
        .or_else(|| visible_tasks.first().copied());
    let chosen_id = chosen_task.map(|t| t.id);

    // ------------------------------------------------------------------------
    // Left Pane: Smart Folders + Custom Folders (Areas) & Lists (Projects)
    // ------------------------------------------------------------------------
    let smart_items: [(TaskFolderSelection, IconKind, &str); 5] = [
        (TaskFolderSelection::Today, IconKind::Sun, "Today"),
        (TaskFolderSelection::Important, IconKind::Flame, "Important"),
        (TaskFolderSelection::Planned, IconKind::Clock, "Planned"),
        (
            TaskFolderSelection::AllTasks,
            IconKind::CheckSquare,
            "Tasks",
        ),
        (
            TaskFolderSelection::Completed,
            IconKind::Target,
            "Completed",
        ),
    ];

    let mut sidebar = ec_card(theme).w(px(262.0)).flex_shrink(0.0).gap(px(10.0));
    sidebar = sidebar.child(
        text("SMART FOLDERS")
            .text_size(fpx(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme.get().palette().ink_55),
    );

    let mut smart_col = view().w_full().gap(px(4.0));
    for (sel, ic, label) in smart_items {
        let count = count_for(sel);
        let is_active = current_folder == sel;
        smart_col = smart_col.child(
            button()
                .accessibility_label(format!("Folder {label}"))
                .selected(is_active)
                .on_press(move || {
                    store.touch_activity();
                    active_folder.set(sel);
                })
                .cursor(Cursor::Pointer)
                .w_full()
                .h(px(36.0))
                .px(px(10.0))
                .rounded(px(8.0))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_active {
                        p.accent_soft
                    } else {
                        p.card.opacity(0.0)
                    }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(ic, 15.0, move || {
                            let p = theme.get().palette();
                            if is_active { p.accent } else { p.ink_70 }
                        }))
                        .child(
                            text(label)
                                .text_size(fpx(13.0))
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_active { p.accent } else { p.ink }
                                }),
                        ),
                )
                .child(
                    text(format!("{count}"))
                        .text_size(fpx(11.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55),
                ),
        );
    }
    sidebar = sidebar.child(smart_col);

    // Divider
    sidebar = sidebar.child(
        view()
            .w_full()
            .h(px(1.0))
            .my(px(2.0))
            .bg(move || theme.get().palette().line),
    );

    sidebar = sidebar.child(
        text("FOLDERS & LISTS")
            .text_size(fpx(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme.get().palette().ink_55),
    );

    let mut folders_col = view().w_full().gap(px(4.0));
    let mut areas: Vec<&Area> = graph.areas().collect();
    areas.sort_by_key(|a| (a.sort_order, a.id));

    for area in &areas {
        let area_id = area.id;
        let area_name = area.name.clone();
        let is_collapsed = collapsed.contains(&area_id);
        let is_active = current_folder == TaskFolderSelection::Folder(area_id);
        let area_count = count_for(TaskFolderSelection::Folder(area_id));

        folders_col = folders_col.child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    button()
                        .accessibility_label(format!("Toggle folder {area_name}"))
                        .on_press(move || {
                            collapsed_folders.update(|set| {
                                if !set.remove(&area_id) {
                                    set.insert(area_id);
                                }
                            });
                        })
                        .cursor(Cursor::Pointer)
                        .w(px(22.0))
                        .h(px(30.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(6.0))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .child(
                            text(if is_collapsed { "▸" } else { "▾" })
                                .text_size(fpx(11.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    button()
                        .accessibility_label(format!("Custom Folder {area_name}"))
                        .selected(is_active)
                        .on_press(move || {
                            store.touch_activity();
                            active_folder.set(TaskFolderSelection::Folder(area_id));
                        })
                        .cursor(Cursor::Pointer)
                        .flex_1()
                        .min_w(px(0.0))
                        .h(px(34.0))
                        .px(px(8.0))
                        .rounded(px(8.0))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_active {
                                p.accent_soft
                            } else {
                                p.card.opacity(0.0)
                            }
                        })
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .flex_1()
                                .min_w(px(0.0))
                                .child(icon(IconKind::Folder, 15.0, move || {
                                    let p = theme.get().palette();
                                    if is_active { p.accent } else { p.ink_70 }
                                }))
                                .child(
                                    text(area_name)
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_size(fpx(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_active { p.accent } else { p.ink }
                                        }),
                                ),
                        )
                        .child(
                            text(format!("{area_count}"))
                                .text_size(fpx(11.0))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                ),
        );

        if !is_collapsed {
            let child_projects: Vec<&Project> = graph
                .projects()
                .filter(|p| p.area_id == Some(area_id))
                .collect();
            for proj in child_projects {
                let pid = proj.id;
                let ptitle = proj.title.clone();
                let list_active = current_folder == TaskFolderSelection::List(pid);
                let list_count = count_for(TaskFolderSelection::List(pid));
                folders_col = folders_col.child(
                    view().w_full().pl(px(24.0)).child(
                        button()
                            .accessibility_label(format!("List {ptitle}"))
                            .selected(list_active)
                            .on_press(move || {
                                store.touch_activity();
                                active_folder.set(TaskFolderSelection::List(pid));
                            })
                            .cursor(Cursor::Pointer)
                            .w_full()
                            .h(px(32.0))
                            .px(px(8.0))
                            .rounded(px(7.0))
                            .bg(move || {
                                let p = theme.get().palette();
                                if list_active {
                                    p.accent_soft
                                } else {
                                    p.card.opacity(0.0)
                                }
                            })
                            .hover(move |s| s.bg(move || theme.get().palette().well))
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(7.0))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(icon(IconKind::List, 14.0, move || {
                                        let p = theme.get().palette();
                                        if list_active { p.accent } else { p.ink_55 }
                                    }))
                                    .child(
                                        text(ptitle)
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .text_size(fpx(12.5))
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if list_active { p.accent } else { p.ink_70 }
                                            }),
                                    ),
                            )
                            .child(
                                text(format!("{list_count}"))
                                    .text_size(fpx(11.0))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                            ),
                    ),
                );
            }
        }
    }

    // Standalone lists (projects with area_id == None)
    for proj in graph.projects().filter(|p| p.area_id.is_none()) {
        let pid = proj.id;
        let ptitle = proj.title.clone();
        let list_active = current_folder == TaskFolderSelection::List(pid);
        let list_count = count_for(TaskFolderSelection::List(pid));
        folders_col = folders_col.child(
            button()
                .accessibility_label(format!("List {ptitle}"))
                .selected(list_active)
                .on_press(move || {
                    store.touch_activity();
                    active_folder.set(TaskFolderSelection::List(pid));
                })
                .cursor(Cursor::Pointer)
                .w_full()
                .h(px(32.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .bg(move || {
                    let p = theme.get().palette();
                    if list_active {
                        p.accent_soft
                    } else {
                        p.card.opacity(0.0)
                    }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(icon(IconKind::List, 14.0, move || {
                            let p = theme.get().palette();
                            if list_active { p.accent } else { p.ink_55 }
                        }))
                        .child(
                            text(ptitle)
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(fpx(12.5))
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if list_active { p.accent } else { p.ink }
                                }),
                        ),
                )
                .child(
                    text(format!("{list_count}"))
                        .text_size(fpx(11.0))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55),
                ),
        );
    }
    sidebar = sidebar.child(folders_col);

    // Add Custom Folder + Add Custom List forms
    let add_folder = move |raw: &str| {
        let name = raw.trim();
        if name.is_empty() {
            return;
        }
        let id = store.alloc_id();
        let sort_order = store
            .task_graph
            .with_untracked(|g| u32::try_from(g.areas().count()).unwrap_or(u32::MAX));
        let _ = new_folder_name.try_set(String::new());
        store.task_graph.update(|g| {
            let _ = g.add_area(Area {
                id,
                name: name.to_owned(),
                color_hex: String::new(),
                sort_order,
            });
        });
        let _ = active_folder.try_set(TaskFolderSelection::Folder(id));
    };

    let add_list = move |raw: &str| {
        let name = raw.trim();
        if name.is_empty() {
            return;
        }
        let id = store.alloc_id();
        let target_area = match active_folder.get_untracked() {
            TaskFolderSelection::Folder(aid) => Some(aid),
            TaskFolderSelection::List(pid) => store
                .task_graph
                .with_untracked(|g| g.project(pid).and_then(|p| p.area_id)),
            _ => None,
        };
        let mut proj = Project::new(id, name.to_owned(), ProjectMode::Parallel);
        proj.area_id = target_area;
        let _ = new_list_name.try_set(String::new());
        store.task_graph.update(|g| {
            let _ = g.add_project(proj);
        });
        let _ = active_folder.try_set(TaskFolderSelection::List(id));
    };

    sidebar = sidebar
        .child(
            view()
                .w_full()
                .h(px(1.0))
                .my(px(2.0))
                .bg(move || theme.get().palette().line),
        )
        .child(
            view()
                .w_full()
                .gap(px(6.0))
                .child(ec_input(
                    theme,
                    "New folder name...",
                    new_folder_name,
                    add_folder,
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "+ New Folder",
                    move || {
                        let raw = new_folder_name.get_untracked();
                        add_folder(&raw);
                    },
                )),
        )
        .child(
            view()
                .w_full()
                .gap(px(6.0))
                .child(ec_input(theme, "New list name...", new_list_name, add_list))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "+ New List",
                    move || {
                        let raw = new_list_name.get_untracked();
                        add_list(&raw);
                    },
                )),
        );

    // ------------------------------------------------------------------------
    // Center Pane: Active Folder / List Task Stream with Subtask Indicators
    // ------------------------------------------------------------------------
    let (folder_title, folder_subtitle): (String, String) = match current_folder {
        TaskFolderSelection::Today => (
            "Today".to_owned(),
            "My Day slate | tasks planned for today".to_owned(),
        ),
        TaskFolderSelection::Important => (
            "Important".to_owned(),
            "Priority P1 commitments requiring focus".to_owned(),
        ),
        TaskFolderSelection::Planned => (
            "Planned".to_owned(),
            "All tasks with scheduled dates or deadlines".to_owned(),
        ),
        TaskFolderSelection::AllTasks => (
            "Tasks".to_owned(),
            "All open tasks across folders, lists, and inbox".to_owned(),
        ),
        TaskFolderSelection::Completed => (
            "Completed".to_owned(),
            "Finished tasks archive: uncheck any item to reopen".to_owned(),
        ),
        TaskFolderSelection::Folder(aid) => (
            graph
                .area(aid)
                .map_or_else(|| format!("Folder #{aid}"), |a| a.name.clone()),
            "Custom folder | includes direct tasks and all lists inside this folder".to_owned(),
        ),
        TaskFolderSelection::List(pid) => (
            graph
                .project(pid)
                .map_or_else(|| format!("List #{pid}"), |p| p.title.clone()),
            "Dedicated task list | click any task to manage its subtasks".to_owned(),
        ),
    };

    let mut center = ec_card(theme)
        .flex_1()
        .min_w(px(330.0))
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text(folder_title)
                                .text_size(fpx(19.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(folder_subtitle)
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(
                    theme,
                    BadgeTone::Accent,
                    format!("{} items", visible_tasks.len()),
                )),
        );

    if visible_tasks.is_empty() {
        center = center.child(empty_notice(
            store,
            "No tasks in this folder yet. Add one above and break it down into subtasks on the right.",
        ));
    } else {
        let mut rows = view().w_full().gap(px(8.0));
        for task in &visible_tasks {
            let tid = task.id;
            let title = task.title.clone();
            let done = task.status == TaskStatus::Completed;
            let is_selected = chosen_id == Some(tid);
            let total_steps = task.checklist.len();
            let done_steps = task.checklist.iter().filter(|s| s.completed).count();
            let container_label = resolve_project_label(&graph, task);
            let priority_badge = task.priority.badge();
            let est_label = task.estimate_minutes.map(|m| format!("{m}m"));

            let mut row_card = view()
                .w_full()
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected { p.accent_soft } else { p.well }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected { p.accent } else { p.line }
                })
                .flex_row()
                .items_start()
                .gap(px(12.0))
                .child(
                    button()
                        .accessibility_label(format!("Toggle {title}"))
                        .on_press(move || toggle_task_completion(store, tid))
                        .cursor(Cursor::Pointer)
                        .pt(px(1.0))
                        .child(tickmark_indicator(
                            26.0,
                            current_tickmark_shape,
                            move || done,
                            move || {
                                let p = theme.get().palette();
                                if done { p.success } else { p.ink_40 }
                            },
                            move || {
                                let p = theme.get().palette();
                                if done { p.success } else { p.card }
                            },
                            move || theme.get().palette().on_accent,
                        )),
                );

            let mut body_col = view().flex_1().min_w(px(0.0)).gap(px(6.0)).child(
                text(title.clone())
                    .text_size(fpx(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || {
                        let p = theme.get().palette();
                        if done { p.ink_55 } else { p.ink }
                    }),
            );

            let mut meta = view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(ec_badge(
                    theme,
                    match task.priority {
                        Priority::P1 => BadgeTone::Danger,
                        Priority::P2 => BadgeTone::Accent,
                        _ => BadgeTone::Neutral,
                    },
                    priority_badge,
                ))
                .child(ec_badge(theme, BadgeTone::Neutral, container_label));

            if let Some(est) = est_label {
                meta = meta.child(ec_badge(theme, BadgeTone::Neutral, est));
            }
            if let Some(dl) = task.hard_deadline {
                let dl_tone = if !done && dl <= today {
                    BadgeTone::Danger
                } else {
                    BadgeTone::Accent
                };
                meta = meta.child(ec_badge(
                    theme,
                    dl_tone,
                    format!("Due {}", format_deadline_tuple(dl)),
                ));
            }
            if total_steps > 0 {
                meta = meta.child(ec_badge(
                    theme,
                    if done_steps == total_steps {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Accent
                    },
                    format!("{done_steps} / {total_steps} steps"),
                ));
            }
            body_col = body_col.child(meta);

            if total_steps > 0 {
                let frac = done_steps as f32 / total_steps as f32;
                body_col = body_col.child(ec_progress_bar(
                    theme,
                    move || frac,
                    if done_steps == total_steps {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Accent
                    },
                ));
            }

            row_card = row_card.child(
                button()
                    .accessibility_label(format!("Select task {title}"))
                    .on_press(move || {
                        store.touch_activity();
                        selected_task_id.set(Some(tid));
                    })
                    .cursor(Cursor::Pointer)
                    .flex_1()
                    .min_w(px(0.0))
                    .child(body_col),
            );

            rows = rows.child(row_card);
        }
        center = center.child(rows);
    }

    // ------------------------------------------------------------------------
    // Right Pane: Microsoft To Do Task Detail & Subtasks / Steps Drawer
    // ------------------------------------------------------------------------
    let right = match chosen_task {
        Some(task) => {
            let tid = task.id;
            let title = task.title.clone();
            let done = task.status == TaskStatus::Completed;
            let in_today = task.do_date == Some(today);
            let is_important = task.priority == Priority::P1;
            let current_priority = task.priority;
            let current_project = task.project_id;
            let current_area = task.area_id;
            let current_deadline = task.hard_deadline;
            let steps = task.checklist.clone();
            let done_steps = steps.iter().filter(|s| s.completed).count();

            let add_step = move |raw: &str| {
                let step_title = raw.trim();
                if step_title.is_empty() {
                    return;
                }
                let step_id = store.alloc_id();
                let _ = new_step_text.try_set(String::new());
                store.task_graph.update(|g| {
                    if let Some(t) = g.task_mut(tid) {
                        t.checklist.push(ChecklistItem {
                            id: step_id,
                            title: step_title.to_owned(),
                            completed: false,
                        });
                    }
                });
            };

            let mut detail = ec_card(theme).w(px(330.0)).flex_shrink(0.0).gap(px(14.0));

            // Task header + main checkbox
            detail = detail.child(
                view()
                    .w_full()
                    .flex_row()
                    .items_start()
                    .gap(px(10.0))
                    .child(
                        button()
                            .accessibility_label(format!("Detail toggle {title}"))
                            .on_press(move || toggle_task_completion(store, tid))
                            .cursor(Cursor::Pointer)
                            .child(tickmark_indicator(
                                26.0,
                                current_tickmark_shape,
                                move || done,
                                move || {
                                    let p = theme.get().palette();
                                    if done { p.success } else { p.ink_40 }
                                },
                                move || {
                                    let p = theme.get().palette();
                                    if done { p.success } else { p.card }
                                },
                                move || theme.get().palette().on_accent,
                            )),
                    )
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.0))
                            .gap(px(4.0))
                            .child(
                                text("TASK DETAILS")
                                    .text_size(fpx(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink_55),
                            )
                            .child(
                                text(title)
                                    .text_size(fpx(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(move || theme.get().palette().ink),
                            ),
                    ),
            );

            // Quick My Day & Important toggles
            detail = detail.child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(ec_pill_tab(
                        theme,
                        if in_today { "In Today ✓" } else { "+ Add to Today" },
                        move || in_today,
                        move || {
                            store.task_graph.update(|g| {
                                if let Some(t) = g.task_mut(tid) {
                                    t.do_date = if t.do_date == Some(today) {
                                        None
                                    } else {
                                        Some(today)
                                    };
                                }
                            });
                        },
                    ))
                    .child(ec_pill_tab(
                        theme,
                        if is_important { "Important ★" } else { "Mark Important" },
                        move || is_important,
                        move || {
                            store.task_graph.update(|g| {
                                if let Some(t) = g.task_mut(tid) {
                                    t.priority = if t.priority == Priority::P1 {
                                        Priority::P3
                                    } else {
                                        Priority::P1
                                    };
                                }
                            });
                        },
                    )),
            );

            // Deadline editor
            let apply_detail_deadline = move |raw: &str| {
                let today_day = store.today.get_untracked();
                let parsed = parse_deadline_input(raw, today_day);
                if raw.trim().is_empty() || parsed.is_some() {
                    let _ = detail_deadline_text.try_set(String::new());
                    store.task_graph.update(|g| {
                        if let Some(t) = g.task_mut(tid) {
                            t.hard_deadline = parsed;
                        }
                    });
                }
            };
            detail = detail.child(
                view()
                    .w_full()
                    .p(px(10.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().well)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .gap(px(8.0))
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                text("Deadline")
                                    .text_size(fpx(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink_70),
                            )
                            .child(ec_badge(
                                theme,
                                match current_deadline {
                                    Some(dl) if !done && dl <= today => BadgeTone::Danger,
                                    Some(_) => BadgeTone::Accent,
                                    None => BadgeTone::Neutral,
                                },
                                match current_deadline {
                                    Some(dl) => format!("Due {}", format_deadline_tuple(dl)),
                                    None => "No deadline".to_owned(),
                                },
                            )),
                    )
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(view().flex_1().min_w(px(0.0)).child(ec_input(
                                theme,
                                "Set deadline (YYYY-MM-DD)",
                                detail_deadline_text,
                                apply_detail_deadline,
                            )))
                            .child(ec_button(
                                theme,
                                ButtonTone::Secondary,
                                "Set",
                                move || {
                                    let raw = detail_deadline_text.get_untracked();
                                    apply_detail_deadline(&raw);
                                },
                            )),
                    )
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(ec_pill_tab(
                                theme,
                                "Today",
                                move || current_deadline == Some(today),
                                move || {
                                    store.task_graph.update(|g| {
                                        if let Some(t) = g.task_mut(tid) {
                                            t.hard_deadline = Some(today);
                                        }
                                    });
                                },
                            ))
                            .child(ec_pill_tab(
                                theme,
                                "Tomorrow",
                                move || {
                                    current_deadline
                                        == Some(store.today.get().add_days(1).to_tuple())
                                },
                                move || {
                                    let tom = store.today.get_untracked().add_days(1).to_tuple();
                                    store.task_graph.update(|g| {
                                        if let Some(t) = g.task_mut(tid) {
                                            t.hard_deadline = Some(tom);
                                        }
                                    });
                                },
                            ))
                            .child(ec_pill_tab(
                                theme,
                                "+1 Week",
                                move || {
                                    current_deadline
                                        == Some(store.today.get().add_days(7).to_tuple())
                                },
                                move || {
                                    let wk = store.today.get_untracked().add_days(7).to_tuple();
                                    store.task_graph.update(|g| {
                                        if let Some(t) = g.task_mut(tid) {
                                            t.hard_deadline = Some(wk);
                                        }
                                    });
                                },
                            ))
                            .child(ec_pill_tab(
                                theme,
                                "Clear",
                                move || current_deadline.is_none(),
                                move || {
                                    store.task_graph.update(|g| {
                                        if let Some(t) = g.task_mut(tid) {
                                            t.hard_deadline = None;
                                        }
                                    });
                                },
                            )),
                    ),
            );

            // Subtasks / Steps section
            let mut steps_block = view()
                .w_full()
                .p(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(10.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Subtasks")
                                .text_size(fpx(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_badge(
                            theme,
                            if !steps.is_empty() && done_steps == steps.len() {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Neutral
                            },
                            format!("{done_steps} / {} done", steps.len()),
                        )),
                );

            if steps.is_empty() {
                steps_block = steps_block.child(
                    text("Break this task into smaller steps below.")
                        .text_size(fpx(12.0))
                        .text_color(move || theme.get().palette().ink_55),
                );
            } else {
                let mut step_rows = view().w_full().gap(px(6.0));
                for item in steps {
                    let sid = item.id;
                    let stitle = item.title.clone();
                    let sdone = item.completed;
                    step_rows = step_rows.child(
                        view()
                            .w_full()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(move || theme.get().palette().card)
                            .border_1()
                            .border_color(move || theme.get().palette().line)
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                button()
                                    .accessibility_label(format!("Toggle subtask {stitle}"))
                                    .on_press(move || {
                                        store.task_graph.update(|g| {
                                            if let Some(t) = g.task_mut(tid)
                                                && let Some(step) =
                                                    t.checklist.iter_mut().find(|c| c.id == sid)
                                            {
                                                step.completed = !step.completed;
                                            }
                                        });
                                    })
                                    .cursor(Cursor::Pointer)
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(tickmark_indicator(
                                        22.0,
                                        current_tickmark_shape,
                                        move || sdone,
                                        move || {
                                            let p = theme.get().palette();
                                            if sdone { p.success } else { p.ink_40 }
                                        },
                                        move || {
                                            let p = theme.get().palette();
                                            if sdone { p.success } else { p.paper }
                                        },
                                        move || theme.get().palette().on_accent,
                                    ))
                                    .child(
                                        text(stitle.clone())
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .text_size(fpx(12.5))
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if sdone { p.ink_55 } else { p.ink }
                                            }),
                                    ),
                            )
                            .child(
                                button()
                                    .accessibility_label(format!("Remove subtask {stitle}"))
                                    .on_press(move || {
                                        store.task_graph.update(|g| {
                                            if let Some(t) = g.task_mut(tid) {
                                                t.checklist.retain(|c| c.id != sid);
                                            }
                                        });
                                    })
                                    .cursor(Cursor::Pointer)
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .child(
                                        text("×")
                                            .text_size(fpx(13.0))
                                            .text_color(move || theme.get().palette().ink_55),
                                    ),
                            ),
                    );
                }
                steps_block = steps_block.child(step_rows);
            }

            // Inline + Add Step input
            steps_block = steps_block.child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(view().flex_1().min_w(px(0.0)).child(ec_input(
                        theme,
                        "Add a subtask / step...",
                        new_step_text,
                        add_step,
                    )))
                    .child(ec_button(theme, ButtonTone::Primary, "Add Step", move || {
                        let raw = new_step_text.get_untracked();
                        add_step(&raw);
                    })),
            );
            detail = detail.child(steps_block);

            // Folder / List assignment pills
            let mut assign_col = view().w_full().gap(px(6.0)).child(
                text("Folder / List")
                    .text_size(fpx(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme.get().palette().ink_70),
            );
            let mut assign_pills = view().w_full().flex_row().flex_wrap().gap(px(6.0)).child(
                ec_pill_tab(
                    theme,
                    "Inbox",
                    move || current_project.is_none() && current_area.is_none(),
                    move || {
                        store.task_graph.update(|g| {
                            if let Some(t) = g.task_mut(tid) {
                                t.project_id = None;
                                t.area_id = None;
                            }
                        });
                    },
                ),
            );
            for area in &areas {
                let aid = area.id;
                let aname = area.name.clone();
                assign_pills = assign_pills.child(ec_pill_tab(
                    theme,
                    aname,
                    move || current_project.is_none() && current_area == Some(aid),
                    move || {
                        store.task_graph.update(|g| {
                            if let Some(t) = g.task_mut(tid) {
                                t.area_id = Some(aid);
                                t.project_id = None;
                            }
                        });
                    },
                ));
            }
            for proj in graph.projects() {
                let pid = proj.id;
                let paid = proj.area_id;
                let ptitle = proj.title.clone();
                assign_pills = assign_pills.child(ec_pill_tab(
                    theme,
                    ptitle,
                    move || current_project == Some(pid),
                    move || {
                        store.task_graph.update(|g| {
                            if let Some(t) = g.task_mut(tid) {
                                t.project_id = Some(pid);
                                t.area_id = paid;
                            }
                        });
                    },
                ));
            }
            assign_col = assign_col.child(assign_pills);
            detail = detail.child(assign_col);

            // Priority selector
            detail = detail.child(
                view()
                    .w_full()
                    .gap(px(6.0))
                    .child(
                        text("Priority")
                            .text_size(fpx(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink_70),
                    )
                    .child(
                        view().w_full().flex_row().flex_wrap().gap(px(6.0)).children(
                            [Priority::P1, Priority::P2, Priority::P3, Priority::P4]
                                .into_iter()
                                .map(move |prio| {
                                    ec_pill_tab(
                                        theme,
                                        prio.badge(),
                                        move || current_priority == prio,
                                        move || {
                                            store.task_graph.update(|g| {
                                                if let Some(t) = g.task_mut(tid) {
                                                    t.priority = prio;
                                                }
                                            });
                                        },
                                    )
                                }),
                        ),
                    ),
            );

            // Delete task
            detail = detail.child(
                view().w_full().flex_row().justify_end().child(ec_button(
                    theme,
                    ButtonTone::Danger,
                    "Delete Task",
                    move || {
                        let _ = selected_task_id.try_set(None);
                        store.task_graph.update(|g| {
                            g.remove_task(tid);
                        });
                    },
                )),
            );

            detail
        }
        None => ec_card(theme)
            .w(px(330.0))
            .flex_shrink(0.0)
            .gap(px(8.0))
            .child(
                text("Task Details & Subtasks")
                    .text_size(fpx(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme.get().palette().ink),
            )
            .child(
                text("Select any task to add subtasks, move it to a folder or list, or adjust its priority.")
                    .text_size(fpx(12.5))
                    .text_color(move || theme.get().palette().ink_55),
            ),
    };

    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_start()
        .gap(px(16.0))
        .child(sidebar)
        .child(center)
        .child(right)
}

fn available_gtd_view(store: AppStore) -> View {
    let today = store.today.get().to_tuple();
    let graph = store.task_graph.get();
    let available = graph.available_tasks(today);
    let available_ids: BTreeSet<u64> = available.iter().map(|t| t.id).collect();

    let gated_open: Vec<&RichTask> = graph
        .tasks()
        .filter(|t| t.status.is_open() && !available_ids.contains(&t.id))
        .collect();
    let completed_count = graph
        .tasks()
        .filter(|t| t.status == TaskStatus::Completed)
        .count();

    let mut avail_card = ec_card(store.theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(IconKind::CheckSquare, 17.0, move || {
                            store.theme.get().palette().accent
                        }))
                        .child(
                            text("Available Next Actions")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Accent,
                            format!("{} available", available.len()),
                        ))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Neutral,
                            format!("{} gated", gated_open.len()),
                        ))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Success,
                            format!("{completed_count} completed"),
                        )),
                ),
        )
        .child(
            text("Only unblocked, non-deferred tasks appear here. Completing the first step in a sequential project unlocks the next.")
                .text_size(crate::ui::fpx(12.5))
                .text_color(move || store.theme.get().palette().ink_55),
        );

    if available.is_empty() {
        avail_card = avail_card.child(empty_notice(store, "All actionable tasks are completed."));
    } else {
        let mut list = view().w_full().gap(px(8.0));
        for task in available {
            list = list.child(render_task_row(store, &graph, task));
        }
        avail_card = avail_card.child(list);
    }

    let mut gated_card = ec_card(store.theme).w_full().gap(px(12.0)).child(
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                text("Gated & Unavailable")
                    .text_size(crate::ui::fpx(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || store.theme.get().palette().ink),
            )
            .child(ec_badge(
                store.theme,
                BadgeTone::Neutral,
                format!("{} held back", gated_open.len()),
            )),
    );

    if gated_open.is_empty() {
        gated_card = gated_card.child(empty_notice(
            store,
            "No tasks are currently gated by sequential projects, dependencies, or defer dates.",
        ));
    } else {
        let mut rows = view().w_full().gap(px(8.0));
        for task in gated_open {
            let reason = explain_unavailable_reason(&graph, task, today);
            let project_label = resolve_project_label(&graph, task);
            rows = rows.child(
                view()
                    .w_full()
                    .px(px(14.0))
                    .py(px(11.0))
                    .rounded(px(radius::WELL))
                    .bg(move || store.theme.get().palette().well.opacity(0.75))
                    .border_1()
                    .border_color(move || store.theme.get().palette().line)
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        view()
                            .flex_1()
                            .gap(px(3.0))
                            .child(
                                text(task.title.clone())
                                    .text_size(crate::ui::fpx(13.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || store.theme.get().palette().ink_70),
                            )
                            .child(
                                text(format!("{project_label} | {reason}"))
                                    .text_size(crate::ui::fpx(11.5))
                                    .text_color(move || store.theme.get().palette().ink_55),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(ec_badge(
                                store.theme,
                                BadgeTone::Neutral,
                                task.priority.badge(),
                            ))
                            .child(ec_badge(store.theme, BadgeTone::Neutral, "Gated")),
                    ),
            );
        }
        gated_card = gated_card.child(rows);
    }

    view()
        .w_full()
        .gap(px(20.0))
        .child(avail_card)
        .child(gated_card)
}

fn eisenhower_matrix_view(store: AppStore) -> View {
    let today = store.today.get().to_tuple();
    let graph = store.task_graph.get();
    let matrix = EisenhowerMatrix::from_graph(&graph, today);

    view()
        .w_full()
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(16.0))
                .child(eisenhower_quadrant_card(
                    store,
                    &graph,
                    EisenhowerQuadrant::DoFirst,
                    "Urgent & important: execute immediately",
                    BadgeTone::Danger,
                    &matrix.do_first,
                ))
                .child(eisenhower_quadrant_card(
                    store,
                    &graph,
                    EisenhowerQuadrant::Schedule,
                    "Important, not urgent: protect deep work blocks",
                    BadgeTone::Accent,
                    &matrix.schedule,
                )),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(16.0))
                .child(eisenhower_quadrant_card(
                    store,
                    &graph,
                    EisenhowerQuadrant::Delegate,
                    "Urgent, lower leverage: delegate or streamline",
                    BadgeTone::Neutral,
                    &matrix.delegate,
                ))
                .child(eisenhower_quadrant_card(
                    store,
                    &graph,
                    EisenhowerQuadrant::Eliminate,
                    "Neither urgent nor important: defer or drop",
                    BadgeTone::Neutral,
                    &matrix.eliminate,
                )),
        )
}

fn eisenhower_quadrant_card(
    store: AppStore,
    graph: &TaskGraph,
    quadrant: EisenhowerQuadrant,
    subtitle: &'static str,
    tone: BadgeTone,
    task_ids: &[u64],
) -> View {
    let mut card = ec_card(store.theme)
        .flex_1()
        .min_w(px(320.0))
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text(quadrant.label())
                                .text_size(crate::ui::fpx(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            text(subtitle)
                                .text_size(crate::ui::fpx(12.0))
                                .text_color(move || store.theme.get().palette().ink_55),
                        ),
                )
                .child(ec_badge(
                    store.theme,
                    tone,
                    format!("{} tasks", task_ids.len()),
                )),
        );

    if task_ids.is_empty() {
        card = card.child(empty_notice(store, "Clear quadrant."));
        return card;
    }

    let mut rows = view().w_full().gap(px(8.0));
    for &id in task_ids {
        if let Some(task) = graph.task(id) {
            rows = rows.child(render_task_row(store, graph, task));
        }
    }
    card.child(rows)
}

fn kanban_board_view(store: AppStore) -> View {
    let graph = store.task_graph.get();
    let board = KanbanBoard::build(&graph, KanbanGroupBy::Priority);

    let mut grid = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_start()
        .gap(px(14.0));

    for column in &board.columns {
        grid = grid.child(kanban_column_card(store, &graph, column));
    }

    grid
}

fn kanban_column_card(store: AppStore, graph: &TaskGraph, column: &KanbanColumn) -> View {
    let badge_tone = match column.key.as_str() {
        "P1" => BadgeTone::Danger,
        "P2" => BadgeTone::Accent,
        _ => BadgeTone::Neutral,
    };

    let mut col = ec_card(store.theme)
        .flex_1()
        .min_w(px(230.0))
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .pb(px(8.0))
                .border_b_1()
                .border_color(move || store.theme.get().palette().line)
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text(column.title.clone())
                        .text_size(crate::ui::fpx(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || store.theme.get().palette().ink),
                )
                .child(ec_badge(
                    store.theme,
                    badge_tone,
                    format!("{}", column.task_ids.len()),
                )),
        );

    if column.task_ids.is_empty() {
        col = col.child(empty_notice(store, "No tasks in lane."));
        return col;
    }

    let mut cards = view().w_full().gap(px(8.0));
    for &task_id in &column.task_ids {
        if let Some(task) = graph.task(task_id) {
            cards = cards.child(kanban_task_tile(store, graph, task));
        }
    }
    col.child(cards)
}

fn kanban_task_tile(store: AppStore, graph: &TaskGraph, task: &RichTask) -> View {
    let task_id = task.id;
    let completed = task.status == TaskStatus::Completed;
    let project_label = resolve_project_label(graph, task);
    let status_label = task_status_label(&task.status);
    let estimate = task.estimate_minutes.unwrap_or(0);

    view()
        .w_full()
        .p(px(12.0))
        .rounded(px(radius::WELL))
        .bg(move || {
            let p = store.theme.get().palette();
            if completed {
                p.well.opacity(0.65)
            } else {
                p.well
            }
        })
        .border_1()
        .border_color(move || store.theme.get().palette().line)
        .gap(px(8.0))
        .child(
            text(task.title.clone())
                .text_size(crate::ui::fpx(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let p = store.theme.get().palette();
                    if completed { p.ink_55 } else { p.ink }
                }),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    text(project_label)
                        .text_size(crate::ui::fpx(11.5))
                        .text_color(move || store.theme.get().palette().ink_55),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(ec_badge(
                            store.theme,
                            if completed {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Neutral
                            },
                            status_label,
                        ))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Neutral,
                            format!("{estimate}m"),
                        )),
                ),
        )
        .child(ec_button(
            store.theme,
            ButtonTone::Secondary,
            if completed { "Reopen" } else { "Complete" },
            move || toggle_task_completion(store, task_id),
        ))
}

fn perspectives_view(store: AppStore, query_text: Signal<String>) -> View {
    let query_card = ec_card(store.theme)
        .w_full()
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(icon(IconKind::Search, 17.0, move || {
                    store.theme.get().palette().accent
                }))
                .child(
                    text("Perspective Query Engine")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || store.theme.get().palette().ink),
                ),
        )
        .child(view().w_full().child(ec_input(
            store.theme,
            "Query tasks (e.g. priority <= P2 AND NOT blocked)",
            query_text,
            |_| {},
        )))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(PERSPECTIVE_PRESETS.into_iter().map(move |(label, expr)| {
                    ec_pill_tab(
                        store.theme,
                        label,
                        move || query_text.get().trim() == expr,
                        move || query_text.set(expr.to_owned()),
                    )
                })),
        );

    let results_section = dynamic(move || {
        let today = store.today.get().to_tuple();
        let graph = store.task_graph.get();
        let raw_query = query_text.get();

        match PerspectiveQuery::parse(&raw_query) {
            Ok(parsed) => {
                let matches = parsed.evaluate(&graph, today);
                let mut card = ec_card(store.theme).w_full().gap(px(12.0)).child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            text("Matching Tasks")
                                .text_size(crate::ui::fpx(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Success,
                            format!("{} match(es)", matches.len()),
                        )),
                );

                if matches.is_empty() {
                    card = card.child(empty_notice(
                        store,
                        "No tasks match the current perspective expression.",
                    ));
                } else {
                    let mut rows = view().w_full().gap(px(8.0));
                    for task in matches {
                        rows = rows.child(render_task_row(store, &graph, task));
                    }
                    card = card.child(rows);
                }
                card
            }
            Err(err) => ec_card(store.theme)
                .w_full()
                .gap(px(10.0))
                .border_l(px(3.0))
                .border_l_color(move || store.theme.get().palette().danger)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Danger,
                            "Query Parse Error",
                        ))
                        .child(
                            text("Check operator syntax or field names.")
                                .text_size(crate::ui::fpx(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || store.theme.get().palette().ink),
                        ),
                )
                .child(
                    text(err.to_string())
                        .text_size(crate::ui::fpx(12.5))
                        .tabular_nums()
                        .text_color(move || store.theme.get().palette().danger),
                )
                .child(
                    text("Supported predicates: priority, energy, status, bucket, estimate, tag:, project:, area:, text:, blocked, available, overdue, deferred, has:deadline, SORT BY, GROUP BY.")
                        .text_size(crate::ui::fpx(12.0))
                        .text_color(move || store.theme.get().palette().ink_55),
                ),
        }
    });

    view()
        .w_full()
        .gap(px(16.0))
        .child(query_card)
        .child(results_section)
}

fn weekly_review_view(store: AppStore) -> View {
    let today = store.today.get();
    let graph = store.task_graph.get();
    let review = match WeeklyReviewState::compute(&graph, today.to_tuple()) {
        Ok(state) => state,
        Err(err) => {
            return ec_card(store.theme).w_full().child(
                text(format!("Unable to compute weekly review: {err}"))
                    .text_size(crate::ui::fpx(13.5))
                    .text_color(move || store.theme.get().palette().danger),
            );
        }
    };

    let kpi_strip = view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(14.0))
        .child(review_kpi_card(
            store,
            "Inbox",
            review.inbox_count,
            if review.inbox_count == 0 {
                BadgeTone::Success
            } else {
                BadgeTone::Accent
            },
            if review.inbox_count == 0 {
                "Inbox zero"
            } else {
                "Awaiting clarification"
            },
        ))
        .child(review_kpi_card(
            store,
            "Overdue",
            review.overdue_task_ids.len(),
            if review.overdue_task_ids.is_empty() {
                BadgeTone::Success
            } else {
                BadgeTone::Danger
            },
            "Past hard deadline",
        ))
        .child(review_kpi_card(
            store,
            "Stale Projects",
            review.stale_projects.len(),
            if review.stale_projects.is_empty() {
                BadgeTone::Success
            } else {
                BadgeTone::Danger
            },
            "Due for GTD review",
        ))
        .child(review_kpi_card(
            store,
            "Next 7 Days",
            review.upcoming_7day_deadline_ids.len(),
            BadgeTone::Accent,
            "Upcoming hard deadlines",
        ));

    let stale_card = stale_projects_card(store, today, &review.stale_projects);
    let deadlines_card = review_deadlines_card(
        store,
        &graph,
        &review.overdue_task_ids,
        &review.upcoming_7day_deadline_ids,
    );

    view()
        .w_full()
        .gap(px(18.0))
        .child(kpi_strip)
        .child(stale_card)
        .child(deadlines_card)
}

fn review_kpi_card(
    store: AppStore,
    title: &'static str,
    count: usize,
    tone: BadgeTone,
    caption: &'static str,
) -> View {
    ec_card(store.theme)
        .flex_1()
        .min_w(px(180.0))
        .gap(px(8.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text(title)
                        .text_size(crate::ui::fpx(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || store.theme.get().palette().ink_70),
                )
                .child(ec_badge(store.theme, tone, format!("{count}"))),
        )
        .child(
            text(format!("{count}"))
                .text_size(crate::ui::fpx(28.0))
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || store.theme.get().palette().ink),
        )
        .child(
            text(caption)
                .text_size(crate::ui::fpx(12.0))
                .text_color(move || store.theme.get().palette().ink_55),
        )
}

fn stale_projects_card(store: AppStore, today: NaiveDay, stale: &[StaleProject]) -> View {
    let card = ec_card(store.theme).w_full().gap(px(12.0)).child(
        view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                text("Projects Needing Review")
                    .text_size(crate::ui::fpx(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || store.theme.get().palette().ink),
            )
            .child(ec_badge(
                store.theme,
                if stale.is_empty() {
                    BadgeTone::Success
                } else {
                    BadgeTone::Danger
                },
                if stale.is_empty() {
                    "All current".to_owned()
                } else {
                    format!("{} stale", stale.len())
                },
            )),
    );

    if stale.is_empty() {
        return card.child(empty_notice(
            store,
            "Every active project is within its GTD review cadence.",
        ));
    }

    let mut rows = view().w_full().gap(px(8.0));
    for item in stale {
        let project_id = item.project_id;
        let cadence = match item.days_since_review {
            Some(days) => format!(
                "{days}d since review | cadence every {}d",
                item.review_interval_days
            ),
            None => format!(
                "Never reviewed | cadence every {}d",
                item.review_interval_days
            ),
        };
        rows = rows.child(
            view()
                .w_full()
                .px(px(14.0))
                .py(px(11.0))
                .rounded(px(radius::WELL))
                .bg(move || store.theme.get().palette().well)
                .border_1()
                .border_color(move || store.theme.get().palette().line)
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text(item.title.clone())
                                .text_size(crate::ui::fpx(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            text(cadence)
                                .text_size(crate::ui::fpx(12.0))
                                .tabular_nums()
                                .text_color(move || store.theme.get().palette().ink_55),
                        ),
                )
                .child(ec_button(
                    store.theme,
                    ButtonTone::Secondary,
                    "Mark Reviewed",
                    move || {
                        store.task_graph.update(|g| {
                            if let Some(proj) = g.project_mut(project_id) {
                                proj.last_reviewed_date = Some(today.to_tuple());
                            }
                        });
                    },
                )),
        );
    }

    card.child(rows)
}

fn review_deadlines_card(
    store: AppStore,
    graph: &TaskGraph,
    overdue_ids: &[u64],
    upcoming_ids: &[u64],
) -> View {
    let card = ec_card(store.theme).w_full().gap(px(12.0)).child(
        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                text("Overdue & Upcoming 7-Day Deadlines")
                    .text_size(crate::ui::fpx(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || store.theme.get().palette().ink),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(ec_badge(
                        store.theme,
                        if overdue_ids.is_empty() {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Danger
                        },
                        format!("{} overdue", overdue_ids.len()),
                    ))
                    .child(ec_badge(
                        store.theme,
                        BadgeTone::Accent,
                        format!("{} upcoming", upcoming_ids.len()),
                    )),
            ),
    );

    if overdue_ids.is_empty() && upcoming_ids.is_empty() {
        return card.child(empty_notice(
            store,
            "No overdue tasks or hard deadlines in the next 7 days.",
        ));
    }

    let mut rows = view().w_full().gap(px(8.0));
    for &id in overdue_ids {
        if let Some(task) = graph.task(id) {
            rows = rows.child(render_task_row(store, graph, task));
        }
    }
    for &id in upcoming_ids {
        if let Some(task) = graph.task(id) {
            rows = rows.child(render_task_row(store, graph, task));
        }
    }
    card.child(rows)
}

fn render_task_row(store: AppStore, graph: &TaskGraph, task: &RichTask) -> impl IntoElement {
    let task_id = task.id;
    let time_slot = task
        .hard_deadline
        .map(|(y, m, d)| SharedString::from(format!("Due {y:04}-{m:02}-{d:02}")));
    let project_label = resolve_project_label(graph, task);

    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(view().flex_1().child(ec_task_row(
            store.theme,
            TaskRowSpec {
                title: task.title.clone().into(),
                time_slot,
                project: project_label.into(),
                priority: task.priority,
                estimate_minutes: task.estimate_minutes.unwrap_or(0),
            },
            move || {
                store.task_graph.with(|g| {
                    g.task(task_id)
                        .is_some_and(|t| t.status == TaskStatus::Completed)
                })
            },
            move || toggle_task_completion(store, task_id),
        )))
        .child(ec_button(
            store.theme,
            ButtonTone::Secondary,
            "Delete",
            move || {
                store.task_graph.update(|g| {
                    g.remove_task(task_id);
                });
                store.time_blocks.update(|blocks| {
                    blocks.retain(|b| b.task_id != Some(task_id));
                });
            },
        ))
}

fn empty_notice(store: AppStore, message: &'static str) -> View {
    view()
        .w_full()
        .px(px(14.0))
        .py(px(12.0))
        .rounded(px(radius::WELL))
        .bg(move || store.theme.get().palette().well.opacity(0.65))
        .child(
            text(message)
                .text_size(crate::ui::fpx(13.0))
                .text_color(move || store.theme.get().palette().ink_55),
        )
}

fn toggle_task_completion(store: AppStore, task_id: u64) {
    store.task_graph.update(|graph| {
        if let Some(task) = graph.task_mut(task_id) {
            task.status = if task.status == TaskStatus::Completed {
                TaskStatus::Active
            } else {
                TaskStatus::Completed
            };
        }
    });
}

fn resolve_project_label(graph: &TaskGraph, task: &RichTask) -> String {
    if let Some(pid) = task.project_id
        && let Some(project) = graph.project(pid)
    {
        return project.title.clone();
    }
    if let Some(aid) = task.area_id
        && let Some(area) = graph.area(aid)
    {
        return area.name.clone();
    }
    if let Some(tag) = task.tags.first() {
        return format!("#{tag}");
    }
    "Inbox".to_owned()
}

fn explain_unavailable_reason(
    graph: &TaskGraph,
    task: &RichTask,
    today: (i32, u8, u8),
) -> &'static str {
    if !task.status.is_actionable() {
        return match task.status {
            TaskStatus::WaitingFor(_) => "Waiting for external response",
            TaskStatus::Someday => "Deferred to Someday / Maybe",
            _ => "Inactive status",
        };
    }
    if task.is_deferred_on(today) {
        return "Deferred until future date";
    }
    if graph.is_task_blocked(task.id) {
        return "Blocked by open dependency";
    }
    if let Some(pid) = task.project_id
        && let Some(project) = graph.project(pid)
    {
        if project.status != ProjectStatus::Active {
            return "Project is on hold";
        }
        if project.mode == ProjectMode::Sequential {
            return "Sequential project: waiting on prior step";
        }
    }
    "Unavailable"
}

fn task_status_label(status: &TaskStatus) -> &'static str {
    match status {
        TaskStatus::Inbox => "Inbox",
        TaskStatus::Active => "Active",
        TaskStatus::WaitingFor(_) => "Waiting",
        TaskStatus::Someday => "Someday",
        TaskStatus::Completed => "Done",
        TaskStatus::Dropped => "Dropped",
    }
}
