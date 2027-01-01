//! Today workspace screen: 2-column v3 planner layout with weekly day strip,
//! vertical scheduled timeline with free-gap & overlap indicators, illustrated
//! Focus Scene Card, unscheduled Pending Tasks panel, and Mini Habits toggle list.

use nsh_base::button;
use nsh_core::prelude::*;
use nsh_ui::{
    BadgeVariant, MenuItemVariant, badge, context_menu, dropdown_menu_checkbox_item,
    dropdown_menu_item, dropdown_menu_label, dropdown_menu_separator,
};

use crate::state::{
    AppStore, DayVesselUnits, DialogKind, FocusSound, HabitBoxStyle, NavSection,
    ScheduleRoadmapStyle, TaskItem, TaskPriority, TaskRecurrence, TaskTrackingMode, add_days_iso,
    day_of_month, day_project_badges, format_clock_ms, format_duration_min,
    format_long_date_with_year, format_short_date, format_time_of_day, min_now_at, sunday_of_iso,
    week_days_iso, weekday_long, weekday_short, workdays_until,
};
use crate::ui::{
    controls::{
        checkbox_circle, count_pill, dark_pill_button, empty_state, icon_button, page_header,
        panel_card, primary_button, section_head, subtle_button,
    },
    icons::{
        IconKind, icon, icon_with_tick, play_icon_filled, project_icon, project_icon_tinted,
        tickmark_glyph,
    },
    theme::{radius, rgb_alpha},
    vessels::{DayVesselData, paint_day_vessels},
};

/// Renders the primary v3 Today workspace screen.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let day_heading = move || -> SharedString {
        let day = store.selected_day.get();
        let today = store.today.get();
        if day == today {
            "Today".into()
        } else if day == add_days_iso(&today, 1) {
            "Tomorrow".into()
        } else if day == add_days_iso(&today, -1) {
            "Yesterday".into()
        } else {
            weekday_long(&day).into()
        }
    };

    let date_picker_btn = button()
        .accessibility_label("Choose date")
        .cursor(Cursor::Pointer)
        .on_press(move || store.open_dialog(DialogKind::GoToDate))
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .py(px(2.0))
        .rounded(px(6.0))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            text(move || format_long_date_with_year(&store.selected_day.get()))
                .text_size(px(14.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || theme.get().palette().muted),
        )
        .child(icon(IconKind::ChevronDown, 14.0, move || {
            theme.get().palette().muted
        }))
        .into_element();

    let new_task_btn = primary_button(theme, Some(IconKind::Plus), "New task", move || {
        store.open_dialog(DialogKind::Task {
            task_id: None,
            day: store.selected_day.get_untracked(),
            start_min: None,
            len_min: 30,
            schedule_mode: false,
        });
    });

    view()
        .w_full()
        .child(page_header(
            theme,
            day_heading,
            Some(date_picker_btn),
            new_task_btn,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_start()
                .gap(px(24.0))
                .child(agenda_panel(store))
                .child(side_column(store)),
        )
}

fn agenda_panel(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let planned_meta = view()
        .border_l_1()
        .border_color(move || theme.get().palette().line)
        .pl(px(11.0))
        .child(
            text(move || {
                let day = store.selected_day.get();
                let total_min: u32 = store
                    .planned_tasks(&day)
                    .iter()
                    .map(|t| u32::from(t.len_min))
                    .sum();
                format!("{} planned", format_duration_min(total_min))
            })
            .text_size(px(12.0))
            .tabular_nums()
            .text_color(move || theme.get().palette().muted),
        )
        .into_element();

    let week_steps = view()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(icon_button(
            theme,
            IconKind::ChevronLeft,
            16.0,
            "Previous week",
            true,
            move || {
                let next = add_days_iso(&store.selected_day.get_untracked(), -7);
                store.selected_day.set(next);
            },
        ))
        .child(icon_button(
            theme,
            IconKind::ChevronRight,
            16.0,
            "Next week",
            true,
            move || {
                let next = add_days_iso(&store.selected_day.get_untracked(), 7);
                store.selected_day.set(next);
            },
        ))
        .into_element();

    panel_card(theme)
        .flex_1()
        .min_w(px(0.0))
        .px(px(23.0))
        .py(px(20.0))
        .child(section_head(
            theme,
            "Schedule",
            Some(planned_meta),
            Some(week_steps),
        ))
        .child(week_strip(store))
        .child(timeline(store))
}

fn week_strip(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let stage_size = signal((640.0_f32, 186.0_f32));

    dynamic(move || {
        let selected = store.selected_day.get();
        let today = store.today.get();
        let week_start = sunday_of_iso(&selected);
        let dates = week_days_iso(&week_start);
        let (pref, color_mode, units, animated) = store.settings.with(|s| {
            (
                s.day_vessel_pref,
                s.day_vessel_color_mode,
                s.day_vessel_units,
                s.day_vessel_animated,
            )
        });
        // Track task mutations so completion fill levels and project dots stay live.
        store.tasks.with(|_| {});

        if let Some(style) = pref.resolve(&week_start) {
            let mut stats: Vec<(usize, usize)> = Vec::with_capacity(dates.len());
            let mut vessel_items: Vec<DayVesselData> = Vec::with_capacity(dates.len());
            for d in &dates {
                let (done, total) = store.day_completion_stats(d);
                stats.push((done, total));
                let frac = if total == 0 {
                    0.0
                } else {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                };
                vessel_items.push(DayVesselData {
                    weekday: weekday_short(d),
                    fraction: frac,
                    is_today: d == &today,
                    is_past: d.as_str() < today.as_str(),
                });
            }

            let canvas_items = vessel_items;
            let vessels_canvas = canvas(move || {
                let (w, h) = stage_size.get();
                let dark = theme.get().is_dark();
                let time_secs = if animated {
                    ((store.now_ms.get() % 3_600_000) as f32) * 0.001
                } else {
                    0.0
                };
                paint_day_vessels(
                    style,
                    dark,
                    color_mode,
                    &canvas_items,
                    time_secs,
                    animated,
                    w,
                    h,
                    false,
                    0,
                )
            })
            .w_full()
            .h_full();

            let mut top_dates_row = view().w_full().flex_row().items_center().gap(px(4.0));
            let mut hit_overlay = view().absolute().inset_0().flex_row().items_stretch();
            let mut bottom_readout_row = view().w_full().flex_row().items_start().gap(px(4.0));

            for (idx, d) in dates.iter().enumerate() {
                let is_chosen = d == &selected;
                let is_today = d == &today;
                let (done, total) = stats[idx];
                let badges = day_project_badges(store, d);
                let wd_upper = weekday_short(d).to_ascii_uppercase();
                let dom = day_of_month(d).to_string();
                let date_aria = format_long_date_with_year(d);
                let is_complete = total > 0 && done >= total;
                let readout = if total == 0 {
                    "0/0".to_owned()
                } else if is_complete {
                    "Done".to_owned()
                } else {
                    match units {
                        DayVesselUnits::Count => format!("{done}/{total}"),
                        DayVesselUnits::Percent => {
                            let pct = ((done * 100) + (total / 2)) / total;
                            format!("{pct}%")
                        }
                    }
                };
                let top_day = d.clone();
                let hit_day = d.clone();
                let bot_day = d.clone();

                // Top weekday + date pill above each vessel (Sun..Sat)
                top_dates_row = top_dates_row.child(
                    view().flex_1().min_w(px(0.0)).items_center().child(
                        button()
                            .accessibility_label(format!("Select {date_aria}"))
                            .selected(is_chosen)
                            .cursor(Cursor::Pointer)
                            .on_press(move || store.selected_day.set(top_day.clone()))
                            .min_w(px(62.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .items_center()
                            .justify_center()
                            .gap(px(1.5))
                            .rounded(px(14.0))
                            .border(px(2.0))
                            .border_color(move || {
                                let p = theme.get().palette();
                                if is_chosen {
                                    p.accent
                                } else {
                                    p.panel.opacity(0.0)
                                }
                            })
                            .bg(move || {
                                let p = theme.get().palette();
                                if is_chosen {
                                    if p.is_dark { p.panel } else { p.ink }
                                } else {
                                    p.panel.opacity(0.0)
                                }
                            })
                            .hover(move |s| {
                                s.bg(move || {
                                    let p = theme.get().palette();
                                    if is_chosen {
                                        if p.is_dark { p.panel } else { p.ink }
                                    } else {
                                        p.soft
                                    }
                                })
                            })
                            .focus_visible(move |s| {
                                s.outline(px(2.0))
                                    .outline_color(move || theme.get().palette().accent)
                            })
                            .child(
                                text(wd_upper)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_chosen {
                                            if p.is_dark { p.accent } else { p.base }
                                        } else if is_today {
                                            p.accent
                                        } else {
                                            p.muted
                                        }
                                    }),
                            )
                            .child(
                                text(dom)
                                    .text_size(px(18.5))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_chosen {
                                            if p.is_dark { p.ink } else { p.base }
                                        } else if is_today {
                                            p.accent
                                        } else {
                                            p.ink
                                        }
                                    }),
                            ),
                    ),
                );

                // Transparent click target directly over the glass vessel
                hit_overlay = hit_overlay.child(
                    button()
                        .accessibility_label(format!("{date_aria}, {readout}"))
                        .selected(is_chosen)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.selected_day.set(hit_day.clone()))
                        .flex_1()
                        .h_full()
                        .rounded(px(radius::BLOCK))
                        .hover(move |s| {
                            s.bg(move || {
                                let p = theme.get().palette();
                                p.accent.opacity(if p.is_dark { 0.08 } else { 0.04 })
                            })
                        })
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        }),
                );

                let mut dots_row = view()
                    .h(px(11.0))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(3.0));
                for (proj_icon_name, tone) in badges {
                    dots_row = dots_row.child(project_icon_tinted(
                        &proj_icon_name,
                        move || tone.tone(),
                        10.0,
                    ));
                }

                // Bottom completion readout + selected underline bracket beneath each vessel
                bottom_readout_row = bottom_readout_row.child(
                    button()
                        .accessibility_label(format!("{date_aria} progress {readout}"))
                        .selected(is_chosen)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.selected_day.set(bot_day.clone()))
                        .flex_1()
                        .min_w(px(0.0))
                        .py(px(2.0))
                        .items_center()
                        .justify_center()
                        .gap(px(4.0))
                        .rounded(px(radius::CHIP))
                        .hover(move |s| s.bg(move || theme.get().palette().soft))
                        .child(view().w(px(42.0)).h(px(3.0)).rounded(px(radius::PILL)).bg(
                            move || {
                                let p = theme.get().palette();
                                if is_chosen {
                                    p.accent
                                } else {
                                    p.panel.opacity(0.0)
                                }
                            },
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .gap(px(3.0))
                                .child(is_complete.then(|| {
                                    icon(IconKind::Check, 14.0, move || {
                                        theme.get().palette().green_fill
                                    })
                                }))
                                .child(
                                    text(readout)
                                        .text_size(px(13.5))
                                        .font_weight(if is_complete || is_chosen {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .tabular_nums()
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_complete {
                                                p.green_fill
                                            } else if is_chosen {
                                                p.accent
                                            } else {
                                                p.muted
                                            }
                                        }),
                                ),
                        )
                        .child(dots_row),
                );
            }

            return view()
                .w_full()
                .pt(px(14.0))
                .pb(px(18.0))
                .mb(px(20.0))
                .border_b_1()
                .border_color(move || theme.get().palette().line)
                .child(
                    view()
                        .w_full()
                        .rounded(px(radius::PANEL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if p.is_dark {
                                p.base.opacity(0.65)
                            } else {
                                p.well.opacity(0.55)
                            }
                        })
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .px(px(10.0))
                        .pt(px(12.0))
                        .pb(px(10.0))
                        .gap(px(4.0))
                        .child(top_dates_row)
                        .child(
                            view()
                                .w_full()
                                .h(px(186.0))
                                .relative()
                                .on_layout(move |bounds: &Bounds<Points>| {
                                    let w = bounds.size.width.0.max(200.0);
                                    let h = bounds.size.height.0.max(110.0);
                                    let (cur_w, cur_h) = stage_size.get_untracked();
                                    if (cur_w - w).abs() > 1.0 || (cur_h - h).abs() > 1.0 {
                                        stage_size.set((w, h));
                                    }
                                })
                                .child(vessels_canvas)
                                .child(hit_overlay),
                        )
                        .child(bottom_readout_row),
                )
                .into_element();
        }

        let mut row = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .pt(px(17.0))
            .pb(px(20.0))
            .mb(px(22.0))
            .border_b_1()
            .border_color(move || theme.get().palette().line);

        for d in dates {
            let is_chosen = d == selected;
            let is_today = d == today;
            let badges = day_project_badges(store, &d);
            let label = format_long_date_with_year(&d);
            let wd = weekday_short(&d);
            let dom = day_of_month(&d).to_string();
            let click_day = d.clone();

            let mut dots_row = view()
                .h(px(12.0))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(4.0));
            for (proj_icon_name, tone) in badges {
                dots_row = dots_row.child(project_icon_tinted(
                    &proj_icon_name,
                    move || {
                        if is_chosen {
                            theme.get().palette().on.opacity(0.92)
                        } else {
                            tone.tone()
                        }
                    },
                    10.5,
                ));
            }

            row = row.child(
                button()
                    .accessibility_label(label)
                    .selected(is_chosen)
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.selected_day.set(click_day.clone()))
                    .flex_1()
                    .min_w(px(0.0))
                    .items_center()
                    .justify_center()
                    .gap(px(5.0))
                    .py(px(10.0))
                    .rounded(px(radius::BLOCK))
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_chosen {
                            p.accent
                        } else {
                            p.panel.opacity(0.0)
                        }
                    })
                    .hover(move |s| {
                        s.bg(move || {
                            let p = theme.get().palette();
                            if is_chosen { p.accent } else { p.well }
                        })
                    })
                    .focus_visible(move |s| {
                        s.outline(px(2.0))
                            .outline_color(move || theme.get().palette().accent)
                    })
                    .child(
                        text(wd)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || {
                                let p = theme.get().palette();
                                if is_chosen {
                                    p.on
                                } else if is_today {
                                    p.accent
                                } else {
                                    p.muted
                                }
                            }),
                    )
                    .child(
                        text(dom)
                            .text_size(px(19.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || {
                                let p = theme.get().palette();
                                if is_chosen {
                                    p.on
                                } else if is_today {
                                    p.accent
                                } else {
                                    p.ink
                                }
                            }),
                    )
                    .child(dots_row),
            );
        }
        row.into_element()
    })
}

