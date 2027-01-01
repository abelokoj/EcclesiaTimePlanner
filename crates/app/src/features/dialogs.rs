//! Modal dialog renderer for every [`DialogKind`] in [`AppStore`].
//!
//! Covers Task CRUD (with live overlap/midnight preview and quick actions),
//! Project, Habit, Track Time (with concurrent start sync), Time Entry,
//! Countdown Timer, full 6-type Reminder with multi-notification rules,
//! Focus/Goal duration pickers, Focus Task picker, Go To Date, Ambient Sound,
//! Search Command Palette, Confirmation prompts, Ringing Alerts, and
//! Argon2id encrypted `.ecclesia` Export/Import dialogs.

use std::collections::BTreeSet;

use nsh_base::{
    ColorChannel, ColorFormat, ColorPickerEvent, ColorSpace, PopoverEvent, SelectEntry, SelectItem,
    button, color_area, color_picker, color_slider, input, popover, select, tooltip,
};
use nsh_core::{Color, file_dialog::FileFilter, prelude::*};

use crate::features::command_palette;
use crate::persistence::{export_encrypted_copy, import_encrypted_copy};
use crate::state::{
    AppStore, ConfirmAction, DialogKind, FocusBrainwave, FocusSound, HabitDraft, HabitKind,
    NoticeRule, NoticeUnit, ReminderItem, ReminderType, RepeatRule, SubtaskItem, TaskPriority,
    TaskRecurrence, TaskTrackingMode, add_days_iso, day_diff_iso, day_of_month, format_date_clock,
    format_duration_min, format_hm, format_long_date, format_month_year, format_short_date,
    format_time_of_day, local_hm_at, monday_of_iso, month_days, month_name, notification_defaults,
    parse_hm, parse_iso_date, reminder_alert_instant_ms, reminder_next_day,
    resolve_custom_notice_date, time_to_reminder, today_iso_at,
};
use crate::ui::{
    controls::{
        count_pill, icon_button, inline_unit_input, numeric_input, primary_button,
        segmented_control, subtle_button, text_input, ui_progress, ui_spinner,
    },
    icons::{
        IconKind, PROJECT_ICON_CATEGORIES, PROJECT_ICON_CHOICES, TickmarkStyle, icon,
        play_icon_filled, project_icon, project_icon_choice, project_icon_tinted, tickmark_glyph,
    },
    theme::{ProjectTone, ThemeId, format_hex_color, parse_hex_color, radius},
};
use crate::updater::{AppUpdateStatus, CURRENT_VERSION, RELEASES_PAGE_URL, format_bytes};

fn dialog_shell(
    store: AppStore,
    title: impl Into<SharedString>,
    body: impl IntoElement,
) -> impl IntoElement {
    let theme = store.theme;
    let title: SharedString = title.into();
    view()
        .w_full()
        .child(
            view()
                .w_full()
                .px(px(22.0))
                .pt(px(19.0))
                .pb(px(14.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    text(title)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(20.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(icon_button(
                    theme,
                    IconKind::X,
                    17.0,
                    "Close",
                    false,
                    move || store.close_dialog(),
                )),
        )
        .child(
            view()
                .w_full()
                .px(px(22.0))
                .pb(px(22.0))
                .gap(px(14.0))
                .child(body),
        )
}

fn field_group(
    theme: Signal<ThemeId>,
    label: impl Into<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    let label: SharedString = label.into();
    view()
        .w_full()
        .gap(px(5.0))
        .child(
            text(label)
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().text),
        )
        .child(control)
}

fn error_banner(theme: Signal<ThemeId>, err: Signal<String>) -> impl IntoElement {
    when(
        move || !err.with(String::is_empty),
        move || {
            text(move || err.get())
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().danger)
        },
    )
}

fn action_footer(
    store: AppStore,
    left: Option<AnyElement>,
    ok_label: &'static str,
    on_ok: impl Fn() + 'static,
) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w_full()
        .pt(px(13.0))
        .mt(px(4.0))
        .border_t_1()
        .border_color(move || theme.get().palette().line)
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(left)
        .child(view().flex_1())
        .child(subtle_button(theme, None, "Cancel", false, move || {
            store.close_dialog();
        }))
        .child(primary_button(theme, None, ok_label, on_ok))
}

fn danger_delete_button(
    theme: Signal<ThemeId>,
    label: &'static str,
    on_press: impl Fn() + 'static,
) -> AnyElement {
    button()
        .accessibility_label(label)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .w(px(36.0))
        .h(px(36.0))
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .hover(move |s| s.bg(move || theme.get().palette().danger.opacity(0.14)))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().danger)
        })
        .child(icon(IconKind::Trash2, 16.0, move || {
            theme.get().palette().danger
        }))
        .into_element()
}

fn project_picker_chips(store: AppStore, selected: Signal<String>) -> impl IntoElement {
    let theme = store.theme;
    let projects = store.projects.get_untracked();
    let mut row = view().w_full().flex_row().flex_wrap().gap(px(6.0));
    for proj in projects {
        let pid_check = proj.id.clone();
        let pid_set = proj.id.clone();
        let is_sel = move || selected.get() == pid_check;
        let is_sel_border = is_sel.clone();
        let is_sel_bg = is_sel.clone();
        let is_sel_text = is_sel.clone();
        row = row.child(
            button()
                .accessibility_label(format!("Project {}", proj.title))
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || selected.set(pid_set.clone()))
                .px(px(10.0))
                .py(px(6.0))
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel_border() {
                        proj.tone.tone()
                    } else {
                        p.line
                    }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel_bg() {
                        proj.tone.wash_for(&p)
                    } else {
                        p.base
                    }
                })
                .child(project_icon(&proj.icon, proj.tone, 14.0))
                .child(
                    text(proj.title)
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel_text() {
                                proj.tone.deep_for(&p)
                            } else {
                                p.text
                            }
                        }),
                ),
        );
    }
    row
}

fn masked_input(
    theme: Signal<ThemeId>,
    placeholder: &'static str,
    value: Signal<String>,
) -> impl IntoElement {
    input()
        .value(move || value.get())
        .on_change(move |raw: &str| value.set(raw.to_owned()))
        .masked(true)
        .placeholder(placeholder)
        .placeholder_color(move || theme.get().palette().muted)
        .caret_color(move || theme.get().palette().accent)
        .min_h(px(40.0))
        .px(px(13.0))
        .py(px(9.0))
        .text_size(px(14.0))
        .text_color(move || theme.get().palette().ink)
        .bg(move || theme.get().palette().base)
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .focus(move |s| s.border_color(move || theme.get().palette().accent))
}

fn shift_month_anchor(iso: &str, delta_months: i32) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    let total = d.year * 12 + (i32::from(d.month) - 1) + delta_months;
    let y = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u8;
    format!("{y:04}-{m:02}-01")
}

fn format_12h_input(min: u16) -> String {
    let wrapped = min % 1440;
    let h24 = wrapped / 60;
    let m = wrapped % 60;
    let h12 = match h24 % 12 {
        0 => 12,
        v => v,
    };
    let suffix = if wrapped < 720 { "AM" } else { "PM" };
    format!("{h12}:{m:02} {suffix}")
}

fn apply_meridiem(time_sig: Signal<String>, want_pm: bool) -> u16 {
    let next_min = match parse_hm(&time_sig.get_untracked()) {
        Some(cur) => {
            let h12 = (cur / 60) % 12;
            let m = cur % 60;
            let h24 = if want_pm { h12 + 12 } else { h12 };
            h24 * 60 + m
        }
        None => {
            if want_pm {
                13 * 60
            } else {
                9 * 60
            }
        }
    };
    time_sig.set(format_12h_input(next_min));
    next_min
}

fn picker_toggle_button(
    theme: Signal<ThemeId>,
    kind: IconKind,
    label: &'static str,
    open_sig: Signal<bool>,
    other_open: Option<Signal<bool>>,
) -> impl IntoElement {
    button()
        .accessibility_label(label)
        .selected(move || open_sig.get())
        .cursor(Cursor::Pointer)
        .on_press(move || {
            let next = !open_sig.get_untracked();
            open_sig.set(next);
            if next && let Some(other) = other_open {
                other.set(false);
            }
        })
        .w(px(38.0))
        .h(px(40.0))
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .rounded(px(radius::CONTROL))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if open_sig.get() { p.accent } else { p.line }
        })
        .bg(move || {
            let p = theme.get().palette();
            if open_sig.get() { p.tint } else { p.base }
        })
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(icon(kind, 16.0, move || {
            let p = theme.get().palette();
            if open_sig.get() { p.accent } else { p.muted }
        }))
}

fn date_input_with_toggle(
    theme: Signal<ThemeId>,
    date_sig: Signal<String>,
    open_sig: Signal<bool>,
    other_open: Option<Signal<bool>>,
    on_submit: impl Fn(&str) + 'static,
) -> impl IntoElement {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(view().flex_1().min_w(px(0.0)).child(text_input(
            theme,
            "YYYY-MM-DD",
            date_sig,
            on_submit,
        )))
        .child(picker_toggle_button(
            theme,
            IconKind::CalendarDays,
            "Open date picker",
            open_sig,
            other_open,
        ))
}

fn date_picker_panel(
    theme: Signal<ThemeId>,
    date_sig: Signal<String>,
    today_iso: String,
    open_sig: Signal<bool>,
) -> impl IntoElement {
    let anchor_seed = parse_iso_date(&date_sig.get_untracked())
        .map(|d| format!("{:04}-{:02}-01", d.year, d.month))
        .unwrap_or_else(|| {
            parse_iso_date(&today_iso).map_or_else(
                || today_iso.clone(),
                |d| format!("{:04}-{:02}-01", d.year, d.month),
            )
        });
    let view_month_sig = signal(anchor_seed);

    when(
        move || open_sig.get(),
        move || {
            let today_btn_iso = today_iso.clone();
            let today_grid_iso = today_iso.clone();

            let header = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(icon_button(
                    theme,
                    IconKind::ChevronLeft,
                    15.0,
                    "Previous month",
                    false,
                    move || {
                        let cur = view_month_sig.get_untracked();
                        view_month_sig.set(shift_month_anchor(&cur, -1));
                    },
                ))
                .child(
                    view().flex_1().items_center().child(
                        text(move || format_month_year(&view_month_sig.get()))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                    ),
                )
                .child(
                    button()
                        .accessibility_label("Pick today")
                        .cursor(Cursor::Pointer)
                        .on_press(move || {
                            date_sig.set(today_btn_iso.clone());
                            if let Some(d) = parse_iso_date(&today_btn_iso) {
                                view_month_sig.set(format!("{:04}-{:02}-01", d.year, d.month));
                            }
                            open_sig.set(false);
                        })
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(radius::CHIP))
                        .bg(move || theme.get().palette().well)
                        .hover(move |s| s.bg(move || theme.get().palette().tint))
                        .child(
                            text("Today")
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().accent),
                        ),
                )
                .child(icon_button(
                    theme,
                    IconKind::ChevronRight,
                    15.0,
                    "Next month",
                    false,
                    move || {
                        let cur = view_month_sig.get_untracked();
                        view_month_sig.set(shift_month_anchor(&cur, 1));
                    },
                ));

            let mut dow_row = view().w_full().flex_row().gap(px(2.0));
            for wd in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
                dow_row = dow_row.child(
                    view().flex_1().items_center().py(px(2.0)).child(
                        text(wd)
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().muted),
                    ),
                );
            }

            let grid = dynamic(move || {
                let anchor = view_month_sig.get();
                let anchor_month = parse_iso_date(&anchor).map(|d| (d.year, d.month));
                let grid_start = monday_of_iso(&anchor);
                let selected_day = date_sig.get();
                let today_cell = today_grid_iso.clone();

                let mut weeks = view().w_full().gap(px(2.0));
                for wk in 0..6_i64 {
                    let mut row = view().w_full().flex_row().gap(px(2.0));
                    for col in 0..7_i64 {
                        let cell_iso = add_days_iso(&grid_start, wk * 7 + col);
                        let in_month =
                            parse_iso_date(&cell_iso).map(|d| (d.year, d.month)) == anchor_month;
                        let is_selected = cell_iso == selected_day;
                        let is_today = cell_iso == today_cell;
                        let day_label = day_of_month(&cell_iso).to_string();
                        let aria_label = format!("Pick date {cell_iso}");
                        let pick_iso = cell_iso.clone();

                        row = row.child(
                            button()
                                .accessibility_label(aria_label)
                                .selected(move || is_selected)
                                .cursor(Cursor::Pointer)
                                .on_press(move || {
                                    date_sig.set(pick_iso.clone());
                                    if let Some(d) = parse_iso_date(&pick_iso) {
                                        view_month_sig
                                            .set(format!("{:04}-{:02}-01", d.year, d.month));
                                    }
                                    open_sig.set(false);
                                })
                                .flex_1()
                                .h(px(30.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(move || {
                                    let p = theme.get().palette();
                                    if is_selected {
                                        p.accent
                                    } else if is_today {
                                        p.accent.opacity(0.6)
                                    } else {
                                        p.panel.opacity(0.0)
                                    }
                                })
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if is_selected {
                                        p.accent
                                    } else if is_today {
                                        p.tint
                                    } else {
                                        p.panel.opacity(0.0)
                                    }
                                })
                                .hover(move |s| {
                                    s.bg(move || {
                                        let p = theme.get().palette();
                                        if is_selected { p.accent } else { p.well }
                                    })
                                })
                                .child(
                                    text(day_label)
                                        .text_size(px(12.0))
                                        .font_weight(if is_selected || is_today {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(move || {
                                            let p = theme.get().palette();
                                            if is_selected {
                                                p.on
                                            } else if is_today {
                                                p.accent
                                            } else if in_month {
                                                p.ink
                                            } else {
                                                p.muted.opacity(0.45)
                                            }
                                        }),
                                ),
                        );
                    }
                    weeks = weeks.child(row);
                }
                weeks
            });

            view()
                .w_full()
                .p(px(10.0))
                .gap(px(6.0))
                .rounded(px(radius::CONTROL))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().panel)
                .child(header)
                .child(dow_row)
                .child(grid)
        },
    )
}

fn am_pm_toggle_with_hook(
    theme: Signal<ThemeId>,
    time_sig: Signal<String>,
    compact: bool,
    on_pick: impl Fn(u16) + Copy + 'static,
) -> impl IntoElement {
    let height = if compact { 34.0 } else { 40.0 };
    let font_sz = if compact { 11.0 } else { 12.0 };
    let btn_w = if compact { 31.0 } else { 36.0 };

    let is_am = move || parse_hm(&time_sig.get()).is_some_and(|m| m < 720);
    let is_pm = move || parse_hm(&time_sig.get()).is_some_and(|m| m >= 720);

    view()
        .h(px(height))
        .p(px(2.0))
        .flex_shrink(0.0)
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .rounded(px(if compact { 8.0 } else { radius::CONTROL }))
        .border_1()
        .border_color(move || theme.get().palette().line)
        .bg(move || theme.get().palette().well)
        .child(
            button()
                .accessibility_label("Select AM")
                .selected(is_am)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    let m = apply_meridiem(time_sig, false);
                    on_pick(m);
                })
                .w(px(btn_w))
                .h_full()
                .items_center()
                .justify_center()
                .rounded(px(if compact { 6.0 } else { 7.0 }))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_am() {
                        p.accent
                    } else {
                        p.well.opacity(0.0)
                    }
                })
                .child(
                    text("AM")
                        .text_size(px(font_sz))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_am() { p.on } else { p.muted }
                        }),
                ),
        )
        .child(
            button()
                .accessibility_label("Select PM")
                .selected(is_pm)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    let m = apply_meridiem(time_sig, true);
                    on_pick(m);
                })
                .w(px(btn_w))
                .h_full()
                .items_center()
                .justify_center()
                .rounded(px(if compact { 6.0 } else { 7.0 }))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_pm() {
                        p.accent
                    } else {
                        p.well.opacity(0.0)
                    }
                })
                .child(
                    text("PM")
                        .text_size(px(font_sz))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_pm() { p.on } else { p.muted }
                        }),
                ),
        )
}

fn time_input_with_toggle(
    theme: Signal<ThemeId>,
    placeholder: &'static str,
    time_sig: Signal<String>,
    open_sig: Signal<bool>,
    other_open: Option<Signal<bool>>,
) -> impl IntoElement {
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(view().flex_1().min_w(px(0.0)).child(text_input(
            theme,
            placeholder,
            time_sig,
            |_| {},
        )))
        .child(am_pm_toggle_with_hook(theme, time_sig, false, |_| {}))
        .child(picker_toggle_button(
            theme,
            IconKind::Clock3,
            "Open time picker",
            open_sig,
            other_open,
        ))
}

fn time_picker_panel(
    theme: Signal<ThemeId>,
    time_sig: Signal<String>,
    allow_empty: bool,
    open_sig: Signal<bool>,
) -> impl IntoElement {
    when(
        move || open_sig.get(),
        move || {
            let current_parts = move || -> (u16, u16, bool, bool) {
                match parse_hm(&time_sig.get()) {
                    Some(m) => {
                        let h24 = m / 60;
                        let min = m % 60;
                        let h12 = match h24 % 12 {
                            0 => 12,
                            v => v,
                        };
                        (h12, min, h24 >= 12, true)
                    }
                    None => (9, 0, false, false),
                }
            };

            let set_parts = move |h12: u16, min: u16, is_pm: bool| {
                let h24 = match (h12, is_pm) {
                    (12, false) => 0,
                    (12, true) => 12,
                    (h, false) => h,
                    (h, true) => h + 12,
                };
                time_sig.set(format_12h_input(h24 * 60 + (min % 60)));
            };

            let header = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text(move || {
                        parse_hm(&time_sig.get())
                            .map_or_else(|| "Select time".to_owned(), format_12h_input)
                    })
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            button()
                                .accessibility_label("Minus 1 minute")
                                .cursor(Cursor::Pointer)
                                .on_press(move || {
                                    let cur = parse_hm(&time_sig.get_untracked()).unwrap_or(9 * 60);
                                    let next = (cur + 1439) % 1440;
                                    time_sig.set(format_12h_input(next));
                                })
                                .px(px(7.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(move || theme.get().palette().well)
                                .hover(move |s| s.bg(move || theme.get().palette().tint))
                                .child(
                                    text("-1m")
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().text),
                                ),
                        )
                        .child(
                            button()
                                .accessibility_label("Plus 1 minute")
                                .cursor(Cursor::Pointer)
                                .on_press(move || {
                                    let cur = parse_hm(&time_sig.get_untracked()).unwrap_or(9 * 60);
                                    let next = (cur + 1) % 1440;
                                    time_sig.set(format_12h_input(next));
                                })
                                .px(px(7.0))
                                .py(px(4.0))
                                .rounded(px(6.0))
                                .bg(move || theme.get().palette().well)
                                .hover(move |s| s.bg(move || theme.get().palette().tint))
                                .child(
                                    text("+1m")
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().text),
                                ),
                        ),
                );

            let mut hour_rows = view().w_full().gap(px(4.0));
            for chunk in [[12_u16, 1, 2, 3, 4, 5], [6, 7, 8, 9, 10, 11]] {
                let mut row = view().w_full().flex_row().gap(px(4.0));
                for h in chunk {
                    let is_sel = move || {
                        let (cur_h, _, _, has_val) = current_parts();
                        has_val && cur_h == h
                    };
                    row = row.child(
                        button()
                            .accessibility_label(format!("Hour {h}"))
                            .selected(is_sel)
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                let (_, cur_m, cur_pm, _) = current_parts();
                                set_parts(h, cur_m, cur_pm);
                            })
                            .flex_1()
                            .h(px(28.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(move || {
                                let p = theme.get().palette();
                                if is_sel() { p.accent } else { p.line }
                            })
                            .bg(move || {
                                let p = theme.get().palette();
                                if is_sel() { p.accent } else { p.base }
                            })
                            .hover(move |s| {
                                s.bg(move || {
                                    let p = theme.get().palette();
                                    if is_sel() { p.accent } else { p.well }
                                })
                            })
                            .child(
                                text(h.to_string())
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_sel() { p.on } else { p.text }
                                    }),
                            ),
                    );
                }
                hour_rows = hour_rows.child(row);
            }

            let mut min_rows = view().w_full().gap(px(4.0));
            for chunk in [[0_u16, 5, 10, 15, 20, 25], [30, 35, 40, 45, 50, 55]] {
                let mut row = view().w_full().flex_row().gap(px(4.0));
                for m in chunk {
                    let is_sel = move || {
                        let (_, cur_m, _, has_val) = current_parts();
                        has_val && cur_m == m
                    };
                    row = row.child(
                        button()
                            .accessibility_label(format!("Minute {m:02}"))
                            .selected(is_sel)
                            .cursor(Cursor::Pointer)
                            .on_press(move || {
                                let (cur_h, _, cur_pm, _) = current_parts();
                                set_parts(cur_h, m, cur_pm);
                            })
                            .flex_1()
                            .h(px(28.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(7.0))
                            .border_1()
                            .border_color(move || {
                                let p = theme.get().palette();
                                if is_sel() { p.accent } else { p.line }
                            })
                            .bg(move || {
                                let p = theme.get().palette();
                                if is_sel() { p.accent } else { p.base }
                            })
                            .hover(move |s| {
                                s.bg(move || {
                                    let p = theme.get().palette();
                                    if is_sel() { p.accent } else { p.well }
                                })
                            })
                            .child(
                                text(format!(":{m:02}"))
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        if is_sel() { p.on } else { p.text }
                                    }),
                            ),
                    );
                }
                min_rows = min_rows.child(row);
            }

            let mut footer = view()
                .w_full()
                .pt(px(4.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0));
            if allow_empty {
                footer = footer.child(
                    button()
                        .accessibility_label("Clear start time")
                        .cursor(Cursor::Pointer)
                        .on_press(move || {
                            time_sig.set(String::new());
                            open_sig.set(false);
                        })
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .child(
                            text("Clear")
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().muted),
                        ),
                );
            } else {
                footer = footer.child(view().flex_1());
            }
            footer = footer.child(
                button()
                    .accessibility_label("Close time picker")
                    .cursor(Cursor::Pointer)
                    .on_press(move || open_sig.set(false))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(6.0))
                    .bg(move || theme.get().palette().tint)
                    .child(
                        text("Done")
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().accent),
                    ),
            );

            view()
                .w_full()
                .p(px(10.0))
                .gap(px(8.0))
                .rounded(px(radius::CONTROL))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .bg(move || theme.get().palette().panel)
                .child(header)
                .child(
                    view()
                        .w_full()
                        .gap(px(4.0))
                        .child(
                            text("Hour")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(hour_rows),
                )
                .child(
                    view()
                        .w_full()
                        .gap(px(4.0))
                        .child(
                            text("Minute")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().muted),
                        )
                        .child(min_rows),
                )
                .child(footer)
        },
    )
}

