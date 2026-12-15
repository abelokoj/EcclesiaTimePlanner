//! Today workspace screen: live NLP Quick-Add, Things 3 Morning / Afternoon /
//! This Evening slate, Structured 24-hour Visual Day Timeline, Radial Day Dial,
//! Daily Capacity Budget, and Morning Ritual / Evening Shutdown summaries.

use ecclesia_temporal::{
    RecurrenceRule, RecurrenceUnit, instant_to_local,
    nlp::{ParsedTaskInput, TaskPriority, parse_task_input},
    rrule::QuotaPeriod,
};
use ecclesia_time_core::{
    CapacityStatus, ConflictScope, DayBucket, FreeGap, MINUTES_PER_DAY, Priority, RichTask,
    TaskGraph, TaskStatus, TimeBlock, Weekday, build_evening_shutdown, build_morning_planning,
    compute_daily_capacity, detect_conflicts, find_free_gaps,
};
use nsh_core::prelude::*;

use crate::features::tasks::{format_deadline_tuple, parse_deadline_input};
use crate::state::{AppStore, to_civil_date};
use crate::ui::{
    clock_faces::radial_day_dial,
    controls::{
        BadgeTone, ButtonTone, TaskRowSpec, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab,
        ec_progress_bar, ec_task_row,
    },
    format_clock_hm, format_minute_clock,
    icons::{IconKind, icon},
    theme::radius,
};

/// Active daily ritual drawer selection on the Today header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RitualView {
    None,
    Morning,
    Evening,
}

/// Renders the primary Today workspace screen.
pub(crate) fn today_view(store: AppStore) -> impl IntoElement {
    let active_ritual = signal(RitualView::None);

    view()
        .w_full()
        .gap(px(20.0))
        .child(today_header(store, active_ritual))
        .child(ritual_summary_drawer(store, active_ritual))
        .child(nlp_quick_add_card(store))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(20.0))
                .child(today_slate_column(store))
                .child(timeline_and_dial_column(store)),
        )
}

fn today_header(store: AppStore, active_ritual: Signal<RitualView>) -> impl IntoElement {
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Today")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || store.theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        let day = store.today.get();
                        format!("{} | {day}", weekday_label(day.weekday()))
                    })
                    .text_size(crate::ui::fpx(13.5))
                    .tabular_nums()
                    .text_color(move || store.theme.get().palette().ink_55),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(dynamic(move || {
                    let today = store.today.get();
                    let graph = store.task_graph.get();
                    let blocks = store.time_blocks.get();
                    let cap = store.daily_capacity_min.get();
                    let morning =
                        build_morning_planning(today, &graph, &blocks, cap, 7 * 60, 22 * 60);
                    let evening = build_evening_shutdown(today, &graph, &blocks);
                    let evening_total =
                        evening.completed_task_ids.len() + evening.unfinished_today_task_ids.len();

                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Neutral,
                            format!(
                                "Morning Ritual | {} ready | {} blocks",
                                morning.available_task_count, morning.scheduled_blocks
                            ),
                        ))
                        .child(ec_badge(
                            store.theme,
                            if evening.unfinished_today_task_ids.is_empty() && evening_total > 0 {
                                BadgeTone::Success
                            } else {
                                BadgeTone::Accent
                            },
                            format!(
                                "Evening Shutdown | {}/{} done",
                                evening.completed_task_ids.len(),
                                evening_total
                            ),
                        ))
                }))
                .child(ec_pill_tab(
                    store.theme,
                    "Morning Ritual",
                    move || active_ritual.get() == RitualView::Morning,
                    move || {
                        active_ritual.update(|cur| {
                            *cur = if *cur == RitualView::Morning {
                                RitualView::None
                            } else {
                                RitualView::Morning
                            };
                        });
                    },
                ))
                .child(ec_pill_tab(
                    store.theme,
                    "Evening Shutdown",
                    move || active_ritual.get() == RitualView::Evening,
                    move || {
                        active_ritual.update(|cur| {
                            *cur = if *cur == RitualView::Evening {
                                RitualView::None
                            } else {
                                RitualView::Evening
                            };
                        });
                    },
                )),
        )
}