fn timeline(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let now_min_sig = computed(move || min_now_at(store.now_ms.get()));
    dynamic(move || {
        let day = store.selected_day.get();
        let today = store.today.get();
        let now_min = now_min_sig.get();
        let h24 = store.settings.with(|s| s.h24);
        let roadmap_style = store.settings.with(|s| s.schedule_roadmap_style);
        let events = store.planned_tasks(&day);

        let mut col = view().w_full();

        if events.is_empty() {
            col = col.child(empty_state(
                theme,
                store.tickmark_style,
                "Open day",
                "Schedule a task or drop one here.",
            ));
        } else {
            let count = events.len();
            for (idx, task) in events.iter().enumerate() {
                let start = task.start_min.unwrap_or(0);
                let end = start.saturating_add(task.len_min);
                let is_now = task.day == today && !task.done && now_min >= start && now_min < end;
                let is_past = task.done || (task.day == today && now_min >= end);
                let is_first = idx == 0;
                let is_last = idx + 1 == count;
                let next_task = events.get(idx + 1);
                let gap_min: i32 = next_task.map_or(0, |nxt| {
                    i32::from(nxt.start_min.unwrap_or(0))
                        - i32::from(start)
                        - i32::from(task.len_min)
                });
                let has_gap_row = next_task.is_some() && !(0..30).contains(&gap_min);

                col = col.child(timeline_slot(
                    store,
                    task.clone(),
                    h24,
                    roadmap_style,
                    is_now,
                    is_past,
                    is_first,
                    is_last && !has_gap_row,
                    idx > 0 && !has_gap_row,
                ));

                if next_task.is_some() {
                    if gap_min >= 30 {
                        let gap_u16 = (gap_min as u16).min(1440);
                        let plan_len = gap_u16.min(60);
                        let gap_day = day.clone();
                        let label = format!("{} free", format_duration_min(gap_min as u32));
                        col = col.child(gap_row(
                            theme,
                            roadmap_style,
                            is_past,
                            IconKind::Plus,
                            13.0,
                            label,
                            false,
                            "Plan this gap",
                            move || {
                                store.open_dialog(DialogKind::Task {
                                    task_id: None,
                                    day: gap_day.clone(),
                                    start_min: Some(end),
                                    len_min: plan_len,
                                    schedule_mode: true,
                                });
                            },
                        ));
                    } else if gap_min < 0 {
                        let overlap_mins = (-gap_min) as u32;
                        let edit_task = task.clone();
                        let label = format!("{} overlap", format_duration_min(overlap_mins));
                        col = col.child(gap_row(
                            theme,
                            roadmap_style,
                            is_past,
                            IconKind::CircleAlert,
                            14.0,
                            label,
                            true,
                            "Resolve overlap",
                            move || {
                                store.open_dialog(DialogKind::Task {
                                    task_id: Some(edit_task.id.clone()),
                                    day: edit_task.day.clone(),
                                    start_min: edit_task.start_min,
                                    len_min: edit_task.len_min,
                                    schedule_mode: false,
                                });
                            },
                        ));
                    }
                }
            }
        }

        let add_ml = match roadmap_style {
            ScheduleRoadmapStyle::MedallionRail => 102.0,
            ScheduleRoadmapStyle::MetroSpine => 106.0,
            ScheduleRoadmapStyle::ProgressRibbon => 78.0,
            ScheduleRoadmapStyle::Minimal => 94.0,
        };
        let add_day = day.clone();
        col = col.child(
            button()
                .accessibility_label("Add time block")
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    let slot = store.next_free_slot(&add_day, 45);
                    store.open_dialog(DialogKind::Task {
                        task_id: None,
                        day: add_day.clone(),
                        start_min: Some(slot),
                        len_min: 45,
                        schedule_mode: true,
                    });
                })
                .ml(px(add_ml))
                .mt(px(12.0))
                .min_h(px(32.0))
                .px(px(6.0))
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .rounded(px(radius::CHIP))
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(icon(IconKind::Plus, 16.0, move || {
                    theme.get().palette().muted
                }))
                .child(
                    text("Add time block")
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().muted),
                ),
        );

        col
    })
}

