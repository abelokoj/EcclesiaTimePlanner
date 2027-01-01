//! Focus Studio workspace with 60-tick horological dial, mode switcher,
//! immersive full-viewport scene backdrop, and ambient noise controls.

use nsh_base::button;
use nsh_core::prelude::*;
use nsh_ui::{BadgeVariant, badge};

use crate::state::{
    AppStore, DialogKind, FocusBrainwave, FocusSound, format_clock_ms, format_micros_suffix,
    local_hand_fractions,
};
use crate::ui::{
    controls::{page_header, panel_card, segmented_control, subtle_button},
    dial::focus_dial,
    icons::{IconKind, icon, play_icon_filled},
    theme::radius,
};

/// Renders the Focus Studio workspace (standard card or full-viewport immersive scene).
pub(crate) fn render(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let studio_contents = move |immersive: bool| {
        let dial_size = if immersive { 430.0 } else { 372.0 };

        let mode_switcher = segmented_control(
            theme,
            vec![
                (0_u8, "Focus"),
                (3_u8, "Flowtime"),
                (1_u8, "Short break"),
                (2_u8, "Long break"),
            ],
            move || store.focus.get().mode,
            move |mode| store.request_focus_mode(mode),
        );

        let dial = focus_dial(
            theme,
            dial_size,
            move || store.settings.with(|s| s.dial_variant),
            move || store.settings.with(|s| s.dial_trail_style),
            move || store.settings.with(|s| s.show_dial_hands),
            move || store.settings.with(|s| s.microsecond_digits),
            move || store.focus.get().progress(store.now_ms.get()),
            move || store.focus.get().length_secs,
            move || store.focus.get().remaining_ms(store.now_ms.get()) >= 3_600_000,
            move || local_hand_fractions(store.now_us.get()),
            move || store.focus.get().mode_label().into(),
            move || {
                let rem = store.focus.get().remaining_ms(store.now_ms.get());
                format_clock_ms(rem, false).into()
            },
            move || {
                let digits = store.settings.with(|s| s.microsecond_digits);
                let rem_us = store.focus.get().remaining_us(store.now_us.get());
                format_micros_suffix(rem_us, digits).into()
            },
            move || {
                let f = store.focus.get();
                if !f.is_work_mode() {
                    "Rest and recharge".into()
                } else {
                    store
                        .task_by_id(&f.task_id)
                        .map_or_else(|| "Choose a task".into(), |t| t.title.into())
                }
            },
            move || {
                if !store.focus.get_untracked().is_flowtime() {
                    store.open_dialog(DialogKind::FocusDuration);
                }
            },
            move || {
                let f = store.focus.get_untracked();
                if !f.is_work_mode() {
                    if f.is_used() {
                        store.finish_focus(false);
                    }
                    store.set_focus_mode(0);
                } else {
                    store.open_dialog(DialogKind::PickFocusTask);
                }
            },
        );

        let primary_play_btn = button()
            .accessibility_label(move || {
                let f = store.focus.get();
                let label = if f.is_running() {
                    "Pause"
                } else if f.is_used() {
                    "Resume"
                } else if !f.is_work_mode() {
                    "Start break"
                } else {
                    "Start focus"
                };
                Some(SharedString::from(label))
            })
            .cursor(Cursor::Pointer)
            .on_press(move || store.toggle_focus_play())
            .h(px(48.0))
            .px(px(36.0))
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(9.0))
            .rounded(px(radius::PILL))
            .bg(move || theme.get().palette().accent)
            .hover(move |s| s.bg(move || theme.get().palette().accent_hover))
            .active(|s| s.opacity(0.88))
            .focus_visible(move |s| {
                s.outline(px(2.0))
                    .outline_color(move || theme.get().palette().accent)
            })
            .child(dynamic(move || {
                let running = store.focus.get().is_running();
                if running {
                    icon(IconKind::Pause, 16.0, move || theme.get().palette().on).into_element()
                } else {
                    play_icon_filled(15.0, move || theme.get().palette().on).into_element()
                }
            }))
            .child(
                text(move || {
                    let f = store.focus.get();
                    if f.is_running() {
                        "Pause"
                    } else if f.is_used() {
                        "Resume"
                    } else if !f.is_work_mode() {
                        "Start break"
                    } else {
                        "Start focus"
                    }
                })
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().on),
            );

        let finish_btn = when(
            move || store.focus.get().is_used(),
            move || {
                button()
                    .accessibility_label("Finish and log session")
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.request_finish_focus())
                    .w(px(48.0))
                    .h(px(48.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::PILL))
                    .bg(move || theme.get().palette().well)
                    .hover(move |s| s.bg(move || theme.get().palette().soft))
                    .active(|s| s.opacity(0.85))
                    .focus_visible(move |s| {
                        s.outline(px(2.0))
                            .outline_color(move || theme.get().palette().accent)
                    })
                    .child(icon(IconKind::Square, 16.0, move || {
                        theme.get().palette().text
                    }))
            },
        );

        let reset_btn = button()
            .accessibility_label("Reset countdown")
            .cursor(Cursor::Pointer)
            .on_press(move || store.reset_focus())
            .w(px(48.0))
            .h(px(48.0))
            .items_center()
            .justify_center()
            .rounded(px(radius::PILL))
            .bg(move || theme.get().palette().well)
            .hover(move |s| s.bg(move || theme.get().palette().soft))
            .active(|s| s.opacity(0.85))
            .focus_visible(move |s| {
                s.outline(px(2.0))
                    .outline_color(move || theme.get().palette().accent)
            })
            .child(icon(IconKind::RotateCcw, 17.0, move || {
                theme.get().palette().text
            }));

        let controls_row = view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .child(primary_play_btn)
            .child(finish_btn)
            .child(reset_btn);

        let secondary_row = view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .child(
                button()
                    .accessibility_label("Ambient sound")
                    .cursor(Cursor::Pointer)
                    .on_press(move || store.open_dialog(DialogKind::AmbientSound))
                    .min_h(px(40.0))
                    .px(px(16.0))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(8.0))
                    .rounded(px(radius::CONTROL))
                    .bg(move || theme.get().palette().panel)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .hover(move |s| s.bg(move || theme.get().palette().well))
                    .focus_visible(move |s| {
                        s.outline(px(2.0))
                            .outline_color(move || theme.get().palette().accent)
                    })
                    .child(dynamic(move || {
                        let sound = store.focus.get().sound;
                        let kind = if sound == FocusSound::Off {
                            IconKind::VolumeX
                        } else {
                            IconKind::Volume2
                        };
                        icon(kind, 16.0, move || theme.get().palette().text).into_element()
                    }))
                    .child(
                        text(move || format!("Sound | {}", store.focus.get().sound.label()))
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().text),
                    )
                    .child(dynamic(move || {
                        let f = store.focus.get();
                        if f.sound != FocusSound::Off
                            && f.brainwave != FocusBrainwave::None
                            && f.binaural_level > 0
                        {
                            badge()
                                .variant(BadgeVariant::Secondary)
                                .child(f.brainwave.label())
                                .into_element()
                        } else {
                            view().into_element()
                        }
                    })),
            )
            .child(dynamic(move || {
                let f = store.focus.get();
                if f.is_flowtime() {
                    let brk = f.suggested_break_mins(store.now_ms.get());
                    badge()
                        .variant(BadgeVariant::Secondary)
                        .child(format!("Adaptive break: {brk}m"))
                        .into_element()
                } else {
                    subtle_button(theme, Some(IconKind::Timer), "Duration", false, move || {
                        store.open_dialog(DialogKind::FocusDuration)
                    })
                    .into_element()
                }
            }));

        view()
            .w_full()
            .items_center()
            .justify_center()
            .gap(px(26.0))
            .child(mode_switcher)
            .child(dial)
            .child(controls_row)
            .child(secondary_row)
    };

    dynamic(move || {
        let full = store.focus.get().full_focus;
        if full {
            view()
                .flex_1()
                .w_full()
                .min_h(px(640.0))
                .relative()
                .overflow_hidden()
                .items_center()
                .justify_center()
                .child(dynamic(move || {
                    image(store.active_scene.get().data_uri())
                        .absolute()
                        .inset_0()
                        .w_full()
                        .h_full()
                        .object_fit(ResizeMode::Cover)
                }))
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(move || theme.get().palette().panel.opacity(0.76)),
                )
                .child(
                    view()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(40.0))
                        .window_drag(true),
                )
                .child(
                    view()
                        .absolute()
                        .top(px(48.0))
                        .right(px(20.0))
                        .window_drag(false)
                        .child(
                            button()
                                .accessibility_label("Exit immersive view")
                                .cursor(Cursor::Pointer)
                                .on_press(move || store.toggle_full_focus())
                                .w(px(38.0))
                                .h(px(38.0))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::CONTROL))
                                .bg(move || theme.get().palette().panel)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .hover(move |s| s.bg(move || theme.get().palette().well))
                                .child(icon(IconKind::Minimize2, 17.0, move || {
                                    theme.get().palette().text
                                })),
                        ),
                )
                .child(
                    view()
                        .relative()
                        .w_full()
                        .py(px(32.0))
                        .px(px(24.0))
                        .items_center()
                        .justify_center()
                        .child(studio_contents(true)),
                )
                .into_element()
        } else {
            let expand_btn = button()
                .accessibility_label("Immersive view")
                .cursor(Cursor::Pointer)
                .on_press(move || store.toggle_full_focus())
                .w(px(38.0))
                .h(px(38.0))
                .items_center()
                .justify_center()
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().panel)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .hover(move |s| s.bg(move || theme.get().palette().well))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(icon(IconKind::Maximize2, 17.0, move || {
                    theme.get().palette().text
                }));

            view()
                .w_full()
                .child(page_header(theme, "Focus", None, expand_btn))
                .child(
                    panel_card(theme)
                        .w_full()
                        .min_h(px(540.0))
                        .py(px(30.0))
                        .px(px(24.0))
                        .items_center()
                        .justify_center()
                        .child(studio_contents(false)),
                )
                .into_element()
        }
    })
}
