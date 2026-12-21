//! Timers workspace with 2-column Countdowns grid and centisecond Stopwatch studio.

use nsh_base::button;
use nsh_core::prelude::*;

use crate::state::{
    AppStore, CountdownTimer, DialogKind, TimersTab, format_clock_ms, format_micros_suffix,
    format_stopwatch_ms, format_stopwatch_us,
};
use crate::ui::{
    controls::{
        empty_state, icon_button, page_header, panel_card, primary_button, segmented_control,
    },
    icons::{IconKind, icon},
    theme::radius,
};

fn render_timer_card(store: AppStore, timer: CountdownTimer) -> impl IntoElement {
    let theme = store.theme;
    let is_running = timer.is_running();
    let is_finished = timer.left_ms == 0;
    let action_label = if is_running {
        "Pause"
    } else if is_finished {
        "Restart"
    } else {
        "Start"
    };
    let id_del = timer.id.clone();
    let id_toggle = timer.id.clone();
    let id_reset = timer.id.clone();
    let timer_readout = timer.clone();
    let timer_micros = timer.clone();

    panel_card(theme)
        .flex_1()
        .min_w(px(0.0))
        .p(px(24.0))
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    text(timer.title)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(icon_button(
                    theme,
                    IconKind::Trash2,
                    16.0,
                    "Remove timer",
                    false,
                    move || store.delete_countdown_timer(&id_del),
                )),
        )
        .child(
            view()
                .flex_row()
                .items_baseline()
                .child(
                    text(move || {
                        let now = store.now_ms.get();
                        format_clock_ms(timer_readout.remaining_ms(now), false)
                    })
                    .text_size(move || {
                        let d = store.settings.with(|s| s.microsecond_digits);
                        px(if d >= 5 {
                            34.0
                        } else if d >= 3 {
                            40.0
                        } else {
                            46.0
                        })
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        let digits = store.settings.with(|s| s.microsecond_digits);
                        let now_u = store.now_us.get();
                        format_micros_suffix(timer_micros.remaining_us(now_u), digits)
                    })
                    .text_size(move || {
                        let d = store.settings.with(|s| s.microsecond_digits);
                        px(if d >= 5 {
                            34.0
                        } else if d >= 3 {
                            40.0
                        } else {
                            46.0
                        })
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().accent.opacity(0.86)),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    button()
                        .accessibility_label(action_label)
                        .cursor(Cursor::Pointer)
                        .on_press(move || store.toggle_countdown_timer(&id_toggle))
                        .min_w(px(108.0))
                        .min_h(px(40.0))
                        .px(px(18.0))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .rounded(px(radius::CONTROL))
                        .bg(move || theme.get().palette().accent)
                        .hover(move |s| s.bg(move || theme.get().palette().accent_hover))
                        .active(|s| s.opacity(0.88))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(icon(
                            if is_running {
                                IconKind::Pause
                            } else {
                                IconKind::Play
                            },
                            15.0,
                            move || theme.get().palette().on,
                        ))
                        .child(
                            text(action_label)
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().on),
                        ),
                )
                .child(icon_button(
                    theme,
                    IconKind::RotateCcw,
                    16.0,
                    "Reset timer",
                    true,
                    move || store.reset_countdown_timer(&id_reset),
                )),
        )
}

