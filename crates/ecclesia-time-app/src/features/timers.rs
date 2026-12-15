//! Timers & Intervals workspace: concurrent Multi-Timer Grid, drift-free
//! Chained Routines / HIIT interval runner, and centisecond Precision Stopwatch.

use std::time::Duration;

use ecclesia_audio::ChimePreset;
use ecclesia_clocks::{
    format_mm_ss,
    multi_timer::{
        MultiTimerBoard, NamedTimer, TimerColor, TimerExtendStep, TimerId, TimerPresetKind,
        TimerPresetLibrary,
    },
    routine::{AdvanceMode, CueKind, RoutineChain, RoutineRunner, RoutineStatus, RoutineStep},
    stopwatch::{Stopwatch, format_mm_ss_cc},
};
use ecclesia_temporal::{AbsoluteInstant, instant_to_local};
use ecclesia_time_core::{TimeLogEntry, TimeLogSource};
use nsh_core::prelude::*;

use crate::audio_playback::play_chime_preset;
use crate::state::{AppStore, RungStepCue, now_instant};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab, ec_progress_bar,
    },
    dial::focus_dial,
    format_clock_hms,
    icons::{IconKind, icon, tickmark_badge},
    theme::radius,
};

/// Active sub-view inside the Timers & Intervals screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TimersSubView {
    #[default]
    MultiTimer,
    Routines,
    Stopwatch,
}

/// Renders the Timers & Intervals workspace starting directly on `initial_tab`.
pub(crate) fn timers_view_with_tab(
    store: AppStore,
    initial_tab: TimersSubView,
) -> impl IntoElement {
    let theme = store.theme;
    let sub_view = signal(initial_tab);
    let loaded_chain: Signal<Option<RoutineChain>> = signal(None);

    // Automatically advance active routines when `clock_now` crosses a step boundary.
    effect(move || {
        let now = store.clock_now.get();
        let due = store.routine_runner.with_untracked(|runner| {
            runner.status() == RoutineStatus::Running
                && runner.remaining_current_step(now).is_zero()
        });
        if due {
            store.routine_runner.update(|runner| {
                let _ = runner.advance_if_due(now);
            });
            if store.chimes_enabled.get_untracked() {
                play_chime_preset(ChimePreset::BreakBell, 0.85);
            }
        }
    });

    view()
        .w_full()
        .gap(px(24.0))
        .child(timers_header(store))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_pill_tab(
                    theme,
                    "Multi-Timer Grid",
                    move || sub_view.get() == TimersSubView::MultiTimer,
                    move || sub_view.set(TimersSubView::MultiTimer),
                ))
                .child(ec_pill_tab(
                    theme,
                    "Chained Routines / HIIT",
                    move || sub_view.get() == TimersSubView::Routines,
                    move || sub_view.set(TimersSubView::Routines),
                ))
                .child(ec_pill_tab(
                    theme,
                    "Precision Stopwatch",
                    move || sub_view.get() == TimersSubView::Stopwatch,
                    move || sub_view.set(TimersSubView::Stopwatch),
                )),
        )
        .child(dynamic(move || match sub_view.get() {
            TimersSubView::MultiTimer => multi_timer_panel(store).into_element(),
            TimersSubView::Routines => routines_panel(store, loaded_chain).into_element(),
            TimersSubView::Stopwatch => stopwatch_panel(store).into_element(),
        }))
}

fn timers_header(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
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
                    text("Timers & Intervals")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Concurrent countdowns, drift-free chained routines & HIIT, and centisecond lap timing.")
                        .text_size(crate::ui::fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_badge(theme, BadgeTone::Accent, move || {
            let running_timers = store
                .multi_timers
                .with(|b| b.timers().iter().filter(|t| t.is_running()).count());
            let routine_active = usize::from(
                store
                    .routine_runner
                    .with(|r| r.status() == RoutineStatus::Running),
            );
            let sw_active = usize::from(store.stopwatch.with(Stopwatch::is_running));
            let active = running_timers + routine_active + sw_active;
            format!("{active} active")
        }))
}