fn ritual_summary_drawer(store: AppStore, active_ritual: Signal<RitualView>) -> impl IntoElement {
    dynamic(move || match active_ritual.get() {
        RitualView::None => view(),
        RitualView::Morning => {
            let today = store.today.get();
            let graph = store.task_graph.get();
            let blocks = store.time_blocks.get();
            let cap = store.daily_capacity_min.get();
            let summary = build_morning_planning(today, &graph, &blocks, cap, 7 * 60, 22 * 60);

            let top_titles: Vec<String> = summary
                .suggested_top_task_ids
                .iter()
                .filter_map(|id| graph.task(*id).map(|t| t.title.clone()))
                .collect();

            ec_card(store.theme)
                .w_full()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            text("Morning Planning Ritual")
                                .text_size(crate::ui::fpx(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(
                                    store.theme,
                                    BadgeTone::Accent,
                                    format!("{} available", summary.available_task_count),
                                ))
                                .child(ec_badge(
                                    store.theme,
                                    BadgeTone::Neutral,
                                    format!("{} free gaps", summary.free_gaps.len()),
                                ))
                                .child(ec_badge(
                                    store.theme,
                                    if summary.conflicts.is_empty() {
                                        BadgeTone::Success
                                    } else {
                                        BadgeTone::Danger
                                    },
                                    if summary.conflicts.is_empty() {
                                        "0 conflicts".to_owned()
                                    } else {
                                        format!("{} conflicts", summary.conflicts.len())
                                    },
                                )),
                        ),
                )
                .child(
                    text(if top_titles.is_empty() {
                        "Your slate is clear. Capture top priorities with quick-add below."
                            .to_owned()
                    } else {
                        format!("Suggested focus: {}", top_titles.join(" | "))
                    })
                    .text_size(crate::ui::fpx(13.0))
                    .text_color(move || store.theme.get().palette().ink_70),
                )
        }
        RitualView::Evening => {
            let today = store.today.get();
            let graph = store.task_graph.get();
            let blocks = store.time_blocks.get();
            let summary = build_evening_shutdown(today, &graph, &blocks);
            let pct = (summary.completion_rate * 100.0).round() as u32;

            ec_card(store.theme)
                .w_full()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            text("Evening Shutdown Ritual")
                                .text_size(crate::ui::fpx(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(
                                    store.theme,
                                    BadgeTone::Success,
                                    format!("{} completed", summary.completed_task_ids.len()),
                                ))
                                .child(ec_badge(
                                    store.theme,
                                    if summary.unfinished_today_task_ids.is_empty() {
                                        BadgeTone::Success
                                    } else {
                                        BadgeTone::Neutral
                                    },
                                    format!(
                                        "{} remaining",
                                        summary.unfinished_today_task_ids.len()
                                    ),
                                ))
                                .child(ec_badge(
                                    store.theme,
                                    BadgeTone::Accent,
                                    format!(
                                        "{pct}% | {}m / {}m",
                                        summary.completed_minutes, summary.planned_minutes
                                    ),
                                )),
                        ),
                )
                .child(
                    text(summary.reflection_prompt)
                        .text_size(crate::ui::fpx(13.0))
                        .text_color(move || store.theme.get().palette().ink_70),
                )
        }
    })
}