/// Renders the Timers workspace (`Countdowns` grid and `Stopwatch` studio).
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let header_actions = primary_button(theme, Some(IconKind::Plus), "New timer", move || {
        store.open_dialog(DialogKind::Timer);
    });

    let tools_row = view()
        .w_full()
        .mb(px(20.0))
        .flex_row()
        .items_center()
        .child(segmented_control(
            theme,
            vec![
                (TimersTab::Countdowns, "Countdowns"),
                (TimersTab::Stopwatch, "Stopwatch"),
            ],
            move || store.timers_tab.get(),
            move |tab| store.timers_tab.set(tab),
        ));

    let body = dynamic(move || match store.timers_tab.get() {
        TimersTab::Countdowns => {
            let timers = store.timers.get();
            if timers.is_empty() {
                return panel_card(theme)
                    .w_full()
                    .child(empty_state(
                        theme,
                        store.tickmark_style,
                        "No timers",
                        "Add a countdown timer to keep track of short breaks or tasks.",
                    ))
                    .into_element();
            }

            let mut grid = view().w_full().gap(px(20.0));
            let mut iter = timers.into_iter();
            while let Some(first) = iter.next() {
                let second = iter.next();
                let mut row = view()
                    .w_full()
                    .flex_row()
                    .gap(px(20.0))
                    .child(render_timer_card(store, first));
                if let Some(t2) = second {
                    row = row.child(render_timer_card(store, t2));
                } else {
                    row = row.child(view().flex_1());
                }
                grid = grid.child(row);
            }
            grid.into_element()
        }
        TimersTab::Stopwatch => {
            let sw = store.stopwatch.get();
            let is_running = sw.is_running();
            let laps = sw.laps.clone();

            let lap_btn = button()
                .accessibility_label("Record lap")
                .disabled(!is_running)
                .cursor(if is_running {
                    Cursor::Pointer
                } else {
                    Cursor::Default
                })
                .on_press(move || store.lap_stopwatch())
                .min_h(px(42.0))
                .px(px(20.0))
                .items_center()
                .justify_center()
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .disabled_style(|s| s.opacity(0.45))
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    text("Lap")
                        .text_size(px(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().text),
                );

            let start_pause_btn = button()
                .accessibility_label(if is_running { "Pause" } else { "Start" })
                .cursor(Cursor::Pointer)
                .on_press(move || store.toggle_stopwatch())
                .min_w(px(124.0))
                .min_h(px(42.0))
                .px(px(24.0))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().accent)
                .hover(move |s| s.bg(move || theme.get().palette().accent_hover))
                .active(|s| s.opacity(0.88))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(icon(
                    if is_running {
                        IconKind::Pause
                    } else {
                        IconKind::Play
                    },
                    16.0,
                    move || theme.get().palette().on,
                ))
                .child(
                    text(if is_running { "Pause" } else { "Start" })
                        .text_size(px(14.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().on),
                );

            let reset_btn = icon_button(
                theme,
                IconKind::RotateCcw,
                16.0,
                "Reset stopwatch",
                true,
                move || store.reset_stopwatch(),
            );

            let mut laps_box = view().w_full().max_w(px(540.0)).mt(px(8.0));
            let lap_count = laps.len();
            for (rev_idx, (lap_idx, lap_ms)) in laps.into_iter().enumerate().rev().enumerate() {
                let mut row = view()
                    .w_full()
                    .py(px(13.0))
                    .flex_row()
                    .items_center()
                    .justify_between();
                if rev_idx + 1 < lap_count {
                    row = row
                        .border_b_1()
                        .border_color(move || theme.get().palette().line);
                }
                row = row
                    .child(
                        text(format!("Lap {}", lap_idx + 1))
                            .text_size(px(14.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().text),
                    )
                    .child(
                        text(move || {
                            let digits = store.settings.with(|s| s.microsecond_digits);
                            format_stopwatch_ms(lap_ms, digits)
                        })
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink),
                    );
                laps_box = laps_box.child(row);
            }

            panel_card(theme)
                .w_full()
                .min_h(px(440.0))
                .py(px(36.0))
                .px(px(24.0))
                .items_center()
                .justify_center()
                .gap(px(24.0))
                .child(
                    text(move || {
                        let now_u = store.now_us.get();
                        let digits = store.settings.with(|s| s.microsecond_digits);
                        let elapsed_u = store.stopwatch.get().elapsed_us(now_u);
                        format_stopwatch_us(elapsed_u, digits)
                    })
                    .text_size(move || {
                        let d = store.settings.with(|s| s.microsecond_digits);
                        px(if d >= 5 {
                            46.0
                        } else if d >= 3 {
                            54.0
                        } else {
                            64.0
                        })
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(12.0))
                        .child(lap_btn)
                        .child(start_pause_btn)
                        .child(reset_btn),
                )
                .child(laps_box)
                .into_element()
        }
    });

    view()
        .w_full()
        .child(page_header(theme, "Timers", None, header_actions))
        .child(tools_row)
        .child(body)
}
