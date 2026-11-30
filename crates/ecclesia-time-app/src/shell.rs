//! Adaptive Pure Rust NSH v0.7.2 application shell unifying Planner and direct
//! Windows-Clock-style timekeeping workspaces (`Today`, `Tasks`, `Focus`, `Habits`,
//! `Analytics`, `Timers`, `Alarm`, `Stopwatch`, `World Clock`, `Vault & Sync`),
//! live focus/timer/alarm engine with native audio playback, inactivity auto-lock,
//! `Ctrl/Cmd+K` Command Palette, independent Overall UI Scale & App Font Size controls,
//! dedicated EcclesiaPDF-style Settings window (`Ctrl/Cmd+,`), encrypted local vault
//! persistence, and Zero-Knowledge Vault Lock curtain.

use std::time::Duration;

use ecclesia_audio::ChimePreset;
use ecclesia_clocks::alarm::Weekday as AlarmWeekday;
use ecclesia_clocks::multi_timer::{TimerExtendStep, TimerId};
use ecclesia_temporal::instant_to_local;
use ecclesia_time_core::Weekday as CoreWeekday;
use nsh_base::button;
use nsh_core::geometry::percentage;
use nsh_core::keymap::When;
use nsh_core::prelude::*;

use crate::audio_playback::{AmbientAudioHandle, play_chime_preset};
use crate::features::{
    analytics::analytics_view,
    clocks::{ClocksTab, clocks_view_with_tab},
    command_palette::command_palette_overlay,
    focus::focus_view,
    habits::habits_view,
    settings::SettingsWindow,
    tasks::tasks_view,
    timers::{TimersSubView, timers_view_with_tab},
    today::today_view,
    vault_sync::vault_sync_view,
};
use crate::state::{ActiveClockAlert, AppStore, NavSection, local_today, now_instant};
use crate::ui::{
    DEFAULT_FONT_PX, DEFAULT_UI_SCALE_PCT, MAX_FONT_PX, MAX_UI_SCALE_PCT, MIN_FONT_PX,
    MIN_UI_SCALE_PCT,
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_card},
    format_clock_hm, fpx,
    icons::{IconKind, icon},
    set_current_font_px,
    theme::radius,
};

fn section_icon(section: NavSection) -> IconKind {
    match section {
        NavSection::Today => IconKind::Clock,
        NavSection::Tasks => IconKind::CheckSquare,
        NavSection::Focus => IconKind::Target,
        NavSection::Timers => IconKind::Timer,
        NavSection::Alarms => IconKind::Bell,
        NavSection::Stopwatch => IconKind::Stopwatch,
        NavSection::WorldClock => IconKind::Globe,
        NavSection::Habits => IconKind::Flame,
        NavSection::Analytics => IconKind::BarChart,
        NavSection::VaultSync => IconKind::Shield,
    }
}

const fn core_to_alarm_weekday(day: CoreWeekday) -> AlarmWeekday {
    match day {
        CoreWeekday::Mon => AlarmWeekday::Mon,
        CoreWeekday::Tue => AlarmWeekday::Tue,
        CoreWeekday::Wed => AlarmWeekday::Wed,
        CoreWeekday::Thu => AlarmWeekday::Thu,
        CoreWeekday::Fri => AlarmWeekday::Fri,
        CoreWeekday::Sat => AlarmWeekday::Sat,
        CoreWeekday::Sun => AlarmWeekday::Sun,
    }
}

/// Deduplication key ensuring an alarm triggers at most once per local calendar minute.
#[derive(Clone, Copy, PartialEq, Eq)]
struct AlarmFireKey {
    alarm_id: u64,
    year: i32,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
}