fn nlp_quick_add_card(store: AppStore) -> impl IntoElement {
    let deadline_draft = signal(String::new());
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(view().flex_1().min_w(px(240.0)).child(ec_input(
                    theme,
                    "Add task with natural language (e.g. Review sermon every fri 9am !p1 #work ~30m)",
                    store.quick_add_text,
                    move |submitted: &str| {
                        let dl = deadline_draft.get_untracked();
                        submit_quick_add(store, submitted, &dl);
                        let _ = deadline_draft.try_set(String::new());
                    },
                )))
                .child(view().w(px(184.0)).child(ec_input(
                    theme,
                    "Deadline (YYYY-MM-DD)",
                    deadline_draft,
                    move |_| {
                        let raw = store.quick_add_text.get_untracked();
                        let dl = deadline_draft.get_untracked();
                        submit_quick_add(store, &raw, &dl);
                        let _ = deadline_draft.try_set(String::new());
                    },
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add",
                    move || {
                        let raw = store.quick_add_text.get_untracked();
                        let dl = deadline_draft.get_untracked();
                        submit_quick_add(store, &raw, &dl);
                        let _ = deadline_draft.try_set(String::new());
                    },
                )),
        )
        .child(dynamic(move || {
            let raw = store.quick_add_text.get();
            let dl_raw = deadline_draft.get();
            let today = store.today.get();
            let parsed_dl = parse_deadline_input(&dl_raw, today);
            if raw.trim().is_empty() && dl_raw.trim().is_empty() {
                return view().flex_row().items_center().gap(px(8.0)).child(
                    text("Live parser recognizes !p1–p4, #project, @context, ~30m, 9am..10am, recurrence, and optional YYYY-MM-DD deadline.")
                        .text_size(crate::ui::fpx(12.0))
                        .text_color(move || theme.get().palette().ink_55),
                );
            }

            let parsed = parse_task_input(&raw, to_civil_date(today));
            let mut pills = view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0));

            if !parsed.clean_title.is_empty() {
                pills = pills.child(ec_badge(
                    theme,
                    BadgeTone::Neutral,
                    format!("Title: {}", parsed.clean_title),
                ));
            }
            if let Some(dl) = parsed_dl {
                pills = pills.child(ec_badge(
                    theme,
                    if dl <= today.to_tuple() {
                        BadgeTone::Danger
                    } else {
                        BadgeTone::Accent
                    },
                    format!("Deadline: {}", format_deadline_tuple(dl)),
                ));
            } else if !dl_raw.trim().is_empty() {
                pills = pills.child(ec_badge(
                    theme,
                    BadgeTone::Danger,
                    "Deadline format: YYYY-MM-DD, tomorrow, or +3d",
                ));
            }
            if let Some(prio) = parsed.priority {
                let mapped = map_nlp_priority(prio);
                let tone = if mapped == Priority::P1 {
                    BadgeTone::Danger
                } else {
                    BadgeTone::Accent
                };
                pills = pills.child(ec_badge(
                    store.theme,
                    tone,
                    format!("Priority: {}", mapped.badge()),
                ));
            }
            if let Some(est) = parsed.estimate_minutes {
                pills = pills.child(ec_badge(
                    store.theme,
                    BadgeTone::Accent,
                    format!("Estimate: {}", format_duration_compact(est)),
                ));
            }
            if let Some(project) = parsed.project.as_ref() {
                pills = pills.child(ec_badge(
                    store.theme,
                    BadgeTone::Success,
                    format!("Project: #{project}"),
                ));
            }
            if let Some(due) = parsed.due_date {
                pills = pills.child(ec_badge(
                    store.theme,
                    BadgeTone::Neutral,
                    format!("Due: {due}"),
                ));
            }
            if let Some(range) = parsed.time_range {
                let use_24h = store.use_24h_clock.get();
                let label = match range.end {
                    Some(end) => {
                        format!(
                            "Time: {}–{}",
                            format_clock_hm(range.start.hour, range.start.minute, use_24h),
                            format_clock_hm(end.hour, end.minute, use_24h)
                        )
                    }
                    None => format!(
                        "Time: {}",
                        format_clock_hm(range.start.hour, range.start.minute, use_24h)
                    ),
                };
                pills = pills.child(ec_badge(store.theme, BadgeTone::Accent, label));
            }
            if let Some(rule) = parsed.recurrence.as_ref() {
                pills = pills.child(ec_badge(
                    store.theme,
                    BadgeTone::Accent,
                    format!("Recurrence: {}", format_recurrence(rule)),
                ));
            }
            for ctx in &parsed.contexts {
                pills = pills.child(ec_badge(
                    store.theme,
                    BadgeTone::Neutral,
                    format!("@{ctx}"),
                ));
            }

            pills
        }))
}

