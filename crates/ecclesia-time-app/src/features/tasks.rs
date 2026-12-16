//! Tasks workspace screen: project & status filter bar, natural-language
//! quick-add input bar, and date-grouped task list with schedule & focus controls.

use nsh_base::input;
use nsh_core::prelude::*;

use crate::features::today::task_row;
use crate::state::{AppStore, ConfirmAction, DialogKind, TaskFilter, TaskItem, format_long_date};
use crate::ui::{
    controls::{
        empty_state, page_header, panel_card, primary_button, segmented_control, subtle_button,
    },
    icons::{IconKind, icon},
    theme::radius,
};

/// Renders the v3 Tasks workspace screen.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let quick_text = signal(String::new());

    let filtered_tasks = move || -> Vec<TaskItem> {
        let proj_filter = store.project_filter.get();
        let filter = store.task_filter.get();
        let today = store.today.get();
        let mut items: Vec<TaskItem> = store.tasks.with(|list| {
            list.iter()
                .filter(|t| {
                    if let Some(ref pid) = proj_filter
                        && &t.project_id != pid
                    {
                        return false;
                    }
                    match filter {
                        TaskFilter::Done => t.done,
                        TaskFilter::All => !t.done,
                        TaskFilter::Today => !t.done && t.day == today,
                        TaskFilter::Unscheduled => !t.done && t.start_min.is_none(),
                    }
                })
                .cloned()
                .collect()
        });
        items.sort_by(|a, b| {
            a.day.cmp(&b.day).then_with(|| {
                a.start_min
                    .unwrap_or(1440)
                    .cmp(&b.start_min.unwrap_or(1440))
            })
        });
        items
    };

    let heading_title = move || -> SharedString {
        match store.project_filter.get() {
            Some(pid) => store.project_by_id(&pid).title.into(),
            None => "Tasks".into(),
        }
    };

    let heading_sub = text(move || {
        let count = filtered_tasks().len();
        let kind = if store.task_filter.get() == TaskFilter::Done {
            "completed"
        } else {
            "open"
        };
        format!("{count} {kind} tasks")
    })
    .text_size(px(13.0))
    .tabular_nums()
    .text_color(move || theme.get().palette().muted)
    .into_element();

    let header_actions = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(when(
            move || store.tasks.with(|list| !list.is_empty()),
            move || {
                subtle_button(theme, Some(IconKind::Trash2), "Clear tasks", false, move || {
                    store.open_dialog(DialogKind::Confirm {
                        title: "Clear all tasks?".to_owned(),
                        message: "All preinstalled and custom tasks will be removed. You can undo right after."
                            .to_owned(),
                        ok_label: "Clear all tasks".to_owned(),
                        action: ConfirmAction::ClearTasks,
                    });
                })
            },
        ))
        .child(primary_button(theme, Some(IconKind::Plus), "New task", move || {
            store.open_dialog(DialogKind::Task {
                task_id: None,
                day: store.selected_day.get_untracked(),
                start_min: None,
                len_min: 30,
                schedule_mode: false,
            });
        }));

    let submit_quick = move || {
        let raw = quick_text.get_untracked();
        if raw.trim().is_empty() {
            return;
        }
        match store.add_quick_task(&raw) {
            Ok(()) => quick_text.set(String::new()),
            Err(msg) => store.notify(msg, false),
        }
    };

    view()
        .w_full()
        .child(page_header(
            theme,
            heading_title,
            Some(heading_sub),
            header_actions,
        ))
        // Tools row: segmented status filter + All projects reset button
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .mb(px(16.0))
                .child(segmented_control(
                    theme,
                    vec![
                        (TaskFilter::All, "Open"),
                        (TaskFilter::Today, "Today"),
                        (TaskFilter::Unscheduled, "Unscheduled"),
                        (TaskFilter::Done, "Completed"),
                    ],
                    move || store.task_filter.get(),
                    move |next| store.task_filter.set(next),
                ))
                .child(when(
                    move || store.project_filter.with(Option::is_some),
                    move || {
                        subtle_button(theme, None, "All projects", false, move || {
                            store.filter_project(None);
                        })
                    },
                )),
        )
        // Quick-add NLP bar
        .child(
            view()
                .w_full()
                .mb(px(20.0))
                .pl(px(16.0))
                .pr(px(10.0))
                .py(px(8.0))
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .rounded(px(radius::BLOCK))
                .bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .child(icon(IconKind::Plus, 20.0, move || {
                    theme.get().palette().muted
                }))
                .child(
                    input()
                        .label("Quick task")
                        .value(move || quick_text.get())
                        .on_change(move |raw: &str| quick_text.set(raw.to_owned()))
                        .on_submit(move |_: &str| submit_quick())
                        .placeholder("Add a task, e.g. Review draft tomorrow at 2pm for 45m")
                        .placeholder_color(move || theme.get().palette().muted)
                        .caret_color(move || theme.get().palette().accent)
                        .flex_1()
                        .min_w(px(0.0))
                        .py(px(6.0))
                        .px(px(4.0))
                        .text_size(px(14.0))
                        .text_color(move || theme.get().palette().ink)
                        .bg(transparent_black()),
                )
                .child(subtle_button(theme, None, "Add", false, submit_quick)),
        )
        // Grouped tasks list panel
        .child(
            panel_card(theme)
                .w_full()
                .px(px(23.0))
                .py(px(10.0))
                .child(dynamic(move || {
                    let items = filtered_tasks();
                    let today = store.today.get();
                    if items.is_empty() {
                        return empty_state(
                            theme,
                            store.tickmark_style,
                            "Nothing in this view",
                            "Try a different filter or create a task.",
                        )
                        .into_element();
                    }

                    let mut days: Vec<String> = Vec::new();
                    for item in &items {
                        if !days.contains(&item.day) {
                            days.push(item.day.clone());
                        }
                    }

                    let mut container = view().w_full();
                    for (group_idx, day_iso) in days.into_iter().enumerate() {
                        let group_title = if day_iso == today {
                            "Today".to_owned()
                        } else {
                            format_long_date(&day_iso)
                        };
                        container = container.child(
                            text(group_title)
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .pt(px(if group_idx == 0 { 12.0 } else { 24.0 }))
                                .pb(px(10.0))
                                .text_color(move || theme.get().palette().ink),
                        );
                        let group_tasks: Vec<TaskItem> =
                            items.iter().filter(|t| t.day == day_iso).cloned().collect();
                        for (row_idx, task) in group_tasks.into_iter().enumerate() {
                            container = container.child(task_row(store, task, true, row_idx == 0));
                        }
                    }
                    container.into_element()
                })),
        )
}
