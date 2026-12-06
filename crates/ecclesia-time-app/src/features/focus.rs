//! Deep Focus studio: horological Pomodoro & Flowtime dial, procedural ambient
//! soundscape mixer, Zen Bowl chime synthesizer preview, and offline Focus Garden.

use std::time::Duration;

use ecclesia_audio::{
    BrainwaveBand, ChimePreset, NoiseKind, SoundscapePreset, encode_wav_pcm16, synthesize_chime,
};
use ecclesia_clocks::{
    BreakKind, FocusMode, FocusPhase, FocusPreset, FocusSessionDraft, FocusTimer, format_mm_ss,
};
use ecclesia_time_core::{TimeLogEntry, TimeLogSource};
use nsh_core::prelude::*;

use crate::audio_playback::{play_chime_preset, play_wav_bytes};
use crate::state::{AppStore, FocusDialVariant, RungStepAnchor, RungStepCue, now_instant};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_input, ec_number_field, ec_pill_tab,
    },
    dial::focus_dial,
    icons::{IconKind, icon},
    theme::radius,
};

/// Standard CD-quality sample rate used for real-time Zen Bowl chime previews.
const CHIME_SAMPLE_RATE: u32 = 44_100;

/// Proportional break divisor for Flowtime mode (`elapsed / 5`, i.e. 20% earned break).
const FLOWTIME_BREAK_DIVISOR: u8 = 5;

/// Diagnostic summary emitted after synthesizing and WAV-encoding a Zen Bowl chime.
#[derive(Debug, Clone, PartialEq)]
struct ChimePreviewReport {
    wav_bytes: usize,
    duration_secs: f32,
    peak_amplitude: f32,
    peak_safe: bool,
    error_message: Option<String>,
}

/// Deep Focus screen combining the horological focus dial, ambient soundscape studio,
/// and offline Focus Garden log.
pub(crate) fn focus_view(store: AppStore) -> impl IntoElement {
    let chime_report: Signal<Option<ChimePreviewReport>> = signal(None);

    view()
        .w_full()
        .gap(px(24.0))
        .child(focus_header(store))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(20.0))
                .items_start()
                .child(focus_dial_card(store))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(360.0))
                        .gap(px(20.0))
                        .child(soundscape_studio_card(store, chime_report))
                        .child(focus_garden_card(store)),
                ),
        )
}