fn submit_quick_add(store: AppStore, raw: &str, deadline_raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }

    let today = store.today.get_untracked();
    let parsed = parse_task_input(trimmed, to_civil_date(today));
    let explicit_deadline = parse_deadline_input(deadline_raw, today);
    let title = if parsed.clean_title.trim().is_empty() {
        trimmed.to_owned()
    } else {
        parsed.clean_title.clone()
    };

    let task_id = store.alloc_id();
    let mut task = RichTask::new(task_id, title.clone());
    task.status = TaskStatus::Active;
    task.priority = parsed
        .priority
        .map(map_nlp_priority)
        .unwrap_or(Priority::P4);
    task.estimate_minutes = parsed
        .estimate_minutes
        .map(|mins| u16::try_from(mins).unwrap_or(u16::MAX))
        .or(Some(30));
    task.hard_deadline = explicit_deadline;
    task.do_date = parsed
        .due_date
        .map(|d| (d.year, d.month, d.day))
        .or_else(|| Some(today.to_tuple()));
    task.bucket = infer_bucket_from_parsed(&parsed);

    for ctx in &parsed.contexts {
        if !task.has_tag(ctx) {
            task.tags.push(ctx.clone());
        }
    }

    let mut matched_project_title = None::<String>;
    store.task_graph.update(|graph| {
        if let Some(proj_name) = parsed.project.as_deref() {
            let found = graph
                .projects()
                .find(|p| {
                    p.title.eq_ignore_ascii_case(proj_name)
                        || p.title
                            .to_ascii_lowercase()
                            .contains(&proj_name.to_ascii_lowercase())
                })
                .map(|p| (p.id, p.title.clone()));
            if let Some((pid, ptitle)) = found {
                task.project_id = Some(pid);
                matched_project_title = Some(ptitle);
            } else if !task.has_tag(proj_name) {
                task.tags.push(proj_name.to_owned());
            }
        }
        let _ = graph.add_task(task);
    });

    // If a wall-clock time was parsed for today, mirror it onto the 24h Visual Day Timeline.
    let is_for_today = parsed
        .due_date
        .is_none_or(|d| (d.year, d.month, d.day) == today.to_tuple());
    if is_for_today && let Some(range) = parsed.time_range {
        let start_minute = range.start.minutes_since_midnight();
        let fallback_len = parsed
            .estimate_minutes
            .map(|m| u16::try_from(m).unwrap_or(60))
            .unwrap_or(30)
            .max(15);
        let end_minute = range
            .end
            .map(|e| e.minutes_since_midnight())
            .unwrap_or_else(|| start_minute.saturating_add(fallback_len))
            .min(MINUTES_PER_DAY);
        if start_minute < end_minute {
            let block_id = store.alloc_id();
            let calendar_set = matched_project_title
                .or_else(|| parsed.project.clone())
                .unwrap_or_else(|| "Today".to_owned());
            store.time_blocks.update(|blocks| {
                blocks.push(TimeBlock {
                    id: block_id,
                    title: title.clone(),
                    start_minute,
                    end_minute,
                    task_id: Some(task_id),
                    calendar_set,
                    buffer_before_min: 0,
                    buffer_after_min: 0,
                    color_hex: String::new(),
                });
                blocks.sort_by_key(|b| (b.start_minute, b.end_minute, b.id));
            });
        }
    }

    store.quick_add_text.set(String::new());
}