#[allow(clippy::too_many_arguments)]
fn timeline_slot(
    store: AppStore,
    task: TaskItem,
    h24: bool,
    roadmap_style: ScheduleRoadmapStyle,
    is_now: bool,
    is_past: bool,
    is_first: bool,
    is_last: bool,
    pad_top: bool,
) -> impl IntoElement {
    let theme = store.theme;
    let proj = store.project_by_id(&task.project_id);
    let tone = proj.tone;
    let start = task.start_min.unwrap_or(0);
    let end = start.saturating_add(task.len_min);
    let start_label = format_time_of_day(Some(start), h24);
    let end_label = format_time_of_day(Some(end), h24);
    let range_meta = format!("{start_label} - {end_label} | {}", proj.title);
    let dur_label = format_duration_min(u32::from(task.len_min));
    let is_done = task.done;
    let block_icon = if is_done {
        IconKind::CircleCheck
    } else {
        IconKind::from_name(&task.icon)
            .or_else(|| IconKind::from_name(&proj.icon))
            .unwrap_or(IconKind::Folder)
    };

    let edit_task = task.clone();
    let menu_task = task.clone();
    let action_id = task.id.clone();
    let action_title = task.title.clone();
    let log_id = task.id.clone();
    let log_title = task.title.clone();
    let tracking_mode = task.tracking_mode;
    let logged_mins = store.logged_minutes_for_task(&task.id);

    let mut title_el = text(task.title.clone())
        .text_size(px(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .truncate()
        .text_color(move || {
            let p = theme.get().palette();
            if is_done { p.muted } else { p.ink }
        });
    if is_done {
        title_el = title_el.line_through();
    }

    // Build left time column + roadmap connector track according to the active ScheduleRoadmapStyle.
    let (time_col, track) = match roadmap_style {
        // Option 1 (Default): Connected Medallion Rail (2.5px continuous route + 26px circular medallions)
        ScheduleRoadmapStyle::MedallionRail => {
            let tc = view()
                .w(px(66.0))
                .flex_shrink(0.0)
                .pt(px(15.0))
                .gap(px(2.0))
                .child(
                    text(start_label.clone())
                        .text_size(px(12.0))
                        .font_weight(if is_now {
                            FontWeight::BOLD
                        } else {
                            FontWeight::SEMIBOLD
                        })
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_now { p.accent } else { p.muted }
                        }),
                )
                .child(when(
                    move || is_now,
                    move || {
                        text("NOW")
                            .text_size(px(9.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(move || theme.get().palette().accent)
                    },
                ));

            let mut tr = view().w(px(36.0)).flex_shrink(0.0).relative();
            let rail_x = 16.75_f32;
            let stem_w = 2.5_f32;
            let top_pad_offset = if pad_top { -12.0 } else { 0.0 };

            if !is_first {
                tr = tr.child(
                    view()
                        .absolute()
                        .left(px(rail_x))
                        .top(px(top_pad_offset))
                        .h(px(23.0 - top_pad_offset))
                        .w(px(stem_w))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_done || is_past {
                                p.green_fill
                            } else if is_now {
                                tone.tone()
                            } else {
                                p.muted.opacity(0.45)
                            }
                        }),
                );
            }
            if !is_last {
                tr = tr.child(
                    view()
                        .absolute()
                        .left(px(rail_x))
                        .top(px(23.0))
                        .bottom(px(0.0))
                        .w(px(stem_w))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_done || is_past {
                                p.green_fill
                            } else {
                                p.muted.opacity(0.45)
                            }
                        }),
                );
            }

            if is_now {
                tr = tr.child(
                    view()
                        .absolute()
                        .top(px(6.0))
                        .left(px(1.0))
                        .w(px(34.0))
                        .h(px(34.0))
                        .rounded(px(radius::PILL))
                        .bg(tone.tone().opacity(0.22)),
                );
            }

            let node_inner = if is_done {
                tickmark_glyph(
                    move || store.tickmark_style.get(),
                    13.0,
                    move || theme.get().palette().on_green,
                )
                .into_element()
            } else {
                project_icon_tinted(
                    &proj.icon,
                    move || {
                        if is_now { white() } else { tone.tone() }
                    },
                    13.0,
                )
                .into_element()
            };

            tr = tr.child(
                view()
                    .absolute()
                    .top(px(10.0))
                    .left(px(5.0))
                    .w(px(26.0))
                    .h(px(26.0))
                    .rounded(px(radius::PILL))
                    .items_center()
                    .justify_center()
                    .border(px(2.0))
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_done { p.green_fill } else { tone.tone() }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_done {
                            p.green_fill
                        } else if is_now {
                            tone.tone()
                        } else {
                            p.panel
                        }
                    })
                    .child(node_inner),
            );
            (tc.into_element(), tr.into_element())
        }

        // Option 2: Metro Route Spine & Horizontal Branch Arms (4px spine + 24px rounded station)
        ScheduleRoadmapStyle::MetroSpine => {
            let tc = view()
                .w(px(64.0))
                .flex_shrink(0.0)
                .justify_center()
                .gap(px(2.0))
                .child(
                    text(start_label.clone())
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_now { p.accent } else { p.ink }
                        }),
                )
                .child(
                    text(end_label.clone())
                        .text_size(px(10.0))
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_now { p.accent } else { p.muted }
                        }),
                );

            let mut tr = view().w(px(42.0)).flex_shrink(0.0).relative();
            let top_pad_offset = if pad_top { -12.0 } else { 0.0 };
            if !is_first {
                tr = tr.child(
                    view()
                        .absolute()
                        .left(px(14.0))
                        .top(px(top_pad_offset))
                        .h(px(39.0 - top_pad_offset))
                        .w(px(4.0))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_done || is_past {
                                p.green_fill
                            } else if is_now {
                                tone.tone()
                            } else {
                                p.muted.opacity(0.45)
                            }
                        }),
                );
            }
            if !is_last {
                tr = tr.child(
                    view()
                        .absolute()
                        .left(px(14.0))
                        .top(px(39.0))
                        .bottom(px(0.0))
                        .w(px(4.0))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_done || is_past {
                                p.green_fill
                            } else {
                                p.muted.opacity(0.45)
                            }
                        }),
                );
            }
            // Horizontal branch arm plugging directly into the schedule card
            tr = tr.child(
                view()
                    .absolute()
                    .left(px(18.0))
                    .top(px(38.0))
                    .w(px(24.0))
                    .h(px(2.5))
                    .bg(move || {
                        if is_done {
                            theme.get().palette().green_fill
                        } else {
                            tone.tone()
                        }
                    }),
            );
            let station_inner = if is_done {
                tickmark_glyph(
                    move || store.tickmark_style.get(),
                    13.0,
                    move || theme.get().palette().on_green,
                )
                .into_element()
            } else {
                project_icon_tinted(
                    &proj.icon,
                    move || if is_now { white() } else { tone.tone() },
                    13.0,
                )
                .into_element()
            };
            tr = tr.child(
                view()
                    .absolute()
                    .left(px(4.0))
                    .top(px(27.0))
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(8.0))
                    .items_center()
                    .justify_center()
                    .border(px(2.0))
                    .border_color(move || {
                        if is_done {
                            theme.get().palette().green_fill
                        } else {
                            tone.tone()
                        }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_done {
                            p.green_fill
                        } else if is_now {
                            tone.tone()
                        } else {
                            tone.wash_for(&p)
                        }
                    })
                    .child(station_inner),
            );
            (tc.into_element(), tr.into_element())
        }

        // Option 3: Sculpted Progress Ribbon (6px recessed groove + start/end time pill badges)
        ScheduleRoadmapStyle::ProgressRibbon => {
            let mut tr = view()
                .w(px(78.0))
                .flex_shrink(0.0)
                .pr(px(10.0))
                .relative()
                .items_center();
            let top_pad_offset = if pad_top { -12.0 } else { 0.0 };
            if !(is_first && is_last) {
                let mut groove = view()
                    .absolute()
                    .left(px(31.0))
                    .w(px(6.0))
                    .rounded(px(radius::PILL))
                    .bg(move || theme.get().palette().well)
                    .border_1()
                    .border_color(move || theme.get().palette().line);
                if is_first {
                    groove = groove.top(px(20.0)).bottom(px(0.0));
                } else if is_last {
                    groove = groove.top(px(top_pad_offset)).h(px(36.0 - top_pad_offset));
                } else {
                    groove = groove.top(px(top_pad_offset)).bottom(px(0.0));
                }
                tr = tr.child(groove);

                if is_done || is_past || is_now {
                    let mut fill = view()
                        .absolute()
                        .left(px(32.0))
                        .w(px(4.0))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_done || is_past {
                                p.green_fill
                            } else {
                                p.accent
                            }
                        });
                    if is_first && !is_now {
                        fill = fill.top(px(21.0)).bottom(px(0.0));
                    } else if is_now {
                        fill = fill
                            .top(px(if is_first { 21.0 } else { top_pad_offset }))
                            .h(px(if is_first {
                                24.0
                            } else {
                                42.0 - top_pad_offset
                            }));
                    } else if is_last {
                        fill = fill.top(px(top_pad_offset)).h(px(34.0 - top_pad_offset));
                    } else {
                        fill = fill.top(px(top_pad_offset)).bottom(px(0.0));
                    }
                    tr = tr.child(fill);
                }
            }
            tr = tr
                .child(
                    view()
                        .mt(px(10.0))
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(8.0))
                        .border(px(1.5))
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_now {
                                p.accent
                            } else if is_done {
                                p.green_fill
                            } else {
                                p.line
                            }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_now {
                                p.accent
                            } else if is_done {
                                p.green_soft
                            } else {
                                p.well
                            }
                        })
                        .child(
                            text(start_label.clone())
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_now {
                                        p.on
                                    } else if is_done {
                                        p.green_fill
                                    } else {
                                        p.ink
                                    }
                                }),
                        ),
                )
                .child(view().flex_1())
                .child(
                    view()
                        .mb(px(6.0))
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(5.0))
                        .bg(move || theme.get().palette().panel)
                        .child(
                            text(end_label)
                                .text_size(px(9.5))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().muted),
                        ),
                );
            (view().into_element(), tr.into_element())
        }

        // Option 4: Classic Minimal Rail (aligned 1.5px hairline + compact circular project icons)
        ScheduleRoadmapStyle::Minimal => {
            let tc = view().w(px(66.0)).flex_shrink(0.0).pt(px(14.0)).child(
                text(start_label.clone())
                    .text_size(px(12.0))
                    .font_weight(if is_now {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .tabular_nums()
                    .text_color(move || {
                        let p = theme.get().palette();
                        if is_now { p.accent } else { p.muted }
                    }),
            );

            let mut tr = view().w(px(28.0)).flex_shrink(0.0).relative();
            let top_pad_offset = if pad_top { -12.0 } else { 0.0 };
            if !(is_first && is_last) {
                let mut line = view()
                    .absolute()
                    .left(px(9.25))
                    .w(px(1.5))
                    .bg(move || theme.get().palette().muted.opacity(0.45));
                if is_first {
                    line = line.top(px(22.0)).bottom(px(0.0));
                } else if is_last {
                    line = line.top(px(top_pad_offset)).h(px(22.0 - top_pad_offset));
                } else {
                    line = line.top(px(top_pad_offset)).bottom(px(0.0));
                }
                tr = tr.child(line);
            }
            tr = tr.child(
                view()
                    .absolute()
                    .top(px(13.0))
                    .left(px(0.0))
                    .w(px(20.0))
                    .h(px(20.0))
                    .rounded(px(radius::PILL))
                    .items_center()
                    .justify_center()
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_now { p.tint } else { p.panel }
                    })
                    .child(project_icon_tinted(
                        &proj.icon,
                        move || {
                            let p = theme.get().palette();
                            if is_now { p.accent } else { tone.tone() }
                        },
                        13.0,
                    )),
            );
            (tc.into_element(), tr.into_element())
        }
    };

    let mut card = view()
        .w_full()
        .min_h(px(79.0))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .rounded(px(radius::BLOCK))
        .border_curve(BorderCurve::Continuous)
        .px(px(16.0))
        .py(px(12.0))
        .bg(move || tone.wash_for(&theme.get().palette()));

    if is_now {
        card = card.border(px(1.5)).border_color(tone.tone());
    } else {
        card = card
            .border_1()
            .border_color(move || tone.wash_for(&theme.get().palette()));
    }
    if is_done {
        card = card.opacity(0.84);
    }

    let quick_log_btn = log_time_icon_button(store, log_id, log_title, Some(tone), 26.0);

    let action_controls: AnyElement = match tracking_mode {
        TaskTrackingMode::CheckOnly => {
            task_tick_button(store, action_id, action_title, is_done, tone, 32.0).into_element()
        }
        TaskTrackingMode::TrackTime => {
            if is_done {
                task_tick_button(store, action_id, action_title, true, tone, 32.0).into_element()
            } else {
                play_focus_button(store, action_id, action_title, Some(tone), 32.0).into_element()
            }
        }
        TaskTrackingMode::Both => {
            let mut pair = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .flex_shrink(0.0)
                .child(task_tick_button(
                    store,
                    action_id.clone(),
                    action_title.clone(),
                    is_done,
                    tone,
                    30.0,
                ));
            if !is_done {
                pair = pair.child(play_focus_button(
                    store,
                    action_id,
                    action_title,
                    Some(tone),
                    30.0,
                ));
            }
            pair.into_element()
        }
    };

    let title_row = view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .min_w(px(0.0))
        .child(view().min_w(px(0.0)).flex_shrink(1.0).child(title_el))
        .child((logged_mins > 0).then(|| {
            view()
                .flex_shrink(0.0)
                .px(px(7.0))
                .py(px(1.5))
                .rounded(px(radius::PILL))
                .bg(move || theme.get().palette().green_soft)
                .border_1()
                .border_color(move || theme.get().palette().green_fill.opacity(0.35))
                .child(
                    text(format!("Logged {}", format_duration_min(logged_mins)))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().green_fill),
                )
        }));

    card = card
        .child(
            button()
                .accessibility_label(format!("Edit {}", edit_task.title))
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.open_dialog(DialogKind::Task {
                        task_id: Some(edit_task.id.clone()),
                        day: edit_task.day.clone(),
                        start_min: edit_task.start_min,
                        len_min: edit_task.len_min,
                        schedule_mode: false,
                    });
                })
                .flex_1()
                .min_w(px(0.0))
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    view()
                        .w(px(33.0))
                        .h(px(33.0))
                        .flex_shrink(0.0)
                        .rounded(px(10.0))
                        .items_center()
                        .justify_center()
                        .bg(move || tone.icon_box_for(&theme.get().palette()))
                        .child(icon_with_tick(
                            block_icon,
                            19.0,
                            move || tone.deep_for(&theme.get().palette()),
                            move || store.tickmark_style.get(),
                        )),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(4.0))
                        .child(title_row)
                        .child(
                            text(range_meta)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::NORMAL)
                                .tabular_nums()
                                .truncate()
                                .text_color(move || tone.deep_for(&theme.get().palette())),
                        ),
                ),
        )
        .child(quick_log_btn)
        .child(
            text(dur_label)
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .flex_shrink(0.0)
                .text_color(move || tone.deep_for(&theme.get().palette())),
        )
        .child(action_controls);

    view()
        .w_full()
        .flex_row()
        .items_stretch()
        .pt(px(if pad_top { 12.0 } else { 0.0 }))
        .child(time_col)
        .child(track)
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .child(wrap_with_task_context_menu(store, menu_task, card)),
        )
}