fn tracking_mode_picker(
    theme: Signal<ThemeId>,
    tick_style: Signal<TickmarkStyle>,
    mode_sig: Signal<TaskTrackingMode>,
) -> impl IntoElement {
    let mut row = view().w_full().flex_row().gap(px(8.0));
    for opt in TaskTrackingMode::ALL {
        let is_selected = move || mode_sig.get() == opt;
        let badge_el: AnyElement = match opt {
            TaskTrackingMode::CheckOnly => view()
                .w(px(18.0))
                .h(px(18.0))
                .rounded(px(radius::PILL))
                .items_center()
                .justify_center()
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.green_fill } else { p.well }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected() {
                        p.green_fill
                    } else {
                        p.box_border
                    }
                })
                .child(tickmark_glyph(
                    move || tick_style.get(),
                    10.5,
                    move || {
                        let p = theme.get().palette();
                        if is_selected() { p.on_green } else { p.muted }
                    },
                ))
                .into_element(),
            TaskTrackingMode::TrackTime => view()
                .w(px(18.0))
                .h(px(18.0))
                .rounded(px(radius::PILL))
                .items_center()
                .justify_center()
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.accent } else { p.well }
                })
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected() {
                        p.accent
                    } else {
                        p.box_border
                    }
                })
                .child(play_icon_filled(8.5, move || {
                    let p = theme.get().palette();
                    if is_selected() { p.on } else { p.muted }
                }))
                .into_element(),
            TaskTrackingMode::Both => view()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(radius::PILL))
                        .items_center()
                        .justify_center()
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_selected() { p.green_fill } else { p.well }
                        })
                        .child(tickmark_glyph(
                            move || tick_style.get(),
                            9.0,
                            move || {
                                let p = theme.get().palette();
                                if is_selected() { p.on_green } else { p.muted }
                            },
                        )),
                )
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(radius::PILL))
                        .items_center()
                        .justify_center()
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_selected() { p.accent } else { p.well }
                        })
                        .child(play_icon_filled(7.5, move || {
                            let p = theme.get().palette();
                            if is_selected() { p.on } else { p.muted }
                        })),
                )
                .into_element(),
        };

        row = row.child(
            button()
                .accessibility_label(format!("Action mode: {}", opt.label()))
                .selected(is_selected)
                .on_press(move || mode_sig.set(opt))
                .flex_1()
                .min_w(px(0.0))
                .p(px(9.0))
                .gap(px(4.0))
                .items_start()
                .rounded(px(radius::CONTROL))
                .border_curve(BorderCurve::Continuous)
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.accent } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_selected() { p.tint } else { p.base }
                })
                .hover(move |s| {
                    s.border_color(move || {
                        let p = theme.get().palette();
                        if is_selected() {
                            p.accent
                        } else {
                            p.box_border
                        }
                    })
                })
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(badge_el)
                        .child(
                            text(opt.label())
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    text(opt.description())
                        .text_size(px(11.0))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    view()
        .w_full()
        .gap(px(6.0))
        .child(row)
        .child(
            text("Right-click any card (or click +) anytime to log time spent or mark done without tracking.")
                .text_size(px(11.5))
                .text_color(move || theme.get().palette().muted),
        )
}

fn render_task_dialog(
    store: AppStore,
    task_id: Option<String>,
    init_day: String,
    init_start: Option<u16>,
    init_len: u16,
    schedule_mode: bool,
) -> AnyElement {
    let theme = store.theme;
    let existing = task_id.as_deref().and_then(|id| store.task_by_id(id));
    let is_edit = existing.is_some();

    let resolved_day = existing.as_ref().map_or(init_day, |t| t.day.clone());
    let resolved_len = existing.as_ref().map_or(init_len.max(1), |t| t.len_min);
    let resolved_start = match (&existing, schedule_mode) {
        (Some(t), true) => Some(
            t.start_min
                .unwrap_or_else(|| store.next_free_slot(&t.day, t.len_min)),
        ),
        (Some(t), false) => t.start_min,
        (None, _) => init_start,
    };

    let heading = match (&existing, schedule_mode, resolved_start) {
        (Some(_), true, _) => "Schedule task",
        (Some(_), false, _) => "Edit task",
        (None, _, None) => "New task",
        (None, _, Some(_)) => "New time block",
    };
    let ok_label = if is_edit {
        "Save changes"
    } else if resolved_start.is_none() {
        "Add task"
    } else {
        "Schedule"
    };

    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |t| t.title.clone()),
    );
    let project_sig = signal(existing.as_ref().map_or_else(
        || {
            store
                .project_filter
                .get_untracked()
                .unwrap_or_else(|| "work".to_owned())
        },
        |t| t.project_id.clone(),
    ));
    let h24_init = store.settings.with_untracked(|s| s.h24);
    let day_sig = signal(resolved_day);
    let start_sig =
        signal(resolved_start.map_or_else(String::new, |m| format_time_of_day(Some(m), h24_init)));
    let date_picker_open = signal(false);
    let time_picker_open = signal(false);
    let len_sig = signal(resolved_len.to_string());
    let note_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |t| t.note.clone()),
    );
    let tracking_mode_sig = signal(existing.as_ref().map_or_else(
        || {
            if resolved_start.is_some() {
                TaskTrackingMode::TrackTime
            } else {
                TaskTrackingMode::CheckOnly
            }
        },
        |t| t.tracking_mode,
    ));
    let priority_sig = signal(existing.as_ref().map_or(TaskPriority::None, |t| t.priority));
    let due_sig = signal(
        existing
            .as_ref()
            .and_then(|t| t.due_date.clone())
            .unwrap_or_default(),
    );
    let recurrence_sig = signal(
        existing
            .as_ref()
            .map_or(TaskRecurrence::None, |t| t.recurrence),
    );
    let subtasks_sig = signal(
        existing
            .as_ref()
            .map_or_else(Vec::new, |t| t.subtasks.clone()),
    );
    let new_sub_sig = signal(String::new());
    let next_sub_seq = signal(existing.as_ref().map_or(1_usize, |t| t.subtasks.len() + 1));
    let err_sig = signal(String::new());

    let tid_submit = task_id.clone();
    let submit = move || {
        let trimmed = title_sig.get_untracked().trim().to_owned();
        if trimmed.is_empty() {
            err_sig.set("Enter a name.".to_owned());
            return;
        }
        let d = day_sig.get_untracked().trim().to_owned();
        if parse_iso_date(&d).is_none() {
            err_sig.set("Choose a valid date (YYYY-MM-DD).".to_owned());
            return;
        }
        let due_raw = due_sig.get_untracked().trim().to_owned();
        let parsed_due = if due_raw.is_empty() {
            None
        } else if parse_iso_date(&due_raw).is_some() {
            Some(due_raw)
        } else {
            err_sig.set("Choose a valid due date (YYYY-MM-DD).".to_owned());
            return;
        };
        let Ok(len_val) = len_sig.get_untracked().trim().parse::<u16>() else {
            err_sig.set("Enter minutes between 1 and 1440.".to_owned());
            return;
        };
        if !(1..=1440).contains(&len_val) {
            err_sig.set("Enter minutes between 1 and 1440.".to_owned());
            return;
        }
        let start_raw = start_sig.get_untracked();
        let parsed_start = if start_raw.trim().is_empty() {
            None
        } else {
            let Some(m) = parse_hm(&start_raw) else {
                err_sig.set("Use HH:MM or H:MM AM/PM for start time.".to_owned());
                return;
            };
            if u32::from(m) + u32::from(len_val) > 1440 {
                err_sig.set("End the block by midnight.".to_owned());
                return;
            }
            Some(m)
        };
        store.upsert_task(
            tid_submit.as_deref(),
            trimmed,
            project_sig.get_untracked(),
            d,
            parsed_start,
            len_val,
            note_sig.get_untracked(),
            tracking_mode_sig.get_untracked(),
            priority_sig.get_untracked(),
            subtasks_sig.get_untracked(),
            parsed_due,
            recurrence_sig.get_untracked(),
        );
        store.close_dialog();
    };

    let tid_preview = task_id.clone();
    let preview_text = text(move || {
        let start_raw = start_sig.get();
        if start_raw.trim().is_empty() {
            return "Leave the time blank to keep this in Tasks.".to_owned();
        }
        let Some(start) = parse_hm(&start_raw) else {
            return "Enter start time as HH:MM or H:MM AM/PM (for example 9:30 AM).".to_owned();
        };
        let len = len_sig.get().trim().parse::<u16>().unwrap_or(30).max(1);
        let end = u32::from(start) + u32::from(len);
        if end > 1440 {
            return "Choose a time that ends by midnight.".to_owned();
        }
        let d = day_sig.get();
        let overlap = store.planned_tasks(&d).into_iter().find(|t| {
            tid_preview.as_deref() != Some(t.id.as_str())
                && t.start_min.is_some_and(|ts| {
                    u32::from(start) < u32::from(ts) + u32::from(t.len_min) && end > u32::from(ts)
                })
        });
        if let Some(other) = overlap {
            return format!(
                "Overlaps with {}. Change the time or keep both.",
                other.title
            );
        }
        let h24 = store.settings.with(|s| s.h24);
        format!(
            "Scheduled from {} to {}",
            format_time_of_day(Some(start), h24),
            format_time_of_day(Some((end % 1440) as u16), h24)
        )
    })
    .text_size(px(12.0))
    .text_color(move || theme.get().palette().muted);

    let quick_actions = existing.as_ref().map(|t| {
        let tid_done = t.id.clone();
        let tid_log = t.id.clone();
        let tid_focus = t.id.clone();
        let tid_track = t.id.clone();
        let done = t.done;
        let mut row = view()
            .flex_row()
            .flex_wrap()
            .gap(px(8.0))
            .child(subtle_button(
                theme,
                Some(if done {
                    IconKind::RotateCcw
                } else {
                    IconKind::Check
                }),
                if done { "Reopen" } else { "Complete" },
                true,
                move || {
                    store.toggle_task_done(&tid_done);
                    store.close_dialog();
                },
            ))
            .child(subtle_button(
                theme,
                Some(IconKind::Plus),
                "Log time",
                true,
                move || {
                    store.open_dialog(DialogKind::LogTaskTime {
                        task_id: tid_log.clone(),
                    });
                },
            ));
        if !done {
            row = row
                .child(subtle_button(
                    theme,
                    Some(IconKind::Play),
                    "Start focus",
                    true,
                    move || {
                        store.close_dialog();
                        store.start_focus_for_task(&tid_focus);
                    },
                ))
                .child(subtle_button(
                    theme,
                    Some(IconKind::Timer),
                    "Track time",
                    true,
                    move || {
                        store.open_dialog(DialogKind::TrackTime {
                            preselect_task_id: Some(tid_track.clone()),
                        });
                    },
                ));
        }
        row
    });

    let delete_btn = task_id.clone().map(|tid| {
        danger_delete_button(theme, "Delete task", move || {
            store.delete_task(&tid);
            store.close_dialog();
        })
    });

    let priority_picker = nsh_ui::toggle_group()
        .variant(nsh_ui::ToggleVariant::Outline)
        .size(nsh_ui::Size::Sm)
        .value(move || Some(vec![SharedString::from(priority_sig.get().as_value())]))
        .on_change(move |vals: &Vec<SharedString>| {
            if let Some(first) = vals.first() {
                priority_sig.set(TaskPriority::from_value(first.as_ref()));
            }
        })
        .accessibility_label("Task priority")
        .child(nsh_ui::toggle_group_item().value("none").child("None"))
        .child(nsh_ui::toggle_group_item().value("low").child("Low"))
        .child(nsh_ui::toggle_group_item().value("medium").child("Med"))
        .child(nsh_ui::toggle_group_item().value("high").child("High"));

    let recurrence_items = vec![
        SelectItem::new("none", "Does not repeat"),
        SelectItem::new("daily", "Daily"),
        SelectItem::new("weekdays", "Weekdays (Mon-Fri)"),
        SelectItem::new("weekly", "Weekly"),
        SelectItem::new("monthly", "Monthly"),
        SelectItem::new("last-business-day", "Last business day"),
    ];
    let recurrence_picker = nsh_ui::select()
        .items(recurrence_items)
        .value(move || {
            nsh_ui::SelectValue::Controlled(Some(SharedString::from(
                recurrence_sig.get().as_value(),
            )))
        })
        .on_change(move |val: &Option<SharedString>| {
            recurrence_sig.set(
                val.as_deref()
                    .map_or(TaskRecurrence::None, TaskRecurrence::from_value),
            );
        })
        .size(nsh_ui::Size::Sm)
        .accessibility_label("Repeat rule");

    let add_subtask = move || {
        let title = new_sub_sig.get_untracked().trim().to_owned();
        if title.is_empty() {
            return;
        }
        let seq = next_sub_seq.get_untracked();
        next_sub_seq.set(seq + 1);
        subtasks_sig.update(|list| {
            list.push(SubtaskItem {
                id: format!("sub-{seq}"),
                title,
                done: false,
            });
        });
        new_sub_sig.set(String::new());
    };

    let subtasks_editor = view()
        .w_full()
        .gap(px(6.0))
        .child(dynamic(move || {
            let items = subtasks_sig.get();
            if items.is_empty() {
                return view().into_element();
            }
            let mut list_col = view().w_full().gap(px(4.0));
            for sub in items {
                let sid_toggle = sub.id.clone();
                let sid_remove = sub.id.clone();
                let done = sub.done;
                let mut label_el = text(sub.title.clone())
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(move || {
                        let p = theme.get().palette();
                        if done { p.muted } else { p.ink }
                    });
                if done {
                    label_el = label_el.line_through();
                }
                list_col = list_col.child(
                    view()
                        .w_full()
                        .px(px(9.0))
                        .py(px(6.0))
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .rounded(px(radius::CONTROL))
                        .bg(move || theme.get().palette().base)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .child(
                            button()
                                .accessibility_label(format!("Toggle subtask {}", sub.title))
                                .cursor(Cursor::Pointer)
                                .on_press(move || {
                                    subtasks_sig.update(|list| {
                                        if let Some(s) =
                                            list.iter_mut().find(|x| x.id == sid_toggle)
                                        {
                                            s.done = !s.done;
                                        }
                                    });
                                })
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(
                                    if done {
                                        IconKind::CircleCheck
                                    } else {
                                        IconKind::Circle
                                    },
                                    15.0,
                                    move || {
                                        let p = theme.get().palette();
                                        if done { p.green } else { p.muted }
                                    },
                                ))
                                .child(label_el),
                        )
                        .child(icon_button(
                            theme,
                            IconKind::X,
                            13.0,
                            "Remove subtask",
                            false,
                            move || {
                                subtasks_sig.update(|list| list.retain(|x| x.id != sid_remove));
                            },
                        )),
                );
            }
            list_col.into_element()
        }))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(view().flex_1().min_w(px(0.0)).child(text_input(
                    theme,
                    "Add subtask...",
                    new_sub_sig,
                    move |_| add_subtask(),
                )))
                .child(subtle_button(
                    theme,
                    Some(IconKind::Plus),
                    "Add",
                    true,
                    move || {
                        add_subtask();
                    },
                )),
        );

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Task",
            text_input(theme, "Task name", title_sig, |_| {}),
        ))
        .child(field_group(
            theme,
            "Project",
            project_picker_chips(store, project_sig),
        ))
        .child(field_group(theme, "Priority", priority_picker))
        .child(field_group(
            theme,
            "Date",
            date_input_with_toggle(
                theme,
                day_sig,
                date_picker_open,
                Some(time_picker_open),
                |_| {},
            ),
        ))
        .child(date_picker_panel(
            theme,
            day_sig,
            store.today.get_untracked(),
            date_picker_open,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(12.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Deadline (optional)",
                    text_input(theme, "YYYY-MM-DD", due_sig, |_| {}),
                )))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Repeat (RRULE)",
                    recurrence_picker,
                ))),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(12.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Start time",
                    time_input_with_toggle(
                        theme,
                        "9:00 AM (optional)",
                        start_sig,
                        time_picker_open,
                        Some(date_picker_open),
                    ),
                )))
                .child(view().w(px(96.0)).flex_shrink(0.0).child(field_group(
                    theme,
                    "Minutes",
                    text_input(theme, "30", len_sig, |_| {}),
                ))),
        )
        .child(time_picker_panel(theme, start_sig, true, time_picker_open))
        .child(preview_text)
        .child(field_group(theme, "Subtasks", subtasks_editor))
        .child(field_group(
            theme,
            "Completion & tracking type",
            tracking_mode_picker(theme, store.tickmark_style, tracking_mode_sig),
        ))
        .child(field_group(
            theme,
            "Notes",
            input()
                .value(move || note_sig.get())
                .on_change(move |raw: &str| note_sig.set(raw.to_owned()))
                .multiline(true)
                .placeholder("Optional details")
                .placeholder_color(move || theme.get().palette().muted)
                .caret_color(move || theme.get().palette().accent)
                .min_h(px(64.0))
                .px(px(12.0))
                .py(px(8.0))
                .text_size(px(13.5))
                .text_color(move || theme.get().palette().ink)
                .bg(move || theme.get().palette().base)
                .rounded(px(radius::CONTROL))
                .border_1()
                .border_color(move || theme.get().palette().line)
                .focus(move |s| s.border_color(move || theme.get().palette().accent)),
        ))
        .child(quick_actions)
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, delete_btn, ok_label, submit));

    dialog_shell(store, heading, body).into_element()
}