fn today_slate_column(store: AppStore) -> impl IntoElement {
    ec_card(store.theme)
        .flex_1()
        .min_w(px(360.0))
        .gap(px(16.0))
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
                            text("Today's Slate")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || store.theme.get().palette().ink),
                        ),
                )
                .child(dynamic(move || {
                    let today = store.today.get().to_tuple();
                    let graph = store.task_graph.get();
                    let blocks = store.time_blocks.get();
                    let (done_min, total_min, done_count, total_count) =
                        summarize_today_tasks(&graph, &blocks, today);
                    let tone = if total_min > 0 && done_min >= total_min {
                        BadgeTone::Success
                    } else {
                        BadgeTone::Accent
                    };
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_badge(
                            store.theme,
                            BadgeTone::Neutral,
                            format!("{done_count}/{total_count}"),
                        ))
                        .child(ec_badge(
                            store.theme,
                            tone,
                            format!("{done_min}m / {total_min}m planned"),
                        ))
                })),
        )
        .child(dynamic(move || {
            let today = store.today.get().to_tuple();
            let graph = store.task_graph.get();
            let blocks = store.time_blocks.get();

            let mut container = view().w_full().gap(px(18.0));
            for bucket in [DayBucket::Morning, DayBucket::Afternoon, DayBucket::Evening] {
                container = container.child(bucket_section(store, &graph, &blocks, today, bucket));
            }
            container
        }))
}

fn bucket_section(
    store: AppStore,
    graph: &TaskGraph,
    blocks: &[TimeBlock],
    today: (i32, u8, u8),
    bucket: DayBucket,
) -> View {
    let mut bucket_tasks: Vec<&RichTask> = graph
        .tasks()
        .filter(|task| {
            task.status != TaskStatus::Dropped
                && task.bucket == bucket
                && is_task_for_today(task, blocks, today)
        })
        .collect();

    bucket_tasks.sort_by_key(|t| {
        (
            t.status == TaskStatus::Completed,
            t.priority,
            t.sort_order,
            t.id,
        )
    });

    let bucket_minutes: u32 = bucket_tasks
        .iter()
        .map(|t| u32::from(t.estimate_minutes.unwrap_or(0)))
        .fold(0_u32, u32::saturating_add);

    let mut section = view().w_full().gap(px(8.0)).child(
        view()
            .w_full()
            .pb(px(6.0))
            .border_b_1()
            .border_color(move || store.theme.get().palette().line)
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                text(bucket.label())
                    .text_size(crate::ui::fpx(14.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || store.theme.get().palette().ink),
            )
            .child(
                text(format!(
                    "{} tasks | {}m",
                    bucket_tasks.len(),
                    bucket_minutes
                ))
                .text_size(crate::ui::fpx(11.5))
                .tabular_nums()
                .text_color(move || store.theme.get().palette().ink_55),
            ),
    );

    if bucket_tasks.is_empty() {
        section = section.child(
            view()
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(radius::WELL))
                .bg(move || store.theme.get().palette().well.opacity(0.6))
                .child(
                    text("Open slate: no tasks scheduled in this window.")
                        .text_size(crate::ui::fpx(12.5))
                        .text_color(move || store.theme.get().palette().ink_55),
                ),
        );
        return section;
    }

    let use_24h = store.use_24h_clock.get();
    for task in bucket_tasks {
        let task_id = task.id;
        let time_slot = blocks.iter().find(|b| b.task_id == Some(task_id)).map(|b| {
            SharedString::from(format!(
                "{}–{}",
                format_minute_clock(b.start_minute, use_24h),
                format_minute_clock(b.end_minute, use_24h)
            ))
        });
        let project_label = match task.hard_deadline {
            Some(dl) => format!(
                "{} | Due {}",
                resolve_project_label(graph, task),
                format_deadline_tuple(dl)
            ),
            None => resolve_project_label(graph, task),
        };

        section = section.child(ec_task_row(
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
        ));
    }

    section
}