fn multi_timer_panel(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let custom_label = signal(String::new());
    let custom_minutes = signal(10_u64);
    let custom_seconds = signal(0_u64);
    let selected_timer_id: Signal<Option<TimerId>> = signal(None);
    let empty_steps: Signal<Vec<RungStepCue>> = signal(Vec::new());
    let timer_ids = computed(move || {
        store.multi_timers.with(|board| {
            board
                .timers()
                .iter()
                .map(NamedTimer::id)
                .collect::<Vec<_>>()
        })
    });

    let active_timer_id = move || -> Option<TimerId> {
        let chosen = selected_timer_id.get();
        store.multi_timers.with(|board| {
            if let Some(id) = chosen
                && board.get(id).is_some()
            {
                return Some(id);
            }
            board
                .timers()
                .iter()
                .find(|t| t.is_running())
                .or_else(|| board.timers().first())
                .map(NamedTimer::id)
        })
    };

    let add_custom_timer = move || {
        let total_secs = custom_minutes
            .get_untracked()
            .saturating_mul(60)
            .saturating_add(custom_seconds.get_untracked());
        if total_secs == 0 {
            return;
        }
        let raw_label = custom_label.get_untracked();
        let label = if raw_label.trim().is_empty() {
            format!("Timer {}", format_mm_ss(Duration::from_secs(total_secs)))
        } else {
            raw_label.trim().to_owned()
        };
        store.multi_timers.update(|board| {
            if let Ok(new_id) =
                board.add_timer(label, Duration::from_secs(total_secs), TimerColor::Cobalt)
            {
                let _ = selected_timer_id.try_set(Some(new_id));
            }
        });
        custom_label.set(String::new());
    };

    let rung_timer_hero = ec_card(theme)
        .w_full()
        .items_center()
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(IconKind::Timer, 18.0, move || {
                            theme.get().palette().rung_vermilion
                        }))
                        .child(
                            text("Rung 3D Rotary Timer")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    store.dial_trail_style.get().label()
                })),
        )
        .child(dynamic(move || {
            let ids = timer_ids.get();
            let active = active_timer_id();
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .children(ids.into_iter().map(move |id| {
                    let label = store.multi_timers.with(|b| {
                        b.get(id)
                            .map(|t| t.label().to_owned())
                            .unwrap_or_else(|| "Timer".to_owned())
                    });
                    ec_pill_tab(
                        theme,
                        label,
                        move || active == Some(id),
                        move || selected_timer_id.set(Some(id)),
                    )
                }))
        }))
        .child(focus_dial(
            theme,
            store.focus_dial_variant,
            store.dial_trail_style,
            store.show_hour_minute_hands,
            move || {
                let loc = instant_to_local(store.clock_now.get());
                (f32::from(loc.hour % 12) + f32::from(loc.minute) / 60.0) / 12.0
            },
            move || {
                let loc = instant_to_local(store.clock_now.get());
                (f32::from(loc.minute) + f32::from(loc.second) / 60.0) / 60.0
            },
            move || {
                active_timer_id().is_some_and(|id| {
                    store
                        .multi_timers
                        .with(|b| b.get(id).is_some_and(NamedTimer::is_running))
                })
            },
            move || {
                let now = now_instant();
                store.clock_now.set(now);
                if let Some(id) = active_timer_id() {
                    store.multi_timers.update(|board| {
                        let _ = board.toggle(id, now);
                    });
                }
            },
            "Toggle Rung Timer Dial",
            move || {
                let now = store.clock_now.get();
                active_timer_id().map_or(0.0, |id| {
                    store.multi_timers.with(|b| {
                        b.get(id).map_or(0.0, |t| {
                            let total = t.target_duration().as_secs_f32().max(1.0);
                            (t.elapsed(now).as_secs_f32() / total).clamp(0.0, 1.0)
                        })
                    })
                })
            },
            move || {
                let now = store.clock_now.get();
                active_timer_id().map_or(0, |id| {
                    store.multi_timers.with(|b| {
                        b.get(id).map_or(0, |t| {
                            u16::try_from(t.remaining(now).as_secs().div_ceil(60))
                                .unwrap_or(60)
                                .min(60)
                        })
                    })
                })
            },
            move || {
                active_timer_id().map_or(5, |id| {
                    store.multi_timers.with(|b| {
                        b.get(id).map_or(5, |t| {
                            u16::try_from(t.target_duration().as_secs() / 60)
                                .unwrap_or(5)
                                .clamp(1, 60)
                        })
                    })
                })
            },
            move || {
                let now = store.clock_now.get();
                active_timer_id().map_or(0.0, |id| {
                    store.multi_timers.with(|b| {
                        b.get(id).map_or(0.0, |t| {
                            let elapsed = t.elapsed(now);
                            let fine_us = if t.is_running() {
                                store.focus_subsec_micros.get() % 1_000
                            } else {
                                0
                            };
                            let sec_in_min = (elapsed.as_secs() % 60) as f32
                                + (elapsed.subsec_millis() as f32 / 1_000.0)
                                + (fine_us as f32 / 1_000_000.0);
                            sec_in_min / 60.0
                        })
                    })
                })
            },
            empty_steps,
            move || {
                let now = store.clock_now.get();
                active_timer_id().is_some_and(|id| {
                    store
                        .multi_timers
                        .with(|b| b.get(id).is_some_and(|t| t.is_ringing(now)))
                })
            },
            move || {
                let now = store.clock_now.get();
                active_timer_id()
                    .and_then(|id| {
                        store
                            .multi_timers
                            .with(|b| b.get(id).map(|t| format_mm_ss(t.remaining(now))))
                    })
                    .unwrap_or_else(|| "00:00".to_owned())
                    .into()
            },
            move || {
                let now = store.clock_now.get();
                let micros = active_timer_id().map_or(0, |id| {
                    store.multi_timers.with(|b| {
                        b.get(id).map_or(0, |t| {
                            let rem = t.remaining(now);
                            let fine_us = if t.is_running() {
                                store.focus_subsec_micros.get() % 1_000
                            } else {
                                0
                            };
                            rem.subsec_millis()
                                .saturating_mul(1_000)
                                .saturating_add(fine_us)
                        })
                    })
                });
                store.format_subsec_suffix(micros).into()
            },
            move || {
                let now = store.clock_now.get();
                active_timer_id()
                    .and_then(|id| {
                        store.multi_timers.with(|b| {
                            b.get(id).map(|t| {
                                let elapsed = t.elapsed(now);
                                let fine_us = if t.is_running() {
                                    store.focus_subsec_micros.get() % 1_000
                                } else {
                                    0
                                };
                                let micros = elapsed
                                    .subsec_millis()
                                    .saturating_mul(1_000)
                                    .saturating_add(fine_us);
                                format!(
                                    "{}{}",
                                    format_mm_ss(elapsed),
                                    store.format_subsec_suffix(micros)
                                )
                            })
                        })
                    })
                    .unwrap_or_else(|| format!("00:00{}", store.format_subsec_suffix(0)))
                    .into()
            },
            move || {
                let now = store.clock_now.get();
                active_timer_id()
                    .and_then(|id| {
                        store.multi_timers.with(|b| {
                            b.get(id).map(|t| {
                                let state = if t.is_ringing(now) {
                                    "Ringing"
                                } else if t.is_running() {
                                    "Running"
                                } else {
                                    "Ready"
                                };
                                format!("{} | {state}", t.label())
                            })
                        })
                    })
                    .unwrap_or_else(|| "Add a timer below".to_owned())
                    .into()
            },
        ));

    view()
        .w_full()
        .gap(px(20.0))
        .child(rung_timer_hero)
        .child(
            ec_card(theme)
                .w_full()
                .gap(px(12.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            text("Quick-Add Presets")
                                .text_size(crate::ui::fpx(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                                    let count = store.multi_timers.with(MultiTimerBoard::len);
                                    format!("{count} timers")
                                }))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    "Pause All",
                                    move || {
                                        let now = now_instant();
                                        store.clock_now.set(now);
                                        store.multi_timers.update(|board| board.pause_all(now));
                                    },
                                )),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .children(
                            [
                                (TimerPresetKind::Tea, "Tea 3m"),
                                (TimerPresetKind::SoftEgg, "Soft Egg 6m"),
                                (TimerPresetKind::Laundry, "Laundry 45m"),
                                (TimerPresetKind::PowerNap, "Power Nap 20m"),
                            ]
                            .into_iter()
                            .map(move |(kind, label)| {
                                ec_button(theme, ButtonTone::Secondary, label, move || {
                                    let library = TimerPresetLibrary::built_in();
                                    if let Some(preset) = library.find_by_kind(kind).cloned() {
                                        store.multi_timers.update(|board| {
                                            let _ = board.add_from_preset(&preset);
                                        });
                                    }
                                })
                            }),
                        ),
                )
                .child(
                    view()
                        .w_full()
                        .pt(px(10.0))
                        .border_t_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(view().flex_1().min_w(px(180.0)).child(ec_input(
                            theme,
                            "Custom timer label (e.g. Standup, Baking)...",
                            custom_label,
                            move |_| add_custom_timer(),
                        )))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "−1m",
                            move || {
                                custom_minutes.update(|m| *m = m.saturating_sub(1));
                            },
                        ))
                        .child(ec_badge(theme, BadgeTone::Accent, move || {
                            format!("{:02}:{:02}", custom_minutes.get(), custom_seconds.get())
                        }))
                        .child(ec_button(theme, ButtonTone::Secondary, "+1m", move || {
                            custom_minutes.update(|m| *m = m.saturating_add(1).min(180));
                        }))
                        .child(ec_button(theme, ButtonTone::Secondary, "+15s", move || {
                            let next_s = custom_seconds.get_untracked() + 15;
                            if next_s >= 60 {
                                custom_seconds.set(next_s - 60);
                                custom_minutes.update(|m| *m = m.saturating_add(1).min(180));
                            } else {
                                custom_seconds.set(next_s);
                            }
                        }))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Add Custom Timer",
                            add_custom_timer,
                        )),
                ),
        )
        .child(when(
            move || timer_ids.with(Vec::is_empty),
            move || {
                ec_card(theme).w_full().child(
                    text("No countdown timers on the board. Add one from the presets above.")
                        .text_size(crate::ui::fpx(13.5))
                        .text_color(move || theme.get().palette().ink_55),
                )
            },
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(16.0))
                .items_start()
                .child(each(
                    move || timer_ids.get(),
                    |id| *id,
                    move |id_signal, _| timer_card(store, id_signal.get_untracked()),
                )),
        )
}