/// Curated 16-color quick-pick spectrum for the Custom Color drawer in Habit & Project dialogs.
const CUSTOM_COLOR_SWATCHES: [(&str, u32); 16] = [
    ("Crimson", 0xD63031),
    ("Coral", 0xE17055),
    ("Tangerine", 0xE67E22),
    ("Amber", 0xF39C12),
    ("Lime", 0x6AB04C),
    ("Emerald", 0x009432),
    ("Teal", 0x00897B),
    ("Cyan", 0x0097A7),
    ("Cobalt", 0x1E60D5),
    ("Indigo", 0x3B3B98),
    ("Violet", 0x8E44AD),
    ("Magenta", 0xD63384),
    ("Berry", 0x9B2242),
    ("Espresso", 0x795548),
    ("Slate", 0x546E7A),
    ("Charcoal", 0x37474F),
];

/// Preset 6-tone color row plus a `Custom` chip that pops up an anchored color picker
/// featuring an interactive 2D saturation/brightness area, rainbow hue slider, 16 curated
/// quick swatches, `#RRGGBB` hex input, and `R / G / B` (`0..=255`) inputs with live preview.
fn color_tone_picker(
    theme: Signal<ThemeId>,
    tick_style: Signal<TickmarkStyle>,
    tone_sig: Signal<ProjectTone>,
    a11y_prefix: &'static str,
    habit_style: bool,
) -> impl IntoElement {
    let init_hex = match tone_sig.get_untracked() {
        ProjectTone::Custom(h) => h & 0x00FF_FFFF,
        other => other.tone_hex(),
    };
    let custom_hex = signal(init_hex);
    let custom_open = signal(false);
    let hex_text = signal(format_hex_color(init_hex));
    let r_text = signal(((init_hex >> 16) & 0xFF).to_string());
    let g_text = signal(((init_hex >> 8) & 0xFF).to_string());
    let b_text = signal((init_hex & 0xFF).to_string());

    let apply_custom_hex = move |hex: u32, sync_hex_text: bool, sync_rgb: bool| {
        let clean = hex & 0x00FF_FFFF;
        custom_hex.set(clean);
        tone_sig.set(ProjectTone::Custom(clean));
        if sync_hex_text {
            hex_text.set(format_hex_color(clean));
        }
        if sync_rgb {
            r_text.set(((clean >> 16) & 0xFF).to_string());
            g_text.set(((clean >> 8) & 0xFF).to_string());
            b_text.set((clean & 0xFF).to_string());
        }
    };

    let mut chip_row = view().w_full().flex_row().flex_wrap().gap(px(6.0));
    for tone in ProjectTone::all() {
        let is_sel = move || tone_sig.get() == tone;
        let a11y = format!("{a11y_prefix}{}", tone.label());
        chip_row = chip_row.child(
            button()
                .accessibility_label(a11y)
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    tone_sig.set(tone);
                    custom_open.set(false);
                })
                .px(px(10.0))
                .py(px(7.0))
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .rounded(px(radius::CHIP))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() {
                        if habit_style {
                            tone.habit_fill(p.is_dark)
                        } else {
                            tone.tone()
                        }
                    } else {
                        p.line
                    }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() {
                        if habit_style {
                            tone.habit_soft(&p)
                        } else {
                            tone.wash_for(&p)
                        }
                    } else {
                        p.base
                    }
                })
                .child(
                    view()
                        .w(px(if habit_style { 10.0 } else { 9.0 }))
                        .h(px(if habit_style { 10.0 } else { 9.0 }))
                        .rounded(px(radius::PILL))
                        .bg(move || {
                            if habit_style {
                                tone.habit_fill(theme.get().is_dark())
                            } else {
                                tone.tone()
                            }
                        }),
                )
                .child(
                    text(tone.label())
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                ),
        );
    }

    // "Custom" chip wrapped in a floating Popover color picker
    let is_custom_sel = move || tone_sig.get().is_custom();
    let custom_trigger = view()
        .accessible(true)
        .role(AccessibilityRole::Button)
        .label(format!("{a11y_prefix}Custom"))
        .cursor(Cursor::Pointer)
        .px(px(10.0))
        .py(px(7.0))
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .rounded(px(radius::CHIP))
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if is_custom_sel() || custom_open.get() {
                ProjectTone::Custom(custom_hex.get()).tone()
            } else {
                p.line
            }
        })
        .bg(move || {
            let p = theme.get().palette();
            if is_custom_sel() {
                let t = ProjectTone::Custom(custom_hex.get());
                if habit_style {
                    t.habit_soft(&p)
                } else {
                    t.wash_for(&p)
                }
            } else {
                p.base
            }
        })
        .hover(move |s| s.border_color(move || theme.get().palette().muted))
        .child(
            view()
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(radius::PILL))
                .bg(move || rgb(custom_hex.get()).to_hsla())
                .border_1()
                .border_color(move || theme.get().palette().muted.opacity(0.35)),
        )
        .child(
            text(move || {
                if is_custom_sel() {
                    SharedString::from(format_hex_color(custom_hex.get()))
                } else {
                    SharedString::from("Custom")
                }
            })
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .tabular_nums()
            .text_color(move || theme.get().palette().ink),
        )
        .child(icon(IconKind::ChevronDown, 12.0, move || {
            theme.get().palette().muted
        }));

    let custom_popover = popover()
        .open(move || Some(custom_open.get()))
        .placement(Placement::Bottom)
        .align(Align::End)
        .offset(px(6.0))
        .margin(px(10.0))
        .close_on_escape(true)
        .close_on_press_outside(true)
        .on_open_change(move |ev: &PopoverEvent| {
            if let PopoverEvent::OpenChange(open_now, _) = *ev {
                custom_open.set(open_now);
                if open_now && !tone_sig.get_untracked().is_custom() {
                    apply_custom_hex(custom_hex.get_untracked(), true, true);
                }
            }
        })
        .trigger(custom_trigger)
        .popup_style(move |s| {
            s.w(px(282.0))
                .p(px(12.0))
                .rounded(px(radius::PANEL))
                .bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .shadow_md()
        })
        .child({
            let mut swatch_grid = view().w_full().gap(px(5.0));
            for row_swatches in CUSTOM_COLOR_SWATCHES.chunks(8) {
                let mut row = view().w_full().flex_row().gap(px(5.0));
                for &(name, sw_hex) in row_swatches {
                    let is_sw = move || tone_sig.get() == ProjectTone::Custom(sw_hex);
                    row = row.child(
                        button()
                            .accessibility_label(format!("Custom swatch {name}"))
                            .tooltip(
                                tooltip()
                                    .delay(180.0)
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(6.0))
                                    .bg(move || theme.get().palette().ink)
                                    .child(
                                        text(name)
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().base),
                                    ),
                            )
                            .selected(is_sw)
                            .cursor(Cursor::Pointer)
                            .on_press(move || apply_custom_hex(sw_hex, true, true))
                            .flex_1()
                            .h(px(22.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(6.0))
                            .bg(rgb(sw_hex).to_hsla())
                            .border(px(2.0))
                            .border_color(move || {
                                if is_sw() {
                                    theme.get().palette().ink
                                } else {
                                    rgb(sw_hex).to_hsla()
                                }
                            })
                            .child(when(is_sw, move || {
                                icon(IconKind::Check, 11.0, move || {
                                    ProjectTone::Custom(sw_hex).habit_on_fill(theme.get().is_dark())
                                })
                            })),
                    );
                }
                swatch_grid = swatch_grid.child(row);
            }

            let hex_input = input()
                .label("Custom color hex")
                .placeholder("#00897B")
                .value(move || hex_text.get())
                .select_text_on_focus(true)
                .on_change(move |raw: &str| {
                    hex_text.set(raw.to_owned());
                    if let Some(parsed) = parse_hex_color(raw) {
                        apply_custom_hex(parsed, false, true);
                    }
                })
                .on_submit(move |raw: &str| {
                    if let Some(parsed) = parse_hex_color(raw) {
                        apply_custom_hex(parsed, true, true);
                    } else {
                        hex_text.set(format_hex_color(custom_hex.get_untracked()));
                    }
                })
                .flex_1()
                .min_w(px(86.0))
                .h(px(30.0))
                .px(px(8.0))
                .rounded(px(radius::CHIP))
                .bg(move || theme.get().palette().base)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .focus(move |s| s.border_color(move || theme.get().palette().accent))
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .tabular_nums()
                .text_color(move || theme.get().palette().ink)
                .placeholder_color(move || theme.get().palette().muted);

            let rgb_box = move |chan_label: &'static str,
                                a11y: &'static str,
                                shift: u32,
                                sig: Signal<String>| {
                view()
                    .flex_1()
                    .flex_row()
                    .items_center()
                    .gap(px(3.0))
                    .h(px(30.0))
                    .px(px(6.0))
                    .rounded(px(radius::CHIP))
                    .bg(move || theme.get().palette().base)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .child(
                        text(chan_label)
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().muted),
                    )
                    .child(
                        input()
                            .label(a11y)
                            .value(move || sig.get())
                            .select_text_on_focus(true)
                            .on_change(move |raw: &str| {
                                sig.set(raw.to_owned());
                                if let Ok(v) = raw.trim().parse::<u16>()
                                    && v <= 255
                                {
                                    let cur = custom_hex.get_untracked();
                                    let mask = !(0xFF_u32 << shift);
                                    let next = (cur & mask) | (u32::from(v) << shift);
                                    apply_custom_hex(next, true, false);
                                }
                            })
                            .on_submit(move |raw: &str| {
                                let cur = custom_hex.get_untracked();
                                let v = raw
                                    .trim()
                                    .parse::<u16>()
                                    .map_or((cur >> shift) & 0xFF, |n| u32::from(n.min(255)));
                                let mask = !(0xFF_u32 << shift);
                                let next = (cur & mask) | (v << shift);
                                apply_custom_hex(next, true, true);
                            })
                            .flex_1()
                            .min_w(px(24.0))
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                    )
            };

            let preview_tile = view()
                .w(px(30.0))
                .h(px(30.0))
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .rounded(px(8.0))
                .bg(move || rgb(custom_hex.get()).to_hsla())
                .child(tickmark_glyph(
                    move || tick_style.get(),
                    16.0,
                    move || {
                        ProjectTone::Custom(custom_hex.get()).habit_on_fill(theme.get().is_dark())
                    },
                ));

            let interactive_picker = color_picker()
                .w_full()
                .gap(px(10.0))
                .format(ColorFormat::Hex)
                .value(move || Some(rgb(custom_hex.get()).to_hsla()))
                .on_change(move |ev: &ColorPickerEvent| {
                    if let ColorPickerEvent::Change(hsla, _) = ev {
                        let packed = Color::from(*hsla).0;
                        let rgb24 = (packed >> 8) & 0x00FF_FFFF;
                        apply_custom_hex(rgb24, true, true);
                    }
                })
                .child(
                    color_area()
                        .w_full()
                        .h(px(132.0))
                        .cursor(Cursor::Crosshair)
                        .accessibility_label("Color saturation and brightness")
                        .fill_thumb(true)
                        .panel_style(move |s| {
                            s.rounded(px(10.0))
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                        })
                        .thumb_style(|s| {
                            s.w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(radius::PILL))
                                .border(px(2.5))
                                .border_color(rgb(0xFFFFFF).to_hsla())
                                .shadow_md()
                        }),
                )
                .child(
                    color_slider()
                        .w_full()
                        .h(px(20.0))
                        .px(px(8.0))
                        .justify_center()
                        .cursor(Cursor::Pointer)
                        .color_space(ColorSpace::Hsb)
                        .channel(ColorChannel::Hue)
                        .accessibility_label("Color hue")
                        .fill_thumb(true)
                        .track_style(|s| s.w_full().h(px(10.0)).rounded(px(radius::PILL)))
                        .thumb_style(|s| {
                            s.w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(radius::PILL))
                                .border(px(2.5))
                                .border_color(rgb(0xFFFFFF).to_hsla())
                                .shadow_md()
                        }),
                );

            let header = view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    text("Custom color")
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    button()
                        .accessibility_label("Done choosing custom color")
                        .cursor(Cursor::Pointer)
                        .on_press(move || custom_open.set(false))
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(7.0))
                        .bg(move || theme.get().palette().accent)
                        .child(
                            text("Done")
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().on),
                        ),
                );

            view()
                .w_full()
                .gap(px(10.0))
                .child(header)
                .child(interactive_picker)
                .child(swatch_grid)
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(preview_tile)
                        .child(hex_input),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(rgb_box("R", "Custom color R", 16, r_text))
                        .child(rgb_box("G", "Custom color G", 8, g_text))
                        .child(rgb_box("B", "Custom color B", 0, b_text)),
                )
        });

    chip_row = chip_row.child(custom_popover);
    chip_row
}

/// Compact emoji-picker style dropdown popover for choosing a project icon from 48 icons,
/// with search, category tabs, icon-only tiles, hover tooltips, and a live preview footer.
fn project_icon_picker_dropdown(
    theme: Signal<ThemeId>,
    tone_sig: Signal<ProjectTone>,
    icon_sig: Signal<String>,
) -> impl IntoElement {
    let picker_open = signal(false);
    let search_sig = signal(String::new());
    let category_sig = signal("All".to_owned());
    let hovered_sig: Signal<Option<&'static str>> = signal(None);

    let trigger = view()
        .w_full()
        .min_h(px(40.0))
        .px(px(11.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(radius::CONTROL))
        .bg(move || theme.get().palette().base)
        .border_1()
        .border_color(move || {
            let p = theme.get().palette();
            if picker_open.get() { p.accent } else { p.line }
        })
        .cursor(Cursor::Pointer)
        .transition_colors()
        .hover(move |s| s.border_color(move || theme.get().palette().muted))
        .accessible(true)
        .role(AccessibilityRole::Button)
        .label("Choose project icon")
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .flex_row()
                .items_center()
                .gap(px(9.0))
                .child(dynamic(move || {
                    let cur = icon_sig.get();
                    project_icon_tinted(&cur, move || tone_sig.get().tone(), 16.0)
                }))
                .child(
                    text(move || {
                        let cur = icon_sig.get();
                        SharedString::from(project_icon_choice(&cur).label)
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme.get().palette().ink),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    text(format!("{} icons", PROJECT_ICON_CHOICES.len()))
                        .text_size(px(11.5))
                        .text_color(move || theme.get().palette().muted),
                )
                .child(icon(IconKind::ChevronDown, 14.0, move || {
                    theme.get().palette().muted
                })),
        );

    popover()
        .w_full()
        .open(move || Some(picker_open.get()))
        .placement(Placement::Bottom)
        .align(Align::Start)
        .offset(px(6.0))
        .margin(px(10.0))
        .close_on_escape(true)
        .close_on_press_outside(true)
        .on_open_change(move |ev: &PopoverEvent| {
            if let PopoverEvent::OpenChange(open_now, _) = *ev {
                picker_open.set(open_now);
                if !open_now {
                    hovered_sig.set(None);
                }
            }
        })
        .trigger(trigger)
        .popup_style(move |s| {
            s.w(px(364.0))
                .p(px(10.0))
                .rounded(px(radius::PANEL))
                .bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .shadow_md()
        })
        .child({
            let search_bar = view()
                .w_full()
                .h(px(34.0))
                .px(px(9.0))
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().base)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .child(icon(IconKind::Search, 14.0, move || {
                    theme.get().palette().muted
                }))
                .child(
                    input()
                        .label("Search icons")
                        .placeholder("Search icons...")
                        .value(move || search_sig.get())
                        .on_change(move |raw: &str| search_sig.set(raw.to_owned()))
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().ink)
                        .placeholder_color(move || theme.get().palette().muted)
                        .caret_color(move || theme.get().palette().accent),
                )
                .child(when(
                    move || !search_sig.with(String::is_empty),
                    move || {
                        button()
                            .accessibility_label("Clear icon search")
                            .cursor(Cursor::Pointer)
                            .on_press(move || search_sig.set(String::new()))
                            .w(px(20.0))
                            .h(px(20.0))
                            .items_center()
                            .justify_center()
                            .rounded(px(5.0))
                            .hover(move |s| s.bg(move || theme.get().palette().well))
                            .child(icon(IconKind::X, 12.0, move || theme.get().palette().muted))
                    },
                ));

            let mut cat_row = view().w_full().flex_row().flex_wrap().gap(px(4.0));
            for cat in PROJECT_ICON_CATEGORIES {
                let is_cat = move || category_sig.with(|cur| cur == cat);
                cat_row = cat_row.child(
                    button()
                        .accessibility_label(format!("Icon category {cat}"))
                        .selected(is_cat)
                        .cursor(Cursor::Pointer)
                        .on_press(move || category_sig.set(cat.to_owned()))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(7.0))
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_cat() { p.tint } else { p.well }
                        })
                        .child(
                            text(cat)
                                .text_size(px(11.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_cat() { p.accent } else { p.muted }
                                }),
                        ),
                );
            }

            let icon_grid = dynamic(move || {
                let q = search_sig.get().trim().to_ascii_lowercase();
                let cat = category_sig.get();
                let filtered: Vec<_> = PROJECT_ICON_CHOICES
                    .iter()
                    .copied()
                    .filter(|c| {
                        let cat_ok = cat == "All" || c.category == cat;
                        let q_ok = q.is_empty()
                            || c.label.to_ascii_lowercase().contains(&q)
                            || c.category.to_ascii_lowercase().contains(&q)
                            || c.id.to_ascii_lowercase().contains(&q);
                        cat_ok && q_ok
                    })
                    .collect();

                if filtered.is_empty() {
                    return view()
                        .w_full()
                        .py(px(22.0))
                        .items_center()
                        .child(
                            text("No matching icons")
                                .text_size(px(12.5))
                                .text_color(move || theme.get().palette().muted),
                        )
                        .into_element();
                }

                let mut rows = view().w_full().gap(px(5.0));
                for chunk in filtered.chunks(8) {
                    let mut row = view().w_full().flex_row().gap(px(5.0));
                    for choice in chunk {
                        let icon_id = choice.id;
                        let icon_label = choice.label;
                        let is_sel = move || icon_sig.with(|cur| cur == icon_id);
                        row = row.child(
                            button()
                                .accessibility_label(format!("Project icon {icon_label}"))
                                .tooltip(
                                    tooltip()
                                        .delay(140.0)
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(move || theme.get().palette().ink)
                                        .child(
                                            text(icon_label)
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || theme.get().palette().base),
                                        ),
                                )
                                .selected(is_sel)
                                .cursor(Cursor::Pointer)
                                .on_mouse_enter(move |_: &MouseEvent| {
                                    hovered_sig.set(Some(icon_id))
                                })
                                .on_mouse_leave(move |_: &MouseEvent| {
                                    if hovered_sig.get_untracked() == Some(icon_id) {
                                        hovered_sig.set(None);
                                    }
                                })
                                .on_press(move || {
                                    icon_sig.set(icon_id.to_owned());
                                    hovered_sig.set(None);
                                    picker_open.set(false);
                                })
                                .w(px(38.0))
                                .h(px(38.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(9.0))
                                .border_1()
                                .border_color(move || {
                                    let p = theme.get().palette();
                                    if is_sel() {
                                        tone_sig.get().tone()
                                    } else {
                                        p.panel.opacity(0.0)
                                    }
                                })
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if is_sel() {
                                        tone_sig.get().wash_for(&p)
                                    } else {
                                        p.base
                                    }
                                })
                                .hover(move |s| s.bg(move || theme.get().palette().well))
                                .focus_visible(move |s| {
                                    s.outline(px(2.0))
                                        .outline_color(move || theme.get().palette().accent)
                                })
                                .child(project_icon_tinted(
                                    icon_id,
                                    move || tone_sig.get().tone(),
                                    18.0,
                                )),
                        );
                    }
                    rows = rows.child(row);
                }
                rows.into_element()
            });

            let preview_footer = view()
                .w_full()
                .pt(px(8.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(dynamic(move || {
                    let active_id = hovered_sig
                        .get()
                        .map(str::to_owned)
                        .unwrap_or_else(|| icon_sig.get());
                    project_icon_tinted(&active_id, move || tone_sig.get().tone(), 17.0)
                }))
                .child(
                    text(move || {
                        let choice = hovered_sig.get().map_or_else(
                            || project_icon_choice(&icon_sig.get()),
                            project_icon_choice,
                        );
                        SharedString::from(choice.label)
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        let choice = hovered_sig.get().map_or_else(
                            || project_icon_choice(&icon_sig.get()),
                            project_icon_choice,
                        );
                        SharedString::from(choice.category)
                    })
                    .text_size(px(11.0))
                    .text_color(move || theme.get().palette().muted),
                );

            view()
                .w_full()
                .gap(px(8.0))
                .child(search_bar)
                .child(cat_row)
                .child(scroll().w_full().max_h(px(210.0)).child(icon_grid))
                .child(preview_footer)
        })
}