#[allow(clippy::too_many_arguments)]
fn gap_row(
    theme: Signal<crate::ui::theme::ThemeId>,
    roadmap_style: ScheduleRoadmapStyle,
    is_past: bool,
    icon_kind: IconKind,
    icon_px: f32,
    label: String,
    is_warning: bool,
    a11y: &'static str,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let rail_color = move || {
        let p = theme.get().palette();
        if is_warning {
            p.danger.opacity(0.75)
        } else if is_past {
            p.green_fill.opacity(0.85)
        } else {
            p.muted.opacity(0.45)
        }
    };

    let (lead_spacer, connector_col, chip_btn) = match roadmap_style {
        ScheduleRoadmapStyle::MedallionRail => {
            let mut rail = view().w(px(36.0)).flex_shrink(0.0).relative();
            // Centered 2.5px vertical dashed segments aligned to x = 16.75 (exact match to timeline_slot)
            for y in [2.0_f32, 10.0, 26.0, 34.0] {
                rail = rail.child(
                    view()
                        .absolute()
                        .left(px(16.75))
                        .top(px(y))
                        .w(px(2.5))
                        .h(px(5.0))
                        .rounded(px(radius::PILL))
                        .bg(rail_color),
                );
            }
            // Centered station dot on the gap bridge
            rail = rail.child(
                view()
                    .absolute()
                    .left(px(14.5))
                    .top(px(17.5))
                    .w(px(7.0))
                    .h(px(7.0))
                    .rounded(px(radius::PILL))
                    .bg(move || theme.get().palette().panel)
                    .border(px(2.0))
                    .border_color(rail_color),
            );
            let pill = button()
                .accessibility_label(a11y)
                .cursor(Cursor::Pointer)
                .on_press(on_press)
                .self_center()
                .ml(px(4.0))
                .px(px(10.0))
                .py(px(4.0))
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(px(radius::PILL))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_warning {
                        p.danger.opacity(0.55)
                    } else {
                        p.line
                    }
                })
                .bg(move || theme.get().palette().well.opacity(0.65))
                .hover(move |s| s.border_color(move || theme.get().palette().accent))
                .child(icon(icon_kind, icon_px, move || {
                    let p = theme.get().palette();
                    if is_warning { p.danger } else { p.accent }
                }))
                .child(
                    text(label)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_warning { p.danger } else { p.muted }
                        }),
                );
            (
                view().w(px(66.0)).flex_shrink(0.0).into_element(),
                rail.into_element(),
                pill.into_element(),
            )
        }
        ScheduleRoadmapStyle::MetroSpine => {
            let mut rail = view().w(px(42.0)).flex_shrink(0.0).relative();
            for y in [3.0_f32, 13.0, 23.0, 33.0] {
                rail = rail.child(
                    view()
                        .absolute()
                        .left(px(14.0))
                        .top(px(y))
                        .w(px(4.0))
                        .h(px(6.0))
                        .rounded(px(2.0))
                        .bg(rail_color),
                );
            }
            let pill = button()
                .accessibility_label(a11y)
                .cursor(Cursor::Pointer)
                .on_press(on_press)
                .self_center()
                .px(px(10.0))
                .py(px(4.0))
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().well)
                .hover(move |s| s.border_color(move || theme.get().palette().accent))
                .child(icon(icon_kind, icon_px, move || {
                    let p = theme.get().palette();
                    if is_warning { p.danger } else { p.accent }
                }))
                .child(
                    text(label)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_warning { p.danger } else { p.muted }
                        }),
                );
            (
                view().w(px(64.0)).flex_shrink(0.0).into_element(),
                rail.into_element(),
                pill.into_element(),
            )
        }
        ScheduleRoadmapStyle::ProgressRibbon => {
            let mut rail = view().w(px(78.0)).flex_shrink(0.0).relative().child(
                view()
                    .absolute()
                    .left(px(31.0))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(px(6.0))
                    .bg(move || theme.get().palette().well)
                    .border_l_1()
                    .border_r_1()
                    .border_color(move || theme.get().palette().line),
            );
            if is_past {
                rail = rail.child(
                    view()
                        .absolute()
                        .left(px(32.0))
                        .top(px(0.0))
                        .bottom(px(0.0))
                        .w(px(4.0))
                        .bg(move || theme.get().palette().green_fill),
                );
            }
            let pill = view()
                .flex_1()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    button()
                        .accessibility_label(a11y)
                        .cursor(Cursor::Pointer)
                        .on_press(on_press)
                        .px(px(10.0))
                        .py(px(4.0))
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .rounded(px(radius::PILL))
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .bg(move || theme.get().palette().well.opacity(0.65))
                        .hover(move |s| s.border_color(move || theme.get().palette().accent))
                        .child(icon(icon_kind, icon_px, move || {
                            let p = theme.get().palette();
                            if is_warning { p.danger } else { p.accent }
                        }))
                        .child(
                            text(label)
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_warning { p.danger } else { p.muted }
                                }),
                        ),
                )
                .child(
                    view()
                        .flex_1()
                        .h(px(1.0))
                        .bg(move || theme.get().palette().line),
                );
            (
                view().into_element(),
                rail.into_element(),
                pill.into_element(),
            )
        }
        ScheduleRoadmapStyle::Minimal => {
            let rail = view().w(px(28.0)).flex_shrink(0.0).relative().child(
                view()
                    .absolute()
                    .left(px(9.25))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(px(1.5))
                    .bg(rail_color),
            );
            let pill = button()
                .accessibility_label(a11y)
                .cursor(Cursor::Pointer)
                .on_press(on_press)
                .self_center()
                .ml(px(4.0))
                .px(px(6.0))
                .py(px(4.0))
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(px(radius::CHIP))
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(icon(icon_kind, icon_px, move || {
                    let p = theme.get().palette();
                    if is_warning { p.danger } else { p.muted }
                }))
                .child(
                    text(label)
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_warning { p.danger } else { p.muted }
                        }),
                );
            (
                view().w(px(66.0)).flex_shrink(0.0).into_element(),
                rail.into_element(),
                pill.into_element(),
            )
        }
    };

    view()
        .w_full()
        .min_h(px(42.0))
        .flex_row()
        .items_stretch()
        .child(lead_spacer)
        .child(connector_col)
        .child(chip_btn)
}

