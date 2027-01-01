//! Habits workspace screen: weekly 7-day check grid with active `TickmarkStyle`
//! buttons, future-day lockouts, clickable habit rename/delete dialog triggers,
//! and live consecutive-day streak counts.

use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{
    AppStore, DialogKind, HabitBoxStyle, add_days_iso, day_of_month, format_long_date_with_year,
    format_short_date, monday_of_iso, week_days_iso, weekday_short,
};
use crate::ui::{
    controls::{empty_state, icon_button, page_header, panel_card, primary_button, subtle_button},
    icons::{IconKind, tickmark_glyph},
    theme::radius,
};

/// Renders the v3 Habits workspace screen.
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let range_sub = text(move || {
        let mon = monday_of_iso(&store.selected_day.get());
        let dates = week_days_iso(&mon);
        let end = dates.last().map_or(mon.as_str(), String::as_str);
        format!("{} - {}", format_short_date(&mon), format_short_date(end))
    })
    .text_size(px(13.0))
    .text_color(move || theme.get().palette().muted)
    .into_element();

    let new_habit_btn = primary_button(theme, Some(IconKind::Plus), "New habit", move || {
        store.open_dialog(DialogKind::Habit { habit_id: None });
    });

    view()
        .w_full()
        .child(page_header(theme, "Habits", Some(range_sub), new_habit_btn))
        // Tools row: Today + Previous/Next week stepper
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .mb(px(18.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(subtle_button(theme, None, "Today", true, move || {
                            store.selected_day.set(store.today.get_untracked());
                        }))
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
                        )),
                ),
        )
        // 7-day habit tracker grid panel
        .child(
            panel_card(theme)
                .w_full()
                .px(px(21.0))
                .py(px(12.0))
                .child(dynamic(move || {
                    let selected = store.selected_day.get();
                    let today = store.today.get();
                    let mon = monday_of_iso(&selected);
                    let dates = week_days_iso(&mon);
                    let habits = store.habits.get();

                    // Header row
                    let mut header = view()
                        .w_full()
                        .min_h(px(54.0))
                        .flex_row()
                        .items_center()
                        .border_b_1()
                        .border_color(move || theme.get().palette().line)
                        .child(
                            view().flex_1().min_w(px(160.0)).child(
                                text("Habit")
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().muted),
                            ),
                        );

                    for d in &dates {
                        let is_today = d == &today;
                        let wd = weekday_short(d);
                        let dom = day_of_month(d).to_string();
                        header = header.child(
                            view()
                                .w(px(62.0))
                                .flex_shrink(0.0)
                                .items_center()
                                .justify_center()
                                .gap(px(2.0))
                                .child(
                                    text(wd)
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_today { p.accent } else { p.muted }
                                        }),
                                )
                                .child(
                                    text(dom)
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .tabular_nums()
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_today { p.accent } else { p.muted }
                                        }),
                                ),
                        );
                    }

                    header = header.child(
                        view()
                            .w(px(68.0))
                            .flex_shrink(0.0)
                            .items_center()
                            .justify_center()
                            .child(
                                text("Streak")
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().muted),
                            ),
                    );

                    let mut grid = view().w_full().child(header);

                    if habits.is_empty() {
                        return grid
                            .child(empty_state(
                                theme,
                                store.tickmark_style,
                                "No habits yet",
                                "Add a daily habit to track your consistency.",
                            ))
                            .into_element();
                    }

                    let h24 = store.settings.with(|s| s.h24);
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
                    let box_radius = box_shape.radius_for(39.0);
                    let tick_px = f32::from(tick_raw).clamp(12.0, 34.0);
                    let total_habits = habits.len();
                    for (row_idx, habit) in habits.into_iter().enumerate() {
                        let is_last = row_idx + 1 == total_habits;
                        let streak_str = format!("{}d", habit.streak(&today));
                        let consistency_str = format!("{}%", habit.consistency_pct(&today, 14));
                        let edit_id = habit.id.clone();
                        let edit_title = habit.title.clone();
                        let tone = habit.tone;
                        let meta_line = habit.meta_summary(h24);
                        let target_opt = habit.counter_target();

                        let mut title_col = view().gap(px(2.0)).child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .w(px(10.0))
                                        .h(px(10.0))
                                        .flex_shrink(0.0)
                                        .rounded(px(radius::PILL))
                                        .bg(move || tone.habit_fill(theme.get().is_dark())),
                                )
                                .child(
                                    text(habit.title.clone())
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                ),
                        );
                        if let Some(meta) = meta_line {
                            title_col = title_col.child(
                                text(meta)
                                    .pl(px(18.0))
                                    .text_size(px(11.5))
                                    .text_color(move || theme.get().palette().muted),
                            );
                        }

                        let mut line = view()
                            .w_full()
                            .min_h(px(72.0))
                            .flex_row()
                            .items_center()
                            .child(
                                view().flex_1().min_w(px(160.0)).pr(px(12.0)).child(
                                    button()
                                        .accessibility_label(format!("Edit habit {edit_title}"))
                                        .cursor(Cursor::Pointer)
                                        .on_press(move || {
                                            store.open_dialog(DialogKind::Habit {
                                                habit_id: Some(edit_id.clone()),
                                            });
                                        })
                                        .py(px(6.0))
                                        .px(px(4.0))
                                        .rounded(px(radius::CHIP))
                                        .hover(move |s| s.bg(move || theme.get().palette().well))
                                        .child(title_col),
                                ),
                            );

                        if !is_last {
                            line = line
                                .border_b_1()
                                .border_color(move || theme.get().palette().line);
                        }

                        for d in &dates {
                            let checked = habit.is_checked(d);
                            let count = habit.count_on(d);
                            let in_range = habit.is_day_in_range(d);
                            let is_locked = d.as_str() > today.as_str() || !in_range;
                            let hid = habit.id.clone();
                            let day_click = d.clone();
                            let a11y = format!("{} {}", habit.title, format_long_date_with_year(d));
                            let partial = target_opt.is_some() && count > 0 && !checked;

                            let mut cell_btn = button()
                                .accessibility_label(a11y)
                                .selected(checked)
                                .disabled(is_locked)
                                .cursor(if is_locked {
                                    Cursor::Default
                                } else {
                                    Cursor::Pointer
                                })
                                .on_press(move || {
                                    if !is_locked {
                                        store.toggle_habit_check(&hid, &day_click);
                                    }
                                })
                                .w(px(39.0))
                                .h(px(39.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(box_radius))
                                .border(px(2.0))
                                .border_color(move || {
                                    let p = theme.get().palette();
                                    if checked || partial {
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
                                            HabitBoxStyle::CleanOutline
                                            | HabitBoxStyle::ThemeFill => p.box_border,
                                        }
                                    }
                                })
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if checked {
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
                                })
                                .hover(move |s| {
                                    if is_locked {
                                        s
                                    } else {
                                        s.border_color(move || tone.habit_fill(theme.get().is_dark()))
                                    }
                                })
                                .focus_visible(move |s| {
                                    s.outline(px(2.0))
                                        .outline_color(move || theme.get().palette().accent)
                                });

                            if is_locked {
                                cell_btn = cell_btn.opacity(0.36);
                            }

                            if let Some(target) = target_opt {
                                if count > 0 {
                                    let label_txt = format!("{count}/{target}");
                                    let txt_sz = if label_txt.len() >= 5 { 10.0 } else { 11.5 };
                                    cell_btn = cell_btn.child(
                                        text(label_txt)
                                            .text_size(px(txt_sz))
                                            .font_weight(FontWeight::BOLD)
                                            .tabular_nums()
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if checked && solid_done {
                                                    tone.habit_on_fill(p.is_dark)
                                                } else {
                                                    tone.deep_for(&p)
                                                }
                                            }),
                                    );
                                }
                            } else if checked {
                                cell_btn = cell_btn.child(tickmark_glyph(
                                    move || store.tickmark_style.get(),
                                    tick_px,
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

                            line = line.child(
                                view()
                                    .w(px(62.0))
                                    .flex_shrink(0.0)
                                    .items_center()
                                    .justify_center()
                                    .child(cell_btn),
                            );
                        }

                        line = line.child(
                            view()
                                .w(px(68.0))
                                .flex_shrink(0.0)
                                .items_center()
                                .justify_center()
                                .gap(px(2.0))
                                .child(
                                    text(streak_str)
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::BOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(consistency_str)
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .tabular_nums()
                                        .text_color(move || tone.deep_for(&theme.get().palette())),
                                ),
                        );

                        grid = grid.child(line);
                    }

                    grid.into_element()
                })),
        )
}