fn timer_card(store: AppStore, id: TimerId) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w(px(304.0))
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(IconKind::Timer, 16.0, move || {
                            let p = theme.get().palette();
                            let ringing = store.multi_timers.with(|board| {
                                board
                                    .get(id)
                                    .is_some_and(|t| t.is_ringing(store.clock_now.get()))
                            });
                            if ringing { p.danger } else { p.accent }
                        }))
                        .child(
                            text(move || {
                                store.multi_timers.with(|board| {
                                    board
                                        .get(id)
                                        .map(|t| t.label().to_owned())
                                        .unwrap_or_default()
                                })
                            })
                            .text_size(crate::ui::fpx(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let now = store.clock_now.get();
                    store.multi_timers.with(|board| match board.get(id) {
                        Some(t) if t.is_ringing(now) => "Ringing",
                        Some(t) if t.is_running() => "Running",
                        Some(_) => "Paused",
                        None => "",
                    })
                })),
        )
        .child(
            view()
                .flex_row()
                .items_end()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_baseline()
                        .gap(px(1.0))
                        .child(
                            text(move || {
                                let now = store.clock_now.get();
                                store.multi_timers.with(|board| {
                                    board
                                        .get(id)
                                        .map(|t| t.format_readout(now))
                                        .unwrap_or_else(|| "00:00".to_owned())
                                })
                            })
                            .text_size(crate::ui::fpx(34.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || {
                                let p = theme.get().palette();
                                let now = store.clock_now.get();
                                let over = store.multi_timers.with(|board| {
                                    board.get(id).is_some_and(|t| {
                                        t.is_ringing(now) || !t.overtime(now).is_zero()
                                    })
                                });
                                if over { p.danger } else { p.ink }
                            }),
                        )
                        .child(
                            text(move || {
                                let now = store.clock_now.get();
                                let micros = store.multi_timers.with(|board| {
                                    board.get(id).map_or(0, |t| {
                                        let dur = if t.is_ringing(now) {
                                            t.overtime(now)
                                        } else {
                                            t.remaining(now)
                                        };
                                        let fine_us = if t.is_running() {
                                            store.focus_subsec_micros.get() % 1_000
                                        } else {
                                            0
                                        };
                                        dur.subsec_millis()
                                            .saturating_mul(1_000)
                                            .saturating_add(fine_us)
                                    })
                                });
                                store.format_subsec_suffix(micros)
                            })
                            .text_size(crate::ui::fpx(34.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    text(move || {
                        store.multi_timers.with(|board| {
                            board
                                .get(id)
                                .map(|t| format!("Target {}", format_mm_ss(t.target_duration())))
                                .unwrap_or_default()
                        })
                    })
                    .text_size(crate::ui::fpx(12.0))
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_progress_bar(
            theme,
            move || {
                let now = store.clock_now.get();
                store
                    .multi_timers
                    .with(|board| board.get(id).map_or(0.0, |t| t.progress(now)))
            },
            BadgeTone::Accent,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    move || {
                        let running = store
                            .multi_timers
                            .with(|board| board.get(id).is_some_and(NamedTimer::is_running));
                        if running { "Pause" } else { "Start" }
                    },
                    move || {
                        let now = now_instant();
                        store.clock_now.set(now);
                        store.multi_timers.update(|board| {
                            let _ = board.toggle(id, now);
                        });
                    },
                ))
                .child(ec_button(theme, ButtonTone::Secondary, "+1m", move || {
                    store.multi_timers.update(|board| {
                        let _ = board.extend_by_step(id, TimerExtendStep::OneMinute);
                    });
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+5m", move || {
                    store.multi_timers.update(|board| {
                        let _ = board.extend_by_step(id, TimerExtendStep::FiveMinutes);
                    });
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Reset",
                    move || {
                        store.clock_now.set(now_instant());
                        store.multi_timers.update(|board| {
                            let _ = board.reset(id);
                        });
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Remove",
                    move || {
                        store.multi_timers.update(|board| {
                            let _ = board.remove(id);
                        });
                    },
                )),
        )
}

fn routines_panel(store: AppStore, loaded_chain: Signal<Option<RoutineChain>>) -> impl IntoElement {
    let theme = store.theme;

    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(20.0))
        .items_start()
        .child(
            ec_card(theme)
                .flex_1()
                .min_w(px(360.0))
                .gap(px(18.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            view()
                                .gap(px(2.0))
                                .child(
                                    text(move || {
                                        store.routine_runner.with(|r| r.name().to_owned())
                                    })
                                    .text_size(crate::ui::fpx(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(move || {
                                        store.routine_runner.with(|r| {
                                            let total = r.steps().len();
                                            let current =
                                                r.current_index().saturating_add(1).min(total);
                                            format!(
                                                "Step {current} of {total} | {}",
                                                routine_status_label(r.status())
                                            )
                                        })
                                    })
                                    .text_size(crate::ui::fpx(12.5))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Load HIIT 8x(40s/20s)",
                            move || {
                                let chain = RoutineChain::hiit(
                                    "HIIT 8x(40s/20s)",
                                    Duration::from_secs(2 * 60),
                                    Duration::from_secs(40),
                                    Duration::from_secs(20),
                                    8,
                                    Duration::from_secs(2 * 60),
                                );
                                if let Ok(runner) = RoutineRunner::try_new(&chain) {
                                    store.clock_now.set(now_instant());
                                    loaded_chain.set(Some(chain));
                                    store.routine_runner.set(runner);
                                }
                            },
                        )),
                )
                .child(
                    view()
                        .w_full()
                        .px(px(18.0))
                        .py(px(18.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .gap(px(10.0))
                        .child(
                            text(move || {
                                store.routine_runner.with(|r| match r.current_step() {
                                    Some(step) => match (step.round_index, step.round_total) {
                                        (Some(idx), Some(total)) => {
                                            format!("{} | Round {idx}/{total}", step.label)
                                        }
                                        _ => step.label.clone(),
                                    },
                                    None => "Routine Completed".to_owned(),
                                })
                            })
                            .text_size(crate::ui::fpx(18.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_baseline()
                                .gap(px(2.0))
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        store.routine_runner.with(|r| {
                                            if r.status() == RoutineStatus::Completed {
                                                return "00:00".to_owned();
                                            }
                                            let overtime = r.overtime_current_step(now);
                                            if !overtime.is_zero() {
                                                format!("+{}", format_mm_ss(overtime))
                                            } else {
                                                format_mm_ss(r.remaining_current_step(now))
                                            }
                                        })
                                    })
                                    .text_size(crate::ui::fpx(44.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || {
                                        let p = theme.get().palette();
                                        let now = store.clock_now.get();
                                        let awaiting = store.routine_runner.with(|r| {
                                            r.status() == RoutineStatus::AwaitingManualAdvance
                                                || !r.overtime_current_step(now).is_zero()
                                        });
                                        if awaiting { p.danger } else { p.ink }
                                    }),
                                )
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        let micros = store.routine_runner.with(|r| {
                                            if r.status() == RoutineStatus::Completed {
                                                return 0;
                                            }
                                            let dur = {
                                                let overtime = r.overtime_current_step(now);
                                                if !overtime.is_zero() {
                                                    overtime
                                                } else {
                                                    r.remaining_current_step(now)
                                                }
                                            };
                                            let fine_us = if r.status() == RoutineStatus::Running {
                                                store.focus_subsec_micros.get() % 1_000
                                            } else {
                                                0
                                            };
                                            dur.subsec_millis()
                                                .saturating_mul(1_000)
                                                .saturating_add(fine_us)
                                        });
                                        store.format_subsec_suffix(micros)
                                    })
                                    .text_size(crate::ui::fpx(44.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_progress_bar(
                            theme,
                            move || {
                                let now = store.clock_now.get();
                                store.routine_runner.with(|r| routine_step_progress(r, now))
                            },
                            BadgeTone::Accent,
                        )),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(12.0))
                        .child(metric_well(
                            theme,
                            "Projected Finish ETA",
                            move || {
                                let now = store.clock_now.get();
                                store
                                    .routine_runner
                                    .with(|r| match r.projected_finish_at(now) {
                                        Some(eta) => {
                                            format_local_hms(eta, store.use_24h_clock.get())
                                        }
                                        None => "Completed".to_owned(),
                                    })
                            },
                            BadgeTone::Accent,
                        ))
                        .child(metric_well(
                            theme,
                            "Total Remaining",
                            move || {
                                let now = store.clock_now.get();
                                store
                                    .routine_runner
                                    .with(|r| format_mm_ss(r.remaining_total(now)))
                            },
                            BadgeTone::Neutral,
                        )),
                )
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            move || match store.routine_runner.with(RoutineRunner::status) {
                                RoutineStatus::Running => "Pause",
                                RoutineStatus::AwaitingManualAdvance => "Advance Step",
                                RoutineStatus::NotStarted
                                | RoutineStatus::Paused
                                | RoutineStatus::Completed => "Start",
                            },
                            move || {
                                let now = now_instant();
                                store.clock_now.set(now);
                                let mut restart_completed = false;
                                store.routine_runner.update(|runner| match runner.status() {
                                    RoutineStatus::Running => runner.pause(now),
                                    RoutineStatus::AwaitingManualAdvance => {
                                        let _ = runner.confirm_manual_advance(now);
                                    }
                                    RoutineStatus::NotStarted | RoutineStatus::Paused => {
                                        let _ = runner.start(now);
                                    }
                                    RoutineStatus::Completed => {
                                        restart_completed = true;
                                    }
                                });
                                if restart_completed {
                                    reset_routine_runner(store, loaded_chain, true);
                                }
                            },
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Skip Step",
                            move || {
                                let now = now_instant();
                                store.clock_now.set(now);
                                store.routine_runner.update(|runner| {
                                    let _ = runner.skip_step(now);
                                });
                            },
                        ))
                        .child(ec_button(theme, ButtonTone::Secondary, "+1m", move || {
                            store.routine_runner.update(|runner| {
                                runner.extend_current_step(Duration::from_secs(60));
                            });
                        }))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Reset",
                            move || {
                                reset_routine_runner(store, loaded_chain, false);
                            },
                        )),
                ),
        )
        .child(
            ec_card(theme)
                .w(px(360.0))
                .gap(px(14.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Step Queue")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_badge(theme, BadgeTone::Neutral, move || {
                            let count = store.routine_runner.with(|r| r.steps().len());
                            format!("{count} steps")
                        })),
                )
                .child(scroll().h(px(340.0)).child(dynamic(move || {
                    let (steps, current_idx, completed) = store.routine_runner.with(|r| {
                        (
                            r.steps().to_vec(),
                            r.current_index(),
                            r.status() == RoutineStatus::Completed,
                        )
                    });
                    view()
                        .w_full()
                        .gap(px(8.0))
                        .children(steps.into_iter().enumerate().map(move |(idx, step)| {
                            let is_done = completed || idx < current_idx;
                            let is_active = !completed && idx == current_idx;
                            let step_title = match (step.round_index, step.round_total) {
                                (Some(r), Some(total)) => {
                                    format!("{} ({r}/{total})", step.label)
                                }
                                _ => step.label,
                            };
                            let meta = format!(
                                "{} | {}",
                                advance_mode_label(step.advance_mode),
                                cue_kind_label(step.cue_kind)
                            );
                            let dur_label = format_mm_ss(step.duration);

                            view()
                                .w_full()
                                .px(px(12.0))
                                .py(px(10.0))
                                .rounded(px(radius::WELL))
                                .border_1()
                                .border_color(move || {
                                    let p = theme.get().palette();
                                    if is_active { p.accent } else { p.line }
                                })
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if is_active { p.accent_soft } else { p.well }
                                })
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    view()
                                        .flex_1()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(if is_done {
                                            tickmark_badge(
                                                24.0,
                                                move || theme.get().palette().success,
                                                move || theme.get().palette().on_accent,
                                            )
                                            .into_element()
                                        } else {
                                            text(format!("{:02}", idx + 1))
                                                .text_size(crate::ui::fpx(12.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .tabular_nums()
                                                .text_color(move || {
                                                    let p = theme.get().palette();
                                                    if is_active { p.accent } else { p.ink_55 }
                                                })
                                                .into_element()
                                        })
                                        .child(
                                            view()
                                                .flex_1()
                                                .gap(px(2.0))
                                                .child(
                                                    text(step_title)
                                                        .text_size(crate::ui::fpx(13.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .tabular_nums()
                                                        .text_color(move || {
                                                            let p = theme.get().palette();
                                                            if is_done { p.ink_55 } else { p.ink }
                                                        }),
                                                )
                                                .child(
                                                    text(meta)
                                                        .text_size(crate::ui::fpx(11.5))
                                                        .text_color(move || {
                                                            theme.get().palette().ink_55
                                                        }),
                                                ),
                                        ),
                                )
                                .child(ec_badge(
                                    theme,
                                    if is_active {
                                        BadgeTone::Accent
                                    } else if is_done {
                                        BadgeTone::Success
                                    } else {
                                        BadgeTone::Neutral
                                    },
                                    dur_label,
                                ))
                        }))
                }))),
        )
}