fn render_project_dialog(
    store: AppStore,
    project_id: Option<String>,
    default_folder_id: Option<String>,
) -> AnyElement {
    let theme = store.theme;
    let existing = project_id.as_deref().and_then(|id| {
        store
            .projects
            .with_untracked(|list| list.iter().find(|p| p.id == id).cloned())
    });
    let default_idx = store.projects.with_untracked(Vec::len) % 6;
    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |p| p.title.clone()),
    );
    let tone_sig = signal(
        existing
            .as_ref()
            .map_or_else(|| ProjectTone::all()[default_idx], |p| p.tone),
    );
    let icon_sig = signal(
        existing
            .as_ref()
            .map_or_else(|| "Folder".to_owned(), |p| p.icon.clone()),
    );
    let initial_folder = existing
        .as_ref()
        .and_then(|p| p.folder_id.clone())
        .or(default_folder_id);
    let folder_sig = signal(initial_folder);
    let err_sig = signal(String::new());

    let mut folder_items = vec![SelectItem::new("__none__", "No folder (Top-level)")];
    for f in store.project_folders.get_untracked() {
        folder_items.push(SelectItem::new(f.id, f.title).group("Folders"));
    }

    let pid_submit = project_id.clone();
    let submit = move || match store.upsert_project(
        pid_submit.as_deref(),
        title_sig.get_untracked(),
        tone_sig.get_untracked(),
        icon_sig.get_untracked(),
        folder_sig.get_untracked(),
    ) {
        Ok(()) => store.close_dialog(),
        Err(msg) => err_sig.set(msg),
    };

    let tone_picker = color_tone_picker(theme, store.tickmark_style, tone_sig, "", false);
    let icon_picker = project_icon_picker_dropdown(theme, tone_sig, icon_sig);
    let folder_picker = nsh_ui::select()
        .items(folder_items)
        .value(move || {
            let val = folder_sig.get().unwrap_or_else(|| "__none__".to_owned());
            nsh_ui::SelectValue::Controlled(Some(SharedString::from(val)))
        })
        .on_change(move |value: &Option<SharedString>| {
            let next = value
                .as_deref()
                .filter(|v| *v != "__none__")
                .map(str::to_owned);
            folder_sig.set(next);
        })
        .size(nsh_ui::Size::Sm)
        .accessibility_label("Project folder");

    let heading = if existing.is_some() {
        "Edit project"
    } else {
        "New project"
    };
    let ok_label = if existing.is_some() {
        "Save project"
    } else {
        "Create project"
    };

    let submit_enter = submit.clone();
    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Project name",
            text_input(theme, "Project name", title_sig, move |_| submit_enter()),
        ))
        .child(field_group(theme, "Folder", folder_picker))
        .child(field_group(theme, "Color", tone_picker))
        .child(field_group(theme, "Icon", icon_picker))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, ok_label, submit));

    dialog_shell(store, heading, body).into_element()
}

fn render_project_folder_dialog(store: AppStore, folder_id: Option<String>) -> AnyElement {
    let theme = store.theme;
    let existing = folder_id.as_deref().and_then(|id| {
        store
            .project_folders
            .with_untracked(|list| list.iter().find(|f| f.id == id).cloned())
    });
    let default_idx = store.project_folders.with_untracked(Vec::len) % 6;
    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |f| f.title.clone()),
    );
    let tone_sig = signal(
        existing
            .as_ref()
            .map_or_else(|| ProjectTone::all()[default_idx], |f| f.tone),
    );
    let icon_sig = signal(
        existing
            .as_ref()
            .map_or_else(|| "Folder".to_owned(), |f| f.icon.clone()),
    );
    let err_sig = signal(String::new());

    let fid_submit = folder_id.clone();
    let submit = move || match store.upsert_project_folder(
        fid_submit.as_deref(),
        title_sig.get_untracked(),
        tone_sig.get_untracked(),
        icon_sig.get_untracked(),
    ) {
        Ok(()) => store.close_dialog(),
        Err(msg) => err_sig.set(msg),
    };

    let delete_btn = folder_id.map(|fid| {
        subtle_button(
            theme,
            Some(IconKind::Trash2),
            "Delete folder",
            false,
            move || {
                store.delete_project_folder(&fid);
                store.close_dialog();
            },
        )
        .into_element()
    });

    let tone_picker = color_tone_picker(theme, store.tickmark_style, tone_sig, "", false);
    let icon_picker = project_icon_picker_dropdown(theme, tone_sig, icon_sig);
    let heading = if existing.is_some() {
        "Edit folder"
    } else {
        "New folder"
    };
    let ok_label = if existing.is_some() {
        "Save folder"
    } else {
        "Create folder"
    };

    let submit_enter = submit.clone();
    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Folder name",
            text_input(theme, "e.g. Academic", title_sig, move |_| submit_enter()),
        ))
        .child(field_group(theme, "Color", tone_picker))
        .child(field_group(theme, "Icon", icon_picker))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, delete_btn, ok_label, submit));

    dialog_shell(store, heading, body).into_element()
}

fn render_habit_dialog(store: AppStore, habit_id: Option<String>) -> AnyElement {
    let theme = store.theme;
    let today = store.today.get_untracked();
    let existing = habit_id.as_deref().and_then(|id| {
        store
            .habits
            .with_untracked(|list| list.iter().find(|h| h.id == id).cloned())
    });
    let default_tone_idx = store.habits.with_untracked(Vec::len) % 6;
    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |h| h.title.clone()),
    );
    let tone_sig = signal(
        existing
            .as_ref()
            .map_or_else(|| ProjectTone::all()[default_tone_idx], |h| h.tone),
    );
    let is_counter_sig = signal(
        existing
            .as_ref()
            .is_some_and(|h| matches!(h.kind, HabitKind::Counter { .. })),
    );
    let target_sig = signal(
        existing
            .as_ref()
            .and_then(|h| h.counter_target())
            .map_or_else(|| "8".to_owned(), |t| t.to_string()),
    );
    let unit_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |h| h.unit.clone()),
    );
    let start_date_sig = signal(
        existing
            .as_ref()
            .and_then(|h| h.start_date.clone())
            .unwrap_or_default(),
    );
    let start_time_sig = signal(
        existing
            .as_ref()
            .and_then(|h| h.start_time.clone())
            .unwrap_or_default(),
    );
    let end_date_sig = signal(
        existing
            .as_ref()
            .and_then(|h| h.end_date.clone())
            .unwrap_or_default(),
    );
    let end_time_sig = signal(
        existing
            .as_ref()
            .and_then(|h| h.end_time.clone())
            .unwrap_or_default(),
    );

    let start_date_open = signal(false);
    let start_time_open = signal(false);
    let end_date_open = signal(false);
    let end_time_open = signal(false);
    let err_sig = signal(String::new());
    let heading = if existing.is_some() {
        "Edit habit"
    } else {
        "New habit"
    };

    let hid_submit = habit_id.clone();
    let submit = move || {
        let kind = if is_counter_sig.get_untracked() {
            let parsed = target_sig
                .get_untracked()
                .trim()
                .parse::<u32>()
                .unwrap_or(0);
            HabitKind::Counter { target: parsed }
        } else {
            HabitKind::Check
        };
        let opt_trim = |sig: Signal<String>| -> Option<String> {
            let s = sig.get_untracked().trim().to_owned();
            if s.is_empty() { None } else { Some(s) }
        };
        let draft = HabitDraft {
            title: title_sig.get_untracked(),
            tone: tone_sig.get_untracked(),
            kind,
            unit: unit_sig.get_untracked(),
            start_date: opt_trim(start_date_sig),
            start_time: opt_trim(start_time_sig),
            end_date: opt_trim(end_date_sig),
            end_time: opt_trim(end_time_sig),
        };
        match store.upsert_habit(hid_submit.as_deref(), draft) {
            Ok(()) => store.close_dialog(),
            Err(msg) => err_sig.set(msg),
        }
    };

    let del_btn = habit_id.map(|hid| {
        danger_delete_button(theme, "Delete habit", move || {
            store.delete_habit(&hid);
            store.close_dialog();
        })
    });

    let tone_picker =
        color_tone_picker(theme, store.tickmark_style, tone_sig, "Habit color ", true);

    let kind_row = segmented_control(
        theme,
        vec![(false, "Checkmark"), (true, "Counter")],
        move || is_counter_sig.get(),
        move |is_cnt| is_counter_sig.set(is_cnt),
    );

    let counter_fields = when(
        move || is_counter_sig.get(),
        move || {
            view()
                .w_full()
                .flex_row()
                .gap(px(10.0))
                .child(view().w(px(130.0)).child(field_group(
                    theme,
                    "Daily target",
                    text_input(theme, "8", target_sig, |_| {}),
                )))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Unit (optional)",
                    text_input(theme, "e.g. glasses, pages", unit_sig, |_| {}),
                )))
        },
    );

    let start_row = view()
        .w_full()
        .gap(px(6.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(10.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Start date (optional)",
                    date_input_with_toggle(
                        theme,
                        start_date_sig,
                        start_date_open,
                        Some(start_time_open),
                        |_| {},
                    ),
                )))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Start time",
                    time_input_with_toggle(
                        theme,
                        "07:00",
                        start_time_sig,
                        start_time_open,
                        Some(start_date_open),
                    ),
                ))),
        )
        .child(date_picker_panel(
            theme,
            start_date_sig,
            today.clone(),
            start_date_open,
        ))
        .child(time_picker_panel(
            theme,
            start_time_sig,
            true,
            start_time_open,
        ));

    let end_row = view()
        .w_full()
        .gap(px(6.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(10.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "End date (optional)",
                    date_input_with_toggle(
                        theme,
                        end_date_sig,
                        end_date_open,
                        Some(end_time_open),
                        |_| {},
                    ),
                )))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "End time",
                    time_input_with_toggle(
                        theme,
                        "21:00",
                        end_time_sig,
                        end_time_open,
                        Some(end_date_open),
                    ),
                ))),
        )
        .child(date_picker_panel(theme, end_date_sig, today, end_date_open))
        .child(time_picker_panel(theme, end_time_sig, true, end_time_open));

    let submit_input = submit.clone();
    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Daily habit",
            text_input(theme, "Daily habit", title_sig, move |_| submit_input()),
        ))
        .child(field_group(theme, "Habit type", kind_row))
        .child(counter_fields)
        .child(field_group(theme, "Color", tone_picker))
        .child(start_row)
        .child(end_row)
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, del_btn, "Save habit", submit));

    dialog_shell(store, heading, body).into_element()
}

fn render_track_time_dialog(store: AppStore, preselect_task_id: Option<String>) -> AnyElement {
    let theme = store.theme;
    let selected_task: Signal<Option<String>> = signal(preselect_task_id);
    let title_sig = signal(String::new());
    let project_sig = signal(
        store
            .project_filter
            .get_untracked()
            .unwrap_or_else(|| "work".to_owned()),
    );
    let sync_first = signal(false);
    let err_sig = signal(String::new());

    const NEW_ACTIVITY_VALUE: &str = "__new_activity__";

    let today = store.today.get_untracked();
    let mut open_tasks = store.tasks.with_untracked(|list| {
        list.iter()
            .filter(|t| !t.done || selected_task.get_untracked().as_deref() == Some(t.id.as_str()))
            .cloned()
            .collect::<Vec<_>>()
    });
    open_tasks.sort_by_key(|t| day_diff_iso(&t.day, &today).abs());

    let mut task_items = Vec::with_capacity(open_tasks.len() + 1);
    task_items.push(SelectItem::new(NEW_ACTIVITY_VALUE, "+ New activity"));
    for t in open_tasks {
        let label = format!("{} | {}", t.title, format_short_date(&t.day));
        task_items.push(SelectItem::new(t.id, label));
    }

    let task_dropdown = styled_select_dropdown(
        theme,
        "Task or activity",
        task_items,
        move || {
            selected_task.with(|opt| match opt {
                Some(id) => SharedString::from(id.clone()),
                None => SharedString::from(NEW_ACTIVITY_VALUE),
            })
        },
        move || {
            selected_task.with(|opt| match opt {
                Some(id) => store.task_by_id(id).map_or_else(
                    || SharedString::from("+ New activity"),
                    |t| SharedString::from(format!("{} | {}", t.title, format_short_date(&t.day))),
                ),
                None => SharedString::from("+ New activity"),
            })
        },
        false,
        move |val| {
            if val.as_ref() == NEW_ACTIVITY_VALUE {
                selected_task.set(None);
            } else {
                selected_task.set(Some(val.to_string()));
            }
            err_sig.set(String::new());
        },
    );

    let has_running = store.running.with_untracked(|list| !list.is_empty());

    let submit = move || {
        let chosen = selected_task.get_untracked();
        let (tid, title, proj) = if let Some(ref id) = chosen {
            if let Some(t) = store.task_by_id(id) {
                (Some(t.id), t.title, t.project_id)
            } else {
                err_sig.set("Choose a valid task.".to_owned());
                return;
            }
        } else {
            let trimmed = title_sig.get_untracked().trim().to_owned();
            if trimmed.is_empty() {
                err_sig.set("Enter a name.".to_owned());
                return;
            }
            (None, trimmed, project_sig.get_untracked())
        };
        match store.start_running_counter(tid, title, proj, sync_first.get_untracked()) {
            Ok(()) => store.close_dialog(),
            Err(msg) => err_sig.set(msg),
        }
    };

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(theme, "Task", task_dropdown))
        .child(when(
            move || selected_task.get().is_none(),
            move || {
                view()
                    .w_full()
                    .gap(px(12.0))
                    .child(field_group(
                        theme,
                        "Activity name",
                        text_input(theme, "What are you working on?", title_sig, |_| {}),
                    ))
                    .child(field_group(
                        theme,
                        "Project",
                        project_picker_chips(store, project_sig),
                    ))
            },
        ))
        .child(when(
            move || has_running,
            move || {
                field_group(
                    theme,
                    "Start from",
                    segmented_control(
                        theme,
                        vec![(false, "Now"), (true, "Same start as first counter")],
                        move || sync_first.get(),
                        move |v| sync_first.set(v),
                    ),
                )
            },
        ))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, "Start counter", submit));

    dialog_shell(store, "Track time", body).into_element()
}

fn render_log_task_time_dialog(store: AppStore, task_id: String) -> AnyElement {
    let theme = store.theme;
    let Some(task) = store.task_by_id(&task_id) else {
        store.close_dialog();
        return view().into_element();
    };
    let proj = store.project_by_id(&task.project_id);
    let planned_min = task.len_min.max(1);

    let hours_sig = signal((planned_min / 60).to_string());
    let mins_sig = signal((planned_min % 60).to_string());
    let note_sig = signal(String::new());
    let mark_done_sig = signal(true);
    let err_sig = signal(String::new());

    let apply_total = move |total_min: u16| {
        hours_sig.set((total_min / 60).to_string());
        mins_sig.set((total_min % 60).to_string());
        err_sig.set(String::new());
    };

    let mut presets = view().w_full().flex_row().flex_wrap().gap(px(6.0));
    for (label, mins) in [
        ("15m", 15_u16),
        ("30m", 30_u16),
        ("45m", 45_u16),
        ("1h", 60_u16),
        ("1h 30m", 90_u16),
    ] {
        presets = presets.child(subtle_button(theme, None, label, true, move || {
            apply_total(mins);
        }));
    }
    let planned_label = format!(
        "Use planned ({})",
        format_duration_min(u32::from(planned_min))
    );
    presets = presets.child(subtle_button(theme, None, planned_label, true, move || {
        apply_total(planned_min)
    }));

    let tid_submit = task.id.clone();
    let submit = move || {
        let h_raw = hours_sig.get_untracked();
        let m_raw = mins_sig.get_untracked();
        let h = if h_raw.trim().is_empty() {
            0_u32
        } else if let Ok(v) = h_raw.trim().parse::<u32>() {
            v
        } else {
            err_sig.set("Enter whole hours (0 to 24).".to_owned());
            return;
        };
        let m = if m_raw.trim().is_empty() {
            0_u32
        } else if let Ok(v) = m_raw.trim().parse::<u32>() {
            v
        } else {
            err_sig.set("Enter whole minutes (0 to 1440).".to_owned());
            return;
        };
        let total = h.saturating_mul(60).saturating_add(m);
        if !(1..=1440).contains(&total) {
            err_sig.set("Enter a duration between 1 minute and 24 hours.".to_owned());
            return;
        }
        store.log_task_time(
            &tid_submit,
            total as u16,
            note_sig.get_untracked(),
            mark_done_sig.get_untracked(),
        );
        store.close_dialog();
    };

    let mark_done_toggle = button()
        .accessibility_label("Also mark this item as done")
        .selected(move || mark_done_sig.get())
        .on_press(move || mark_done_sig.update(|v| *v = !*v))
        .w_full()
        .py(px(6.0))
        .px(px(2.0))
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .rounded(px(radius::CHIP))
        .hover(move |s| s.bg(move || theme.get().palette().well))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(
            view()
                .w(px(20.0))
                .h(px(20.0))
                .rounded(px(6.0))
                .border_curve(BorderCurve::Continuous)
                .items_center()
                .justify_center()
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if mark_done_sig.get() {
                        p.green_fill
                    } else {
                        p.box_border
                    }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if mark_done_sig.get() {
                        p.green_fill
                    } else {
                        p.base
                    }
                })
                .child(when(
                    move || mark_done_sig.get(),
                    move || {
                        tickmark_glyph(
                            move || store.tickmark_style.get(),
                            12.0,
                            move || theme.get().palette().on_green,
                        )
                    },
                )),
        )
        .child(
            text("Also mark this item as done")
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink),
        );

    let subtitle = format!(
        "{} | {} | planned {}",
        task.title,
        proj.title,
        format_duration_min(u32::from(planned_min))
    );

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(
            text(subtitle)
                .text_size(px(12.5))
                .text_color(move || theme.get().palette().muted),
        )
        .child(field_group(theme, "Quick duration", presets))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(12.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Hours",
                    text_input(theme, "0", hours_sig, |_| {}),
                )))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Minutes",
                    text_input(theme, "30", mins_sig, |_| {}),
                ))),
        )
        .child(field_group(
            theme,
            "Note (optional)",
            text_input(theme, "What did you accomplish?", note_sig, |_| {}),
        ))
        .child(mark_done_toggle)
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, "Save to Time Log", submit));

    dialog_shell(store, "Log time spent", body).into_element()
}