fn timeline_and_dial_column(store: AppStore) -> impl IntoElement {
    let now_minute = move || {
        let local = instant_to_local(store.clock_now.get());
        u16::from(local.hour) * 60 + u16::from(local.minute)
    };

    view()
        .flex_1()
        .min_w(px(360.0))
        .gap(px(20.0))
        .child(
            ec_card(store.theme)
                .w_full()
                .gap(px(16.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(IconKind::Clock, 17.0, move || {
                                    store.theme.get().palette().accent
                                }))
                                .child(
                                    text("24-Hour Day Dial")
                                        .text_size(crate::ui::fpx(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || store.theme.get().palette().ink),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(store.theme, BadgeTone::Accent, move || {
                                    let local = instant_to_local(store.clock_now.get());
                                    format!(
                                        "Now {}",
                                        format_clock_hm(
                                            local.hour,
                                            local.minute,
                                            store.use_24h_clock.get()
                                        )
                                    )
                                }))
                                .child(dynamic(move || {
                                    let blocks = store.time_blocks.get();
                                    let conflicts =
                                        detect_conflicts(&blocks, ConflictScope::IncludeBuffers);
                                    if conflicts.is_empty() {
                                        view().child(ec_badge(
                                            store.theme,
                                            BadgeTone::Success,
                                            "0 conflicts",
                                        ))
                                    } else {
                                        view().child(ec_badge(
                                            store.theme,
                                            BadgeTone::Danger,
                                            format!("{} conflict(s)", conflicts.len()),
                                        ))
                                    }
                                })),
                        ),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(20.0))
                        .child(radial_day_dial(
                            store.theme,
                            store.time_blocks,
                            now_minute,
                            168.0,
                        ))
                        .child(daily_capacity_panel(store)),
                ),
        )
        .child(visual_day_timeline_card(store))
}