fn reset_routine_runner(
    store: AppStore,
    loaded_chain: Signal<Option<RoutineChain>>,
    auto_start: bool,
) {
    let now = now_instant();
    store.clock_now.set(now);

    let chain = store.routine_runner.with_untracked(|runner| {
        if let Some(saved) = loaded_chain.get_untracked()
            && saved.name == runner.name()
        {
            return saved;
        }
        let mut rebuilt = RoutineChain::new(runner.name());
        if let Some(habit_id) = runner.linked_habit_id() {
            rebuilt = rebuilt.with_linked_habit(habit_id);
        }
        for step in runner.steps() {
            rebuilt.push_step(RoutineStep::new(
                step.label.clone(),
                step.duration,
                step.advance_mode,
                step.cue_kind,
            ));
        }
        rebuilt
    });

    if let Ok(mut fresh) = RoutineRunner::try_new(&chain) {
        if auto_start {
            let _ = fresh.start(now);
        }
        store.routine_runner.set(fresh);
    }
}

fn stopwatch_panel(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let saved_status: Signal<Option<String>> = signal(None);

    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .gap(px(20.0))
        .items_start()
        .child(
            ec_card(theme)
                .flex_1()
                .min_w(px(360.0))
                .gap(px(18.0))
                .items_center()
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Precision Stopwatch")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_badge(theme, BadgeTone::Accent, move || {
                            if store.stopwatch.with(Stopwatch::is_running) {
                                "Running"
                            } else {
                                "Standby"
                            }
                        })),
                )
                .child(
                    view()
                        .items_center()
                        .gap(px(6.0))
                        .py(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .items_baseline()
                                .justify_center()
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        let digits = store.microsecond_digits.get().min(6);
                                        store.stopwatch.with(|sw| match digits {
                                            0 => format_mm_ss(sw.elapsed(now)),
                                            1 => {
                                                let elap = sw.elapsed(now);
                                                format!(
                                                    "{}.{}",
                                                    format_mm_ss(elap),
                                                    elap.subsec_millis() / 100
                                                )
                                            }
                                            _ => sw.format_mm_ss_cc(now),
                                        })
                                    })
                                    .text_size(crate::ui::fpx(56.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(move || {
                                        let digits = store.microsecond_digits.get().min(6);
                                        if digits <= 2 {
                                            return String::new();
                                        }
                                        let now = store.clock_now.get();
                                        let tail_4 = store.stopwatch.with(|sw| {
                                            let elap = sw.elapsed(now);
                                            let rem_ms = elap.subsec_millis() % 10;
                                            let fine_us = if sw.is_running() {
                                                store.focus_subsec_micros.get() % 1_000
                                            } else {
                                                0
                                            };
                                            rem_ms.saturating_mul(1_000).saturating_add(fine_us)
                                        });
                                        let extra = usize::from(digits - 2).min(4);
                                        let full = format!("{tail_4:04}");
                                        full[..extra].to_owned()
                                    })
                                    .text_size(crate::ui::fpx(56.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(
                            text(move || {
                                let now = store.clock_now.get();
                                store.stopwatch.with(|sw| {
                                    format!(
                                        "Current Split {}",
                                        format_mm_ss_cc(sw.current_lap_elapsed(now))
                                    )
                                })
                            })
                            .text_size(crate::ui::fpx(13.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_center()
                        .gap(px(8.0))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            move || {
                                if store.stopwatch.with(Stopwatch::is_running) {
                                    "Pause"
                                } else {
                                    "Start"
                                }
                            },
                            move || {
                                let now = now_instant();
                                store.clock_now.set(now);
                                store.stopwatch.update(|sw| sw.toggle(now));
                            },
                        ))
                        .child(ec_button(theme, ButtonTone::Secondary, "Lap", move || {
                            let now = now_instant();
                            store.clock_now.set(now);
                            store.stopwatch.update(|sw| {
                                let _ = sw.record_lap(now, None);
                            });
                        }))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Save to Time Log",
                            move || {
                                let now = now_instant();
                                store.clock_now.set(now);
                                let elapsed = store.stopwatch.with_untracked(|sw| sw.elapsed(now));
                                let elapsed_ms =
                                    i64::try_from(elapsed.as_millis()).unwrap_or(0);
                                if elapsed_ms == 0 {
                                    saved_status.set(Some(
                                        "Start the stopwatch before saving to Time Log.".to_owned(),
                                    ));
                                    return;
                                }
                                let duration_ms = elapsed_ms.max(60_000);
                                let end_ms = now.utc_ms();
                                let start_ms = end_ms.saturating_sub(duration_ms);
                                let (billable, client_id, rate) =
                                    store.resolve_project_billable_rate(Some(10), None);
                                let lap_count = store.stopwatch.with_untracked(|sw| sw.laps().len());
                                let entry = TimeLogEntry {
                                    id: store.alloc_id(),
                                    task_id: None,
                                    project_id: Some(10),
                                    tags: vec!["stopwatch".to_owned()],
                                    start_utc_ms: start_ms,
                                    end_utc_ms: end_ms,
                                    billable_cents_per_hour: rate,
                                    source: TimeLogSource::Stopwatch,
                                    notes: format!(
                                        "Stopwatch session ({}, {lap_count} laps)",
                                        format_mm_ss_cc(elapsed)
                                    ),
                                    billable,
                                    client_id,
                                    ..TimeLogEntry::default()
                                };
                                let logged_mins = entry.rounded_minutes();
                                store.time_logs.update(|logs| logs.push(entry));
                                saved_status.set(Some(format!(
                                    "Saved {logged_mins}m stopwatch session to Time Log."
                                )));
                            },
                        ))
                        .child(ec_button(theme, ButtonTone::Secondary, "Reset", move || {
                            store.clock_now.set(now_instant());
                            store.stopwatch.update(Stopwatch::reset);
                            saved_status.set(None);
                        })),
                )
                .child(dynamic(move || {
                    saved_status
                        .get()
                        .map(|msg| ec_badge(theme, BadgeTone::Success, msg))
                }))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(10.0))
                        .child(metric_well(
                            theme,
                            "Fastest",
                            move || {
                                store.stopwatch.with(|sw| {
                                    sw.lap_stats()
                                        .map(|s| format_mm_ss_cc(s.fastest_lap))
                                        .unwrap_or_else(|| "--:--.--".to_owned())
                                })
                            },
                            BadgeTone::Success,
                        ))
                        .child(metric_well(
                            theme,
                            "Slowest",
                            move || {
                                store.stopwatch.with(|sw| {
                                    sw.lap_stats()
                                        .map(|s| format_mm_ss_cc(s.slowest_lap))
                                        .unwrap_or_else(|| "--:--.--".to_owned())
                                })
                            },
                            BadgeTone::Danger,
                        ))
                        .child(metric_well(
                            theme,
                            "Average",
                            move || {
                                store.stopwatch.with(|sw| {
                                    sw.lap_stats()
                                        .map(|s| format_mm_ss_cc(s.average_lap))
                                        .unwrap_or_else(|| "--:--.--".to_owned())
                                })
                            },
                            BadgeTone::Neutral,
                        )),
                ),
        )
        .child(
            ec_card(theme)
                .w(px(360.0))
                .gap(px(14.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Lap Splits")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_badge(theme, BadgeTone::Neutral, move || {
                            let count = store.stopwatch.with(|sw| sw.laps().len());
                            format!("{count} laps")
                        })),
                )
                .child(
                    scroll().h(px(320.0)).child(dynamic(move || {
                        let (laps, stats) = store
                            .stopwatch
                            .with(|sw| (sw.laps().to_vec(), sw.lap_stats()));
                        if laps.is_empty() {
                            return view()
                                .w_full()
                                .px(px(14.0))
                                .py(px(16.0))
                                .rounded(px(radius::WELL))
                                .bg(move || theme.get().palette().well)
                                .child(
                                    text("Press Lap while timing to record splits and live fastest/slowest/average stats.")
                                        .text_size(crate::ui::fpx(13.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                                .into_element();
                        }

                        view()
                            .w_full()
                            .gap(px(8.0))
                            .children(laps.into_iter().enumerate().rev().map(move |(idx, lap)| {
                                let ext_badge = stats.and_then(|s| {
                                    if s.lap_count < 2 {
                                        None
                                    } else if idx == s.fastest_index {
                                        Some(ec_badge(theme, BadgeTone::Success, "Fastest"))
                                    } else if idx == s.slowest_index {
                                        Some(ec_badge(theme, BadgeTone::Danger, "Slowest"))
                                    } else {
                                        None
                                    }
                                });
                                let title = match lap.label {
                                    Some(ref custom) => format!("Lap {:02} | {custom}", lap.number),
                                    None => format!("Lap {:02}", lap.number),
                                };
                                let split_text = format_mm_ss_cc(lap.split_duration());
                                let total_text = format_mm_ss_cc(lap.total_duration());

                                view()
                                    .w_full()
                                    .px(px(12.0))
                                    .py(px(10.0))
                                    .rounded(px(radius::WELL))
                                    .bg(move || theme.get().palette().well)
                                    .border_1()
                                    .border_color(move || theme.get().palette().line)
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                text(title)
                                                    .text_size(crate::ui::fpx(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .tabular_nums()
                                                    .text_color(move || theme.get().palette().ink),
                                            )
                                            .child(ext_badge),
                                    )
                                    .child(
                                        view()
                                            .items_end()
                                            .gap(px(2.0))
                                            .child(
                                                text(split_text)
                                                    .text_size(crate::ui::fpx(13.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .tabular_nums()
                                                    .text_color(move || theme.get().palette().ink),
                                            )
                                            .child(
                                                text(format!("Total {total_text}"))
                                                    .text_size(crate::ui::fpx(11.0))
                                                    .tabular_nums()
                                                    .text_color(move || {
                                                        theme.get().palette().ink_55
                                                    }),
                                            ),
                                    )
                            }))
                            .into_element()
                    })),
                ),
        )
}

fn metric_well(
    theme: Signal<crate::ui::theme::ThemeId>,
    label: &'static str,
    value: impl IntoReactive<SharedString>,
    tone: BadgeTone,
) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(104.0))
        .px(px(12.0))
        .py(px(10.0))
        .rounded(px(radius::WELL))
        .bg(move || theme.get().palette().well)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(4.0))
        .child(
            text(label)
                .text_size(crate::ui::fpx(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink_55),
        )
        .child(
            text(value)
                .text_size(crate::ui::fpx(16.0))
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || {
                    let p = theme.get().palette();
                    match tone {
                        BadgeTone::Neutral => p.ink,
                        BadgeTone::Accent => p.accent,
                        BadgeTone::Danger => p.danger,
                        BadgeTone::Success => p.success,
                    }
                }),
        )
}

