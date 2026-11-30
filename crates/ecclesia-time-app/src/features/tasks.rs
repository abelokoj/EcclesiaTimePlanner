//! Full GTD Tasks workspace screen: Available GTD (with sequential project
//! gating), Eisenhower 2x2 Matrix, Priority Kanban Board, Live Perspective
//! Query Engine, and GTD Weekly Review Wizard.

use std::collections::BTreeSet;

use ecclesia_temporal::nlp::{TaskPriority, parse_task_input};
use ecclesia_time_core::{
    DayBucket, EisenhowerMatrix, EisenhowerQuadrant, KanbanBoard, KanbanColumn, KanbanGroupBy,
    NaiveDay, PerspectiveQuery, Priority, ProjectMode, ProjectStatus, RichTask, StaleProject,
    TaskGraph, TaskStatus, WeeklyReviewState,
};
use nsh_core::prelude::*;

use crate::state::{AppStore, to_civil_date};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, TaskRowSpec, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab,
        ec_task_row,
    },
    icons::{IconKind, icon},
    theme::radius,
};

/// Active sub-view inside the Tasks workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum TasksSubView {
    #[default]
    AvailableGtd,
    Eisenhower,
    Kanban,
    Perspectives,
    WeeklyReview,
}

impl TasksSubView {
    const fn all() -> [Self; 5] {
        [
            Self::AvailableGtd,
            Self::Eisenhower,
            Self::Kanban,
            Self::Perspectives,
            Self::WeeklyReview,
        ]
    }

    const fn label(self) -> &'static str {
        match self {
            Self::AvailableGtd => "Available GTD",
            Self::Eisenhower => "Eisenhower 2x2",
            Self::Kanban => "Kanban",
            Self::Perspectives => "Perspectives",
            Self::WeeklyReview => "Weekly Review",
        }
    }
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

/// Renders the full GTD Tasks workspace screen.
pub(crate) fn tasks_view(store: AppStore) -> impl IntoElement {
    let active_tab = signal(TasksSubView::AvailableGtd);
    let query_text = signal("priority <= P2 AND NOT blocked".to_owned());
    let new_task_text = signal(String::new());

    view()
        .w_full()
        .gap(px(20.0))
        .child(tasks_header(store, active_tab))
        .child(tasks_quick_add_bar(store, new_task_text))
        .child(dynamic(move || match active_tab.get() {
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
                                        "{avail} available now · {open} open across {} projects",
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

fn tasks_quick_add_bar(store: AppStore, draft: Signal<String>) -> impl IntoElement {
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
        task.do_date = parsed
            .due_date
            .map(|d| (d.year, d.month, d.day))
            .or_else(|| Some(today.to_tuple()));
        task.bucket = DayBucket::Morning;
        for ctx in &parsed.contexts {
            if !task.has_tag(ctx) {
                task.tags.push(ctx.clone());
            }
        }
        store.task_graph.update(|graph| {
            let _ = graph.add_task(task);
        });
        draft.set(String::new());
    };

    ec_card(store.theme).w_full().child(
        view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(view().flex_1().child(ec_input(
                store.theme,
                "Add task to GTD inbox (e.g. Draft release notes !p2 ~45m @work)",
                draft,
                submit,
            )))
            .child(ec_button(
                store.theme,
                ButtonTone::Primary,
                "Add Task",
                move || {
                    let raw = draft.get_untracked();
                    submit(&raw);
                },
            )),
    )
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
                                text(format!("{project_label} · {reason}"))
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
                    "Urgent & important — execute immediately",
                    BadgeTone::Danger,
                    &matrix.do_first,
                ))
                .child(eisenhower_quadrant_card(
                    store,
                    &graph,
                    EisenhowerQuadrant::Schedule,
                    "Important, not urgent — protect deep work blocks",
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
                    "Urgent, lower leverage — delegate or streamline",
                    BadgeTone::Neutral,
                    &matrix.delegate,
                ))
                .child(eisenhower_quadrant_card(
                    store,
                    &graph,
                    EisenhowerQuadrant::Eliminate,
                    "Neither urgent nor important — defer or drop",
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
                "{days}d since review · cadence every {}d",
                item.review_interval_days
            ),
            None => format!(
                "Never reviewed · cadence every {}d",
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
            return "Sequential project — waiting on prior step";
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