fn focus_header(store: AppStore) -> impl IntoElement {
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
                    text("Deep Focus")
                        .text_size(crate::ui::fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Drift-free Pomodoro & Flowtime studio, procedural soundscapes, and offline Focus Garden.")
                        .text_size(crate::ui::fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(ec_badge(theme, BadgeTone::Accent, move || {
            let (count, total_ms) = store.focus_logs.with(|logs| {
                let sum = logs.iter().fold(0_u64, |acc, log| acc.saturating_add(log.actual_ms));
                (logs.len(), sum)
            });
            let total_min = total_ms / 60_000;
            format!("{count} sessions · {total_min}m logged")
        }))
}

fn focus_dial_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let draft_step_mins = signal(5_u16);
    let draft_step_anchor = signal(RungStepAnchor::AfterStart);

    ec_card(theme)
        .w(px(412.0))
        .gap(px(18.0))
        .items_center()
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(icon(IconKind::Target, 18.0, move || {
                            theme.get().palette().accent
                        }))
                        .child(
                            text("Horological Focus Dial")
                                .text_size(crate::ui::fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let timer = store.focus_timer.get();
                    match timer.phase() {
                        FocusPhase::Focus => match timer.mode() {
                            FocusMode::Flowtime { .. } => "Flowtime".to_owned(),
                            FocusMode::Pomodoro { .. } => {
                                format!("Round {}", timer.completed_sessions().saturating_add(1))
                            }
                            _ => "Focus".to_owned(),
                        },
                        FocusPhase::Break => break_kind_label(timer.break_kind()).to_owned(),
                    }
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .justify_center()
                .gap(px(6.0))
                .children(FocusPreset::all().into_iter().map(move |preset| {
                    ec_pill_tab(
                        theme,
                        preset.short_label(),
                        move || {
                            let timer = store.focus_timer.get();
                            matches!(timer.mode(), FocusMode::Pomodoro { .. })
                                && timer.preset() == preset
                        },
                        move || {
                            store.clock_now.set(now_instant());
                            store
                                .focus_timer
                                .update(|timer| timer.select_preset(preset));
                        },
                    )
                }))
                .child(ec_pill_tab(
                    theme,
                    "Flowtime",
                    move || matches!(store.focus_timer.get().mode(), FocusMode::Flowtime { .. }),
                    move || {
                        store.clock_now.set(now_instant());
                        store.focus_timer.update(|timer| {
                            let _ = timer.select_mode(FocusMode::Flowtime {
                                break_divisor: FLOWTIME_BREAK_DIVISOR,
                            });
                        });
                    },
                )),
        )
        .child(
            // Dial Variant Switcher: Rung 60-Tick Ring vs. Swiss Sweep Second Hand
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .child(ec_pill_tab(
                    theme,
                    FocusDialVariant::TickRing.label(),
                    move || store.focus_dial_variant.get() == FocusDialVariant::TickRing,
                    move || {
                        store.focus_dial_variant.set(FocusDialVariant::TickRing);
                        store.persist_settings();
                    },
                ))
                .child(ec_pill_tab(
                    theme,
                    FocusDialVariant::SweepHand.label(),
                    move || store.focus_dial_variant.get() == FocusDialVariant::SweepHand,
                    move || {
                        store.focus_dial_variant.set(FocusDialVariant::SweepHand);
                        store.persist_settings();
                    },
                )),
        )
        .child(focus_dial(
            theme,
            store.focus_dial_variant,
            move || store.focus_timer.get().is_running(),
            move || {
                let now = now_instant();
                store.clock_now.set(now);
                store.focus_timer.update(|timer| {
                    if timer.is_running() {
                        timer.pause(now);
                    } else {
                        timer.start(now);
                    }
                });
            },
            "Toggle Focus Dial",
            move || {
                let timer = store.focus_timer.get();
                let now = store.clock_now.get();
                if timer.phase() == FocusPhase::Focus
                    && matches!(timer.mode(), FocusMode::Flowtime { .. })
                {
                    let elapsed_secs = timer.elapsed(now).as_secs_f32();
                    (elapsed_secs % 3600.0) / 3600.0
                } else {
                    timer.progress(now)
                }
            },
            move || {
                let timer = store.focus_timer.get();
                let now = store.clock_now.get();
                let secs = timer
                    .remaining(now)
                    .map_or_else(|| timer.elapsed(now).as_secs(), |d| d.as_secs());
                u16::try_from(secs.div_ceil(60)).unwrap_or(60).min(60)
            },
            move || {
                let timer = store.focus_timer.get();
                let secs = timer.preset().focus_duration().as_secs();
                u16::try_from(secs / 60).unwrap_or(25).clamp(1, 60)
            },
            move || {
                let timer = store.focus_timer.get();
                let now = store.clock_now.get();
                let elapsed = timer.elapsed(now);
                let fine_us = if timer.is_running() {
                    store.focus_subsec_micros.get() % 1_000
                } else {
                    0
                };
                let sec_in_min = (elapsed.as_secs() % 60) as f32
                    + (elapsed.subsec_millis() as f32 / 1_000.0)
                    + (fine_us as f32 / 1_000_000.0);
                sec_in_min / 60.0
            },
            store.rung_steps,
            move || store.focus_timer.get().is_overtime(store.clock_now.get()),
            move || {
                store
                    .focus_timer
                    .get()
                    .format_readout(store.clock_now.get())
                    .into()
            },
            move || {
                let timer = store.focus_timer.get();
                let now = store.clock_now.get();
                let dur = timer.remaining(now).unwrap_or_else(|| timer.elapsed(now));
                let fine_us = if timer.is_running() {
                    store.focus_subsec_micros.get() % 1_000
                } else {
                    0
                };
                let micros = dur
                    .subsec_millis()
                    .saturating_mul(1_000)
                    .saturating_add(fine_us);
                format!(".{micros:06}").into()
            },
            move || {
                let timer = store.focus_timer.get();
                let now = store.clock_now.get();
                let elapsed = timer.elapsed(now);
                let fine_us = if timer.is_running() {
                    store.focus_subsec_micros.get() % 1_000
                } else {
                    0
                };
                let micros = elapsed
                    .subsec_millis()
                    .saturating_mul(1_000)
                    .saturating_add(fine_us);
                format!("{}.{:06}", format_mm_ss(elapsed), micros).into()
            },
            move || {
                let timer = store.focus_timer.get();
                let now = store.clock_now.get();
                match (timer.phase(), timer.mode()) {
                    (FocusPhase::Focus, FocusMode::Flowtime { .. }) => {
                        let earned = format_mm_ss(timer.earned_break_at(now));
                        format!("Flowtime · {earned} break earned").into()
                    }
                    (FocusPhase::Focus, _) => {
                        let state = if timer.is_running() {
                            "Running"
                        } else {
                            "Ready"
                        };
                        format!("{} · {state}", timer.preset().short_label()).into()
                    }
                    (FocusPhase::Break, _) => {
                        let state = if timer.is_running() {
                            "Resting"
                        } else {
                            "Paused"
                        };
                        format!("{} · {state}", break_kind_label(timer.break_kind())).into()
                    }
                }
            },
        ))
        .child(
            // Rung Sequential Step Cues strip + compact Add Step bar
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text("Rung Step Cues")
                                .text_size(crate::ui::fpx(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink_70),
                        )
                        .child(ec_badge(theme, BadgeTone::Neutral, move || {
                            format!("{} cues", store.rung_steps.with(Vec::len))
                        })),
                )
                .child(dynamic(move || {
                    let steps = store.rung_steps.get();
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .children(steps.into_iter().enumerate().map(move |(idx, cue)| {
                            let cue_id = cue.id;
                            view()
                                .min_w(px(116.0))
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(radius::WELL))
                                .bg(move || theme.get().palette().well)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .flex_row()
                                .items_start()
                                .justify_between()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .gap(px(2.0))
                                        .child(
                                            text(format!("STEP #{}", idx + 1))
                                                .text_size(crate::ui::fpx(10.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(move || {
                                                    theme.get().palette().rung_vermilion
                                                }),
                                        )
                                        .child(
                                            text(format!("{}M", cue.minutes))
                                                .text_size(crate::ui::fpx(15.0))
                                                .font_weight(FontWeight::BOLD)
                                                .tabular_nums()
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(
                                            text(cue.anchor.label())
                                                .text_size(crate::ui::fpx(9.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink_55),
                                        ),
                                )
                                .child(
                                    nsh_base::button()
                                        .accessibility_label(format!("Remove Step {}", idx + 1))
                                        .on_press(move || {
                                            store
                                                .rung_steps
                                                .update(|list| list.retain(|s| s.id != cue_id));
                                        })
                                        .px(px(4.0))
                                        .child(
                                            text("×")
                                                .text_size(crate::ui::fpx(12.0))
                                                .text_color(move || theme.get().palette().ink_55),
                                        ),
                                )
                        }))
                }))
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_number_field(
                            theme,
                            "Step Cue Minutes",
                            move || i64::from(draft_step_mins.get()),
                            move |next| draft_step_mins.set(next as u16),
                            1,
                            55,
                            1,
                            "m",
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "After Start",
                            move || draft_step_anchor.get() == RungStepAnchor::AfterStart,
                            move || draft_step_anchor.set(RungStepAnchor::AfterStart),
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Before End",
                            move || draft_step_anchor.get() == RungStepAnchor::BeforeEnd,
                            move || draft_step_anchor.set(RungStepAnchor::BeforeEnd),
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "+ Add Step",
                            move || {
                                let id = store.alloc_id();
                                let mins = draft_step_mins.get_untracked().clamp(1, 55);
                                let anchor = draft_step_anchor.get_untracked();
                                store.rung_steps.update(|list| {
                                    list.push(RungStepCue {
                                        id,
                                        minutes: mins,
                                        anchor,
                                    });
                                });
                            },
                        )),
                ),
        )
        .child(
            view()
                .w_full()
                .gap(px(6.0))
                .child(
                    text("Pre-session Intention")
                        .text_size(crate::ui::fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                )
                .child(ec_input(
                    theme,
                    "State a single concrete outcome for this block...",
                    store.focus_intention,
                    move |_| {},
                )),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    move || {
                        if store.focus_timer.get().is_running() {
                            "Pause"
                        } else {
                            "Start Focus"
                        }
                    },
                    move || {
                        let now = now_instant();
                        store.clock_now.set(now);
                        store.focus_timer.update(|timer| timer.toggle(now));
                    },
                ))
                .child(ec_button(theme, ButtonTone::Secondary, "+5m", move || {
                    store
                        .focus_timer
                        .update(|timer| timer.extend(Duration::from_secs(5 * 60)));
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Reset",
                    move || {
                        store.clock_now.set(now_instant());
                        store.focus_timer.update(FocusTimer::reset);
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Complete Session",
                    move || {
                        complete_or_advance_focus(store);
                    },
                )),
        )
}

fn complete_or_advance_focus(store: AppStore) {
    let now = now_instant();
    store.clock_now.set(now);

    let intention_raw = store.focus_intention.get_untracked();
    let intention = if intention_raw.trim().is_empty() {
        "Focused work block".to_owned()
    } else {
        intention_raw.trim().to_owned()
    };

    let mut completed_log = None;
    store.focus_timer.update(|timer| {
        if timer.phase() == FocusPhase::Focus {
            let draft = FocusSessionDraft {
                task_id: None,
                intention,
                reflection: "Completed in Deep Focus studio".to_owned(),
                distraction_tags: Vec::new(),
                garden_species: None,
            };
            if let Ok(log) = timer.complete_focus_session(now, draft) {
                completed_log = Some(log);
            }
        } else {
            timer.finish_phase_at(now);
        }
    });

    if let Some(log) = completed_log {
        let log_id = store.alloc_id();
        let end_ms = now.utc_ms();
        let actual_ms = i64::try_from(log.actual_ms.max(60_000)).unwrap_or(60_000);
        let start_ms = end_ms.saturating_sub(actual_ms);
        let project_id = log
            .task_id
            .and_then(|tid| {
                store
                    .task_graph
                    .with_untracked(|g| g.task(tid).and_then(|t| t.project_id))
            })
            .or(Some(10));
        let (billable, client_id, rate) = store.resolve_project_billable_rate(project_id, None);
        let notes = log.intention.clone();
        store.time_logs.update(|entries| {
            entries.push(TimeLogEntry {
                id: log_id,
                task_id: log.task_id,
                project_id,
                tags: vec!["focus".to_owned()],
                start_utc_ms: start_ms,
                end_utc_ms: end_ms,
                billable_cents_per_hour: rate,
                source: TimeLogSource::Pomodoro,
                notes,
                billable,
                client_id,
                ..TimeLogEntry::default()
            });
        });
        store.focus_logs.update(|logs| logs.push(log));
        if store.chimes_enabled.get_untracked() {
            play_chime_preset(ChimePreset::ZenBowl, 0.85);
        }
    }
}

fn soundscape_studio_card(
    store: AppStore,
    chime_report: Signal<Option<ChimePreviewReport>>,
) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Ambient Soundscape Studio")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    if store.soundscape_playing.get() {
                        "Audio Active"
                    } else {
                        "Muted"
                    }
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    move || {
                        if store.soundscape_playing.get() {
                            "Mute Audio"
                        } else {
                            "Start Audio"
                        }
                    },
                    move || {
                        store.soundscape_playing.update(|playing| *playing = !*playing);
                    },
                ))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(ec_pill_tab(
                            theme,
                            "Deep Focus",
                            move || {
                                store
                                    .soundscape_preset
                                    .with(|preset| preset.name() == "Deep Focus")
                            },
                            move || {
                                store.soundscape_preset.set(SoundscapePreset::deep_focus());
                                store.active_noise.set(NoiseKind::Brown);
                                store.active_band.set(BrainwaveBand::Alpha);
                            },
                        ))
                        .child(ec_pill_tab(
                            theme,
                            "Rainy Study",
                            move || {
                                store
                                    .soundscape_preset
                                    .with(|preset| preset.name() == "Rainy Study")
                            },
                            move || {
                                store.soundscape_preset.set(SoundscapePreset::rainy_study());
                                store.active_noise.set(NoiseKind::Pink);
                            },
                        )),
                ),
        )
        .child(
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    text("Procedural Noise")
                        .text_size(crate::ui::fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(
                            [
                                (NoiseKind::White, "White"),
                                (NoiseKind::Pink, "Pink"),
                                (NoiseKind::Brown, "Brown"),
                            ]
                            .into_iter()
                            .map(move |(kind, label)| {
                                ec_pill_tab(
                                    theme,
                                    label,
                                    move || store.active_noise.get() == kind,
                                    move || store.active_noise.set(kind),
                                )
                            }),
                        ),
                ),
        )
        .child(
            view()
                .w_full()
                .gap(px(8.0))
                .child(
                    text("Binaural Focus Band")
                        .text_size(crate::ui::fpx(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_70),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(
                            [
                                (BrainwaveBand::Alpha, "Alpha 10 Hz"),
                                (BrainwaveBand::Beta, "Beta 14 Hz"),
                                (BrainwaveBand::Gamma, "Gamma 40 Hz"),
                                (BrainwaveBand::Theta, "Theta 6 Hz"),
                            ]
                            .into_iter()
                            .map(move |(band, label)| {
                                ec_pill_tab(
                                    theme,
                                    label,
                                    move || store.active_band.get() == band,
                                    move || store.active_band.set(band),
                                )
                            }),
                        ),
                ),
        )
        .child(
            view()
                .w_full()
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .gap(px(6.0))
                .child(
                    text(move || {
                        let preset_summary = store.soundscape_preset.with(|preset| {
                            let gain_pct = (preset.master_gain() * 100.0).round() as u32;
                            format!(
                                "{} · {} channels · Master {gain_pct}%",
                                preset.name(),
                                preset.channels().len()
                            )
                        });
                        let noise = noise_label(store.active_noise.get());
                        let band = store.active_band.get();
                        format!(
                            "{preset_summary} · {noise} Noise + {:.0} Hz Binaural",
                            band.beat_hz()
                        )
                    })
                    .text_size(crate::ui::fpx(12.5))
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_70),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Preview Zen Chime",
                            move || {
                                chime_report.set(Some(synthesize_zen_chime_preview()));
                            },
                        ))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(200.0))
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(move || {
                                        chime_report.with(|report| match report {
                                            None => "Synthesizes a 44.1 kHz stereo PCM16 Zen Bowl WAV on demand.".to_owned(),
                                            Some(r) => {
                                                if let Some(err) = &r.error_message {
                                                    format!("Chime synthesis error: {err}")
                                                } else {
                                                    let bytes = format_with_commas(r.wav_bytes);
                                                    let status = if r.peak_safe {
                                                        "Peak-safe"
                                                    } else {
                                                        "Clipping detected"
                                                    };
                                                    format!(
                                                        "{bytes} B stereo WAV ({:.1}s) · Peak {:.2} · {status}",
                                                        r.duration_secs, r.peak_amplitude
                                                    )
                                                }
                                            }
                                        })
                                    })
                                    .text_size(crate::ui::fpx(12.0))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_70),
                                ),
                        ),
                ),
        )
}