/// Top-level adaptive application shell mounted inside the main window.
#[component]
pub(crate) fn Shell() -> impl IntoElement {
    let store = AppStore::create();
    let settings_window = SettingsWindow::new();
    let ambient_audio = AmbientAudioHandle::new();

    // Persist theme changes automatically regardless of where the user switched themes
    // (Settings window, Vault & Sync, or Command Palette).
    let last_theme = signal(store.theme.get_untracked());
    effect(move || {
        let next = store.theme.get();
        if next != last_theme.get_untracked() {
            last_theme.set(next);
            store.touch_activity();
            store.persist_settings();
        }
    });

    // Automatically seal & persist user workspace mutations to encrypted `vault.ecbin`.
    let workspace_initialized = signal(false);
    effect(move || {
        store.task_graph.with(|_| {});
        store.time_blocks.with(|_| {});
        store.world_cities.with(|_| {});
        store.alarms.with(|_| {});
        store.milestones.with(|_| {});
        store.habits.with(|_| {});
        store.focus_logs.with(|_| {});
        store.time_logs.with(|_| {});
        store.sync_targets.with(|_| {});
        store.recovery_phrase_preview.with(|_| {});
        if workspace_initialized.get_untracked() {
            store.touch_activity();
            store.save_workspace();
        } else {
            workspace_initialized.set(true);
        }
    });

    // Drive native looping ambient soundscape audio whenever Focus audio toggles or layers change.
    effect(move || {
        let playing = store.soundscape_playing.get();
        let preset = store.soundscape_preset.get();
        let noise = store.active_noise.get();
        let band = store.active_band.get();
        if playing {
            ambient_audio.start(preset, noise, band);
        } else {
            ambient_audio.stop();
        }
    });

    let _ambient_loop = set_interval(AmbientAudioHandle::loop_interval(), move || {
        ambient_audio.tick_loop();
    });

    // Open or focus the dedicated EcclesiaPDF-style Settings window whenever triggered.
    let last_settings_tick = signal(0_u64);
    effect(move || {
        let tick = store.settings_open_tick.get();
        if tick > last_settings_tick.get_untracked() {
            last_settings_tick.set(tick);
            store.touch_activity();
            settings_window.open(store);
        }
    });

    // Re-apply any saved non-default app icon shortly after window creation so live
    // OS window/dock icons and shortcuts stay consistent across launches & self-updates.
    let _icon_restore = set_timeout(Duration::from_millis(150), move || {
        let saved = store.app_icon.get_untracked();
        if !saved.is_default() {
            let _ = ecclesia_time_platform::apply_app_icon(saved);
        }
    });

    // Global app-wide shortcuts (`KeyScope::App` + `When::Always` so every shortcut works
    // in both the main window and standalone Settings window, even while an input is focused).
    let app_wide = KeyOptions {
        when: When::Always,
        scope: KeyScope::App,
        ..KeyOptions::default()
    };

    on_key_with("mod+k", app_wide, move |_| {
        store.touch_activity();
        if store.vault_locked.get_untracked() {
            return;
        }
        if settings_window.is_fallback_open() {
            settings_window.close();
        }
        store.command_open.update(|open| *open = !*open);
    });
    on_key_with("mod+,", app_wide, move |_| {
        store.touch_activity();
        if store.vault_locked.get_untracked() {
            return;
        }
        store.command_open.set(false);
        store.open_settings();
    });

    let zoom_in = move |_: &str| {
        store.touch_activity();
        store.ui_scale_pct.update(|pct| {
            *pct = pct
                .saturating_add(5)
                .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
        });
        store.persist_settings();
    };
    on_key_with("mod+=", app_wide, zoom_in);
    on_key_with("mod+shift+=", app_wide, zoom_in);
    on_key_with("mod+-", app_wide, move |_| {
        store.touch_activity();
        store.ui_scale_pct.update(|pct| {
            *pct = pct
                .saturating_sub(5)
                .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
        });
        store.persist_settings();
    });
    on_key_with("mod+0", app_wide, move |_| {
        store.touch_activity();
        store.ui_scale_pct.set(DEFAULT_UI_SCALE_PCT);
        store.persist_settings();
    });

    let font_up = move |_: &str| {
        store.touch_activity();
        let next = store
            .font_size_px
            .get_untracked()
            .saturating_add(1)
            .clamp(MIN_FONT_PX, MAX_FONT_PX);
        set_current_font_px(next);
        store.font_size_px.set(next);
        store.persist_settings();
    };
    on_key_with("mod+alt+=", app_wide, font_up);
    on_key_with("mod+alt+shift+=", app_wide, font_up);
    on_key_with("mod+alt+-", app_wide, move |_| {
        store.touch_activity();
        let next = store
            .font_size_px
            .get_untracked()
            .saturating_sub(1)
            .clamp(MIN_FONT_PX, MAX_FONT_PX);
        set_current_font_px(next);
        store.font_size_px.set(next);
        store.persist_settings();
    });
    on_key_with("mod+alt+0", app_wide, move |_| {
        store.touch_activity();
        set_current_font_px(DEFAULT_FONT_PX);
        store.font_size_px.set(DEFAULT_FONT_PX);
        store.persist_settings();
    });

    for (key, target) in [
        ("mod+1", NavSection::Today),
        ("mod+2", NavSection::Tasks),
        ("mod+3", NavSection::Focus),
        ("mod+4", NavSection::Habits),
        ("mod+5", NavSection::Analytics),
        ("mod+6", NavSection::Timers),
        ("mod+7", NavSection::Alarms),
        ("mod+8", NavSection::Stopwatch),
        ("mod+9", NavSection::WorldClock),
    ] {
        on_key_with(key, app_wide, move |_| {
            store.touch_activity();
            if store.vault_locked.get_untracked() {
                return;
            }
            if settings_window.is_fallback_open() {
                settings_window.close();
            }
            store.command_open.set(false);
            store.section.set(target);
        });
    }

    on_key_with("mod+shift+l", app_wide, move |_| {
        store.touch_activity();
        let next_locked = !store.vault_locked.get_untracked();
        if next_locked {
            store.command_open.set(false);
            settings_window.close();
        }
        store.vault_locked.set(next_locked);
    });

    on_key_with("escape", app_wide, move |_| {
        store.touch_activity();
        if store.command_open.get_untracked() {
            store.command_query.set(String::new());
            store.command_open.set(false);
        } else if settings_window.is_fallback_open() {
            settings_window.close();
        } else if store.active_alert.with_untracked(Option::is_some) {
            store.active_alert.set(None);
        }
    });

    // Live clock, timer-ringing, alarm-firing, date-rollover, and auto-lock monitor.
    let focus_was_overtime = signal(false);
    let alerted_timer_ids: Signal<Vec<u64>> = signal(Vec::new());
    let last_fired_alarm: Signal<Option<AlarmFireKey>> = signal(None);

    let _ticker = set_interval(Duration::from_millis(250), move || {
        let now = now_instant();
        let active_sec = store.section.get_untracked();
        let focus_running = store.focus_timer.with_untracked(|t| t.is_running());
        let any_timer_running = store
            .multi_timers
            .with_untracked(|b| b.timers().iter().any(|t| t.is_running()));
        let routine_running = store
            .routine_runner
            .with_untracked(|r| r.status() == ecclesia_clocks::routine::RoutineStatus::Running);
        let sw_running = store.stopwatch.with_untracked(|s| s.is_running());
        let any_alarm_enabled = store
            .alarms
            .with_untracked(|list| list.iter().any(|a| a.enabled));

        let needs_clock_tick = focus_running
            || any_timer_running
            || routine_running
            || sw_running
            || matches!(
                active_sec,
                NavSection::WorldClock | NavSection::Alarms | NavSection::Today
            );
        if needs_clock_tick {
            store.clock_now.set(now);
        }

        // Roll `today` over cleanly if midnight passed while running.
        let current_day = local_today(now);
        if current_day != store.today.get_untracked() {
            store.today.set(current_day);
        }

        // Enforce inactivity auto-lock timeout when configured in Settings.
        if !store.vault_locked.get_untracked()
            && let Some(mins) = store.auto_lock_minutes.get_untracked()
        {
            let idle_ms = now
                .utc_ms()
                .saturating_sub(store.last_activity_ms.get_untracked());
            let limit_ms = i64::from(mins).saturating_mul(60_000);
            if idle_ms >= limit_ms {
                store.vault_locked.set(true);
            }
        }

        // Play Zen Bowl chime once when a running Focus session crosses 00:00 into overtime.
        let is_focus_over =
            focus_running && store.focus_timer.with_untracked(|t| t.is_overtime(now));
        if is_focus_over && !focus_was_overtime.get_untracked() {
            focus_was_overtime.set(true);
            if store.chimes_enabled.get_untracked() {
                play_chime_preset(ChimePreset::ZenBowl, 0.85);
            }
        } else if !is_focus_over && focus_was_overtime.get_untracked() {
            focus_was_overtime.set(false);
        }

        // Detect newly ringing Multi-Timers and raise a global alert + chime.
        let ringing_now: Vec<(u64, String)> = store.multi_timers.with_untracked(|board| {
            board
                .timers()
                .iter()
                .filter(|t| t.is_ringing(now))
                .map(|t| (t.id().raw(), t.label().to_owned()))
                .collect()
        });
        let prev_alerted = alerted_timer_ids.get_untracked();
        for (tid, label) in &ringing_now {
            if !prev_alerted.contains(tid) {
                store.active_alert.set(Some(ActiveClockAlert::Timer {
                    timer_id: *tid,
                    label: label.clone(),
                }));
                if store.chimes_enabled.get_untracked() {
                    play_chime_preset(ChimePreset::BreakBell, 0.9);
                }
            }
        }
        let active_ring_ids: Vec<u64> = ringing_now.into_iter().map(|(id, _)| id).collect();
        if active_ring_ids != prev_alerted {
            alerted_timer_ids.set(active_ring_ids);
        }

        // Trigger enabled wall-clock alarms when local `(hour, minute)` matches.
        if any_alarm_enabled {
            let local = instant_to_local(now);
            let today_wd = core_to_alarm_weekday(current_day.weekday());
            let use_24h = store.use_24h_clock.get_untracked();
            let triggered = store.alarms.with_untracked(|list| {
                list.iter().find_map(|alarm| {
                    if !alarm.enabled {
                        return None;
                    }
                    if alarm.time_of_day.hour != local.hour
                        || alarm.time_of_day.minute != local.minute
                    {
                        return None;
                    }
                    if !alarm.repeat_weekdays.is_empty()
                        && !alarm.repeat_weekdays.contains(today_wd)
                    {
                        return None;
                    }
                    if alarm.skip_next_date == Some((local.year, local.month, local.day)) {
                        return None;
                    }
                    let key = AlarmFireKey {
                        alarm_id: alarm.id,
                        year: local.year,
                        month: local.month,
                        day: local.day,
                        hour: local.hour,
                        minute: local.minute,
                    };
                    if last_fired_alarm.get_untracked() == Some(key) {
                        return None;
                    }
                    Some((
                        key,
                        alarm.id,
                        alarm.label.clone(),
                        format_clock_hm(alarm.time_of_day.hour, alarm.time_of_day.minute, use_24h),
                    ))
                })
            });
            if let Some((key, alarm_id, label, time_label)) = triggered {
                last_fired_alarm.set(Some(key));
                store.active_alert.set(Some(ActiveClockAlert::Alarm {
                    alarm_id,
                    label,
                    time_label,
                }));
                if store.chimes_enabled.get_untracked() {
                    play_chime_preset(ChimePreset::AlarmCrescendoPulse, 0.95);
                }
            }
        }
    });

    // Outer viewport frame clips cleanly; inner `.absolute().top_0().left_0()` surface avoids
    // Flexbox shrinking when `ui_scale_pct < 100%`, filling 100% of the window at every scale.
    view()
        .relative()
        .flex_1()
        .overflow_hidden()
        .bg(move || store.theme.get().palette().paper)
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .origin_top_left()
                .scale(move || f32::from(store.ui_scale_pct.get()) / 100.0)
                .w(move || percentage(100.0 / f32::from(store.ui_scale_pct.get())))
                .h(move || percentage(100.0 / f32::from(store.ui_scale_pct.get())))
                .bg(move || store.theme.get().palette().paper)
                .text_color(move || store.theme.get().palette().ink)
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .child(dynamic(move || {
                            let _font_px = store.font_size_px.get();
                            sidebar_rail(store).into_element()
                        }))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .child(dynamic(move || {
                                    let _font_px = store.font_size_px.get();
                                    active_alert_banner(store).into_element()
                                }))
                                .child(scroll().flex_1().child(
                                    view().p(px(28.0)).gap(px(20.0)).child(dynamic(move || {
                                        // Re-render active view whenever section OR app font size changes.
                                        let _font_px = store.font_size_px.get();
                                        match store.section.get() {
                                            NavSection::Today => today_view(store).into_element(),
                                            NavSection::Tasks => tasks_view(store).into_element(),
                                            NavSection::Focus => focus_view(store).into_element(),
                                            NavSection::Timers => timers_view_with_tab(
                                                store,
                                                TimersSubView::MultiTimer,
                                            )
                                            .into_element(),
                                            NavSection::Alarms => {
                                                clocks_view_with_tab(store, ClocksTab::Alarms)
                                                    .into_element()
                                            }
                                            NavSection::Stopwatch => timers_view_with_tab(
                                                store,
                                                TimersSubView::Stopwatch,
                                            )
                                            .into_element(),
                                            NavSection::WorldClock => {
                                                clocks_view_with_tab(store, ClocksTab::WorldClock)
                                                    .into_element()
                                            }
                                            NavSection::Habits => habits_view(store).into_element(),
                                            NavSection::Analytics => {
                                                analytics_view(store).into_element()
                                            }
                                            NavSection::VaultSync => {
                                                vault_sync_view(store).into_element()
                                            }
                                        }
                                    })),
                                )),
                        ),
                )
                .child(dynamic(move || {
                    let _font_px = store.font_size_px.get();
                    command_palette_overlay(store).into_element()
                }))
                .child(settings_window.fallback_modal(store))
                .child(dynamic(move || {
                    let _font_px = store.font_size_px.get();
                    vault_lock_curtain(store).into_element()
                })),
        )
}