fn render_time_entry_dialog(
    store: AppStore,
    log_id: Option<String>,
    init_project: Option<String>,
    init_day: Option<String>,
) -> AnyElement {
    let theme = store.theme;
    let existing = log_id.as_deref().and_then(|id| {
        store
            .logs
            .with_untracked(|list| list.iter().find(|l| l.id == id).cloned())
    });

    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |l| l.title.clone()),
    );
    let project_sig = signal(existing.as_ref().map_or_else(
        || init_project.unwrap_or_else(|| "work".to_owned()),
        |l| l.project_id.clone(),
    ));
    let h24_init = store.settings.with_untracked(|s| s.h24);
    let day_sig = signal(existing.as_ref().map_or_else(
        || init_day.unwrap_or_else(|| store.selected_day.get_untracked()),
        |l| l.day.clone(),
    ));
    let start_sig = signal(format_time_of_day(
        Some(existing.as_ref().map_or(540, |l| l.start_min)),
        h24_init,
    ));
    let date_picker_open = signal(false);
    let time_picker_open = signal(false);
    let mins_sig = signal(
        existing
            .as_ref()
            .map_or(30_i64, |l| (l.duration_ms / 60_000).max(1))
            .to_string(),
    );
    let err_sig = signal(String::new());

    let lid_submit = log_id.clone();
    let submit = move || {
        let trimmed = title_sig.get_untracked().trim().to_owned();
        if trimmed.is_empty() {
            err_sig.set("Enter a name.".to_owned());
            return;
        }
        let d = day_sig.get_untracked().trim().to_owned();
        if parse_iso_date(&d).is_none() {
            err_sig.set("Choose a valid date (YYYY-MM-DD).".to_owned());
            return;
        }
        let Some(start) = parse_hm(&start_sig.get_untracked()) else {
            err_sig.set("Use HH:MM or H:MM AM/PM for start time.".to_owned());
            return;
        };
        let Ok(mins) = mins_sig.get_untracked().trim().parse::<u16>() else {
            err_sig.set("Enter minutes between 1 and 1440.".to_owned());
            return;
        };
        if !(1..=1440).contains(&mins) {
            err_sig.set("Enter minutes between 1 and 1440.".to_owned());
            return;
        }
        store.upsert_time_log(
            lid_submit.as_deref(),
            trimmed,
            project_sig.get_untracked(),
            d,
            start,
            mins,
        );
        store.close_dialog();
    };

    let del_btn = log_id.map(|lid| {
        danger_delete_button(theme, "Delete entry", move || {
            store.delete_time_log(&lid);
            store.close_dialog();
        })
    });

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Activity",
            text_input(theme, "Activity name", title_sig, |_| {}),
        ))
        .child(field_group(
            theme,
            "Project",
            project_picker_chips(store, project_sig),
        ))
        .child(field_group(
            theme,
            "Date",
            date_input_with_toggle(
                theme,
                day_sig,
                date_picker_open,
                Some(time_picker_open),
                |_| {},
            ),
        ))
        .child(date_picker_panel(
            theme,
            day_sig,
            store.today.get_untracked(),
            date_picker_open,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(12.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Start time",
                    time_input_with_toggle(
                        theme,
                        "9:00 AM",
                        start_sig,
                        time_picker_open,
                        Some(date_picker_open),
                    ),
                )))
                .child(view().w(px(96.0)).flex_shrink(0.0).child(field_group(
                    theme,
                    "Minutes",
                    text_input(theme, "30", mins_sig, |_| {}),
                ))),
        )
        .child(time_picker_panel(theme, start_sig, false, time_picker_open))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, del_btn, "Save entry", submit));

    dialog_shell(store, "Time entry", body).into_element()
}

fn render_timer_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let title_sig = signal(String::new());
    let mins_sig = signal("5".to_owned());
    let secs_sig = signal("0".to_owned());
    let err_sig = signal(String::new());

    let submit = move || {
        let trimmed = title_sig.get_untracked().trim().to_owned();
        if trimmed.is_empty() {
            err_sig.set("Enter a name.".to_owned());
            return;
        }
        let mins = mins_sig.get_untracked().trim().parse::<u64>().unwrap_or(0);
        let secs = secs_sig.get_untracked().trim().parse::<u64>().unwrap_or(0);
        let total = mins.saturating_mul(60).saturating_add(secs);
        if total == 0 {
            err_sig.set("Set at least one second.".to_owned());
            return;
        }
        store.add_countdown_timer(trimmed, total);
        store.close_dialog();
    };

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Timer name",
            text_input(theme, "Tea break", title_sig, move |_| submit()),
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(12.0))
                .child(view().flex_1().child(field_group(
                    theme,
                    "Minutes",
                    text_input(theme, "5", mins_sig, |_| {}),
                )))
                .child(view().flex_1().child(field_group(
                    theme,
                    "Seconds",
                    text_input(theme, "0", secs_sig, |_| {}),
                ))),
        )
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, "Add timer", submit));

    dialog_shell(store, "New timer", body).into_element()
}

#[derive(Clone, Copy, PartialEq)]
struct DraftNoticeRule {
    id: u64,
    rule: Signal<NoticeRule>,
    day_text: Signal<String>,
    time_text: Signal<String>,
    lead_amount_text: Signal<String>,
    custom_lead_open: Signal<bool>,
}

fn make_draft_rule(id: u64, rule: NoticeRule) -> DraftNoticeRule {
    let day_str = rule
        .custom_date
        .as_deref()
        .and_then(parse_iso_date)
        .map_or_else(|| "1".to_owned(), |d| format!("{:02}", d.day));
    let time_str = rule.time_hm.clone();
    let amount_str = if rule.amount > 0 {
        rule.amount.to_string()
    } else {
        "15".to_owned()
    };
    DraftNoticeRule {
        id,
        rule: signal(rule),
        day_text: signal(day_str),
        time_text: signal(time_str),
        lead_amount_text: signal(amount_str),
        custom_lead_open: signal(false),
    }
}

fn month_select_items() -> Vec<SelectItem> {
    (1_u8..=12)
        .map(|m| SelectItem::new(m.to_string(), month_name(m)))
        .collect()
}

fn styled_select_dropdown<FVal, FLabel, FChange>(
    theme: Signal<ThemeId>,
    a11y_label: impl Into<SharedString>,
    items: Vec<SelectItem>,
    selected_value: FVal,
    display_label: FLabel,
    compact: bool,
    on_pick: FChange,
) -> impl IntoElement
where
    FVal: Fn() -> SharedString + Copy + 'static,
    FLabel: Fn() -> SharedString + Copy + 'static,
    FChange: Fn(SharedString) + 'static,
{
    let min_h = if compact { 34.0 } else { 40.0 };
    let font_sz = if compact { 12.5 } else { 13.0 };
    let px_pad = if compact { 9.0 } else { 11.0 };

    let trigger = view()
        .w_full()
        .min_h(px(min_h))
        .px(px(px_pad))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(if compact { 8.0 } else { radius::CONTROL }))
        .bg(move || {
            let p = theme.get().palette();
            if compact { p.panel } else { p.base }
        })
        .border_1()
        .border_color(move || theme.get().palette().line)
        .cursor(Cursor::Pointer)
        .transition_colors()
        .hover(move |s| s.border_color(move || theme.get().palette().muted))
        .child(
            text(display_label)
                .flex_1()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(font_sz))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink),
        )
        .child(icon(IconKind::ChevronDown, 14.0, move || {
            theme.get().palette().muted
        }));

    select()
        .w_full()
        .items(items)
        .value(move || Some(selected_value()))
        .cover(false)
        .offset(px(4.0))
        .accessibility_label(a11y_label.into())
        .trigger(trigger)
        .popup_style(move |s| {
            s.bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .rounded(px(radius::CONTROL))
                .p(px(4.0))
                .shadow_md()
        })
        .list_style(|s| s.max_h(px(248.0)))
        .item_style(move |s| {
            s.rounded(px(7.0))
                .cursor(Cursor::Pointer)
                .text_size(px(13.0))
                .text_color(move || theme.get().palette().ink)
        })
        .render_item(move |entry: &SelectEntry| {
            let entry_val = entry.value.clone();
            let entry_title = entry.title.clone();
            let is_sel = computed(move || selected_value() == entry_val);
            view()
                .w_full()
                .px(px(9.0))
                .py(px(6.0))
                .rounded(px(7.0))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel.get() {
                        p.tint
                    } else {
                        p.panel.opacity(0.0)
                    }
                })
                .hover(move |s| {
                    s.bg(move || {
                        let p = theme.get().palette();
                        if is_sel.get() { p.tint } else { p.well }
                    })
                })
                .child(
                    text(entry_title)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel.get() { p.accent } else { p.ink }
                        }),
                )
                .child(when(
                    move || is_sel.get(),
                    move || icon(IconKind::Check, 13.0, move || theme.get().palette().accent),
                ))
        })
        .on_change(move |val: &Option<SharedString>| {
            if let Some(chosen) = val {
                on_pick(chosen.clone());
            }
        })
}

fn month_dropdown<FMonth, FPick>(
    theme: Signal<ThemeId>,
    a11y_label: impl Into<SharedString>,
    current_month: FMonth,
    compact: bool,
    on_pick: FPick,
) -> impl IntoElement
where
    FMonth: Fn() -> u8 + Copy + 'static,
    FPick: Fn(u8) + 'static,
{
    styled_select_dropdown(
        theme,
        a11y_label,
        month_select_items(),
        move || SharedString::from(current_month().clamp(1, 12).to_string()),
        move || SharedString::from(month_name(current_month().clamp(1, 12))),
        compact,
        move |val| {
            if let Ok(m) = val.parse::<u8>()
                && (1..=12).contains(&m)
            {
                on_pick(m);
            }
        },
    )
}

fn notice_timing_options(kind: ReminderType) -> Vec<(SharedString, NoticeRule)> {
    if kind.is_annual() {
        vec![
            (SharedString::from("on"), NoticeRule::on("09:00")),
            (
                SharedString::from("d1"),
                NoticeRule::before_days(1, "09:00"),
            ),
            (
                SharedString::from("d3"),
                NoticeRule::before_days(3, "09:00"),
            ),
            (
                SharedString::from("d7"),
                NoticeRule::before_days(7, "09:00"),
            ),
            (
                SharedString::from("w2"),
                NoticeRule::before_weeks(2, "09:00"),
            ),
        ]
    } else if kind == ReminderType::Alarm {
        vec![
            (SharedString::from("at"), NoticeRule::at()),
            (SharedString::from("m5"), NoticeRule::before_minutes(5)),
            (SharedString::from("m15"), NoticeRule::before_minutes(15)),
            (SharedString::from("a5"), NoticeRule::after_minutes(5)),
        ]
    } else {
        vec![
            (SharedString::from("at"), NoticeRule::at()),
            (SharedString::from("m5"), NoticeRule::before_minutes(5)),
            (SharedString::from("m15"), NoticeRule::before_minutes(15)),
            (SharedString::from("m30"), NoticeRule::before_minutes(30)),
            (SharedString::from("h1"), NoticeRule::before_hours(1)),
            (
                SharedString::from("d1"),
                NoticeRule::before_days(1, "09:00"),
            ),
        ]
    }
}

fn notice_rule_option_key(kind: ReminderType, rule: &NoticeRule) -> SharedString {
    if rule.unit == NoticeUnit::Custom {
        return SharedString::from("custom");
    }
    if let Some((key, _)) = notice_timing_options(kind)
        .into_iter()
        .find(|(_, preset)| preset == rule)
    {
        return key;
    }
    SharedString::from("current")
}