fn synthesize_zen_chime_preview() -> ChimePreviewReport {
    match synthesize_chime(ChimePreset::ZenBowl, CHIME_SAMPLE_RATE) {
        Ok(buffer) => {
            let mut peak = 0.0_f32;
            let mut peak_safe = true;
            for &sample in buffer.left().iter().chain(buffer.right().iter()) {
                if !sample.is_finite() || !(-1.0..=1.0).contains(&sample) {
                    peak_safe = false;
                } else {
                    peak = peak.max(sample.abs());
                }
            }
            match encode_wav_pcm16(buffer.sample_rate(), buffer.left(), buffer.right()) {
                Ok(wav) => {
                    let wav_len = wav.len();
                    play_wav_bytes(wav, 0.85);
                    ChimePreviewReport {
                        wav_bytes: wav_len,
                        duration_secs: ChimePreset::ZenBowl.duration_secs(),
                        peak_amplitude: peak,
                        peak_safe,
                        error_message: None,
                    }
                }
                Err(err) => ChimePreviewReport {
                    wav_bytes: 0,
                    duration_secs: 0.0,
                    peak_amplitude: 0.0,
                    peak_safe: false,
                    error_message: Some(err.to_string()),
                },
            }
        }
        Err(err) => ChimePreviewReport {
            wav_bytes: 0,
            duration_secs: 0.0,
            peak_amplitude: 0.0,
            peak_safe: false,
            error_message: Some(err.to_string()),
        },
    }
}