fn side_column(store: AppStore) -> impl IntoElement {
    view()
        .w(px(370.0))
        .flex_shrink(0.0)
        .gap(px(20.0))
        .child(focus_scene_card(store))
        .child(pending_tasks_panel(store))
        .child(mini_habits_panel(store))
        .child(milestone_card(store))
}

fn focus_scene_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let light_ink = rgb(0x262A21).to_hsla();
    let scene_ink = move || {
        if theme.get().is_dark() {
            white()
        } else {
            light_ink
        }
    };

    let countdown_text = move || -> SharedString {
        let now = store.now_ms.get();
        let rem = store.focus.with(|f| f.remaining_ms(now));
        format_clock_ms(rem, false).into()
    };

    let task_label = move || -> SharedString {
        let f = store.focus.get();
        if !f.is_work_mode() {
            return "Rest and recharge".into();
        }
        let base = store
            .task_by_id(&f.task_id)
            .map_or_else(|| "Choose a task".to_owned(), |t| t.title);
        if f.sound != FocusSound::Off {
            format!("{base} | {}", f.sound_summary()).into()
        } else {
            base.into()
        }
    };

    view()
        .w_full()
        .min_h(px(276.0))
        .rounded(px(radius::PANEL))
        .relative()
        .overflow_hidden()
        .bg(move || theme.get().palette().base)
        // Dynamic illustrated / photography scene background (inset 1px so bright sky edges
        // stay strictly inside the rounded 1px border at every Windows DPI scale)
        .child(
            image(move || store.active_scene.get().data_uri())
                .absolute()
                .inset(px(1.0))
                .rounded(px(radius::PANEL - 1.0))
                .object_fit(ResizeMode::Cover)
                .pointer_events(PointerEvents::None),
        )
        // Adaptive light/dark & photo-aware scrim overlay inset cleanly inside the border
        .child(
            view()
                .absolute()
                .inset(px(1.0))
                .rounded(px(radius::PANEL - 1.0))
                .pointer_events(PointerEvents::None)
                .bg_linear_to_b()
                .gradient_from(move || {
                    let dark = theme.get().is_dark();
                    let photo = store.active_scene.get().is_photo();
                    if dark {
                        rgb_alpha(0x12261F, 0.91).to_hsla()
                    } else if photo {
                        rgb_alpha(0xFFF9ED, 0.78).to_hsla()
                    } else {
                        rgb_alpha(0xFFF9ED, 0.42).to_hsla()
                    }
                })
                .gradient_via(move || {
                    let dark = theme.get().is_dark();
                    let photo = store.active_scene.get().is_photo();
                    if dark {
                        rgb_alpha(0x233525, 0.68).to_hsla()
                    } else if photo {
                        rgb_alpha(0xFFF9ED, 0.56).to_hsla()
                    } else {
                        rgb_alpha(0xFFF9ED, 0.08).to_hsla()
                    }
                })
                .gradient_to(move || {
                    let dark = theme.get().is_dark();
                    let photo = store.active_scene.get().is_photo();
                    if dark {
                        rgb_alpha(0x132218, 0.34).to_hsla()
                    } else if photo {
                        rgb_alpha(0xFFF9ED, 0.24).to_hsla()
                    } else {
                        transparent_black()
                    }
                }),
        )
        // Foreground layout
        .child(
            view()
                .relative()
                .w_full()
                .min_h(px(276.0))
                .px(px(19.0))
                .py(px(15.0))
                .items_center()
                .justify_between()
                // Header row
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(icon(IconKind::Scan, 19.0, scene_ink))
                        .child(
                            text("Focus timer")
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(scene_ink),
                        )
                        .child(view().flex_1())
                        .child(
                            button()
                                .accessibility_label("Previous scene")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.step_scene(false))
                                .w(px(26.0))
                                .h(px(26.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::CHIP))
                                .hover(|s| s.bg(rgb_alpha(0xFFFFFF, 0.36).to_hsla()))
                                .child(icon(IconKind::ChevronLeft, 14.0, scene_ink)),
                        )
                        .child(
                            button()
                                .accessibility_label("Scene slideshow loop")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.cycle_scene_loop_secs())
                                .h(px(26.0))
                                .px(px(8.0))
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .rounded(px(radius::PILL))
                                .bg(move || {
                                    let looping = store.settings.with(|s| s.scene_loop_secs > 0);
                                    if looping {
                                        theme.get().palette().accent
                                    } else if theme.get().is_dark() {
                                        rgb_alpha(0x182123, 0.45).to_hsla()
                                    } else {
                                        rgb_alpha(0xFFFFFF, 0.48).to_hsla()
                                    }
                                })
                                .hover(|s| s.opacity(0.90))
                                .child(icon(IconKind::RotateCcw, 12.0, move || {
                                    if store.settings.with(|s| s.scene_loop_secs > 0) {
                                        theme.get().palette().on
                                    } else {
                                        scene_ink()
                                    }
                                }))
                                .child(
                                    text(move || {
                                        let secs = store.settings.with(|s| s.scene_loop_secs);
                                        if secs == 0 {
                                            SharedString::from("Loop")
                                        } else {
                                            SharedString::from(crate::data::format_loop_interval(
                                                secs,
                                            ))
                                        }
                                    })
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .tabular_nums()
                                    .text_color(move || {
                                        if store.settings.with(|s| s.scene_loop_secs > 0) {
                                            theme.get().palette().on
                                        } else {
                                            scene_ink()
                                        }
                                    }),
                                ),
                        )
                        .child(
                            button()
                                .accessibility_label("Next scene")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.step_scene(true))
                                .w(px(26.0))
                                .h(px(26.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::CHIP))
                                .hover(|s| s.bg(rgb_alpha(0xFFFFFF, 0.36).to_hsla()))
                                .child(icon(IconKind::ChevronRight, 14.0, scene_ink)),
                        )
                        .child(
                            button()
                                .accessibility_label("Open focus studio")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.go(NavSection::Focus))
                                .w(px(30.0))
                                .h(px(30.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::CHIP))
                                .hover(|s| s.bg(rgb_alpha(0xFFFFFF, 0.36).to_hsla()))
                                .child(icon(IconKind::Maximize2, 16.0, scene_ink)),
                        ),
                )
                // Center countdown and task picker
                .child(
                    view()
                        .w_full()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            button()
                                .accessibility_label("Set duration")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.open_dialog(DialogKind::FocusDuration))
                                .px(px(8.0))
                                .rounded(px(10.0))
                                .hover(|s| s.bg(rgb_alpha(0xFFFFFF, 0.24).to_hsla()))
                                .child(
                                    text(countdown_text)
                                        .text_size(px(56.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .tabular_nums()
                                        .text_color(scene_ink),
                                ),
                        )
                        .child(
                            button()
                                .accessibility_label("Choose focus task")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.open_dialog(DialogKind::PickFocusTask))
                                .max_w(px(300.0))
                                .px(px(10.0))
                                .py(px(4.0))
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .rounded(px(7.0))
                                .bg(move || {
                                    if theme.get().is_dark() {
                                        rgb_alpha(0x182123, 0.39).to_hsla()
                                    } else {
                                        transparent_black()
                                    }
                                })
                                .hover(|s| s.bg(rgb_alpha(0xFFFFFF, 0.28).to_hsla()))
                                .child(
                                    text(task_label)
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .text_color(scene_ink),
                                )
                                .child(when(
                                    move || store.focus.with(|f| f.is_work_mode()),
                                    move || icon(IconKind::ChevronDown, 14.0, scene_ink),
                                )),
                        ),
                )
                // Bottom pill controls (+ Flowtime toggle + Sound Mixer shortcut)
                .child(dynamic(move || {
                    let f = store.focus.get();
                    let running = f.is_running();
                    let used = f.is_used();
                    let is_flow = f.is_flowtime();
                    let cta_label = if running {
                        "Pause"
                    } else if used {
                        "Resume"
                    } else if !f.is_work_mode() {
                        "Start break"
                    } else {
                        "Start focus"
                    };
                    let cta_icon = if running {
                        IconKind::Pause
                    } else {
                        IconKind::Play
                    };

                    let mut controls = view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .pb(px(6.0))
                        .child(dark_pill_button(
                            theme,
                            Some(cta_icon),
                            !running,
                            cta_label,
                            move || store.toggle_focus_play(),
                        ));

                    if used {
                        controls = controls.child(
                            button()
                                .accessibility_label("Finish and log session")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.request_finish_focus())
                                .w(px(38.0))
                                .h(px(38.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::PILL))
                                .bg(move || theme.get().palette().scene_end_bg)
                                .hover(|s| s.opacity(0.90))
                                .child(icon(IconKind::Square, 15.0, move || {
                                    theme.get().palette().scene_end_ink
                                })),
                        );
                    }

                    controls = controls
                        .child(
                            button()
                                .accessibility_label(if is_flow {
                                    "Switch to countdown Focus"
                                } else {
                                    "Switch to Flowtime"
                                })
                                .selected(is_flow)
                                .cursor(Cursor::Pointer)
                                .on_press(move || {
                                    store.request_focus_mode(if is_flow { 0 } else { 3 });
                                })
                                .h(px(34.0))
                                .px(px(11.0))
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .rounded(px(radius::PILL))
                                .bg(move || {
                                    if is_flow {
                                        theme.get().palette().accent
                                    } else if theme.get().is_dark() {
                                        rgb_alpha(0x182123, 0.56).to_hsla()
                                    } else {
                                        rgb_alpha(0xFFF9ED, 0.78).to_hsla()
                                    }
                                })
                                .hover(|s| s.opacity(0.92))
                                .child(
                                    text("Flowtime")
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || {
                                            if is_flow {
                                                theme.get().palette().on
                                            } else {
                                                scene_ink()
                                            }
                                        }),
                                ),
                        )
                        .child(
                            button()
                                .accessibility_label("Open Sound Mixer")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.open_dialog(DialogKind::AmbientSound))
                                .h(px(34.0))
                                .px(px(11.0))
                                .flex_row()
                                .items_center()
                                .gap(px(5.0))
                                .rounded(px(radius::PILL))
                                .bg(move || {
                                    if theme.get().is_dark() {
                                        rgb_alpha(0x182123, 0.56).to_hsla()
                                    } else {
                                        rgb_alpha(0xFFF9ED, 0.78).to_hsla()
                                    }
                                })
                                .hover(|s| s.opacity(0.92))
                                .child(icon(
                                    if f.sound == FocusSound::Off {
                                        IconKind::VolumeX
                                    } else {
                                        IconKind::Volume2
                                    },
                                    13.5,
                                    scene_ink,
                                ))
                                .child(
                                    text("Sound Mixer")
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(scene_ink),
                                ),
                        );
                    controls
                }))
                .child(
                    view()
                        .test_id("today-scene-caption")
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            if theme.get().is_dark() {
                                rgb_alpha(0x182123, 0.48).to_hsla()
                            } else {
                                rgb_alpha(0xFFF9ED, 0.62).to_hsla()
                            }
                        })
                        .child(
                            text(move || {
                                let scene = store.active_scene.get();
                                SharedString::from(format!(
                                    "{} | {}",
                                    scene.category().label(),
                                    scene.label()
                                ))
                            })
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(scene_ink),
                        ),
                ),
        )
        // Crisp 1px rounded border overlay painted cleanly over all four edges without DPI seams
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(px(radius::PANEL))
                .border_1()
                .border_color(move || {
                    if theme.get().is_dark() {
                        theme.get().palette().line
                    } else {
                        rgb_alpha(0x63380A, 0.08).to_hsla()
                    }
                })
                .pointer_events(PointerEvents::None),
        )
}