fn active_alert_banner(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    dynamic(move || {
        let Some(alert) = store.active_alert.get() else {
            return view().into_element();
        };
        let (badge_text, heading, detail) = match &alert {
            ActiveClockAlert::Alarm {
                label, time_label, ..
            } => (
                "Alarm Ringing",
                format!("{label} ({time_label})"),
                "Dismiss or snooze this alarm.".to_owned(),
            ),
            ActiveClockAlert::Timer { label, .. } => (
                "Timer Complete",
                label.clone(),
                "Countdown reached 00:00.".to_owned(),
            ),
        };
        let alert_for_snooze = alert.clone();
        let alert_for_dismiss = alert;

        view()
            .w_full()
            .px(px(20.0))
            .py(px(12.0))
            .bg(move || theme.get().palette().danger_soft)
            .border_b_1()
            .border_color(move || theme.get().palette().danger)
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(icon(IconKind::Bell, 16.0, move || {
                        theme.get().palette().danger
                    }))
                    .child(ec_badge(theme, BadgeTone::Danger, badge_text))
                    .child(
                        text(heading)
                            .text_size(fpx(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(
                        text(detail)
                            .text_size(fpx(12.5))
                            .text_color(move || theme.get().palette().ink_70),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(ec_button(
                        theme,
                        ButtonTone::Secondary,
                        match alert_for_snooze {
                            ActiveClockAlert::Alarm { .. } => "Open Alarms",
                            ActiveClockAlert::Timer { .. } => "+5m",
                        },
                        move || {
                            store.touch_activity();
                            match &alert_for_snooze {
                                ActiveClockAlert::Alarm { .. } => {
                                    store.section.set(NavSection::Alarms);
                                    store.active_alert.set(None);
                                }
                                ActiveClockAlert::Timer { timer_id, .. } => {
                                    let now = now_instant();
                                    store.clock_now.set(now);
                                    store.multi_timers.update(|board| {
                                        let _ = board.extend_by_step(
                                            TimerId::new(*timer_id),
                                            TimerExtendStep::FiveMinutes,
                                        );
                                    });
                                    store.active_alert.set(None);
                                }
                            }
                        },
                    ))
                    .child(ec_button(
                        theme,
                        ButtonTone::Primary,
                        "Dismiss",
                        move || {
                            store.touch_activity();
                            if let ActiveClockAlert::Timer { timer_id, .. } = &alert_for_dismiss {
                                store.multi_timers.update(|board| {
                                    let _ = board.reset(TimerId::new(*timer_id));
                                });
                            } else if let ActiveClockAlert::Alarm { alarm_id, .. } =
                                &alert_for_dismiss
                            {
                                // Auto-disable one-shot alarms after dismissal.
                                store.alarms.update(|list| {
                                    if let Some(alarm) = list.iter_mut().find(|a| a.id == *alarm_id)
                                        && alarm.repeat_weekdays.is_empty()
                                    {
                                        alarm.disable();
                                    }
                                });
                            }
                            store.active_alert.set(None);
                        },
                    )),
            )
            .into_element()
    })
}

fn nav_button(store: AppStore, sec: NavSection) -> impl IntoElement {
    let theme = store.theme;
    button()
        .accessibility_label(sec.label())
        .selected(move || store.section.get() == sec)
        .on_press(move || {
            store.touch_activity();
            store.section.set(sec);
        })
        .min_h(px(34.0))
        .px(px(10.0))
        .py(px(6.0))
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .rounded(px(radius::CONTROL))
        .bg(move || {
            let p = theme.get().palette();
            if store.section.get() == sec {
                p.accent_soft
            } else {
                p.card.opacity(0.0)
            }
        })
        .hover(move |s| {
            s.bg(move || {
                let p = theme.get().palette();
                if store.section.get() == sec {
                    p.accent_soft
                } else {
                    p.well
                }
            })
        })
        .active(|s| s.opacity(0.8))
        .focus_visible(move |s| {
            s.outline(px(2.0))
                .outline_color(move || theme.get().palette().accent)
        })
        .child(view().w(px(3.0)).h(px(16.0)).rounded(px(2.0)).bg(move || {
            let p = theme.get().palette();
            if store.section.get() == sec {
                p.accent
            } else {
                p.card.opacity(0.0)
            }
        }))
        .child(icon(section_icon(sec), 15.0, move || {
            let p = theme.get().palette();
            if store.section.get() == sec {
                p.accent
            } else {
                p.ink_55
            }
        }))
        .child(
            text(sec.label())
                .text_size(fpx(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || {
                    let p = theme.get().palette();
                    if store.section.get() == sec {
                        p.accent
                    } else {
                        p.ink
                    }
                }),
        )
}

fn rail_group_caption(store: AppStore, label: &'static str) -> impl IntoElement {
    let theme = store.theme;
    view().px(px(10.0)).pt(px(8.0)).pb(px(2.0)).child(
        text(label)
            .text_size(fpx(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme.get().palette().ink_55),
    )
}

fn sidebar_rail(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w(px(228.0))
        .p(px(14.0))
        .gap(px(4.0))
        .bg(move || theme.get().palette().card)
        .border_r_1()
        .border_color(move || theme.get().palette().line)
        .child(
            view()
                .px(px(8.0))
                .pt(px(4.0))
                .pb(px(8.0))
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(9.0))
                        .child(
                            image(move || store.app_icon.get().tile_data_uri())
                                .size(px(22.0))
                                .rounded(px(5.0)),
                        )
                        .child(
                            text("Ecclesia")
                                .text_size(fpx(16.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    theme.get().label().to_owned()
                })),
        )
        .child(
            button()
                .accessibility_label("Open Command Palette")
                .on_press(move || {
                    store.touch_activity();
                    store.command_open.set(true);
                })
                .min_h(px(34.0))
                .px(px(10.0))
                .py(px(6.0))
                .mb(px(4.0))
                .flex_row()
                .items_center()
                .justify_between()
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .active(|s| s.opacity(0.82))
                .focus_visible(move |s| {
                    s.outline(px(2.0))
                        .outline_color(move || theme.get().palette().accent)
                })
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .child(icon(IconKind::Search, 14.0, move || {
                            theme.get().palette().ink_55
                        }))
                        .child(
                            text("Command & Math")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_70),
                        ),
                )
                .child(
                    text("Ctrl+K")
                        .text_size(fpx(10.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            scroll().flex_1().child(
                view()
                    .gap(px(2.0))
                    .child(rail_group_caption(store, "PLANNER"))
                    .children(
                        NavSection::planner_sections()
                            .into_iter()
                            .map(move |sec| nav_button(store, sec)),
                    )
                    .child(
                        view()
                            .my(px(6.0))
                            .mx(px(8.0))
                            .h(px(1.0))
                            .bg(move || theme.get().palette().line),
                    )
                    .child(rail_group_caption(store, "CLOCK & TIME"))
                    .children(
                        NavSection::clock_sections()
                            .into_iter()
                            .map(move |sec| nav_button(store, sec)),
                    ),
            ),
        )
        .child(
            view()
                .pt(px(8.0))
                .gap(px(5.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .child(nav_button(store, NavSection::VaultSync))
                .child(
                    button()
                        .accessibility_label("Settings")
                        .on_press(move || {
                            store.touch_activity();
                            store.open_settings();
                        })
                        .min_h(px(34.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .rounded(px(radius::CONTROL))
                        .bg(move || theme.get().palette().card.opacity(0.0))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .active(|s| s.opacity(0.8))
                        .focus_visible(move |s| {
                            s.outline(px(2.0))
                                .outline_color(move || theme.get().palette().accent)
                        })
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(view().w(px(3.0)).h(px(16.0)))
                                .child(icon(IconKind::Settings, 15.0, move || {
                                    theme.get().palette().ink_55
                                }))
                                .child(
                                    text("Settings")
                                        .text_size(fpx(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                ),
                        )
                        .child(
                            text("Ctrl+,")
                                .text_size(fpx(10.5))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    // Mini Focus Status HUD pill in sidebar
                    button()
                        .accessibility_label("Jump to Active Focus Timer")
                        .on_press(move || {
                            store.touch_activity();
                            store.section.set(NavSection::Focus);
                        })
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .active(|s| s.opacity(0.82))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .child(icon(IconKind::Target, 14.0, move || {
                                    let p = theme.get().palette();
                                    if store.focus_timer.get().is_running() {
                                        p.accent
                                    } else {
                                        p.ink_55
                                    }
                                }))
                                .child(
                                    text(move || {
                                        if store.focus_timer.get().is_running() {
                                            "Focusing"
                                        } else {
                                            "Focus"
                                        }
                                    })
                                    .text_size(fpx(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || theme.get().palette().ink_70),
                                ),
                        )
                        .child(
                            text(move || {
                                store
                                    .focus_timer
                                    .get()
                                    .format_readout(store.clock_now.get())
                            })
                            .text_size(fpx(12.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    button()
                        .accessibility_label("Lock Vault")
                        .on_press(move || store.vault_locked.set(true))
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .active(|s| s.opacity(0.82))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon(IconKind::Shield, 14.0, move || {
                                    theme.get().palette().success
                                }))
                                .child(
                                    text("Local-First Vault")
                                        .text_size(fpx(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink_70),
                                ),
                        )
                        .child(icon(IconKind::Lock, 13.0, move || {
                            theme.get().palette().ink_55
                        })),
                ),
        )
}

fn vault_lock_curtain(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    when(store.vault_locked, move || {
        view()
            .absolute()
            .inset_0()
            .z_index(120)
            .items_center()
            .justify_center()
            .bg(move || theme.get().palette().paper)
            .child(
                ec_card(theme)
                    .w(px(380.0))
                    .items_center()
                    .gap(px(16.0))
                    .child(icon(IconKind::Lock, 32.0, move || {
                        theme.get().palette().accent
                    }))
                    .child(
                        text("Ecclesia Vault Locked")
                            .text_size(fpx(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(
                        text("Zero plaintext in active view. Sensitive notifications redacted.")
                            .text_size(fpx(13.0))
                            .text_color(move || theme.get().palette().ink_55),
                    )
                    .child(ec_badge(theme, BadgeTone::Neutral, move || {
                        format!("Vault ID: {}", store.vault_id_short.get())
                    }))
                    .child(ec_button(
                        theme,
                        ButtonTone::Primary,
                        "Unlock Vault",
                        move || {
                            store.touch_activity();
                            store.vault_locked.set(false);
                        },
                    )),
            )
    })
}
