//! Search / Command Palette modal body (`Ctrl+K`): live case-insensitive search
//! across quick actions, all 11 navigation sections, and workspace tasks.

use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{AppStore, DialogKind, NavSection, format_short_date};
use crate::ui::{
    controls::text_input,
    icons::{IconKind, icon_with_tick},
    theme::radius,
};

#[derive(Clone)]
enum PaletteAction {
    NewTask,
    TrackTime,
    CreateReminder,
    NewTimer,
    Navigate(NavSection),
    EditTask {
        id: String,
        day: String,
        start_min: Option<u16>,
        len_min: u16,
    },
}

struct PaletteEntry {
    label: String,
    icon_kind: IconKind,
    action: PaletteAction,
}

fn build_entries(store: AppStore, raw_query: &str) -> Vec<PaletteEntry> {
    let q = raw_query.trim().to_ascii_lowercase();
    let mut entries = Vec::with_capacity(48);

    // 1. Quick actions
    entries.push(PaletteEntry {
        label: "New task".to_owned(),
        icon_kind: IconKind::Plus,
        action: PaletteAction::NewTask,
    });
    entries.push(PaletteEntry {
        label: "Track time".to_owned(),
        icon_kind: IconKind::Play,
        action: PaletteAction::TrackTime,
    });
    entries.push(PaletteEntry {
        label: "Create reminder".to_owned(),
        icon_kind: IconKind::Bell,
        action: PaletteAction::CreateReminder,
    });
    entries.push(PaletteEntry {
        label: "New timer".to_owned(),
        icon_kind: IconKind::Timer,
        action: PaletteAction::NewTimer,
    });

    // 2. All 11 navigation sections
    for section in NavSection::all() {
        entries.push(PaletteEntry {
            label: section.label().to_owned(),
            icon_kind: section.icon(),
            action: PaletteAction::Navigate(section),
        });
    }

    // 3. Workspace tasks
    store.tasks.with(|list| {
        for task in list {
            entries.push(PaletteEntry {
                label: format!("{} | {}", task.title, format_short_date(&task.day)),
                icon_kind: IconKind::SquareCheck,
                action: PaletteAction::EditTask {
                    id: task.id.clone(),
                    day: task.day.clone(),
                    start_min: task.start_min,
                    len_min: task.len_min,
                },
            });
        }
    });

    entries
        .into_iter()
        .filter(|e| q.is_empty() || e.label.to_ascii_lowercase().contains(&q))
        .take(35)
        .collect()
}

fn execute_action(store: AppStore, action: PaletteAction) {
    match action {
        PaletteAction::NewTask => {
            store.open_dialog(DialogKind::Task {
                task_id: None,
                day: store.selected_day.get_untracked(),
                start_min: None,
                len_min: 30,
                schedule_mode: false,
            });
        }
        PaletteAction::TrackTime => {
            store.open_dialog(DialogKind::TrackTime {
                preselect_task_id: None,
            });
        }
        PaletteAction::CreateReminder => {
            store.open_dialog(DialogKind::Reminder {
                reminder_id: None,
                default_date: None,
            });
        }
        PaletteAction::NewTimer => {
            store.open_dialog(DialogKind::Timer);
        }
        PaletteAction::Navigate(section) => {
            store.close_dialog();
            store.go(section);
        }
        PaletteAction::EditTask {
            id,
            day,
            start_min,
            len_min,
        } => {
            store.open_dialog(DialogKind::Task {
                task_id: Some(id),
                day,
                start_min,
                len_min,
                schedule_mode: false,
            });
        }
    }
}

/// Renders the Search / Command Palette modal body inside `dialogs::render_dialog`.
pub(crate) fn dialog_body(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let query = signal(String::new());

    view()
        .w_full()
        .gap(px(12.0))
        .child(text_input(
            theme,
            "Find a task or command",
            query,
            move |submitted: &str| {
                if let Some(first) = build_entries(store, submitted).into_iter().next() {
                    execute_action(store, first.action);
                }
            },
        ))
        .child(scroll().w_full().max_h(px(360.0)).child(dynamic(move || {
            let q = query.get();
            let matches = build_entries(store, &q);
            if matches.is_empty() {
                return view()
                    .w_full()
                    .py(px(14.0))
                    .px(px(6.0))
                    .child(
                        text("No matches")
                            .text_size(px(13.5))
                            .text_color(move || theme.get().palette().muted),
                    )
                    .into_element();
            }

            let mut list = view().w_full().gap(px(2.0));
            for entry in matches {
                let action = entry.action;
                let icon_kind = entry.icon_kind;
                let label = entry.label;
                list = list.child(
                    button()
                        .accessibility_label(label.clone())
                        .cursor(Cursor::Pointer)
                        .on_press(move || execute_action(store, action.clone()))
                        .w_full()
                        .px(px(12.0))
                        .py(px(11.0))
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .rounded(px(radius::NAV))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(icon_with_tick(
                            icon_kind,
                            17.0,
                            move || theme.get().palette().muted,
                            move || store.tickmark_style.get(),
                        ))
                        .child(
                            text(label)
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(move || theme.get().palette().ink),
                        ),
                );
            }
            list.into_element()
        })))
}