fn render_reminder_dialog(
    store: AppStore,
    reminder_id: Option<String>,
    default_date: Option<String>,
) -> AnyElement {
    let theme = store.theme;
    let existing = reminder_id.as_deref().and_then(|id| {
        store
            .reminders
            .with_untracked(|list| list.iter().find(|r| r.id == id).cloned())
    });

    let now = store.now_ms.get_untracked();
    let fallback_date = default_date
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| add_days_iso(&today_iso_at(now), 1));
    let init_kind = existing.as_ref().map_or(ReminderType::Reminder, |r| r.kind);
    let init_date = existing.as_ref().map_or(fallback_date, |r| r.date.clone());
    let h24_init = store.settings.with_untracked(|s| s.h24);
    let init_time = existing.as_ref().map_or_else(
        || format_time_of_day(Some(540), h24_init),
        |r| {
            parse_hm(&r.time_hm).map_or_else(
                || r.time_hm.clone(),
                |m| format_time_of_day(Some(m), h24_init),
            )
        },
    );
    let init_month = parse_iso_date(&init_date).map_or(1_u8, |d| d.month);
    let init_md = parse_iso_date(&init_date).map_or(1_u8, |d| d.day);

    let kind_sig = signal(init_kind);
    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |r| r.title.clone()),
    );
    let date_sig = signal(init_date);
    let time_sig = signal(init_time);
    let rem_date_picker_open = signal(false);
    let rem_time_picker_open = signal(false);
    let month_sig = signal(init_month);
    let md_sig = signal(init_md.to_string());
    let year_sig = signal(
        existing
            .as_ref()
            .and_then(|r| r.year)
            .map_or_else(String::new, |y| y.to_string()),
    );
    let duration_sig = signal(
        existing
            .as_ref()
            .and_then(|r| r.duration_min)
            .unwrap_or(60)
            .to_string(),
    );
    let location_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |r| r.location.clone()),
    );
    let repeat_sig = signal(existing.as_ref().map_or(RepeatRule::Once, |r| r.repeat));
    let next_rule_id = stored(1_u64);
    let alloc_rule = move |rule: NoticeRule| -> DraftNoticeRule {
        let id = next_rule_id.get();
        next_rule_id.replace(id + 1);
        make_draft_rule(id, rule)
    };
    let initial_rules: Vec<NoticeRule> = existing.as_ref().map_or_else(
        || notification_defaults(init_kind),
        |r| {
            if r.rules.is_empty() {
                notification_defaults(r.kind)
            } else {
                r.rules.clone()
            }
        },
    );
    let rules_sig = signal(
        initial_rules
            .into_iter()
            .map(alloc_rule)
            .collect::<Vec<_>>(),
    );
    let err_sig = signal(String::new());

    let heading = if existing.is_some() {
        "Edit reminder"
    } else {
        "New reminder"
    };
    let ok_label = if existing.is_some() {
        "Save changes"
    } else {
        "Save reminder"
    };

    // 6-type grid picker
    let mut type_grid = view().w_full().flex_row().gap(px(6.0));
    for kind in ReminderType::all() {
        let is_sel = move || kind_sig.get() == kind;
        let tone = kind.tone();
        type_grid = type_grid.child(
            button()
                .accessibility_label(kind.label())
                .selected(is_sel)
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    if kind_sig.get_untracked() != kind {
                        kind_sig.set(kind);
                        if kind.is_annual() {
                            repeat_sig.set(RepeatRule::Yearly);
                        } else if repeat_sig.get_untracked() == RepeatRule::Yearly {
                            repeat_sig.set(RepeatRule::Once);
                        }
                        rules_sig.set(
                            notification_defaults(kind)
                                .into_iter()
                                .map(alloc_rule)
                                .collect(),
                        );
                    }
                })
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(60.0))
                .py(px(8.0))
                .px(px(4.0))
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .rounded(px(11.0))
                .border_1()
                .border_color(move || {
                    let p = theme.get().palette();
                    if is_sel() { tone.tone() } else { p.line }
                })
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel() { tone.wash_for(&p) } else { p.base }
                })
                .child(icon(kind.icon(), 18.0, move || {
                    let p = theme.get().palette();
                    if is_sel() { tone.deep_for(&p) } else { p.muted }
                }))
                .child(
                    text(kind.label())
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .text_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { tone.deep_for(&p) } else { p.muted }
                        }),
                ),
        );
    }

    let existing_id = existing.as_ref().map(|r| r.id.clone());
    let build_draft = move || -> ReminderItem {
        let kind = kind_sig.get_untracked();
        let annual = kind.is_annual();
        let date = if annual {
            let m = month_sig.get_untracked().clamp(1, 12);
            let max_d = month_days(2000, m);
            let day = md_sig
                .get_untracked()
                .trim()
                .parse::<u8>()
                .unwrap_or(1)
                .clamp(1, max_d);
            format!("2000-{m:02}-{day:02}")
        } else {
            date_sig.get_untracked().trim().to_owned()
        };
        let time_hm = if annual {
            "00:00".to_owned()
        } else {
            let raw = time_sig.get_untracked();
            parse_hm(&raw).map_or_else(|| raw.trim().to_owned(), format_hm)
        };
        let year = if annual {
            year_sig.get_untracked().trim().parse::<i32>().ok()
        } else {
            None
        };
        let duration_min = if kind == ReminderType::Event {
            duration_sig.get_untracked().trim().parse::<u16>().ok()
        } else {
            None
        };
        let title_raw = title_sig.get_untracked().trim().to_owned();
        let title = if title_raw.is_empty() && kind == ReminderType::Alarm {
            "Alarm".to_owned()
        } else {
            title_raw
        };
        ReminderItem {
            id: reminder_id.clone().unwrap_or_default(),
            kind,
            title,
            date,
            time_hm,
            duration_min,
            location: if kind == ReminderType::Event {
                location_sig.get_untracked().trim().to_owned()
            } else {
                String::new()
            },
            year,
            repeat: if annual {
                RepeatRule::Yearly
            } else if kind == ReminderType::Task {
                RepeatRule::Once
            } else {
                repeat_sig.get_untracked()
            },
            rules: rules_sig
                .get_untracked()
                .into_iter()
                .map(|draft_rule| {
                    let mut r = draft_rule.rule.get_untracked();
                    if let Some(min) = parse_hm(&r.time_hm) {
                        r.time_hm = format_hm(min);
                    }
                    r
                })
                .collect(),
            done: existing.as_ref().is_some_and(|r| r.done),
            task_id: existing.as_ref().and_then(|r| r.task_id.clone()),
            skips: existing.as_ref().map_or_else(Vec::new, |r| r.skips.clone()),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: store.now_ms.get_untracked(),
        }
    };

    // Dynamic fields area per reminder type
    let dynamic_fields = dynamic(move || {
        let kind = kind_sig.get();
        let annual = kind.is_annual();

        let title_field = field_group(
            theme,
            if kind == ReminderType::Alarm {
                "Alarm label (optional)"
            } else {
                kind.title_prompt()
            },
            text_input(
                theme,
                if kind == ReminderType::Alarm {
                    "Alarm"
                } else {
                    kind.title_prompt()
                },
                title_sig,
                |_| {},
            ),
        );

        let schedule_fields = if annual {
            let month_picker = month_dropdown(
                theme,
                "Month",
                move || month_sig.get(),
                false,
                move |m| {
                    month_sig.set(m);
                    let max_d = month_days(2000, m);
                    if let Ok(cur_d) = md_sig.get_untracked().trim().parse::<u8>()
                        && cur_d > max_d
                    {
                        md_sig.set(format!("{max_d:02}"));
                    }
                },
            );

            view()
                .w_full()
                .flex_row()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_1()
                        .child(field_group(theme, "Month", month_picker)),
                )
                .child(view().w(px(76.0)).child(field_group(
                    theme,
                    "Day",
                    text_input(theme, "15", md_sig, |_| {}),
                )))
                .child(view().flex_1().child(field_group(
                    theme,
                    if kind == ReminderType::Birthday {
                        "Birth year (optional)"
                    } else {
                        "First year (optional)"
                    },
                    text_input(theme, "YYYY", year_sig, |_| {}),
                )))
                .into_element()
        } else {
            let mut repeat_chips = view().w_full().flex_row().flex_wrap().gap(px(6.0));
            for rule in RepeatRule::all() {
                let is_sel = move || repeat_sig.get() == rule;
                repeat_chips = repeat_chips.child(
                    button()
                        .accessibility_label(rule.label())
                        .selected(is_sel)
                        .cursor(Cursor::Pointer)
                        .on_press(move || repeat_sig.set(rule))
                        .px(px(9.0))
                        .py(px(5.0))
                        .rounded(px(radius::CHIP))
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.accent } else { p.line }
                        })
                        .bg(move || {
                            let p = theme.get().palette();
                            if is_sel() { p.tint } else { p.base }
                        })
                        .child(
                            text(rule.label())
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || {
                                    let p = theme.get().palette();
                                    if is_sel() { p.accent } else { p.text }
                                }),
                        ),
                );
            }

            let mut col = view()
                .w_full()
                .gap(px(10.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .gap(px(10.0))
                        .child(view().w(px(172.0)).flex_shrink(0.0).child(field_group(
                            theme,
                            if kind == ReminderType::Task {
                                "Due date"
                            } else {
                                "Date"
                            },
                            date_input_with_toggle(
                                theme,
                                date_sig,
                                rem_date_picker_open,
                                Some(rem_time_picker_open),
                                |_| {},
                            ),
                        )))
                        .child(view().flex_1().min_w(px(0.0)).child(field_group(
                            theme,
                            if kind == ReminderType::Task {
                                "Due time"
                            } else if kind == ReminderType::Event {
                                "Start time"
                            } else {
                                "Time"
                            },
                            time_input_with_toggle(
                                theme,
                                "9:00 AM",
                                time_sig,
                                rem_time_picker_open,
                                Some(rem_date_picker_open),
                            ),
                        ))),
                )
                .child(date_picker_panel(
                    theme,
                    date_sig,
                    store.today.get_untracked(),
                    rem_date_picker_open,
                ))
                .child(time_picker_panel(
                    theme,
                    time_sig,
                    false,
                    rem_time_picker_open,
                ));
            if kind == ReminderType::Event {
                col = col
                    .child(field_group(
                        theme,
                        "Duration (minutes)",
                        text_input(theme, "60", duration_sig, |_| {}),
                    ))
                    .child(field_group(
                        theme,
                        "Location (optional)",
                        text_input(theme, "Room or meeting link", location_sig, |_| {}),
                    ));
            }
            if kind != ReminderType::Task {
                col = col.child(field_group(theme, "Repeat", repeat_chips));
            }
            col.into_element()
        };

        view()
            .w_full()
            .gap(px(10.0))
            .child(title_field)
            .child(schedule_fields)
    });

    // Live reminder preview line
    let build_draft_preview = build_draft.clone();
    let preview_row = view()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .child(icon(IconKind::CalendarClock, 15.0, move || {
            theme.get().palette().accent
        }))
        .child(
            text(move || {
                // Subscribe to signals so preview updates live
                let _ = (
                    kind_sig.get(),
                    date_sig.get(),
                    time_sig.get(),
                    month_sig.get(),
                    md_sig.get(),
                    repeat_sig.get(),
                );
                let draft = build_draft_preview();
                if parse_iso_date(&draft.date).is_none()
                    || (!draft.kind.is_annual() && parse_hm(&draft.time_hm).is_none())
                {
                    return "Choose a valid date and time.".to_owned();
                }
                let now = store.now_ms.get();
                let d = reminder_next_day(&draft, now).unwrap_or_else(|| draft.date.clone());
                format!(
                    "{} | {}",
                    time_to_reminder(&draft, &d, now, false),
                    format_long_date(&d)
                )
            })
            .text_size(px(12.5))
            .text_color(move || theme.get().palette().text),
        );

    // Multi-notification rules list (with dropdown presets + manual Month / Day / Time)
    let build_draft_add = build_draft.clone();
    let build_draft_rules = build_draft.clone();
    let notifications_section = view()
        .w_full()
        .pt(px(10.0))
        .border_t_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(9.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(
                    text("Notifications")
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(count_pill(theme, move || {
                    rules_sig.with(Vec::len).to_string()
                }))
                .child(view().flex_1())
                .child(
                    button()
                        .accessibility_label("Add notification")
                        .cursor(Cursor::Pointer)
                        .on_press(move || {
                            let draft = build_draft_add();
                            let now_val = store.now_ms.get_untracked();
                            let occ = reminder_next_day(&draft, now_val)
                                .unwrap_or_else(|| draft.date.clone());
                            let used: BTreeSet<i64> = draft
                                .rules
                                .iter()
                                .map(|r| reminder_alert_instant_ms(&draft, &occ, r))
                                .collect();
                            let candidates: Vec<NoticeRule> = if draft.kind.is_annual() {
                                vec![
                                    NoticeRule::before_days(1, "09:00"),
                                    NoticeRule::before_days(3, "09:00"),
                                    NoticeRule::before_weeks(1, "09:00"),
                                    NoticeRule::on("09:00"),
                                ]
                            } else if draft.kind == ReminderType::Alarm {
                                vec![
                                    NoticeRule::before_minutes(5),
                                    NoticeRule::after_minutes(5),
                                    NoticeRule::before_minutes(15),
                                    NoticeRule::at(),
                                ]
                            } else {
                                vec![
                                    NoticeRule::before_minutes(15),
                                    NoticeRule::before_hours(1),
                                    NoticeRule::before_days(1, "09:00"),
                                    NoticeRule::before_minutes(30),
                                    NoticeRule::at(),
                                ]
                            };
                            let seed_rule = candidates
                                .into_iter()
                                .find(|cand| {
                                    !used.contains(&reminder_alert_instant_ms(&draft, &occ, cand))
                                })
                                .unwrap_or_else(|| {
                                    let n = (draft.rules.len() as u32 + 2) * 2;
                                    if draft.kind.is_annual() {
                                        NoticeRule::before_days(n, "09:00")
                                    } else {
                                        NoticeRule::before_minutes(n * 5)
                                    }
                                });
                            let fire_ms = reminder_alert_instant_ms(&draft, &occ, &seed_rule);
                            let custom_rule =
                                NoticeRule::custom(today_iso_at(fire_ms), local_hm_at(fire_ms));
                            let entry = alloc_rule(custom_rule);
                            rules_sig.update(|list| list.push(entry));
                        })
                        .px(px(8.0))
                        .py(px(4.0))
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .rounded(px(radius::CHIP))
                        .hover(move |s| s.bg(move || theme.get().palette().tint))
                        .child(icon(IconKind::Plus, 14.0, move || {
                            theme.get().palette().accent
                        }))
                        .child(
                            text("Add notification")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().accent),
                        ),
                ),
        )
        .child(view().w_full().gap(px(8.0)).child(each(
            move || rules_sig.get(),
            |item| item.id,
            move |item_sig, _idx| {
                let entry = item_sig.get_untracked();
                let entry_id = entry.id;
                let rule_sig = entry.rule;
                let day_text = entry.day_text;
                let time_text = entry.time_text;
                let lead_amount_text = entry.lead_amount_text;
                let custom_lead_open = entry.custom_lead_open;
                let build_draft_pick = build_draft_rules.clone();
                let build_draft_fire = build_draft_rules.clone();
                let build_draft_month = build_draft_rules.clone();
                let build_draft_day = build_draft_rules.clone();

                let timing_dropdown = dynamic(move || {
                    let kind = kind_sig.get();
                    let cur_rule = rule_sig.get_untracked();
                    let presets = notice_timing_options(kind);
                    let mut select_items: Vec<SelectItem> = presets
                        .iter()
                        .map(|(k, r)| SelectItem::new(k.clone(), r.label(kind)))
                        .collect();
                    if notice_rule_option_key(kind, &cur_rule) == "current" {
                        select_items.insert(0, SelectItem::new("current", cur_rule.label(kind)));
                    }
                    select_items.push(SelectItem::new("custom_lead", "Custom lead time"));
                    select_items.push(SelectItem::new("custom", "Custom date & time"));

                    let build_draft_pick = build_draft_pick.clone();
                    let presets_for_pick = presets.clone();
                    styled_select_dropdown(
                        theme,
                        "Notification timing",
                        select_items,
                        move || {
                            if custom_lead_open.get() {
                                return SharedString::from("custom_lead");
                            }
                            let k = kind_sig.get();
                            rule_sig.with(|r| notice_rule_option_key(k, r))
                        },
                        move || {
                            let k = kind_sig.get();
                            SharedString::from(rule_sig.with(|r| r.label(k)))
                        },
                        true,
                        move |chosen_key| {
                            if chosen_key == "custom" {
                                custom_lead_open.set(false);
                                let draft = build_draft_pick();
                                let now_val = store.now_ms.get_untracked();
                                let occ = reminder_next_day(&draft, now_val)
                                    .unwrap_or_else(|| draft.date.clone());
                                let cur = rule_sig.get_untracked();
                                let (iso, hm) = if cur.unit == NoticeUnit::Custom
                                    && let Some(cd) = cur.custom_date.clone()
                                {
                                    (cd, cur.time_hm)
                                } else {
                                    let fire_ms = reminder_alert_instant_ms(&draft, &occ, &cur);
                                    (today_iso_at(fire_ms), local_hm_at(fire_ms))
                                };
                                let day_num = parse_iso_date(&iso).map_or(1_u8, |d| d.day);
                                day_text.set(format!("{day_num:02}"));
                                time_text.set(hm.clone());
                                rule_sig.set(NoticeRule::custom(iso, hm));
                            } else if chosen_key == "custom_lead" {
                                custom_lead_open.set(true);
                                let cur = rule_sig.get_untracked();
                                let (unit, amount) = match cur.unit {
                                    NoticeUnit::Minutes
                                    | NoticeUnit::Hours
                                    | NoticeUnit::Days
                                    | NoticeUnit::Weeks
                                    | NoticeUnit::After => (cur.unit, cur.amount.max(1)),
                                    _ if kind.is_annual() => (NoticeUnit::Days, 3),
                                    _ => (NoticeUnit::Minutes, 15),
                                };
                                lead_amount_text.set(amount.to_string());
                                rule_sig.set(NoticeRule {
                                    unit,
                                    amount,
                                    time_hm: if cur.time_hm.is_empty() {
                                        "09:00".to_owned()
                                    } else {
                                        cur.time_hm
                                    },
                                    custom_date: None,
                                });
                            } else if let Some((_, preset)) =
                                presets_for_pick.iter().find(|(k, _)| *k == chosen_key)
                            {
                                custom_lead_open.set(false);
                                rule_sig.set(preset.clone());
                            }
                        },
                    )
                });

                let custom_lead_editor = when(
                    move || {
                        custom_lead_open.get()
                            || (rule_sig.with(|r| {
                                matches!(
                                    r.unit,
                                    NoticeUnit::Minutes
                                        | NoticeUnit::Hours
                                        | NoticeUnit::Days
                                        | NoticeUnit::Weeks
                                        | NoticeUnit::After
                                )
                            }) && notice_rule_option_key(kind_sig.get(), &rule_sig.get())
                                == "current")
                    },
                    move || {
                        let unit_items = vec![
                            SelectItem::new("min", "Minutes before"),
                            SelectItem::new("hr", "Hours before"),
                            SelectItem::new("day", "Days before"),
                            SelectItem::new("wk", "Weeks before"),
                            SelectItem::new("after", "Minutes after"),
                        ];
                        let unit_picker = styled_select_dropdown(
                            theme,
                            "Notification lead unit",
                            unit_items,
                            move || {
                                SharedString::from(match rule_sig.with(|r| r.unit) {
                                    NoticeUnit::Hours => "hr",
                                    NoticeUnit::Days => "day",
                                    NoticeUnit::Weeks => "wk",
                                    NoticeUnit::After => "after",
                                    _ => "min",
                                })
                            },
                            move || {
                                SharedString::from(match rule_sig.with(|r| r.unit) {
                                    NoticeUnit::Hours => "Hours before",
                                    NoticeUnit::Days => "Days before",
                                    NoticeUnit::Weeks => "Weeks before",
                                    NoticeUnit::After => "Minutes after",
                                    _ => "Minutes before",
                                })
                            },
                            true,
                            move |key| {
                                let next_unit = match key.as_ref() {
                                    "hr" => NoticeUnit::Hours,
                                    "day" => NoticeUnit::Days,
                                    "wk" => NoticeUnit::Weeks,
                                    "after" => NoticeUnit::After,
                                    _ => NoticeUnit::Minutes,
                                };
                                rule_sig.update(|r| {
                                    r.unit = next_unit;
                                    if r.amount == 0 {
                                        r.amount = 1;
                                        lead_amount_text.set("1".to_owned());
                                    }
                                    r.custom_date = None;
                                });
                            },
                        );

                        let amount_input = input()
                            .label("Notification lead amount")
                            .placeholder("15")
                            .value(move || lead_amount_text.get())
                            .select_text_on_focus(true)
                            .on_change(move |v: &str| {
                                lead_amount_text.set(v.to_owned());
                                if let Ok(amt) = v.trim().parse::<u32>()
                                    && (1..=999).contains(&amt)
                                {
                                    rule_sig.update(|r| r.amount = amt);
                                }
                            })
                            .w_full()
                            .h(px(34.0))
                            .px(px(9.0))
                            .rounded(px(8.0))
                            .bg(move || theme.get().palette().panel)
                            .border_1()
                            .border_color(move || theme.get().palette().line)
                            .text_size(px(12.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink)
                            .placeholder_color(move || theme.get().palette().muted);

                        view()
                            .w_full()
                            .pl(px(22.0))
                            .pt(px(4.0))
                            .flex_row()
                            .items_end()
                            .gap(px(8.0))
                            .child(
                                view()
                                    .w(px(84.0))
                                    .gap(px(3.0))
                                    .child(
                                        text("Amount")
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().muted),
                                    )
                                    .child(amount_input),
                            )
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(130.0))
                                    .gap(px(3.0))
                                    .child(
                                        text("Unit")
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().muted),
                                    )
                                    .child(unit_picker),
                            )
                    },
                );

                let custom_editor = when(
                    move || rule_sig.with(|r| r.unit == NoticeUnit::Custom),
                    move || {
                        let build_draft_month = build_draft_month.clone();
                        let build_draft_day = build_draft_day.clone();

                        let custom_month_picker = month_dropdown(
                            theme,
                            "Notification month",
                            move || {
                                rule_sig.with(|r| {
                                    r.custom_date
                                        .as_deref()
                                        .and_then(parse_iso_date)
                                        .map_or(1_u8, |d| d.month)
                                })
                            },
                            true,
                            move |new_m| {
                                let draft = build_draft_month();
                                let occ = reminder_next_day(&draft, store.now_ms.get_untracked())
                                    .unwrap_or_else(|| draft.date.clone());
                                let fallback_year = parse_iso_date(&occ).map_or(2026, |d| d.year);
                                let mut cur_r = rule_sig.get_untracked();
                                let cur_date =
                                    cur_r.custom_date.as_deref().and_then(parse_iso_date);
                                let y = cur_date.map_or(fallback_year, |d| d.year);
                                let max_d = month_days(y, new_m);
                                let raw_d = day_text
                                    .get_untracked()
                                    .trim()
                                    .parse::<u8>()
                                    .unwrap_or_else(|_| cur_date.map_or(1, |d| d.day));
                                let clamped_d = raw_d.clamp(1, max_d);
                                if raw_d > max_d {
                                    day_text.set(format!("{clamped_d:02}"));
                                }
                                cur_r.custom_date =
                                    Some(format!("{y:04}-{new_m:02}-{clamped_d:02}"));
                                rule_sig.set(cur_r);
                            },
                        );

                        let custom_day_input = input()
                            .label("Notification day")
                            .placeholder("01")
                            .value(move || day_text.get())
                            .select_text_on_focus(true)
                            .on_change(move |v: &str| {
                                let s = v.to_owned();
                                day_text.set(s.clone());
                                if let Ok(d_val) = s.trim().parse::<u8>()
                                    && (1..=31).contains(&d_val)
                                {
                                    let draft = build_draft_day();
                                    let occ =
                                        reminder_next_day(&draft, store.now_ms.get_untracked())
                                            .unwrap_or_else(|| draft.date.clone());
                                    let fallback = parse_iso_date(&occ);
                                    let mut cur_r = rule_sig.get_untracked();
                                    let cur_date = cur_r
                                        .custom_date
                                        .as_deref()
                                        .and_then(parse_iso_date)
                                        .or(fallback);
                                    let y = cur_date.map_or(2026, |d| d.year);
                                    let m = cur_date.map_or(1, |d| d.month);
                                    let clamped = d_val.clamp(1, month_days(y, m));
                                    cur_r.custom_date = Some(format!("{y:04}-{m:02}-{clamped:02}"));
                                    rule_sig.set(cur_r);
                                }
                            })
                            .w_full()
                            .h(px(34.0))
                            .px(px(9.0))
                            .rounded(px(8.0))
                            .bg(move || theme.get().palette().panel)
                            .border_1()
                            .border_color(move || theme.get().palette().line)
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().ink)
                            .placeholder_color(move || theme.get().palette().muted);

                        let custom_time_input = input()
                            .label("Notification time")
                            .placeholder("09:00")
                            .value(move || time_text.get())
                            .select_text_on_focus(true)
                            .on_change(move |v: &str| {
                                let s = v.to_owned();
                                time_text.set(s.clone());
                                if let Some(min) = parse_hm(&s) {
                                    rule_sig.update(|r| r.time_hm = format_hm(min));
                                }
                            })
                            .w_full()
                            .h(px(34.0))
                            .px(px(9.0))
                            .rounded(px(8.0))
                            .bg(move || theme.get().palette().panel)
                            .border_1()
                            .border_color(move || theme.get().palette().line)
                            .text_size(px(12.5))
                            .text_color(move || theme.get().palette().ink)
                            .placeholder_color(move || theme.get().palette().muted);

                        view()
                            .w_full()
                            .pl(px(22.0))
                            .pt(px(4.0))
                            .flex_row()
                            .items_end()
                            .gap(px(8.0))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(120.0))
                                    .gap(px(3.0))
                                    .child(
                                        text("Month")
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().muted),
                                    )
                                    .child(custom_month_picker),
                            )
                            .child(
                                view()
                                    .w(px(64.0))
                                    .gap(px(3.0))
                                    .child(
                                        text("Day")
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().muted),
                                    )
                                    .child(custom_day_input),
                            )
                            .child(
                                view()
                                    .w(px(164.0))
                                    .flex_shrink(0.0)
                                    .gap(px(3.0))
                                    .child(
                                        text("Time")
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().muted),
                                    )
                                    .child(
                                        view()
                                            .w_full()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(
                                                view()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .child(custom_time_input),
                                            )
                                            .child(am_pm_toggle_with_hook(
                                                theme,
                                                time_text,
                                                true,
                                                move |min| {
                                                    rule_sig.update(|r| r.time_hm = format_hm(min));
                                                },
                                            )),
                                    ),
                            )
                    },
                );

                view()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .gap(px(5.0))
                    .rounded(px(radius::CONTROL))
                    .bg(move || theme.get().palette().well)
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon(IconKind::Bell, 14.0, move || {
                                theme.get().palette().muted
                            }))
                            .child(view().flex_1().min_w(px(0.0)).child(timing_dropdown))
                            .child(when(
                                move || rules_sig.with(Vec::len) > 1,
                                move || {
                                    icon_button(
                                        theme,
                                        IconKind::X,
                                        14.0,
                                        "Remove notification",
                                        false,
                                        move || {
                                            rules_sig.update(|list| {
                                                if list.len() > 1 {
                                                    list.retain(|x| x.id != entry_id);
                                                }
                                            });
                                        },
                                    )
                                },
                            )),
                    )
                    .child(custom_lead_editor)
                    .child(custom_editor)
                    .child(
                        text(move || {
                            let _ = (
                                kind_sig.get(),
                                date_sig.get(),
                                time_sig.get(),
                                month_sig.get(),
                                md_sig.get(),
                                repeat_sig.get(),
                            );
                            let r = rule_sig.get();
                            let draft = build_draft_fire();
                            let now = store.now_ms.get();
                            let h24 = store.settings.with(|s| s.h24);
                            let occ_day = reminder_next_day(&draft, now)
                                .unwrap_or_else(|| draft.date.clone());
                            if r.unit == NoticeUnit::Custom {
                                let raw_day = day_text.get();
                                let raw_time = time_text.get();
                                let parsed_day = raw_day.trim().parse::<u8>().ok();
                                let custom_iso =
                                    r.custom_date.as_deref().unwrap_or(occ_day.as_str());
                                let resolved =
                                    resolve_custom_notice_date(&draft, &occ_day, custom_iso);
                                let max_d = parse_iso_date(&resolved)
                                    .map_or(31, |d| month_days(d.year, d.month));
                                if parsed_day.is_none_or(|d| d == 0 || d > max_d)
                                    || parse_hm(&raw_time).is_none()
                                {
                                    return "Enter a valid day and time (HH:MM or H:MM AM/PM)."
                                        .to_owned();
                                }
                            }
                            let fire_ms = reminder_alert_instant_ms(&draft, &occ_day, &r);
                            format_date_clock(fire_ms, h24)
                        })
                        .pl(px(22.0))
                        .text_size(px(11.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().muted),
                    )
            },
        )));

    let submit = move || {
        let draft = build_draft();
        if draft.title.trim().is_empty() && draft.kind != ReminderType::Alarm {
            err_sig.set("Enter a name.".to_owned());
            return;
        }
        if parse_iso_date(&draft.date).is_none() {
            err_sig.set("Choose a valid date (YYYY-MM-DD).".to_owned());
            return;
        }
        if !draft.kind.is_annual() && parse_hm(&draft.time_hm).is_none() {
            err_sig.set("Choose a valid time (HH:MM or H:MM AM/PM).".to_owned());
            return;
        }
        if draft.rules.is_empty() {
            err_sig.set("Choose at least one notification.".to_owned());
            return;
        }
        for entry in rules_sig.get_untracked() {
            let r = entry.rule.get_untracked();
            if r.unit == NoticeUnit::Custom {
                let raw_day = entry.day_text.get_untracked();
                let raw_time = entry.time_text.get_untracked();
                let Some(cd) = r.custom_date.as_deref().and_then(parse_iso_date) else {
                    err_sig.set("Choose a valid notification month and day.".to_owned());
                    return;
                };
                let max_d = month_days(cd.year, cd.month);
                if raw_day.trim().parse::<u8>().is_err_and(|_| true)
                    || raw_day
                        .trim()
                        .parse::<u8>()
                        .is_ok_and(|d| d == 0 || d > max_d)
                {
                    err_sig.set(format!(
                        "Enter a day between 1 and {max_d} for {}.",
                        month_name(cd.month)
                    ));
                    return;
                }
                if parse_hm(&raw_time).is_none() {
                    err_sig
                        .set("Choose a valid notification time (HH:MM or H:MM AM/PM).".to_owned());
                    return;
                }
            }
        }
        store.upsert_reminder(draft);
        store.close_dialog();
    };

    let del_btn = existing_id.map(|rid| {
        danger_delete_button(theme, "Delete reminder", move || {
            store.delete_reminder(&rid);
            store.close_dialog();
        })
    });

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(type_grid)
        .child(dynamic_fields)
        .child(preview_row)
        .child(notifications_section)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .child(icon(IconKind::Info, 14.0, move || {
                    theme.get().palette().muted
                }))
                .child(
                    text("Alerts work while the planner is open and active.")
                        .text_size(px(12.0))
                        .text_color(move || theme.get().palette().muted),
                ),
        )
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, del_btn, ok_label, submit));

    dialog_shell(store, heading, body).into_element()
}