fn daily_capacity_panel(store: AppStore) -> impl IntoElement {
    dynamic(move || {
        let blocks = store.time_blocks.get();
        let cap = store.daily_capacity_min.get();
        let budget = compute_daily_capacity(&blocks, cap);
        let fraction = if budget.capacity_minutes == 0 {
            0.0
        } else {
            (budget.planned_minutes as f32) / (budget.capacity_minutes as f32)
        };
        let bar_tone = match budget.status {
            CapacityStatus::UnderCapacity => BadgeTone::Accent,
            CapacityStatus::AtCapacity => BadgeTone::Success,
            CapacityStatus::Overbooked => BadgeTone::Danger,
        };
        let status_label = match budget.status {
            CapacityStatus::UnderCapacity => {
                format!(
                    "{} remaining",
                    format_duration_compact(budget.remaining_minutes)
                )
            }
            CapacityStatus::AtCapacity => "At daily capacity".to_owned(),
            CapacityStatus::Overbooked => {
                format!(
                    "Overbooked by {}",
                    format_duration_compact(budget.overbooked_minutes)
                )
            }
        };

        let mut panel = view()
            .flex_1()
            .min_w(px(180.0))
            .gap(px(10.0))
            .child(
                text("Daily Capacity Budget")
                    .text_size(crate::ui::fpx(14.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || store.theme.get().palette().ink),
            )
            .child(
                view()
                    .flex_row()
                    .items_baseline()
                    .gap(px(6.0))
                    .child(
                        text(format_duration_compact(budget.planned_minutes))
                            .text_size(crate::ui::fpx(24.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || store.theme.get().palette().ink),
                    )
                    .child(
                        text(format!(
                            "/ {} cap",
                            format_duration_compact(budget.capacity_minutes)
                        ))
                        .text_size(crate::ui::fpx(13.0))
                        .tabular_nums()
                        .text_color(move || store.theme.get().palette().ink_55),
                    ),
            )
            .child(ec_progress_bar(store.theme, move || fraction, bar_tone))
            .child(
                text(status_label)
                    .text_size(crate::ui::fpx(12.0))
                    .tabular_nums()
                    .text_color(move || store.theme.get().palette().ink_70),
            );

        if let Some(warning) = budget.warning {
            panel = panel.child(ec_badge(store.theme, BadgeTone::Danger, warning));
        }

        panel
    })
}

/// Unified chronological timeline item pairing scheduled blocks with open free gaps.
enum TimelineEntry {
    Block {
        block: TimeBlock,
        has_conflict: bool,
    },
    Gap(FreeGap),
}

fn visual_day_timeline_card(store: AppStore) -> impl IntoElement {
    ec_card(store.theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Visual Day Timeline")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || store.theme.get().palette().ink),
                )
                .child(dynamic(move || {
                    let blocks = store.time_blocks.get();
                    let gaps =
                        find_free_gaps(&blocks, 7 * 60, 22 * 60, 15, ConflictScope::IncludeBuffers);
                    view().child(ec_badge(
                        store.theme,
                        BadgeTone::Neutral,
                        format!("{} blocks | {} free gaps", blocks.len(), gaps.len()),
                    ))
                })),
        )
        .child(dynamic(move || {
            let blocks = store.time_blocks.get();
            let conflicts = detect_conflicts(&blocks, ConflictScope::IncludeBuffers);
            let gaps = find_free_gaps(&blocks, 7 * 60, 22 * 60, 15, ConflictScope::IncludeBuffers);

            let mut entries: Vec<(u16, u8, TimelineEntry)> =
                Vec::with_capacity(blocks.len() + gaps.len());
            for block in blocks {
                let has_conflict = conflicts
                    .iter()
                    .any(|c| c.first_block_id == block.id || c.second_block_id == block.id);
                entries.push((
                    block.start_minute,
                    0,
                    TimelineEntry::Block {
                        block,
                        has_conflict,
                    },
                ));
            }
            for gap in gaps {
                entries.push((gap.start_minute, 1, TimelineEntry::Gap(gap)));
            }
            entries.sort_by_key(|(start, kind, _)| (*start, *kind));

            let mut list = view().w_full().gap(px(8.0));
            if entries.is_empty() {
                list = list.child(
                    text("No time blocks scheduled yet. Add a time range like 14:00..15:30 above.")
                        .text_size(crate::ui::fpx(13.0))
                        .text_color(move || store.theme.get().palette().ink_55),
                );
                return list;
            }

            for (_, _, entry) in entries {
                match entry {
                    TimelineEntry::Block {
                        block,
                        has_conflict,
                    } => {
                        list = list.child(timeline_block_row(store, &block, has_conflict));
                    }
                    TimelineEntry::Gap(gap) => {
                        list = list.child(timeline_gap_row(store, gap));
                    }
                }
            }
            list
        }))
}

fn timeline_block_row(store: AppStore, block: &TimeBlock, has_conflict: bool) -> View {
    let use_24h = store.use_24h_clock.get();
    let time_range = format!(
        "{}–{}",
        format_minute_clock(block.start_minute, use_24h),
        format_minute_clock(block.end_minute, use_24h)
    );
    let duration_label = format_duration_compact(u32::from(block.duration_minutes()));
    let buffer_total = block
        .buffer_before_min
        .saturating_add(block.buffer_after_min);
    let subtitle = if buffer_total > 0 {
        format!("{} | +{}m buffer", block.calendar_set, buffer_total)
    } else {
        block.calendar_set.clone()
    };

    let mut badges = view().flex_row().items_center().gap(px(6.0));
    if has_conflict {
        badges = badges.child(ec_badge(store.theme, BadgeTone::Danger, "Conflict"));
    }
    badges = badges.child(ec_badge(store.theme, BadgeTone::Accent, duration_label));

    view()
        .w_full()
        .px(px(14.0))
        .py(px(11.0))
        .rounded(px(radius::WELL))
        .bg(move || store.theme.get().palette().card)
        .border_1()
        .border_color(move || {
            let p = store.theme.get().palette();
            if has_conflict { p.danger } else { p.line }
        })
        .border_l(px(3.0))
        .border_l_color(move || {
            let p = store.theme.get().palette();
            if has_conflict { p.danger } else { p.accent }
        })
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    text(time_range)
                        .text_size(crate::ui::fpx(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums()
                        .text_color(move || store.theme.get().palette().ink_70),
                )
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text(block.title.clone())
                                .text_size(crate::ui::fpx(13.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || store.theme.get().palette().ink),
                        )
                        .child(
                            text(subtitle)
                                .text_size(crate::ui::fpx(11.5))
                                .tabular_nums()
                                .text_color(move || store.theme.get().palette().ink_55),
                        ),
                ),
        )
        .child(badges)
}