fn pending_tasks_panel(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let count_badge = count_pill(theme, move || {
        let day = store.selected_day.get();
        let list = store.backlog_tasks(&day);
        let done = list.iter().filter(|t| t.done).count();
        format!("{done}/{}", list.len())
    })
    .into_element();

    let right_actions = view()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(icon_button(
            theme,
            IconKind::ArrowUpRight,
            17.0,
            "View all tasks",
            false,
            move || store.go(NavSection::Tasks),
        ))
        .child(icon_button(
            theme,
            IconKind::Plus,
            17.0,
            "Add task",
            false,
            move || {
                store.open_dialog(DialogKind::Task {
                    task_id: None,
                    day: store.selected_day.get_untracked(),
                    start_min: None,
                    len_min: 30,
                    schedule_mode: false,
                });
            },
        ))
        .into_element();

    panel_card(theme)
        .w_full()
        .px(px(20.0))
        .pt(px(16.0))
        .pb(px(12.0))
        .child(view().pb(px(10.0)).child(section_head(
            theme,
            "Tasks",
            Some(count_badge),
            Some(right_actions),
        )))
        .child(dynamic(move || {
            let day = store.selected_day.get();
            let items = store.backlog_tasks(&day);
            let mut list_col = view().w_full();
            if items.is_empty() {
                list_col = list_col.child(empty_state(
                    theme,
                    store.tickmark_style,
                    "No unscheduled tasks",
                    "",
                ));
            } else {
                let open_items: Vec<TaskItem> = items.iter().filter(|t| !t.done).cloned().collect();
                let done_items: Vec<TaskItem> = items.iter().filter(|t| t.done).cloned().collect();
                for (idx, task) in open_items.iter().cloned().enumerate() {
                    list_col = list_col.child(task_row(store, task, false, idx == 0));
                }
                if !done_items.is_empty() {
                    list_col = list_col.child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .pt(px(if open_items.is_empty() { 4.0 } else { 12.0 }))
                            .pb(px(4.0))
                            .child(
                                text(format!("Completed ({})", done_items.len()))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().muted),
                            ),
                    );
                    for (idx, task) in done_items.into_iter().enumerate() {
                        list_col = list_col.child(task_row(store, task, false, idx == 0));
                    }
                }
            }

            list_col.child(
                view()
                    .w_full()
                    .border_t_1()
                    .border_color(move || theme.get().palette().line)
                    .pt(px(10.0))
                    .mt(px(2.0))
                    .child(
                        button()
                            .accessibility_label("Add task")
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                store.open_dialog(DialogKind::Task {
                                    task_id: None,
                                    day: store.selected_day.get_untracked(),
                                    start_min: None,
                                    len_min: 30,
                                    schedule_mode: false,
                                });
                            })
                            .w_full()
                            .min_h(px(32.0))
                            .px(px(4.0))
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .rounded(px(radius::CHIP))
                            .hover(move |s| s.bg(move || theme.get().palette().well))
                            .child(icon(IconKind::Plus, 16.0, move || {
                                theme.get().palette().muted
                            }))
                            .child(
                                text("Add task")
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || theme.get().palette().muted),
                            ),
                    ),
            )
        }))
}

fn mini_habits_panel(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let open_habits_btn = icon_button(
        theme,
        IconKind::ArrowUpRight,
        17.0,
        "View habits",
        false,
        move || store.go(NavSection::Habits),
    )
    .into_element();

    panel_card(theme)
        .w_full()
        .px(px(23.0))
        .py(px(20.0))
        .child(
            view()
                .pb(px(6.0))
                .child(section_head(theme, "Habits", None, Some(open_habits_btn))),
        )
        .child(dynamic(move || {
            let day = store.selected_day.get();
            let habits = store.habits.get();
            if habits.is_empty() {
                return view()
                    .pt(px(8.0))
                    .child(subtle_button(
                        theme,
                        None,
                        "Create habit",
                        false,
                        move || store.open_dialog(DialogKind::Habit { habit_id: None }),
                    ))
                    .into_element();
            }

            let (box_style, box_shape, tick_raw, solid_open, solid_done) =
                store.settings.with(|s| {
                    (
                        s.habit_box_style,
                        s.habit_box_shape,
                        s.tickmark_size_px,
                        s.task_circle_solid_open,
                        s.task_circle_solid_done,
                    )
                });
            let mini_radius = box_shape.radius_for(24.0);
            let mini_tick_px = (f32::from(tick_raw) * 0.64).clamp(10.0, 20.0);
            let mut list = view().w_full();
            for habit in habits {
                let is_on = habit.is_checked(&day);
                let count = habit.count_on(&day);
                let pct = habit.consistency_pct(&day, 14);
                let target_opt = habit.counter_target();
                let partial = target_opt.is_some() && count > 0 && !is_on;
                let tone = habit.tone;
                let hid = habit.id.clone();
                let toggle_day = day.clone();
                let title = habit.title.clone();

                let mut mini_box = view()
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink(0.0)
                    .items_center()
                    .justify_center()
                    .rounded(px(mini_radius))
                    .border(px(2.0))
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_on || partial {
                            tone.habit_fill(p.is_dark)
                        } else {
                            match box_style {
                                HabitBoxStyle::SoftColor => {
                                    if solid_open {
                                        tone.habit_fill(p.is_dark)
                                    } else {
                                        tone.habit_soft_border(&p)
                                    }
                                }
                                HabitBoxStyle::CleanOutline | HabitBoxStyle::ThemeFill => {
                                    p.box_border
                                }
                            }
                        }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_on {
                            if solid_done {
                                tone.habit_fill(p.is_dark)
                            } else {
                                tone.habit_soft(&p)
                            }
                        } else if partial {
                            tone.habit_soft(&p)
                        } else {
                            match box_style {
                                HabitBoxStyle::CleanOutline => p.panel.opacity(0.0),
                                HabitBoxStyle::ThemeFill => p.well,
                                HabitBoxStyle::SoftColor => {
                                    if solid_open {
                                        tone.habit_fill(p.is_dark)
                                    } else {
                                        tone.habit_soft(&p)
                                    }
                                }
                            }
                        }
                    });
                if is_on {
                    mini_box = mini_box.child(tickmark_glyph(
                        move || store.tickmark_style.get(),
                        mini_tick_px,
                        move || {
                            let p = theme.get().palette();
                            if solid_done {
                                tone.habit_on_fill(p.is_dark)
                            } else {
                                tone.deep_for(&p)
                            }
                        },
                    ));
                }

                let mut row = view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        button()
                            .accessibility_label(format!("Toggle habit {title}"))
                            .selected(is_on)
                            .cursor(Cursor::Pointer)
                            .on_press(move || store.toggle_habit_check(&hid, &toggle_day))
                            .flex_1()
                            .min_w(px(0.0))
                            .py(px(8.0))
                            .px(px(4.0))
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .rounded(px(radius::CHIP))
                            .hover(move |s| s.bg(move || theme.get().palette().well))
                            .child(mini_box)
                            .child(
                                text(title.clone())
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_on { tone.deep_for(&p) } else { p.text }
                                    }),
                            ),
                    );

                if let Some(target) = target_opt {
                    let hid_dec = habit.id.clone();
                    let day_dec = day.clone();
                    let hid_inc = habit.id.clone();
                    let day_inc = day.clone();
                    row = row.child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .flex_shrink(0.0)
                            .child(
                                button()
                                    .accessibility_label(format!("Decrease {title}"))
                                    .cursor(Cursor::Pointer)
                                    .on_press(move || {
                                        store.step_habit_count(&hid_dec, &day_dec, -1)
                                    })
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(move || theme.get().palette().line)
                                    .bg(move || theme.get().palette().panel)
                                    .hover(move |s| s.bg(move || theme.get().palette().well))
                                    .child(
                                        text("-")
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(move || theme.get().palette().text),
                                    ),
                            )
                            .child(
                                text(format!("{count}/{target}"))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .tabular_nums()
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_on { tone.deep_for(&p) } else { p.muted }
                                    }),
                            )
                            .child(
                                button()
                                    .accessibility_label(format!("Increase {title}"))
                                    .cursor(Cursor::Pointer)
                                    .on_press(move || store.step_habit_count(&hid_inc, &day_inc, 1))
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(move || theme.get().palette().line)
                                    .bg(move || theme.get().palette().panel)
                                    .hover(move |s| s.bg(move || theme.get().palette().well))
                                    .child(
                                        text("+")
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(move || theme.get().palette().text),
                                    ),
                            ),
                    );
                }

                row = row.child(
                    text(format!("{pct}%"))
                        .flex_shrink(0.0)
                        .min_w(px(34.0))
                        .text_right()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || tone.deep_for(&theme.get().palette())),
                );

                list = list.child(row);
            }
            list.into_element()
        }))
}