fn render_focus_duration_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let (init_secs, is_used) = store.focus.with_untracked(|f| (f.length_secs, f.is_used()));
    let init_h = init_secs / 3600;
    let init_m = (init_secs % 3600) / 60;
    let init_s = init_secs % 60;

    let hrs_sig = signal(init_h.to_string());
    let min_sig = signal(init_m.to_string());
    let sec_sig = signal(init_s.to_string());
    let err_sig = signal(String::new());

    let parse_total_secs = move || -> Result<u64, String> {
        let parse_part = |raw: &str, name: &str| -> Result<u64, String> {
            let t = raw.trim();
            if t.is_empty() {
                return Ok(0);
            }
            t.parse::<u64>()
                .map_err(|_| format!("Enter a valid whole number for {name}."))
        };
        let h = parse_part(&hrs_sig.get_untracked(), "hours")?;
        let m = parse_part(&min_sig.get_untracked(), "minutes")?;
        let s = parse_part(&sec_sig.get_untracked(), "seconds")?;
        let total = h
            .saturating_mul(3600)
            .saturating_add(m.saturating_mul(60))
            .saturating_add(s);
        if total == 0 || total > 24 * 3600 {
            return Err("Enter a duration between 1 second and 24 hours.".to_owned());
        }
        Ok(total)
    };

    let submit = move || match parse_total_secs() {
        Ok(total_secs) => {
            store.set_focus_duration_secs(total_secs);
            store.close_dialog();
        }
        Err(msg) => err_sig.set(msg),
    };

    let set_hms = move |h: u64, m: u64, s: u64| {
        hrs_sig.set(h.to_string());
        min_sig.set(m.to_string());
        sec_sig.set(s.to_string());
        err_sig.set(String::new());
    };

    let fields_row = view()
        .w_full()
        .flex_row()
        .items_end()
        .gap(px(8.0))
        .child(view().flex_1().min_w(px(0.0)).child(field_group(
            theme,
            "Hours",
            numeric_input(theme, "0", hrs_sig, move |_| submit()),
        )))
        .child(
            text(":")
                .pb(px(10.0))
                .text_size(px(18.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || theme.get().palette().muted),
        )
        .child(view().flex_1().min_w(px(0.0)).child(field_group(
            theme,
            "Minutes",
            numeric_input(theme, "25", min_sig, move |_| submit()),
        )))
        .child(
            text(":")
                .pb(px(10.0))
                .text_size(px(18.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || theme.get().palette().muted),
        )
        .child(view().flex_1().min_w(px(0.0)).child(field_group(
            theme,
            "Seconds",
            numeric_input(theme, "0", sec_sig, move |_| submit()),
        )));

    let live_summary = text(move || {
        let h = hrs_sig.get().trim().parse::<u64>().unwrap_or(0);
        let m = min_sig.get().trim().parse::<u64>().unwrap_or(0);
        let s = sec_sig.get().trim().parse::<u64>().unwrap_or(0);
        let total = h
            .saturating_mul(3600)
            .saturating_add(m.saturating_mul(60))
            .saturating_add(s);
        let nh = total / 3600;
        let nm = (total % 3600) / 60;
        let ns = total % 60;
        if total == 0 {
            "Total: 0s (minimum 1 second)".to_owned()
        } else if total > 24 * 3600 {
            "Maximum focus duration is 24 hours".to_owned()
        } else if nh > 0 {
            format!("Total: {nh}h {nm:02}m {ns:02}s")
        } else if ns > 0 {
            format!("Total: {nm}m {ns:02}s")
        } else {
            format!("Total: {nm}m")
        }
    })
    .text_size(px(12.5))
    .font_weight(FontWeight::MEDIUM)
    .tabular_nums()
    .text_color(move || theme.get().palette().muted);

    let mut presets = view().w_full().flex_row().flex_wrap().gap(px(6.0));
    for (label, h, m, s) in [
        ("5m", 0_u64, 5_u64, 0_u64),
        ("15m", 0, 15, 0),
        ("25m", 0, 25, 0),
        ("50m", 0, 50, 0),
        ("1h", 1, 0, 0),
        ("1h 30m", 1, 30, 0),
        ("2h", 2, 0, 0),
    ] {
        presets = presets.child(subtle_button(theme, None, label, true, move || {
            set_hms(h, m, s);
        }));
    }

    let note = is_used.then(|| {
        text("This resets the current countdown.")
            .text_size(px(12.5))
            .text_color(move || theme.get().palette().muted)
    });

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(fields_row)
        .child(live_summary)
        .child(presets)
        .child(note)
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, "Apply", submit));

    dialog_shell(store, "Timer duration", body).into_element()
}

fn render_pick_focus_task_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let current_id = store.focus.with_untracked(|f| f.task_id.clone());
    let is_used = store.focus.with_untracked(|f| f.is_used());
    let tasks = store.tasks.with_untracked(|list| {
        list.iter()
            .filter(|t| !t.done || t.id == current_id)
            .take(15)
            .cloned()
            .collect::<Vec<_>>()
    });

    let mut list_col = view().w_full().gap(px(4.0));
    let is_open_sel = current_id.is_empty();
    list_col = list_col.child(
        button()
            .accessibility_label("Open focus session")
            .cursor(Cursor::Pointer)
            .on_press(move || {
                store.set_focus_task(String::new());
                store.close_dialog();
            })
            .w_full()
            .px(px(12.0))
            .py(px(10.0))
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .rounded(px(radius::CONTROL))
            .bg(move || {
                let p = theme.get().palette();
                if is_open_sel { p.tint } else { p.panel }
            })
            .hover(move |s| s.bg(move || theme.get().palette().well))
            .child(icon(
                if is_open_sel {
                    IconKind::CircleCheck
                } else {
                    IconKind::Circle
                },
                16.0,
                move || {
                    let p = theme.get().palette();
                    if is_open_sel { p.accent } else { p.muted }
                },
            ))
            .child(
                text("Open focus session")
                    .text_size(px(14.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme.get().palette().ink),
            ),
    );

    for t in tasks {
        let is_sel = t.id == current_id;
        let tid = t.id.clone();
        let label = format!("{} | {}", t.title, format_short_date(&t.day));
        list_col = list_col.child(
            button()
                .accessibility_label(label.clone())
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.set_focus_task(tid.clone());
                    store.close_dialog();
                })
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .rounded(px(radius::CONTROL))
                .bg(move || {
                    let p = theme.get().palette();
                    if is_sel { p.tint } else { p.panel }
                })
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .child(icon(
                    if is_sel {
                        IconKind::CircleCheck
                    } else {
                        IconKind::Circle
                    },
                    16.0,
                    move || {
                        let p = theme.get().palette();
                        if is_sel { p.accent } else { p.muted }
                    },
                ))
                .child(
                    text(label)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(13.5))
                        .text_color(move || theme.get().palette().ink),
                ),
        );
    }

    let body = view().w_full().gap(px(10.0)).child(list_col).child(when(
        move || is_used,
        move || {
            text("Switching saves the current session.")
                .text_size(px(12.5))
                .text_color(move || theme.get().palette().muted)
        },
    ));

    dialog_shell(store, "Focus on", body).into_element()
}

fn render_go_to_date_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let date_sig = signal(store.selected_day.get_untracked());
    let picker_open = signal(false);
    let err_sig = signal(String::new());

    let submit = move || {
        let d = date_sig.get_untracked().trim().to_owned();
        if parse_iso_date(&d).is_none() {
            err_sig.set("Choose a valid date (YYYY-MM-DD).".to_owned());
            return;
        }
        store.selected_day.set(d);
        store.close_dialog();
    };

    let today_btn = subtle_button(theme, None, "Today", true, move || {
        let t = store.today.get_untracked();
        store.selected_day.set(t);
        store.close_dialog();
    })
    .into_element();

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Date",
            date_input_with_toggle(theme, date_sig, picker_open, None, move |_| submit()),
        ))
        .child(date_picker_panel(
            theme,
            date_sig,
            store.today.get_untracked(),
            picker_open,
        ))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, Some(today_btn), "Go", submit));

    dialog_shell(store, "Go to date", body).into_element()
}

fn render_ambient_sound_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;

    let mut noise_grid = view().w_full().gap(px(6.0));
    for chunk in FocusSound::all().chunks(2) {
        let mut row = view().w_full().flex_row().gap(px(6.0));
        for &sound in chunk {
            let is_sel = move || store.focus.get().sound == sound;
            row = row.child(
                button()
                    .accessibility_label(sound.label())
                    .selected(is_sel)
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.set_focus_sound(sound))
                    .flex_1()
                    .min_w(px(0.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(radius::CONTROL))
                    .border_1()
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_sel() { p.accent } else { p.line }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_sel() { p.tint } else { p.panel }
                    })
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .child(dynamic(move || {
                        let sel = is_sel();
                        icon(
                            if sel {
                                IconKind::CircleCheck
                            } else {
                                IconKind::Circle
                            },
                            15.0,
                            move || {
                                let p = theme.get().palette();
                                if sel { p.accent } else { p.muted }
                            },
                        )
                    }))
                    .child(
                        text(sound.label())
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink),
                    ),
            );
        }
        noise_grid = noise_grid.child(row);
    }

    let mut brain_grid = view().w_full().gap(px(6.0));
    for chunk in FocusBrainwave::all().chunks(2) {
        let mut row = view().w_full().flex_row().gap(px(6.0));
        for &band in chunk {
            let is_sel = move || store.focus.get().brainwave == band;
            row = row.child(
                button()
                    .accessibility_label(band.label())
                    .selected(is_sel)
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.set_focus_brainwave(band))
                    .flex_1()
                    .min_w(px(0.0))
                    .px(px(11.0))
                    .py(px(9.0))
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .rounded(px(radius::CONTROL))
                    .border_1()
                    .border_color(move || {
                        let p = theme.get().palette();
                        if is_sel() { p.accent } else { p.line }
                    })
                    .bg(move || {
                        let p = theme.get().palette();
                        if is_sel() { p.tint } else { p.panel }
                    })
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .child(dynamic(move || {
                        let sel = is_sel();
                        icon(
                            if sel {
                                IconKind::CircleCheck
                            } else {
                                IconKind::Circle
                            },
                            14.0,
                            move || {
                                let p = theme.get().palette();
                                if sel { p.accent } else { p.muted }
                            },
                        )
                    }))
                    .child(
                        text(band.label())
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink),
                    ),
            );
        }
        brain_grid = brain_grid.child(row);
    }

    let noise_levels = nsh_ui::toggle_group()
        .variant(nsh_ui::ToggleVariant::Outline)
        .size(nsh_ui::Size::Sm)
        .value(move || {
            let cur = store.focus.get().noise_level;
            let nearest = [0_u8, 25, 50, 70, 100]
                .into_iter()
                .min_by_key(|&v| v.abs_diff(cur))
                .unwrap_or(70);
            Some(vec![SharedString::from(nearest.to_string())])
        })
        .on_change(move |vals: &Vec<SharedString>| {
            if let Some(v) = vals.first().and_then(|s| s.parse::<u8>().ok()) {
                store.set_focus_noise_level(v);
            }
        })
        .accessibility_label("Noise layer level")
        .child(nsh_ui::toggle_group_item().value("0").child("0%"))
        .child(nsh_ui::toggle_group_item().value("25").child("25%"))
        .child(nsh_ui::toggle_group_item().value("50").child("50%"))
        .child(nsh_ui::toggle_group_item().value("70").child("70%"))
        .child(nsh_ui::toggle_group_item().value("100").child("100%"));

    let binaural_levels = nsh_ui::toggle_group()
        .variant(nsh_ui::ToggleVariant::Outline)
        .size(nsh_ui::Size::Sm)
        .value(move || {
            let cur = store.focus.get().binaural_level;
            let nearest = [0_u8, 25, 45, 70, 100]
                .into_iter()
                .min_by_key(|&v| v.abs_diff(cur))
                .unwrap_or(45);
            Some(vec![SharedString::from(nearest.to_string())])
        })
        .on_change(move |vals: &Vec<SharedString>| {
            if let Some(v) = vals.first().and_then(|s| s.parse::<u8>().ok()) {
                store.set_focus_binaural_level(v);
            }
        })
        .accessibility_label("Binaural layer level")
        .child(nsh_ui::toggle_group_item().value("0").child("0%"))
        .child(nsh_ui::toggle_group_item().value("25").child("25%"))
        .child(nsh_ui::toggle_group_item().value("45").child("45%"))
        .child(nsh_ui::toggle_group_item().value("70").child("70%"))
        .child(nsh_ui::toggle_group_item().value("100").child("100%"));

    let summary_bar = view()
        .w_full()
        .px(px(12.0))
        .py(px(9.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .rounded(px(radius::CONTROL))
        .bg(move || theme.get().palette().base)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .child(
            text("Active mix")
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().muted),
        )
        .child(
            text(move || store.focus.get().sound_summary())
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        );

    let body = view()
        .w_full()
        .gap(px(14.0))
        .child(field_group(theme, "Noise color", noise_grid))
        .child(field_group(
            theme,
            "Brainwave entrainment (binaural beats)",
            brain_grid,
        ))
        .child(field_group(theme, "Noise volume", noise_levels))
        .child(field_group(theme, "Binaural volume", binaural_levels))
        .child(summary_bar)
        .child(
            view()
                .w_full()
                .pt(px(8.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .justify_end()
                .child(primary_button(theme, None, "Done", move || {
                    store.close_dialog();
                })),
        );

    dialog_shell(store, "Sound mixer", body).into_element()
}

fn render_milestone_dialog(store: AppStore, milestone_id: Option<String>) -> AnyElement {
    let theme = store.theme;
    let existing = milestone_id.as_deref().and_then(|id| {
        store
            .milestones
            .with_untracked(|list| list.iter().find(|m| m.id == id).cloned())
    });
    let default_date = add_days_iso(&store.today.get_untracked(), 25);

    let title_sig = signal(
        existing
            .as_ref()
            .map_or_else(String::new, |m| m.title.clone()),
    );
    let date_sig = signal(
        existing
            .as_ref()
            .map_or(default_date, |m| m.target_date.clone()),
    );
    let picker_open = signal(false);
    let project_sig: Signal<Option<String>> =
        signal(existing.as_ref().and_then(|m| m.project_id.clone()));
    let hours_sig = signal(existing.as_ref().map_or_else(
        || "40".to_owned(),
        |m| {
            ((m.target_minutes as f32) / 60.0)
                .max(1.0)
                .round()
                .to_string()
        },
    ));
    let tone_sig = signal(existing.as_ref().map_or(ProjectTone::Clay, |m| m.tone));
    let err_sig = signal(String::new());

    let mut project_items = vec![SelectItem::new("__all__", "All projects")];
    for p in store.projects.get_untracked() {
        project_items.push(SelectItem::new(p.id, p.title).group("Projects"));
    }

    let project_picker = nsh_ui::select()
        .items(project_items)
        .value(move || {
            let val = project_sig.get().unwrap_or_else(|| "__all__".to_owned());
            nsh_ui::SelectValue::Controlled(Some(SharedString::from(val)))
        })
        .on_change(move |val: &Option<SharedString>| {
            let next = val
                .as_deref()
                .filter(|v| *v != "__all__")
                .map(str::to_owned);
            project_sig.set(next);
        })
        .size(nsh_ui::Size::Sm)
        .accessibility_label("Milestone project");

    let mid_submit = milestone_id.clone();
    let submit = move || {
        let Ok(hours) = hours_sig.get_untracked().trim().parse::<f32>() else {
            err_sig.set("Enter target hours (for example 40).".to_owned());
            return;
        };
        if !hours.is_finite() || hours <= 0.0 || hours > 10_000.0 {
            err_sig.set("Enter target hours between 0.5 and 10000.".to_owned());
            return;
        }
        let target_minutes = (hours * 60.0).round().clamp(30.0, 600_000.0) as u32;
        match store.upsert_milestone(
            mid_submit.as_deref(),
            title_sig.get_untracked(),
            date_sig.get_untracked().trim().to_owned(),
            project_sig.get_untracked(),
            target_minutes,
            tone_sig.get_untracked(),
        ) {
            Ok(()) => store.close_dialog(),
            Err(msg) => err_sig.set(msg),
        }
    };

    let delete_btn = milestone_id.map(|mid| {
        danger_delete_button(theme, "Delete milestone", move || {
            store.delete_milestone(&mid);
            store.close_dialog();
        })
    });

    let heading = if existing.is_some() {
        "Edit milestone"
    } else {
        "New milestone"
    };
    let ok_label = if existing.is_some() {
        "Save milestone"
    } else {
        "Add milestone"
    };

    let submit_title = submit.clone();
    let submit_date = submit.clone();
    let submit_hours = submit.clone();
    let tone_picker = color_tone_picker(
        theme,
        store.tickmark_style,
        tone_sig,
        "Milestone color ",
        false,
    );

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(field_group(
            theme,
            "Milestone title",
            text_input(theme, "e.g. Thesis Defense", title_sig, move |_| {
                submit_title()
            }),
        ))
        .child(field_group(
            theme,
            "Target date",
            date_input_with_toggle(theme, date_sig, picker_open, None, move |_| submit_date()),
        ))
        .child(date_picker_panel(
            theme,
            date_sig,
            store.today.get_untracked(),
            picker_open,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .gap(px(12.0))
                .child(view().flex_1().min_w(px(0.0)).child(field_group(
                    theme,
                    "Linked project",
                    project_picker,
                )))
                .child(view().w(px(118.0)).flex_shrink(0.0).child(field_group(
                    theme,
                    "Target hours",
                    text_input(theme, "40", hours_sig, move |_| submit_hours()),
                ))),
        )
        .child(field_group(theme, "Accent color", tone_picker))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, delete_btn, ok_label, submit));

    dialog_shell(store, heading, body).into_element()
}

fn render_confirm_dialog(
    store: AppStore,
    title: String,
    message: String,
    ok_label: String,
    action: ConfirmAction,
) -> AnyElement {
    let theme = store.theme;
    let show_complete_task = matches!(
        action,
        ConfirmAction::FinishFocusSession {
            can_complete_task: true
        }
    );

    let mut body = view().w_full().gap(px(14.0)).child(
        text(message)
            .text_size(px(14.0))
            .text_color(move || theme.get().palette().text),
    );

    if show_complete_task {
        body = body.child(
            button()
                .accessibility_label("Save and complete task")
                .cursor(Cursor::Pointer)
                .on_press(move || {
                    store.close_dialog();
                    store.finish_focus(true);
                })
                .w_full()
                .min_h(px(40.0))
                .px(px(14.0))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .transition_colors()
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(icon(IconKind::CircleCheck, 16.0, move || {
                    theme.get().palette().green
                }))
                .child(
                    text("Save and complete task")
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().text),
                ),
        );
    }

    body = body.child(
        view()
            .w_full()
            .pt(px(13.0))
            .border_t_1()
            .border_color(move || theme.get().palette().line)
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(subtle_button(theme, None, "Cancel", false, move || {
                store.close_dialog();
            }))
            .child(primary_button(theme, None, ok_label, move || {
                store.execute_confirm(action.clone());
            })),
    );
    dialog_shell(store, title, body).into_element()
}