fn focus_garden_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Offline Focus Garden")
                        .text_size(crate::ui::fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Success, move || {
                    let count = store.focus_logs.with(Vec::len);
                    format!("{count} specimens")
                })),
        )
        .child(dynamic(move || {
            let logs = store.focus_logs.get();
            if logs.is_empty() {
                return view()
                    .w_full()
                    .px(px(14.0))
                    .py(px(16.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().well)
                    .child(
                        text(
                            "Complete a focus session to grow your first offline garden specimen.",
                        )
                        .text_size(crate::ui::fpx(13.0))
                        .text_color(move || theme.get().palette().ink_55),
                    )
                    .into_element();
            }

            view()
                .w_full()
                .gap(px(10.0))
                .children(logs.into_iter().rev().map(move |log| {
                    let duration_summary = format_actual_vs_planned(log.actual_ms, log.planned_ms);
                    let overtime_badge = (log.overtime_ms > 0).then(|| {
                        ec_badge(
                            theme,
                            BadgeTone::Danger,
                            format!("+{} overtime", format_compact_ms(log.overtime_ms)),
                        )
                    });
                    let reflection_node = (!log.reflection.trim().is_empty()).then(|| {
                        text(log.reflection)
                            .text_size(crate::ui::fpx(12.0))
                            .text_color(move || theme.get().palette().ink_55)
                    });

                    view()
                        .w_full()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(6.0))
                        .child(
                            view()
                                .w_full()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .child(
                                    text(log.intention)
                                        .text_size(crate::ui::fpx(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(ec_badge(
                                    theme,
                                    BadgeTone::Success,
                                    log.garden_species.label(),
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(duration_summary)
                                        .text_size(crate::ui::fpx(12.0))
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_70),
                                )
                                .child(overtime_badge),
                        )
                        .child(reflection_node)
                }))
                .into_element()
        }))
}

const fn break_kind_label(kind: BreakKind) -> &'static str {
    match kind {
        BreakKind::Short => "Short Break",
        BreakKind::Long => "Long Break",
        BreakKind::Earned => "Earned Break",
        _ => "Break",
    }
}

const fn noise_label(kind: NoiseKind) -> &'static str {
    match kind {
        NoiseKind::White => "White",
        NoiseKind::Pink => "Pink",
        NoiseKind::Brown => "Brown",
        _ => "Ambient",
    }
}

fn format_actual_vs_planned(actual_ms: u64, planned_ms: u64) -> String {
    let actual = format_compact_ms(actual_ms);
    if planned_ms == 0 {
        format!("{actual} actual · Flowtime")
    } else {
        let planned = format_compact_ms(planned_ms);
        format!("{actual} actual / {planned} planned")
    }
}

fn format_compact_ms(ms: u64) -> String {
    let total_secs = ms / 1_000;
    if total_secs < 60 {
        format!("{total_secs}s")
    } else {
        let mins = total_secs / 60;
        format!("{mins}m")
    }
}

fn format_with_commas(value: usize) -> String {
    let digits = value.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