fn timeline_gap_row(store: AppStore, gap: FreeGap) -> View {
    let use_24h = store.use_24h_clock.get();
    let window = format!(
        "{}–{}",
        format_minute_clock(gap.start_minute, use_24h),
        format_minute_clock(gap.end_minute, use_24h)
    );
    let free_label = format!(
        "{} free",
        format_duration_compact(u32::from(gap.duration_minutes))
    );

    view()
        .w_full()
        .px(px(14.0))
        .py(px(8.0))
        .rounded(px(radius::WELL))
        .bg(move || store.theme.get().palette().well.opacity(0.75))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            text(window)
                .text_size(crate::ui::fpx(11.5))
                .tabular_nums()
                .text_color(move || store.theme.get().palette().ink_55),
        )
        .child(ec_badge(store.theme, BadgeTone::Success, free_label))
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

fn is_task_for_today(task: &RichTask, blocks: &[TimeBlock], today: (i32, u8, u8)) -> bool {
    task.do_date == Some(today)
        || task.hard_deadline == Some(today)
        || blocks.iter().any(|b| b.task_id == Some(task.id))
}

fn summarize_today_tasks(
    graph: &TaskGraph,
    blocks: &[TimeBlock],
    today: (i32, u8, u8),
) -> (u32, u32, usize, usize) {
    let mut done_min = 0_u32;
    let mut total_min = 0_u32;
    let mut done_count = 0_usize;
    let mut total_count = 0_usize;

    for task in graph.tasks() {
        if task.status == TaskStatus::Dropped || !is_task_for_today(task, blocks, today) {
            continue;
        }
        let est = u32::from(task.estimate_minutes.unwrap_or(0));
        total_min = total_min.saturating_add(est);
        total_count = total_count.saturating_add(1);
        if task.status == TaskStatus::Completed {
            done_min = done_min.saturating_add(est);
            done_count = done_count.saturating_add(1);
        }
    }

    (done_min, total_min, done_count, total_count)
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

fn map_nlp_priority(priority: TaskPriority) -> Priority {
    match priority {
        TaskPriority::P1 => Priority::P1,
        TaskPriority::P2 => Priority::P2,
        TaskPriority::P3 => Priority::P3,
        TaskPriority::P4 => Priority::P4,
    }
}

fn infer_bucket_from_parsed(parsed: &ParsedTaskInput) -> DayBucket {
    match parsed.time_range {
        Some(range) if range.start.hour < 12 => DayBucket::Morning,
        Some(range) if range.start.hour < 17 => DayBucket::Afternoon,
        Some(_) => DayBucket::Evening,
        None => DayBucket::Morning,
    }
}

fn format_duration_compact(minutes: u32) -> String {
    let hours = minutes / 60;
    let rem = minutes % 60;
    match (hours, rem) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

fn format_recurrence(rule: &RecurrenceRule) -> String {
    match rule {
        RecurrenceRule::RRule(spec) => spec.to_rfc5545(),
        RecurrenceRule::AfterCompletion { amount, unit } => {
            let unit_label = match unit {
                RecurrenceUnit::Days => "d",
                RecurrenceUnit::Weeks => "w",
                RecurrenceUnit::Months => "mo",
                RecurrenceUnit::Years => "y",
            };
            format!("every! {amount}{unit_label}")
        }
        RecurrenceRule::TimesPerPeriod { count, period } => {
            let p = match period {
                QuotaPeriod::Week => "week",
                QuotaPeriod::Month => "month",
            };
            format!("{count}x/{p}")
        }
        RecurrenceRule::SolarAnchor {
            event,
            offset_minutes,
        } => {
            if *offset_minutes == 0 {
                format!("{event:?}")
            } else {
                format!("{event:?} ({offset_minutes:+}m)")
            }
        }
    }
}

const fn weekday_label(weekday: Weekday) -> &'static str {
    match weekday {
        Weekday::Mon => "Monday",
        Weekday::Tue => "Tuesday",
        Weekday::Wed => "Wednesday",
        Weekday::Thu => "Thursday",
        Weekday::Fri => "Friday",
        Weekday::Sat => "Saturday",
        Weekday::Sun => "Sunday",
    }
}