#[allow(clippy::too_many_arguments)]
fn render_ringing_alert_dialog(
    store: AppStore,
    title: String,
    subtitle: String,
    detail: String,
    countdown: String,
    reminder_id: Option<String>,
    reminder_day: Option<String>,
    alert_icon: IconKind,
    tone: Option<ProjectTone>,
) -> AnyElement {
    let theme = store.theme;

    let snooze_mins_sig = signal(10_u16);
    let snooze_text_sig = signal("10".to_owned());
    let snooze_controls = reminder_id.map(|rid| {
        let day = reminder_day.unwrap_or_else(|| store.today.get_untracked());
        let rid_submit = rid.clone();
        let day_submit = day.clone();
        view()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(inline_unit_input(
                theme,
                "Custom snooze minutes",
                "min",
                38.0,
                snooze_text_sig,
                move || snooze_mins_sig.get() != 10,
                move |raw| {
                    snooze_text_sig.set(raw.to_owned());
                    if let Ok(v) = raw.trim().parse::<u16>()
                        && (1..=1440).contains(&v)
                    {
                        snooze_mins_sig.set(v);
                    }
                },
                move |raw| {
                    let mins = raw
                        .trim()
                        .parse::<u16>()
                        .unwrap_or_else(|_| snooze_mins_sig.get_untracked())
                        .clamp(1, 1440);
                    snooze_mins_sig.set(mins);
                    snooze_text_sig.set(mins.to_string());
                    store.snooze_reminder(&rid_submit, &day_submit, u32::from(mins));
                },
            ))
            .child(subtle_button(
                theme,
                Some(IconKind::AlarmClockPlus),
                move || format!("Snooze {} min", snooze_mins_sig.get()),
                false,
                move || {
                    let mins = snooze_mins_sig.get_untracked().clamp(1, 1440);
                    store.snooze_reminder(&rid, &day, u32::from(mins));
                },
            ))
    });

    let body = view()
        .w_full()
        .py(px(10.0))
        .items_center()
        .gap(px(14.0))
        .child(
            view()
                .w(px(54.0))
                .h(px(54.0))
                .items_center()
                .justify_center()
                .rounded(px(16.0))
                .bg(move || {
                    let p = theme.get().palette();
                    tone.map_or(p.tint, |t| t.wash_for(&p))
                })
                .child(icon(alert_icon, 26.0, move || {
                    let p = theme.get().palette();
                    tone.map_or(p.accent, |t| t.deep_for(&p))
                })),
        )
        .child(
            text(subtitle)
                .text_size(px(20.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(when(
            {
                let has_detail = !detail.is_empty();
                move || has_detail
            },
            move || {
                text(detail.clone())
                    .text_size(px(13.5))
                    .text_color(move || theme.get().palette().text)
            },
        ))
        .child(when(
            {
                let has_count = !countdown.is_empty();
                move || has_count
            },
            move || {
                text(countdown.clone())
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().muted)
            },
        ))
        .child(
            view()
                .mt(px(6.0))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(snooze_controls)
                .child(primary_button(theme, None, "Dismiss", move || {
                    store.close_dialog();
                })),
        );

    dialog_shell(store, title, body).into_element()
}

fn render_export_encrypted_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let pass_sig = signal(String::new());
    let repeat_sig = signal(String::new());
    let err_sig = signal(String::new());
    let busy_sig = signal(false);

    let submit = move || {
        if busy_sig.get_untracked() {
            return;
        }
        let pass = pass_sig.get_untracked();
        let rep = repeat_sig.get_untracked();
        if pass.len() < 10 {
            err_sig.set("Choose a passphrase with at least 10 characters.".to_owned());
            return;
        }
        if pass != rep {
            err_sig.set("Passphrases do not match.".to_owned());
            return;
        }
        busy_sig.set(true);
        err_sig.set(String::new());
        let snap = store.snapshot();
        let default_name = format!("Ecclesia-{}.ecclesia", store.today.get_untracked());
        spawn(async move {
            match file_dialog()
                .title("Save encrypted workspace copy")
                .file_name(default_name)
                .filter(FileFilter::new("Ecclesia Backup", ["ecclesia"]))
                .save_file()
                .await
            {
                Ok(Some(path)) => match export_encrypted_copy(&path, &pass, &snap) {
                    Ok(()) => {
                        store.close_dialog();
                        store.notify("Encrypted file created", false);
                    }
                    Err(msg) => {
                        busy_sig.set(false);
                        err_sig.set(msg);
                    }
                },
                Ok(None) => {
                    busy_sig.set(false);
                }
                Err(msg) => {
                    busy_sig.set(false);
                    err_sig.set(msg);
                }
            }
        });
    };

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(
            text(
                "Choose a passphrase with at least 10 characters. You need it to reopen this file.",
            )
            .text_size(px(13.5))
            .text_color(move || theme.get().palette().text),
        )
        .child(field_group(
            theme,
            "Passphrase",
            masked_input(theme, "At least 10 characters", pass_sig),
        ))
        .child(field_group(
            theme,
            "Repeat passphrase",
            masked_input(theme, "Repeat passphrase", repeat_sig),
        ))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, "Save file", submit));

    dialog_shell(store, "Save encrypted copy", body).into_element()
}

fn render_import_encrypted_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let pass_sig = signal(String::new());
    let err_sig = signal(String::new());
    let busy_sig = signal(false);

    let submit = move || {
        if busy_sig.get_untracked() {
            return;
        }
        let pass = pass_sig.get_untracked();
        if pass.len() < 10 {
            err_sig.set("Enter the passphrase for this backup file.".to_owned());
            return;
        }
        busy_sig.set(true);
        err_sig.set(String::new());
        spawn(async move {
            match file_dialog()
                .title("Open encrypted workspace copy")
                .filter(FileFilter::new("Ecclesia Backup", ["ecclesia"]))
                .open_file()
                .await
            {
                Ok(Some(path)) => match import_encrypted_copy(&path, &pass) {
                    Ok(snap) => {
                        store.restore_snapshot(snap);
                        store.close_dialog();
                        store.notify("Workspace opened", false);
                    }
                    Err(msg) => {
                        busy_sig.set(false);
                        err_sig.set(msg);
                    }
                },
                Ok(None) => {
                    busy_sig.set(false);
                }
                Err(msg) => {
                    busy_sig.set(false);
                    err_sig.set(msg);
                }
            }
        });
    };

    let body = view()
        .w_full()
        .gap(px(12.0))
        .child(
            text("Opening this file replaces the current session.")
                .text_size(px(13.5))
                .text_color(move || theme.get().palette().text),
        )
        .child(field_group(
            theme,
            "Passphrase",
            masked_input(theme, "Enter backup passphrase", pass_sig),
        ))
        .child(error_banner(theme, err_sig))
        .child(action_footer(store, None, "Open file", submit));

    dialog_shell(store, "Open encrypted copy", body).into_element()
}

fn render_update_release_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let body = view().w_full().gap(px(14.0)).child(dynamic(move || {
        match store.update_status.get() {
            AppUpdateStatus::Checking => view()
                .w_full()
                .py(px(12.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(ui_spinner(
                    nsh_ui::Size::Md,
                    "Checking for software updates",
                ))
                .child(
                    text("Checking GitHub Releases for a newer version...")
                        .text_size(px(13.5))
                        .text_color(move || theme.get().palette().text),
                )
                .into_element(),
            AppUpdateStatus::Available(info) => {
                let ver = info.version.clone();
                let ver_skip = ver.clone();
                let notes = info.notes.clone().unwrap_or_else(|| {
                    "Includes desktop stability, performance, and UI improvements.".to_owned()
                });
                let size_meta = info
                    .size
                    .map(|b| format!(" | {}", format_bytes(b)))
                    .unwrap_or_default();
                let can_install = info.can_install;
                let info_dl = info.clone();
                let release_url = info.url.clone();
                view()
                    .w_full()
                    .gap(px(12.0))
                    .child(
                        text(format!("v{CURRENT_VERSION} -> v{ver}{size_meta}"))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().accent),
                    )
                    .child(
                        view()
                            .w_full()
                            .max_h(px(180.0))
                            .p(px(12.0))
                            .rounded(px(radius::CONTROL))
                            .bg(move || theme.get().palette().base)
                            .border_1()
                            .border_color(move || theme.get().palette().line)
                            .child(
                                scroll().w_full().max_h(px(156.0)).scrollbar(true).child(
                                    text(notes)
                                        .text_size(px(13.0))
                                        .text_color(move || theme.get().palette().text),
                                ),
                            ),
                    )
                    .child(
                        view()
                            .w_full()
                            .pt(px(4.0))
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(subtle_button(
                                theme,
                                None,
                                "Skip this version",
                                true,
                                move || store.dismiss_update_version(ver_skip.clone()),
                            ))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(subtle_button(
                                        theme,
                                        Some(IconKind::ExternalLink),
                                        "Release page",
                                        true,
                                        move || {
                                            store.open_update_release_page(Some(RELEASES_PAGE_URL))
                                        },
                                    ))
                                    .child(if can_install {
                                        primary_button(
                                            theme,
                                            Some(IconKind::Download),
                                            "Download update",
                                            move || {
                                                store.download_available_update(info_dl.clone())
                                            },
                                        )
                                        .into_element()
                                    } else {
                                        let url_open = release_url.clone();
                                        primary_button(
                                            theme,
                                            Some(IconKind::Download),
                                            "Download from GitHub",
                                            move || store.open_update_release_page(Some(&url_open)),
                                        )
                                        .into_element()
                                    }),
                            ),
                    )
                    .into_element()
            }
            AppUpdateStatus::Downloading {
                info,
                received,
                total,
            } => {
                let ratio = total
                    .filter(|&t| t > 0)
                    .map_or(0.0, |t| ((received as f32) / (t as f32)).clamp(0.0, 1.0));
                let progress_label = match total {
                    Some(t) if t > 0 => format!(
                        "Downloading v{}: {} of {} ({:.0}%)",
                        info.version,
                        format_bytes(received),
                        format_bytes(t),
                        ratio * 100.0
                    ),
                    _ => format!("Downloading v{}: {}", info.version, format_bytes(received)),
                };
                view()
                    .w_full()
                    .gap(px(12.0))
                    .child(
                        text(progress_label)
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(ui_progress(ratio, "Software update download progress"))
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .justify_end()
                            .child(subtle_button(theme, None, "Cancel download", true, move || {
                                store.cancel_update_download();
                            })),
                    )
                    .into_element()
            }
            AppUpdateStatus::ReadyToInstall { info } => {
                let ver = info.version.clone();
                let ver_quit = ver.clone();
                view()
                    .w_full()
                    .gap(px(12.0))
                    .child(
                        text(format!(
                            "Update v{ver} is verified (SHA-256) and ready to install."
                        ))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().green),
                    )
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(8.0))
                            .child(subtle_button(theme, None, "Install on quit", true, move || {
                                store.install_update_on_quit(ver_quit.clone());
                                store.close_dialog();
                            }))
                            .child(primary_button(
                                theme,
                                Some(IconKind::Check),
                                "Install & relaunch",
                                move || store.install_update_and_relaunch(),
                            )),
                    )
                    .into_element()
            }
            AppUpdateStatus::UpToDate { version } => view()
                .w_full()
                .gap(px(12.0))
                .child(
                    text(format!("You are up to date (v{version})."))
                        .text_size(px(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().green),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .justify_end()
                        .child(subtle_button(theme, None, "Close", true, move || {
                            store.close_dialog();
                        })),
                )
                .into_element(),
            AppUpdateStatus::ScheduledOnQuit { version } => view()
                .w_full()
                .gap(px(12.0))
                .child(
                    text(format!(
                        "Update v{version} is staged and will finish when you close the app."
                    ))
                    .text_size(px(13.5))
                    .text_color(move || theme.get().palette().text),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(subtle_button(theme, None, "Close", true, move || {
                            store.close_dialog();
                        }))
                        .child(primary_button(
                            theme,
                            Some(IconKind::Check),
                            "Install & relaunch now",
                            move || store.install_update_and_relaunch(),
                        )),
                )
                .into_element(),
            AppUpdateStatus::Error(msg) => view()
                .w_full()
                .gap(px(12.0))
                .child(
                    text(msg)
                        .text_size(px(13.0))
                        .text_color(move || theme.get().palette().accent),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .justify_end()
                        .gap(px(8.0))
                        .child(subtle_button(
                            theme,
                            Some(IconKind::ExternalLink),
                            "GitHub Releases",
                            true,
                            move || store.open_update_release_page(Some(RELEASES_PAGE_URL)),
                        ))
                        .child(primary_button(
                            theme,
                            Some(IconKind::Download),
                            "Try again",
                            move || store.check_for_updates(),
                        )),
                )
                .into_element(),
            AppUpdateStatus::Idle => view()
                .w_full()
                .gap(px(12.0))
                .child(
                    text("Check GitHub Releases for a newer desktop version of Ecclesia Time Planner.")
                        .text_size(px(13.5))
                        .text_color(move || theme.get().palette().text),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .justify_end()
                        .child(primary_button(
                            theme,
                            Some(IconKind::Download),
                            "Check for updates",
                            move || store.check_for_updates(),
                        )),
                )
                .into_element(),
        }
    }));

    dialog_shell(store, "Software update", body).into_element()
}

fn render_whats_new_dialog(store: AppStore) -> AnyElement {
    let theme = store.theme;
    let highlights = [
        (
            "Flowtime & Interactive Sound Mixer (v0.4.0)",
            "Switch into open-ended count-up Flowtime mode with adaptive break suggestions, and mix Brown, Pink, or White noise with Alpha, Beta, Theta, Delta, or Gamma binaural entrainment bands.",
        ),
        (
            "Priority Tasks, Subtasks, Deadlines & Recurring Rules (v0.4.0)",
            "Mark High, Medium, or Low priority, track checkable subtasks (e.g. 2/3 subtasks), set separate deadlines, and configure Daily, Weekdays, Weekly, Monthly, or Last Business Day recurring tasks.",
        ),
        (
            "Habit Rolling Consistency & Milestone Countdown (v0.4.0)",
            "Inspect 14-day habit consistency percentages alongside streaks, and track upcoming project milestones with a live Mon-Fri workday countdown and required weekly pace on Today.",
        ),
        (
            "Day Vessels V2 with Weekly Auto-Rotation (v0.3.0)",
            "Today's week strip features 8 live GPU-rendered laboratory glassware styles (Crystal, Walnut, Metal, Vial, Beaker, Cone, Round, Measure) that rotate cyclically every week by default, plus full controls in Settings.",
        ),
        (
            "Collapsible Project Folders & Colored Task Circles (v0.3.0)",
            "Organize projects into collapsible sidebar folders, tint task circles in each project's color, and review completed Today tasks in a collapsible bottom tray.",
        ),
        (
            "Kubai Icons as Default",
            "Layered, Duotone, and Line vector icons with hover motion are now default, with the original Classic Line icon style preserved in Settings.",
        ),
    ];

    let mut list = view().w_full().gap(px(10.0));
    for (title, detail) in highlights {
        list = list.child(
            view()
                .w_full()
                .p(px(12.0))
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().base)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(3.0))
                .child(
                    text(title)
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(detail)
                        .text_size(px(12.5))
                        .text_color(move || theme.get().palette().muted),
                ),
        );
    }

    let body = view()
        .w_full()
        .gap(px(14.0))
        .child(
            text(format!("Highlights in v{CURRENT_VERSION}"))
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().muted),
        )
        .child(list)
        .child(
            view()
                .w_full()
                .flex_row()
                .justify_between()
                .items_center()
                .gap(px(8.0))
                .child(subtle_button(
                    theme,
                    Some(IconKind::ExternalLink),
                    "Full changelog",
                    true,
                    move || store.open_update_release_page(Some(RELEASES_PAGE_URL)),
                ))
                .child(primary_button(theme, None, "Done", move || {
                    store.close_dialog();
                })),
        );

    dialog_shell(store, "What's new", body).into_element()
}

/// Renders the active modal dialog content inside the shell's centered modal host.
pub(crate) fn render_dialog(store: AppStore) -> impl IntoElement {
    let Some(kind) = store.dialog.get() else {
        return view().into_element();
    };

    match kind {
        DialogKind::Task {
            task_id,
            day,
            start_min,
            len_min,
            schedule_mode,
        } => render_task_dialog(store, task_id, day, start_min, len_min, schedule_mode),
        DialogKind::Project {
            project_id,
            default_folder_id,
        } => render_project_dialog(store, project_id, default_folder_id),
        DialogKind::ProjectFolder { folder_id } => render_project_folder_dialog(store, folder_id),
        DialogKind::Habit { habit_id } => render_habit_dialog(store, habit_id),
        DialogKind::TrackTime { preselect_task_id } => {
            render_track_time_dialog(store, preselect_task_id)
        }
        DialogKind::LogTaskTime { task_id } => render_log_task_time_dialog(store, task_id),
        DialogKind::TimeEntry {
            log_id,
            project_id,
            day,
        } => render_time_entry_dialog(store, log_id, project_id, day),
        DialogKind::Timer => render_timer_dialog(store),
        DialogKind::Reminder {
            reminder_id,
            default_date,
        } => render_reminder_dialog(store, reminder_id, default_date),
        DialogKind::FocusDuration => render_focus_duration_dialog(store),
        DialogKind::PickFocusTask => render_pick_focus_task_dialog(store),
        DialogKind::GoToDate => render_go_to_date_dialog(store),
        DialogKind::AmbientSound => render_ambient_sound_dialog(store),
        DialogKind::Milestone { milestone_id } => render_milestone_dialog(store, milestone_id),
        DialogKind::SearchPalette => {
            dialog_shell(store, "Search", command_palette::dialog_body(store)).into_element()
        }
        DialogKind::Confirm {
            title,
            message,
            ok_label,
            action,
        } => render_confirm_dialog(store, title, message, ok_label, action),
        DialogKind::RingingAlert {
            title,
            subtitle,
            detail,
            countdown,
            reminder_id,
            reminder_day,
            icon: alert_icon,
            tone,
        } => render_ringing_alert_dialog(
            store,
            title,
            subtitle,
            detail,
            countdown,
            reminder_id,
            reminder_day,
            alert_icon,
            tone,
        ),
        DialogKind::ExportEncrypted => render_export_encrypted_dialog(store),
        DialogKind::ImportEncrypted => render_import_encrypted_dialog(store),
        DialogKind::UpdateRelease => render_update_release_dialog(store),
        DialogKind::WhatsNew => render_whats_new_dialog(store),
    }
}