fn routine_step_progress(runner: &RoutineRunner, now: AbsoluteInstant) -> f32 {
    if runner.status() == RoutineStatus::Completed {
        return 1.0;
    }
    let Some(step) = runner.current_step() else {
        return 1.0;
    };
    let total = step.duration.as_secs_f64();
    if total <= 0.0 {
        return 1.0;
    }
    let remaining = runner.remaining_current_step(now).as_secs_f64();
    ((total - remaining) / total).clamp(0.0, 1.0) as f32
}

const fn routine_status_label(status: RoutineStatus) -> &'static str {
    match status {
        RoutineStatus::NotStarted => "Ready",
        RoutineStatus::Running => "Running",
        RoutineStatus::Paused => "Paused",
        RoutineStatus::AwaitingManualAdvance => "Awaiting Advance",
        RoutineStatus::Completed => "Completed",
    }
}

const fn advance_mode_label(mode: AdvanceMode) -> &'static str {
    match mode {
        AdvanceMode::Auto => "Auto",
        AdvanceMode::Manual => "Manual",
    }
}

const fn cue_kind_label(cue: CueKind) -> &'static str {
    match cue {
        CueKind::Chime => "Chime",
        CueKind::Bell => "Bell",
        CueKind::Whistle => "Whistle",
        CueKind::VoicePrompt => "Voice",
        CueKind::Silent => "Silent",
        _ => "Cue",
    }
}

fn format_local_hms(instant: AbsoluteInstant, use_24h: bool) -> String {
    let local = instant_to_local(instant);
    format_clock_hms(local.hour, local.minute, local.second, use_24h)
}