fn milestone_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let add_btn = icon_button(
        theme,
        IconKind::Plus,
        17.0,
        "Add milestone",
        false,
        move || store.open_dialog(DialogKind::Milestone { milestone_id: None }),
    )
    .into_element();

    panel_card(theme)
        .w_full()
        .px(px(23.0))
        .py(px(18.0))
        .child(
            view()
                .pb(px(8.0))
                .child(section_head(theme, "Milestone", None, Some(add_btn))),
        )
        .child(dynamic(move || {
            let today = store.today.get();
            let list = store.milestones.get();
            // Subscribe to time logs so weekly pace stays live.
            store.logs.with(|_| {});

            if list.is_empty() {
                return view()
                    .w_full()
                    .gap(px(8.0))
                    .child(
                        text("Track workdays remaining and weekly pace toward a key deadline.")
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().muted),
                    )
                    .child(subtle_button(
                        theme,
                        Some(IconKind::Plus),
                        "Add milestone",
                        false,
                        move || store.open_dialog(DialogKind::Milestone { milestone_id: None }),
                    ))
                    .into_element();
            }

            let idx = store.active_milestone_idx.get() % list.len();
            let m = list[idx].clone();
            let workdays = workdays_until(&today, &m.target_date);
            let pace = store.milestone_pace_hours_per_week(&m, &today);
            let logged_mins = store.milestone_logged_minutes(&m);
            let hero_text = if workdays <= 0 {
                "Due today".to_owned()
            } else if workdays == 1 {
                "1 workday".to_owned()
            } else {
                format!("{workdays} workdays")
            };
            let pace_str = if logged_mins >= m.target_minutes {
                "Target reached".to_owned()
            } else {
                format!("Pace: {pace:.1}h/wk")
            };
            let sub_text = format!("Until {} | {pace_str}", m.title);
            let mid_edit = m.id.clone();
            let tone = m.tone;
            let count = list.len();

            let mut card_body = view().w_full().gap(px(6.0)).child(
                button()
                    .accessibility_label(format!("Edit milestone {}", m.title))
                    .cursor(Cursor::Pointer)
                    .on_press(move || {
                        store.open_dialog(DialogKind::Milestone {
                            milestone_id: Some(mid_edit.clone()),
                        });
                    })
                    .w_full()
                    .p(px(10.0))
                    .items_start()
                    .gap(px(4.0))
                    .rounded(px(radius::BLOCK))
                    .bg(move || tone.wash_for(&theme.get().palette()))
                    .hover(move |s| s.opacity(0.94))
                    .child(
                        text(hero_text)
                            .text_size(px(23.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || tone.deep_for(&theme.get().palette())),
                    )
                    .child(
                        text(sub_text)
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().text),
                    )
                    .child(
                        text(format!(
                            "Target {} | Logged {} / {}",
                            format_short_date(&m.target_date),
                            format_duration_min(logged_mins),
                            format_duration_min(m.target_minutes)
                        ))
                        .text_size(px(11.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().muted),
                    ),
            );

            if count > 1 {
                card_body = card_body.child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(format!("{} of {count}", idx + 1))
                                .text_size(px(11.5))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .child(icon_button(
                                    theme,
                                    IconKind::ChevronLeft,
                                    14.0,
                                    "Previous milestone",
                                    false,
                                    move || store.step_active_milestone(-1),
                                ))
                                .child(icon_button(
                                    theme,
                                    IconKind::ChevronRight,
                                    14.0,
                                    "Next milestone",
                                    false,
                                    move || store.step_active_milestone(1),
                                )),
                        ),
                );
            }

            card_body.into_element()
        }))
}

/// Circular tick-mark completion button for schedule blocks (`CheckOnly` and `Both` modes).
fn task_tick_button(
    store: AppStore,
    task_id: String,
    task_title: String,
    is_done: bool,
    tone: crate::ui::theme::ProjectTone,
    size_px: f32,
) -> impl IntoElement {
    let theme = store.theme;
    let label = if is_done {
        format!("Reopen {task_title}")
    } else {
        format!("Mark {task_title} done")
    };
    let tick_size = (size_px * 0.46).clamp(12.0, 16.0);

    button()
        .accessibility_label(label)
        .selected(is_done)
        .cursor(Cursor::Pointer)
        .on_press(move || store.toggle_task_done(&task_id))
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .border(px(if is_done { 1.0 } else { 1.75 }))
        .border_color(move || {
            let p = theme.get().palette();
            if is_done {
                p.green_fill
            } else {
                tone.deep_for(&p).opacity(0.45)
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            if is_done {
                p.green_fill
            } else {
                p.panel.opacity(0.35)
            }
        })
        .hover(move |s| {
            s.border_color(move || theme.get().palette().green_fill)
                .bg(move || {
                    let p = theme.get().palette();
                    if is_done {
                        p.green_fill.opacity(0.88)
                    } else {
                        p.green_soft
                    }
                })
        })
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(tickmark_glyph(
            move || store.tickmark_style.get(),
            tick_size,
            move || {
                let p = theme.get().palette();
                if is_done {
                    p.on_green
                } else {
                    tone.deep_for(&p).opacity(0.38)
                }
            },
        ))
}

/// Compact `+` button to retroactively log time spent on any task or schedule block.
fn log_time_icon_button(
    store: AppStore,
    task_id: String,
    task_title: String,
    tone: Option<crate::ui::theme::ProjectTone>,
    size_px: f32,
) -> impl IntoElement {
    let theme = store.theme;
    button()
        .accessibility_label(format!("Log time spent for {task_title}"))
        .cursor(Cursor::Pointer)
        .on_press(move || {
            store.open_dialog(DialogKind::LogTaskTime {
                task_id: task_id.clone(),
            });
        })
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            match tone {
                Some(t) => t.deep_for(&p).opacity(0.20),
                None => p.line,
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            match tone {
                Some(_) => p.panel.opacity(0.38),
                None => p.panel.opacity(0.0),
            }
        })
        .hover(move |s| {
            s.bg(move || {
                let p = theme.get().palette();
                match tone {
                    Some(t) => t.deep_for(&p).opacity(0.14),
                    None => p.well,
                }
            })
        })
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon(IconKind::Plus, 13.0, move || {
            let p = theme.get().palette();
            match tone {
                Some(t) => t.deep_for(&p),
                None => p.muted,
            }
        }))
}

/// Wraps any schedule card or task row in a native right-click [`nsh_ui::context_menu`].
fn wrap_with_task_context_menu(
    store: AppStore,
    task: TaskItem,
    trigger_el: impl IntoElement,
) -> impl IntoElement {
    let theme = store.theme;
    let is_done = task.done;
    let mode = task.tracking_mode;
    let title = task.title.clone();
    let tid_done = task.id.clone();
    let tid_log = task.id.clone();
    let tid_focus = task.id.clone();
    let tid_track = task.id.clone();
    let tid_m1 = task.id.clone();
    let tid_m2 = task.id.clone();
    let tid_m3 = task.id.clone();
    let tid_del = task.id.clone();
    let edit_task = task;

    context_menu()
        .trigger(trigger_el)
        .content_class("w-60")
        .child(dropdown_menu_label().child(title))
        .child(
            dropdown_menu_item()
                .on_select(move || store.toggle_task_done(&tid_done))
                .child(icon(
                    if is_done {
                        IconKind::RotateCcw
                    } else {
                        IconKind::Check
                    },
                    14.0,
                    move || {
                        let p = theme.get().palette();
                        if is_done { p.muted } else { p.green_fill }
                    },
                ))
                .child(if is_done {
                    "Mark as not done"
                } else {
                    "Mark as done (no time)"
                }),
        )
        .child(
            dropdown_menu_item()
                .on_select(move || {
                    store.open_dialog(DialogKind::LogTaskTime {
                        task_id: tid_log.clone(),
                    });
                })
                .child(icon(IconKind::Plus, 14.0, move || {
                    theme.get().palette().accent
                }))
                .child("Log time spent..."),
        )
        .child(
            dropdown_menu_item()
                .on_select(move || store.start_focus_for_task(&tid_focus))
                .child(icon(IconKind::Play, 14.0, move || {
                    theme.get().palette().accent
                }))
                .child("Start live timer"),
        )
        .child(
            dropdown_menu_item()
                .on_select(move || {
                    store.open_dialog(DialogKind::TrackTime {
                        preselect_task_id: Some(tid_track.clone()),
                    });
                })
                .child(icon(IconKind::Timer, 14.0, move || {
                    theme.get().palette().muted
                }))
                .child("Track in Time log..."),
        )
        .child(dropdown_menu_separator())
        .child(dropdown_menu_label().child("Card button style"))
        .child(
            dropdown_menu_checkbox_item()
                .checked(mode == TaskTrackingMode::CheckOnly)
                .on_change(move |_: &bool| {
                    store.set_task_tracking_mode(&tid_m1, TaskTrackingMode::CheckOnly);
                })
                .child("Tick mark only"),
        )
        .child(
            dropdown_menu_checkbox_item()
                .checked(mode == TaskTrackingMode::TrackTime)
                .on_change(move |_: &bool| {
                    store.set_task_tracking_mode(&tid_m2, TaskTrackingMode::TrackTime);
                })
                .child("Track time (live timer)"),
        )
        .child(
            dropdown_menu_checkbox_item()
                .checked(mode == TaskTrackingMode::Both)
                .on_change(move |_: &bool| {
                    store.set_task_tracking_mode(&tid_m3, TaskTrackingMode::Both);
                })
                .child("Both (Tick + Timer)"),
        )
        .child(dropdown_menu_separator())
        .child(
            dropdown_menu_item()
                .on_select(move || {
                    store.open_dialog(DialogKind::Task {
                        task_id: Some(edit_task.id.clone()),
                        day: edit_task.day.clone(),
                        start_min: edit_task.start_min,
                        len_min: edit_task.len_min,
                        schedule_mode: false,
                    });
                })
                .child(icon(IconKind::Pencil, 14.0, move || {
                    theme.get().palette().muted
                }))
                .child("Edit"),
        )
        .child(
            dropdown_menu_item()
                .variant(MenuItemVariant::Destructive)
                .on_select(move || store.delete_task(&tid_del))
                .child(icon(IconKind::Trash2, 14.0, move || {
                    theme.get().palette().danger
                }))
                .child("Delete"),
        )
}

/// Shared circular play-focus button used in Today timeline blocks, Pending Tasks, and Tasks rows.
pub(crate) fn play_focus_button(
    store: AppStore,
    task_id: String,
    task_title: String,
    tone: Option<crate::ui::theme::ProjectTone>,
    size_px: f32,
) -> impl IntoElement {
    let theme = store.theme;
    let label = if store
        .focus
        .with_untracked(|f| f.task_id == task_id && f.is_used())
    {
        format!("Open focus session for {task_title}")
    } else {
        format!("Start {task_title}")
    };
    let live_id = task_id.clone();
    let is_live = move || store.focus.with(|f| f.task_id == live_id && f.is_used());
    let press_id = task_id;

    button()
        .accessibility_label(label)
        .cursor(Cursor::Pointer)
        .on_press(move || store.start_focus_for_task(&press_id))
        .w(px(size_px))
        .h(px(size_px))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::PILL))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            match tone {
                Some(t) => t.deep_for(&p).opacity(0.24),
                None => p.line,
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            match tone {
                Some(_) => p.panel.opacity(0.55),
                None => p.panel.opacity(0.0),
            }
        })
        .hover(move |s| {
            s.bg(move || {
                let p = theme.get().palette();
                match tone {
                    Some(t) => t.deep_for(&p).opacity(0.14),
                    None => p.well,
                }
            })
        })
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(dynamic(move || {
            let color_fn = move || {
                let p = theme.get().palette();
                match tone {
                    Some(t) => t.deep_for(&p),
                    None => p.muted,
                }
            };
            if is_live() {
                icon(IconKind::AudioLines, 15.0, color_fn).into_element()
            } else {
                play_icon_filled(13.0, color_fn).into_element()
            }
        }))
}

/// Shared v3 task row used by both Today's Pending Tasks panel and the full Tasks screen.
pub(crate) fn task_row(
    store: AppStore,
    task: TaskItem,
    show_date_and_schedule: bool,
    is_first: bool,
) -> impl IntoElement {
    let theme = store.theme;
    let proj = store.project_by_id(&task.project_id);
    let tone = proj.tone;
    let is_done = task.done;
    let h24 = store.settings.with(|s| s.h24);
    let today = store.today.get();

    let check_id = task.id.clone();
    let check_label = if is_done {
        format!("Reopen {}", task.title)
    } else {
        format!("Complete {}", task.title)
    };

    let edit_task = task.clone();
    let sched_task = task.clone();
    let menu_task = task.clone();
    let play_id = task.id.clone();
    let play_title = task.title.clone();
    let log_id = task.id.clone();
    let log_title = task.title.clone();
    let tracking_mode = task.tracking_mode;
    let logged_mins = store.logged_minutes_for_task(&task.id);
    let dur_str = format_duration_min(u32::from(task.len_min));

    let mut title_el = text(task.title.clone())
        .text_size(px(14.0))
        .font_weight(FontWeight::MEDIUM)
        .truncate()
        .text_color(move || {
            let p = theme.get().palette();
            if is_done { p.muted } else { p.ink }
        });
    if is_done {
        title_el = title_el.line_through();
    }

    let priority = task.priority;
    let recurrence = task.recurrence;
    let sub_total = task.subtasks.len();
    let sub_done = task.subtasks.iter().filter(|s| s.done).count();
    let due_str = task.due_date.as_deref().map(format_short_date);

    let mut meta_parts = vec![proj.title.clone()];
    if show_date_and_schedule {
        let day_part = if task.day == today {
            "Today".to_owned()
        } else {
            format_short_date(&task.day)
        };
        match task.start_min {
            Some(sm) => {
                meta_parts.push(format!("{day_part}, {}", format_time_of_day(Some(sm), h24)))
            }
            None => meta_parts.push(day_part),
        }
    }
    if sub_total > 0 {
        meta_parts.push(format!("{sub_done}/{sub_total} subtasks"));
    }
    if let Some(due_label) = due_str {
        meta_parts.push(format!("Due {due_label}"));
    }
    if recurrence != TaskRecurrence::None {
        meta_parts.push(recurrence.summary_label().to_owned());
    }
    let meta_line = meta_parts.join(" | ");

    let mut row = view()
        .w_full()
        .min_h(px(58.0))
        .py(px(11.0))
        .flex_row()
        .items_center()
        .gap(px(12.0));

    if !is_first {
        row = row
            .border_t_1()
            .border_color(move || theme.get().palette().line);
    }

    row = row
        .child(checkbox_circle(
            theme,
            store.tickmark_style,
            Some(tone),
            move || is_done,
            move || store.settings.with(|s| s.task_circle_solid_open),
            move || store.settings.with(|s| s.task_circle_solid_done),
            check_label,
            move || store.toggle_task_done(&check_id),
        ))
        .child(
            button()
                .accessibility_label(format!("Edit {}", edit_task.title))
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.open_dialog(DialogKind::Task {
                        task_id: Some(edit_task.id.clone()),
                        day: edit_task.day.clone(),
                        start_min: edit_task.start_min,
                        len_min: edit_task.len_min,
                        schedule_mode: false,
                    });
                })
                .flex_1()
                .min_w(px(0.0))
                .items_start()
                .gap(px(4.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .min_w(px(0.0))
                        .child(view().min_w(px(0.0)).flex_shrink(1.0).child(title_el))
                        .child(priority.badge_label().map(|lbl| {
                            let variant = match priority {
                                TaskPriority::High => BadgeVariant::Destructive,
                                TaskPriority::Medium => BadgeVariant::Warning,
                                _ => BadgeVariant::Secondary,
                            };
                            badge().variant(variant).child(lbl)
                        }))
                        .child(
                            (recurrence != TaskRecurrence::None)
                                .then(|| badge().variant(BadgeVariant::Info).child("RRULE")),
                        )
                        .child((logged_mins > 0).then(|| {
                            view()
                                .flex_shrink(0.0)
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(radius::PILL))
                                .bg(move || theme.get().palette().green_soft)
                                .child(
                                    text(format!("Logged {}", format_duration_min(logged_mins)))
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().green_fill),
                                )
                        })),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(project_icon(&proj.icon, tone, 13.0))
                        .child(
                            text(meta_line)
                                .text_size(px(12.0))
                                .font_weight(FontWeight::NORMAL)
                                .tabular_nums()
                                .truncate()
                                .text_color(move || theme.get().palette().muted),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .flex_shrink(0.0)
                .child(log_time_icon_button(store, log_id, log_title, None, 26.0))
                .child(
                    text(dur_str)
                        .text_size(px(12.0))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().muted),
                )
                .child(if is_done || tracking_mode == TaskTrackingMode::CheckOnly {
                    None
                } else {
                    Some(play_focus_button(store, play_id, play_title, None, 28.0))
                }),
        );

    if show_date_and_schedule {
        row = row.child(icon_button(
            theme,
            IconKind::CalendarPlus,
            16.0,
            "Schedule task",
            false,
            move || {
                let start = sched_task
                    .start_min
                    .unwrap_or_else(|| store.next_free_slot(&sched_task.day, sched_task.len_min));
                store.open_dialog(DialogKind::Task {
                    task_id: Some(sched_task.id.clone()),
                    day: sched_task.day.clone(),
                    start_min: Some(start),
                    len_min: sched_task.len_min,
                    schedule_mode: true,
                });
            },
        ));
    }

    view()
        .w_full()
        .child(wrap_with_task_context_menu(store, menu_task, row))
}
