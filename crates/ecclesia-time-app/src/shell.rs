//! Adaptive Pure Rust NSH 0.8+ application shell unifying Planner and direct
//! Windows-Clock-style timekeeping workspaces (`Today`, `Tasks`, `Focus`, `Habits`,
//! `Analytics`, `Timers`, `Alarm`, `Stopwatch`, `World Clock`, `Vault & Sync`),
//! live focus/timer/alarm engine with native audio playback, OS notifications &
//! Windows taskbar badges, reactive native dark/light title bar sync, native
//! desktop application menu bar, inactivity auto-lock, `Ctrl/Cmd+K` Command Palette,
//! independent Overall UI Scale & App Font Size controls, dedicated EcclesiaPDF-style
//! Settings window (`Ctrl/Cmd+,`), encrypted local vault persistence, graceful quit
//! flush, and Zero-Knowledge Vault Lock curtain.

use std::time::{Duration, Instant};

use ecclesia_audio::ChimePreset;
use ecclesia_clocks::alarm::Weekday as AlarmWeekday;
use ecclesia_clocks::multi_timer::{TimerExtendStep, TimerId};
use ecclesia_temporal::instant_to_local;
use ecclesia_time_core::{
    ActivityCrumb, IdleDisposition, TimeLogEntry, TimeLogSource, Weekday as CoreWeekday,
    prune_expired_crumbs, recover_idle_time,
};
use ecclesia_time_platform::{foreground_window_sample, is_excluded_window, os_idle_duration};
use nsh_base::button;
use nsh_core::desktop::MenuRole;
use nsh_core::element::desktop::{MenuItem, main_window, on_app_quit, set_application_menu};
use nsh_core::geometry::percentage;
use nsh_core::keymap::When;
use nsh_core::notifications::Notification;
use nsh_core::platform::Appearance;
use nsh_core::prelude::*;

use crate::audio_playback::{AmbientAudioHandle, play_chime_preset};
use crate::features::{
    analytics::analytics_view,
    clocks::{ClocksTab, clocks_view_with_tab},
    command_palette::command_palette_overlay,
    focus::focus_view,
    habits::habits_view,
    overview::overview_view,
    reminders::reminders_view,
    settings::SettingsWindow,
    tasks::tasks_view,
    timers::{TimersSubView, timers_view_with_tab},
    today::today_view,
    vault_sync::vault_sync_view,
    work_time::{format_hh_mm_ss, work_time_view},
};
use crate::persistence::is_ephemeral_test_process;
use crate::state::{
    ActiveClockAlert, AppStore, NavSection, PendingIdleRecovery, local_today, now_instant,
};
use crate::ui::{
    DEFAULT_FONT_PX, DEFAULT_UI_SCALE_PCT, MAX_FONT_PX, MAX_UI_SCALE_PCT, MIN_FONT_PX,
    MIN_UI_SCALE_PCT,
    controls::{BadgeTone, ButtonTone, ec_badge, ec_button, ec_card},
    format_clock_hm, fpx,
    icons::{IconKind, icon},
    set_current_font_px,
    theme::{ThemeId, radius},
};

fn section_icon(section: NavSection) -> IconKind {
    match section {
        NavSection::Overview => IconKind::LayoutGrid,
        NavSection::Today => IconKind::Clock,
        NavSection::Tasks => IconKind::CheckSquare,
        NavSection::WorkTime => IconKind::Briefcase,
        NavSection::Focus => IconKind::Target,
        NavSection::Timers => IconKind::Timer,
        NavSection::Alarms => IconKind::Bell,
        NavSection::Reminders => IconKind::Calendar,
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

    // Persist theme changes and synchronize native OS window title bar appearance
    // (Windows dark/light caption repaint in NSH 0.8+, macOS & Linux scheme sync).
    let last_theme = signal(store.theme.get_untracked());
    effect(move || {
        let next = store.theme.get();
        set_color_scheme(if next.is_dark() {
            Appearance::Dark
        } else {
            Appearance::Light
        });
        if next != last_theme.get_untracked() {
            last_theme.set(next);
            store.touch_activity();
            store.persist_settings();
        }
    });

    // Sync native desktop Application Menu Bar (File, Edit, View, Workspaces, Window)
    // reactively with active theme, active workspace, and vault lock state (NSH 0.8+).
    effect(move || {
        let active_theme = store.theme.get();
        let active_section = store.section.get();
        let locked = store.vault_locked.get();
        let lock_enabled = store.vault_lock_enabled.get();
        set_application_menu(Some(build_application_menu(
            store,
            settings_window,
            active_theme,
            active_section,
            locked,
            lock_enabled,
        )));
    });

    // Keep native Windows taskbar / macOS dock notification badge synchronized with active
    // alerts and remaining Today tasks (redacted to 0 whenever the Vault is locked).
    effect(move || {
        let locked = store.vault_locked.get();
        let alert_count = u32::from(store.active_alert.with(Option::is_some));
        let remaining_today = store.task_graph.with(|graph| {
            graph
                .tasks()
                .filter(|t| t.status != ecclesia_time_core::TaskStatus::Completed)
                .count()
                .min(99) as u32
        });
        let badge = if locked {
            0
        } else {
            alert_count.saturating_add(remaining_today)
        };
        set_badge(badge);
    });

    // Route native OS notification clicks straight to the matching workspace & focus window.
    let _notification_presses = spawn(async move {
        loop {
            let id = next_notification_press().await;
            main_window().show();
            main_window().focus();
            if store.vault_locked.get_untracked() {
                continue;
            }
            if id.starts_with("alarm:") {
                store.section.set(NavSection::Alarms);
            } else if id.starts_with("reminder:") {
                store.section.set(NavSection::Reminders);
            } else if id.starts_with("timer:") {
                store.section.set(NavSection::Timers);
            } else if id.starts_with("focus:") {
                store.section.set(NavSection::Focus);
            }
        }
    });

    // Flush encrypted local vault & preferences atomically on graceful app quit.
    on_app_quit(move || {
        store.save_workspace();
        store.persist_settings();
        async {}
    });

    // Automatically seal & persist user workspace mutations to encrypted `vault.ecbin`.
    let workspace_initialized = signal(false);
    effect(move || {
        store.task_graph.with(|_| {});
        store.time_blocks.with(|_| {});
        store.world_cities.with(|_| {});
        store.alarms.with(|_| {});
        store.reminders.with(|_| {});
        store.milestones.with(|_| {});
        store.habits.with(|_| {});
        store.focus_logs.with(|_| {});
        store.time_logs.with(|_| {});
        store.sync_targets.with(|_| {});
        store.recovery_phrase_preview.with(|_| {});
        store.work_schedule.with(|_| {});
        store.active_shift.with(|_| {});
        store.parallel_shifts.with(|_| {});
        store.work_favorites.with(|_| {});
        store.leaves.with(|_| {});
        store.leave_allowance.with(|_| {});
        store.clients.with(|_| {});
        store.project_billing.with(|_| {});
        store.tag_modifiers.with(|_| {});
        store.expenses.with(|_| {});
        store.rounding_rule.with(|_| {});
        store.currency.with(|_| {});
        store.activity_policy.with(|_| {});
        store.activity_rules.with(|_| {});
        store.activity_crumbs.with(|_| {});
        store.idle_threshold_minutes.with(|_| {});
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
        ("mod+shift+o", NavSection::Overview),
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

    on_key_with("mod+shift+w", app_wide, move |_| {
        store.touch_activity();
        if store.vault_locked.get_untracked() {
            return;
        }
        if settings_window.is_fallback_open() {
            settings_window.close();
        }
        store.command_open.set(false);
        store.section.set(NavSection::WorkTime);
    });

    on_key_with("mod+shift+r", app_wide, move |_| {
        store.touch_activity();
        if store.vault_locked.get_untracked() {
            return;
        }
        if settings_window.is_fallback_open() {
            settings_window.close();
        }
        store.command_open.set(false);
        store.section.set(NavSection::Reminders);
    });

    on_key_with("mod+shift+l", app_wide, move |_| {
        store.touch_activity();
        let currently_locked = store.vault_locked.get_untracked();
        if !currently_locked && !store.vault_lock_enabled.get_untracked() {
            return;
        }
        let next_locked = !currently_locked;
        if next_locked {
            store.command_open.set(false);
            settings_window.close();
        }
        store.vault_locked.set(next_locked);
    });

    on_key_with("mod+b", app_wide, move |_| {
        store.touch_activity();
        if store.vault_locked.get_untracked() {
            return;
        }
        store.sidebar_open.update(|open| *open = !*open);
        store.persist_settings();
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
        } else if store.pending_idle_recovery.with_untracked(Option::is_some) {
            store.pending_idle_recovery.set(None);
        }
    });

    // Live clock, timer-ringing, alarm-firing, date-rollover, OS idle recovery,
    // opt-in local activity sampling, and auto-lock monitor.
    let focus_was_overtime = signal(false);
    let alerted_timer_ids: Signal<Vec<u64>> = signal(Vec::new());
    let alerted_reminder_ids: Signal<Vec<u64>> = signal(Vec::new());
    let last_fired_alarm: Signal<Option<AlarmFireKey>> = signal(None);
    let last_idle_prompt_start_ms: Signal<Option<i64>> = signal(None);
    let last_activity_sample_ms: Signal<i64> = signal(now_instant().utc_ms());
    let hi_res_epoch = Instant::now();

    // High-resolution 33 ms live ticker (desktop live mode only; never runs in deterministic tests)
    // driving Windows-Clock microsecond precision (`.xxxxxx`) and the smooth Sweep Second Hand
    // across Focus, Multi-Timers, Routines, Stopwatch, and Active / Parallel Work Shifts.
    let _focus_hi_res_ticker = set_interval(Duration::from_millis(33), move || {
        if is_ephemeral_test_process() {
            return;
        }
        let focus_active = store.focus_timer.with_untracked(|t| t.is_running());
        let timer_active = store
            .multi_timers
            .with_untracked(|b| b.timers().iter().any(|t| t.is_running()));
        let routine_active = store
            .routine_runner
            .with_untracked(|r| r.status() == ecclesia_clocks::routine::RoutineStatus::Running);
        let sw_active = store.stopwatch.with_untracked(|s| s.is_running());
        let shift_active = store
            .active_shift
            .with_untracked(|opt| opt.as_ref().is_some_and(|s| !s.is_paused()))
            || store
                .parallel_shifts
                .with_untracked(|list| list.iter().any(|s| !s.is_paused()));
        let reminders_live = store.section.get_untracked() == NavSection::Reminders
            && store
                .reminders
                .with_untracked(|list| list.iter().any(|r| !r.acknowledged));
        if focus_active
            || timer_active
            || routine_active
            || sw_active
            || shift_active
            || reminders_live
        {
            store.clock_now.set(now_instant());
            store
                .focus_subsec_micros
                .set(hi_res_epoch.elapsed().subsec_micros());
        }
    });

    let _ticker = set_interval(Duration::from_millis(250), move || {
        let now = now_instant();
        let active_sec = store.section.get_untracked();
        let focus_running = store.focus_timer.with_untracked(|t| t.is_running());
        let active_shift_present = store.active_shift.with_untracked(Option::is_some)
            || store.parallel_shifts.with_untracked(|l| !l.is_empty());
        let active_shift_working = store
            .active_shift
            .with_untracked(|opt| opt.as_ref().is_some_and(|s| !s.is_paused()));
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

        let analog_hands_live = store.show_hour_minute_hands.get_untracked()
            && matches!(active_sec, NavSection::Focus | NavSection::Timers);
        let needs_clock_tick = focus_running
            || active_shift_present
            || any_timer_running
            || routine_running
            || sw_running
            || analog_hands_live
            || matches!(
                active_sec,
                NavSection::WorldClock
                    | NavSection::Alarms
                    | NavSection::Reminders
                    | NavSection::Today
                    | NavSection::WorkTime
            );
        if needs_clock_tick {
            store.clock_now.set(now);
        }

        // Roll `today` over cleanly if midnight passed while running.
        let current_day = local_today(now);
        if current_day != store.today.get_untracked() {
            store.today.set(current_day);
        }

        // OS idle time detection while a Work Shift or Focus Timer is actively running.
        if !is_ephemeral_test_process()
            && !store.vault_locked.get_untracked()
            && (active_shift_working || focus_running)
            && store.pending_idle_recovery.with_untracked(Option::is_none)
            && let Some(idle_dur) = os_idle_duration()
        {
            let threshold_secs =
                u64::from(store.idle_threshold_minutes.get_untracked().max(1)) * 60;
            if idle_dur.as_secs() >= threshold_secs {
                let idle_ms = i64::try_from(idle_dur.as_millis()).unwrap_or(i64::MAX);
                let idle_start_ms = now.utc_ms().saturating_sub(idle_ms);
                let session_start_ms = if active_shift_working {
                    store
                        .active_shift
                        .with_untracked(|opt| opt.as_ref().map(|s| s.started_utc_ms))
                        .unwrap_or(now.utc_ms())
                } else {
                    let elapsed_ms = store
                        .focus_timer
                        .with_untracked(|t| i64::try_from(t.elapsed(now).as_millis()).unwrap_or(0));
                    now.utc_ms().saturating_sub(elapsed_ms)
                };
                let already_prompted = last_idle_prompt_start_ms
                    .get_untracked()
                    .is_some_and(|prev| (idle_start_ms - prev).abs() < 30_000);
                if idle_start_ms >= session_start_ms && !already_prompted {
                    last_idle_prompt_start_ms.set(Some(idle_start_ms));
                    store.pending_idle_recovery.set(Some(PendingIdleRecovery {
                        idle_start_utc_ms: idle_start_ms,
                        detected_at_utc_ms: now.utc_ms(),
                        idle_minutes: u32::try_from(idle_dur.as_secs() / 60).unwrap_or(u32::MAX),
                        target_label: if active_shift_working {
                            "Work Shift".to_owned()
                        } else {
                            "Focus Session".to_owned()
                        },
                        is_work_shift: active_shift_working,
                    }));
                }
            }
        }

        // Opt-in local passive activity sampling (ONLY when activity_policy.enabled == true).
        let activity_enabled = store.activity_policy.with_untracked(|p| p.enabled);
        let vault_locked = store.vault_locked.get_untracked();
        if !activity_enabled || vault_locked {
            last_activity_sample_ms.set(now.utc_ms());
        } else if !is_ephemeral_test_process()
            && now
                .utc_ms()
                .saturating_sub(last_activity_sample_ms.get_untracked())
                >= 10_000
        {
            let prev_ms = last_activity_sample_ms.get_untracked();
            last_activity_sample_ms.set(now.utc_ms());
            let policy = store.activity_policy.get_untracked();
            if let Some(sample) = foreground_window_sample()
                && !is_excluded_window(&sample, &policy.blocklist_terms)
                && !policy.is_blocked(&sample.app_name, &sample.window_title)
            {
                let threshold_secs =
                    u64::from(store.idle_threshold_minutes.get_untracked().max(1)) * 60;
                let is_afk = os_idle_duration().is_some_and(|d| d.as_secs() >= threshold_secs);
                let clamped_start_ms = prev_ms
                    .max(now.utc_ms().saturating_sub(15_000))
                    .min(now.utc_ms());
                store.activity_crumbs.update(|crumbs| {
                    if let Some(last) = crumbs.last_mut()
                        && last.app_name == sample.app_name
                        && last.window_title == sample.window_title
                        && last.is_afk == is_afk
                        && now.utc_ms().saturating_sub(last.end_utc_ms) <= 15_000
                    {
                        last.end_utc_ms = now.utc_ms();
                    } else {
                        crumbs.push(ActivityCrumb {
                            start_utc_ms: clamped_start_ms,
                            end_utc_ms: now.utc_ms(),
                            app_name: sample.app_name,
                            window_title: sample.window_title,
                            is_afk,
                        });
                    }
                    prune_expired_crumbs(crumbs, now.utc_ms(), &policy);
                });
            }
        }

        // Enforce inactivity auto-lock timeout when Vault Lock is enabled & configured in Settings.
        if store.vault_lock_enabled.get_untracked()
            && !store.vault_locked.get_untracked()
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

        // Play Zen Bowl chime & show OS notification once when a running Focus session crosses 00:00.
        let is_focus_over =
            focus_running && store.focus_timer.with_untracked(|t| t.is_overtime(now));
        if is_focus_over && !focus_was_overtime.get_untracked() {
            focus_was_overtime.set(true);
            if store.chimes_enabled.get_untracked() {
                play_chime_preset(ChimePreset::ZenBowl, 0.85);
            }
            let locked = store.vault_locked.get_untracked();
            dispatch_os_alert(
                "focus:complete",
                "Focus Session Complete",
                "Your scheduled deep-work interval has finished.",
                locked,
            );
        } else if !is_focus_over && focus_was_overtime.get_untracked() {
            focus_was_overtime.set(false);
        }

        // Detect newly ringing Multi-Timers and raise a global alert, OS notification + chime.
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
                let locked = store.vault_locked.get_untracked();
                dispatch_os_alert(
                    &format!("timer:{tid}"),
                    "Timer Complete",
                    &format!("{label} has finished."),
                    locked,
                );
            }
        }
        let active_ring_ids: Vec<u64> = ringing_now.into_iter().map(|(id, _)| id).collect();
        if active_ring_ids != prev_alerted {
            alerted_timer_ids.set(active_ring_ids);
        }

        // Detect due event reminders (honoring lead_alert_minutes & snooze timestamps).
        let due_reminders: Vec<(u64, String)> = store.reminders.with_untracked(|list| {
            list.iter()
                .filter(|r| !r.acknowledged && now.utc_ms() >= r.effective_alert_utc_ms())
                .map(|r| (r.id, r.event_name.clone()))
                .collect()
        });
        let prev_rem_alerted = alerted_reminder_ids.get_untracked();
        for (rid, event_name) in &due_reminders {
            if !prev_rem_alerted.contains(rid) {
                store.active_alert.set(Some(ActiveClockAlert::Reminder {
                    reminder_id: *rid,
                    event_name: event_name.clone(),
                }));
                if store.chimes_enabled.get_untracked() {
                    play_chime_preset(ChimePreset::BreakBell, 0.85);
                }
                let locked = store.vault_locked.get_untracked();
                dispatch_os_alert(
                    &format!("reminder:{rid}"),
                    "Event Reminder",
                    &format!("Time for {event_name}"),
                    locked,
                );
            }
        }
        let active_rem_ids: Vec<u64> = due_reminders.into_iter().map(|(id, _)| id).collect();
        if active_rem_ids != prev_rem_alerted {
            alerted_reminder_ids.set(active_rem_ids);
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
                        alarm.time_of_day.hour,
                        alarm.time_of_day.minute,
                    ))
                })
            });
            if let Some((key, alarm_id, label, hour, minute)) = triggered {
                let time_label = format_clock_hm(hour, minute, use_24h);
                last_fired_alarm.set(Some(key));
                let locked = store.vault_locked.get_untracked();
                dispatch_os_alert(
                    &format!("alarm:{alarm_id}"),
                    "Alarm Ringing",
                    &format!("{label} ({time_label})"),
                    locked,
                );
                store.active_alert.set(Some(ActiveClockAlert::Alarm {
                    alarm_id,
                    label,
                    hour,
                    minute,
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
                        .min_h(px(0.0))
                        .child(dynamic(move || {
                            let _font_px = store.font_size_px.get();
                            top_global_bar(store).into_element()
                        }))
                        .child(
                            view()
                                .flex_1()
                                .min_h(px(0.0))
                                .flex_row()
                                .child(when(store.sidebar_open, move || {
                                    view()
                                        .flex_row()
                                        .flex_shrink(0.0)
                                        .child(dynamic(move || {
                                            let _font_px = store.font_size_px.get();
                                            icon_rail(store).into_element()
                                        }))
                                        .child(dynamic(move || {
                                            let _font_px = store.font_size_px.get();
                                            sidebar_rail(store).into_element()
                                        }))
                                }))
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .child(dynamic(move || {
                                            let _font_px = store.font_size_px.get();
                                            active_alert_banner(store).into_element()
                                        }))
                                        .child(dynamic(move || {
                                            let _font_px = store.font_size_px.get();
                                            idle_recovery_banner(store).into_element()
                                        }))
                                        .child(scroll().flex_1().child(
                                            view().p(px(26.0)).gap(px(20.0)).child(dynamic(
                                                move || {
                                                    // Re-render active view whenever section, app font size, or tickmark shape changes.
                                                    let _font_px = store.font_size_px.get();
                                                    let _tickmark = store.tickmark_shape.get();
                                                    match store.section.get() {
                                                        NavSection::Overview => {
                                                            overview_view(store).into_element()
                                                        }
                                                        NavSection::Today => {
                                                            today_view(store).into_element()
                                                        }
                                                        NavSection::Tasks => {
                                                            tasks_view(store).into_element()
                                                        }
                                                        NavSection::WorkTime => {
                                                            work_time_view(store).into_element()
                                                        }
                                                        NavSection::Focus => {
                                                            focus_view(store).into_element()
                                                        }
                                                        NavSection::Timers => timers_view_with_tab(
                                                            store,
                                                            TimersSubView::MultiTimer,
                                                        )
                                                        .into_element(),
                                                        NavSection::Alarms => clocks_view_with_tab(
                                                            store,
                                                            ClocksTab::Alarms,
                                                        )
                                                        .into_element(),
                                                        NavSection::Reminders => {
                                                            reminders_view(store).into_element()
                                                        }
                                                        NavSection::Stopwatch => {
                                                            timers_view_with_tab(
                                                                store,
                                                                TimersSubView::Stopwatch,
                                                            )
                                                            .into_element()
                                                        }
                                                        NavSection::WorldClock => {
                                                            clocks_view_with_tab(
                                                                store,
                                                                ClocksTab::WorldClock,
                                                            )
                                                            .into_element()
                                                        }
                                                        NavSection::Habits => {
                                                            habits_view(store).into_element()
                                                        }
                                                        NavSection::Analytics => {
                                                            analytics_view(store).into_element()
                                                        }
                                                        NavSection::VaultSync => {
                                                            vault_sync_view(store).into_element()
                                                        }
                                                    }
                                                },
                                            )),
                                        )),
                                ),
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
                label,
                hour,
                minute,
                ..
            } => {
                let time_label = format_clock_hm(*hour, *minute, store.use_24h_clock.get());
                (
                    "Alarm Ringing",
                    format!("{label} ({time_label})"),
                    "Dismiss or snooze this alarm.".to_owned(),
                )
            }
            ActiveClockAlert::Timer { label, .. } => (
                "Timer Complete",
                label.clone(),
                "Countdown reached 00:00.".to_owned(),
            ),
            ActiveClockAlert::Reminder { event_name, .. } => (
                "Reminder Due",
                event_name.clone(),
                "Scheduled event reminder reached its trigger time.".to_owned(),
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
                            ActiveClockAlert::Reminder { .. } => "+15m Snooze",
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
                                ActiveClockAlert::Reminder { reminder_id, .. } => {
                                    let now = now_instant();
                                    store.clock_now.set(now);
                                    store.reminders.update(|list| {
                                        if let Some(rem) =
                                            list.iter_mut().find(|r| r.id == *reminder_id)
                                        {
                                            rem.snoozed_until_utc_ms =
                                                Some(now.utc_ms().saturating_add(15 * 60_000));
                                        }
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
                            } else if let ActiveClockAlert::Reminder { reminder_id, .. } =
                                &alert_for_dismiss
                            {
                                store.reminders.update(|list| {
                                    if let Some(rem) =
                                        list.iter_mut().find(|r| r.id == *reminder_id)
                                    {
                                        rem.acknowledged = true;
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

fn idle_recovery_banner(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    dynamic(move || {
        let Some(pending) = store.pending_idle_recovery.get() else {
            return view().into_element();
        };
        let p_keep = pending.clone();
        let p_discard = pending.clone();
        let p_break = pending.clone();

        let apply_disposition = move |req: &PendingIdleRecovery, disposition: IdleDisposition| {
            store.touch_activity();
            let now = now_instant();
            store.clock_now.set(now);
            let break_id = store.alloc_id();

            if req.is_work_shift {
                if let Some(mut shift) = store.active_shift.get_untracked() {
                    let probe = TimeLogEntry {
                        id: 0,
                        task_id: shift.task_id,
                        project_id: shift.project_id,
                        tags: shift.tags.clone(),
                        start_utc_ms: shift.started_utc_ms,
                        end_utc_ms: req.detected_at_utc_ms.max(shift.started_utc_ms),
                        billable_cents_per_hour: shift.billable_cents_per_hour,
                        source: TimeLogSource::WorkClock,
                        notes: shift.notes.clone(),
                        billable: shift.billable,
                        client_id: shift.client_id,
                        invoiced_ref: None,
                        breaks: shift.breaks.clone(),
                    };
                    if let Ok(recovery) = recover_idle_time(
                        &probe,
                        req.idle_start_utc_ms
                            .clamp(probe.start_utc_ms, probe.end_utc_ms),
                        disposition,
                        break_id,
                    ) {
                        let _ = shift.recover_idle(
                            req.idle_start_utc_ms
                                .clamp(shift.started_utc_ms, req.detected_at_utc_ms),
                            req.detected_at_utc_ms.max(shift.started_utc_ms),
                            disposition,
                            break_id,
                        );
                        store.active_shift.set(Some(shift));
                        if let Some(break_entry) = recovery.break_entry {
                            store.time_logs.update(|logs| logs.push(break_entry));
                        }
                    }
                }
            } else {
                let end_ms = req.detected_at_utc_ms;
                let elapsed_ms = store.focus_timer.with_untracked(|t| {
                    i64::try_from(t.elapsed(now).as_millis()).unwrap_or(60_000)
                });
                let start_ms = end_ms.saturating_sub(elapsed_ms.max(60_000));
                let probe = TimeLogEntry {
                    id: 0,
                    task_id: None,
                    project_id: Some(10),
                    tags: vec!["focus".to_owned()],
                    start_utc_ms: start_ms,
                    end_utc_ms: end_ms,
                    billable_cents_per_hour: None,
                    source: TimeLogSource::Pomodoro,
                    notes: "Active focus session".to_owned(),
                    billable: false,
                    ..TimeLogEntry::default()
                };
                if let Ok(recovery) = recover_idle_time(
                    &probe,
                    req.idle_start_utc_ms.clamp(start_ms, end_ms),
                    disposition,
                    break_id,
                ) {
                    if let Some(break_entry) = recovery.break_entry {
                        store.time_logs.update(|logs| logs.push(break_entry));
                    }
                    if disposition != IdleDisposition::Keep {
                        store.focus_timer.update(|t| t.pause(now));
                    }
                }
            }
            store.pending_idle_recovery.set(None);
        };

        view()
            .w_full()
            .px(px(20.0))
            .py(px(12.0))
            .bg(move || theme.get().palette().accent_soft)
            .border_b_1()
            .border_color(move || theme.get().palette().accent)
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
                    .child(icon(IconKind::Clock, 16.0, move || {
                        theme.get().palette().accent
                    }))
                    .child(ec_badge(theme, BadgeTone::Accent, "Idle Time Detected"))
                    .child(
                        text(format!(
                            "You were away for {}m during your active {}.",
                            pending.idle_minutes, pending.target_label
                        ))
                        .text_size(fpx(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(ec_button(theme, ButtonTone::Primary, "Keep", move || {
                        apply_disposition(&p_keep, IdleDisposition::Keep)
                    }))
                    .child(ec_button(
                        theme,
                        ButtonTone::Secondary,
                        "Discard",
                        move || apply_disposition(&p_discard, IdleDisposition::Discard),
                    ))
                    .child(ec_button(
                        theme,
                        ButtonTone::Secondary,
                        "Log as Break",
                        move || apply_disposition(&p_break, IdleDisposition::ReassignBreak),
                    ))
                    .child(ec_button(
                        theme,
                        ButtonTone::Secondary,
                        "Dismiss",
                        move || {
                            store.touch_activity();
                            store.pending_idle_recovery.set(None);
                        },
                    )),
            )
            .into_element()
    })
}

/// v2 Prototype Persistent Top Global Header Bar (`48 px`):
/// brand mark, global `Ctrl+K` search trigger, live floating mini-timer pill,
/// quick `12h/24h` toggle, Rung Light/Dark rocker, and `+ New Entry` CTA.
fn top_global_bar(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let toggle_light_dark = move || {
        store.touch_activity();
        let next = store.theme.get_untracked().toggled_counterpart();
        store.theme.set(next);
        store.persist_settings();
    };

    view()
        .w_full()
        .h(px(48.0))
        .px(px(14.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .bg(move || theme.get().palette().card)
        .border_b_1()
        .border_color(move || theme.get().palette().line)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    image(move || store.app_icon.get().tile_data_uri())
                        .w(px(26.0))
                        .h(px(26.0))
                        .rounded(px(6.0))
                        .object_fit(ResizeMode::Contain),
                )
                .child(
                    // EcclesiaFileManager-style left sidebar collapse/expand button (`Ctrl/Cmd+B`)
                    button()
                        .accessibility_label("Toggle Left Sidebar")
                        .on_press(move || {
                            store.touch_activity();
                            store.sidebar_open.update(|open| *open = !*open);
                            store.persist_settings();
                        })
                        .cursor(Cursor::Pointer)
                        .w(px(32.0))
                        .h(px(32.0))
                        .flex_shrink(0.0)
                        .rounded(px(8.0))
                        .bg(move || {
                            let p = theme.get().palette();
                            if store.sidebar_open.get() {
                                p.well
                            } else {
                                p.accent_soft
                            }
                        })
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if store.sidebar_open.get() {
                                p.line
                            } else {
                                p.accent
                            }
                        })
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .active(|s| s.opacity(0.82))
                        .items_center()
                        .justify_center()
                        .child(icon(IconKind::SidebarLeft, 17.0, move || {
                            let p = theme.get().palette();
                            if store.sidebar_open.get() {
                                p.ink_70
                            } else {
                                p.accent
                            }
                        })),
                )
                .child(
                    text("Ecclesia Time Planner")
                        .text_size(fpx(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    button()
                        .accessibility_label("Open Command Palette")
                        .on_press(move || {
                            store.touch_activity();
                            store.command_open.set(true);
                        })
                        .h(px(32.0))
                        .w(px(284.0))
                        .px(px(10.0))
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .rounded(px(8.0))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .active(|s| s.opacity(0.84))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_row()
                                .items_center()
                                .gap(px(7.0))
                                .child(icon(IconKind::Search, 14.0, move || {
                                    theme.get().palette().ink_55
                                }))
                                .child(
                                    text("Search entries, time math...")
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_size(fpx(12.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(
                            text("Ctrl+K")
                                .flex_shrink(0.0)
                                .text_size(fpx(10.5))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                ),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    // Persistent floating live mini-timer pill
                    button()
                        .accessibility_label("Top Live Shift Pill")
                        .on_press(move || {
                            store.touch_activity();
                            store.section.set(NavSection::WorkTime);
                        })
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().paper)
                        .border_1()
                        .border_color(move || {
                            let p = theme.get().palette();
                            if store.active_shift.with(Option::is_some) {
                                p.rung_vermilion
                            } else {
                                p.line
                            }
                        })
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .active(|s| s.opacity(0.84))
                        .child(view().size(px(7.0)).rounded(px(4.0)).bg(move || {
                            let p = theme.get().palette();
                            match store.active_shift.get() {
                                Some(s) if s.is_paused() => p.danger,
                                Some(_) => p.rung_vermilion,
                                None => p.success,
                            }
                        }))
                        .child(
                            text(move || {
                                let extra = store.parallel_shifts.with(Vec::len);
                                let base = match store.active_shift.get() {
                                    Some(s) if !s.notes.trim().is_empty() => s.notes,
                                    Some(_) => "Active Shift".to_owned(),
                                    None => "Work Clock".to_owned(),
                                };
                                if extra > 0 {
                                    format!("{base} (+{extra})")
                                } else {
                                    base
                                }
                            })
                            .text_size(fpx(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let now = store.clock_now.get();
                                match store.active_shift.get() {
                                    Some(shift) => format!(
                                        "{}{}",
                                        format_hh_mm_ss(shift.elapsed_net_secs(now.utc_ms())),
                                        store.shift_micros_suffix(&shift, now.utc_ms())
                                    ),
                                    None => "Ready".to_owned(),
                                }
                            })
                            .text_size(fpx(11.5))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().accent),
                        ),
                )
                .child(
                    // Quick 12h / 24h Clock Format Pill
                    button()
                        .accessibility_label("Quick Toggle Clock Format")
                        .on_press(move || {
                            store.touch_activity();
                            store.use_24h_clock.update(|v| *v = !*v);
                            store.persist_settings();
                        })
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .items_center()
                        .justify_center()
                        .active(|s| s.opacity(0.82))
                        .child(
                            text(move || {
                                if store.use_24h_clock.get() {
                                    "24h"
                                } else {
                                    "12h"
                                }
                            })
                            .text_size(fpx(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    // Rung-style Light / Dark Theme Rocker
                    button()
                        .accessibility_label("Quick Toggle Light Dark Theme")
                        .on_press(toggle_light_dark)
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .active(|s| s.opacity(0.82))
                        .child(dynamic(move || {
                            let is_dark = theme.get().is_dark();
                            icon(
                                if is_dark {
                                    IconKind::Moon
                                } else {
                                    IconKind::Sun
                                },
                                14.0,
                                move || theme.get().palette().ink,
                            )
                        }))
                        .child(
                            text(move || theme.get().label())
                                .text_size(fpx(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    // Primary + New Entry CTA
                    button()
                        .accessibility_label("Quick New Time Entry")
                        .on_press(move || {
                            store.touch_activity();
                            store.section.set(NavSection::WorkTime);
                        })
                        .h(px(32.0))
                        .px(px(12.0))
                        .rounded(px(8.0))
                        .bg(move || theme.get().palette().hero_bg)
                        .items_center()
                        .justify_center()
                        .active(|s| s.opacity(0.84))
                        .child(
                            text("+ New Entry")
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().hero_ink),
                        ),
                ),
        )
}

/// Tier 1 Far-Left Narrow Icon Rail (`52 px`, Toggl pattern) with distinct `Rail ...` a11y labels.
fn icon_rail(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let rail_items: [NavSection; 7] = [
        NavSection::Overview,
        NavSection::Today,
        NavSection::Focus,
        NavSection::WorkTime,
        NavSection::Tasks,
        NavSection::Analytics,
        NavSection::WorldClock,
    ];

    dynamic(move || {
        let icon_px = f32::from(store.sidebar_icon_size_px.get()).clamp(16.0, 24.0);
        view()
            .w(px(52.0))
            .py(px(12.0))
            .items_center()
            .justify_between()
            .bg(move || theme.get().palette().rail)
            .border_r_1()
            .border_color(move || theme.get().palette().line)
            .child(
                view()
                    .items_center()
                    .gap(px(6.0))
                    .children(rail_items.into_iter().map(move |sec| {
                        button()
                            .accessibility_label(format!("Rail {}", sec.label()))
                            .selected(move || store.section.get() == sec)
                            .on_press(move || {
                                store.touch_activity();
                                store.section.set(sec);
                            })
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded(px(10.0))
                            .items_center()
                            .justify_center()
                            .bg(move || {
                                let p = theme.get().palette();
                                if store.section.get() == sec {
                                    p.card
                                } else {
                                    p.card.opacity(0.0)
                                }
                            })
                            .border_1()
                            .border_color(move || {
                                let p = theme.get().palette();
                                if store.section.get() == sec {
                                    p.line
                                } else {
                                    p.card.opacity(0.0)
                                }
                            })
                            .hover(move |s| s.bg(move || theme.get().palette().card))
                            .active(|s| s.opacity(0.82))
                            .child(icon(section_icon(sec), icon_px, move || {
                                let p = theme.get().palette();
                                if store.section.get() == sec {
                                    p.rung_vermilion
                                } else {
                                    p.ink_55
                                }
                            }))
                    })),
            )
            .child(
                view()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        button()
                            .accessibility_label("Rail Vault")
                            .on_press(move || {
                                store.touch_activity();
                                store.section.set(NavSection::VaultSync);
                            })
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded(px(10.0))
                            .items_center()
                            .justify_center()
                            .bg(move || theme.get().palette().success_soft)
                            .active(|s| s.opacity(0.82))
                            .child(icon(IconKind::Shield, 18.0, move || {
                                theme.get().palette().success
                            })),
                    )
                    .child(when(store.vault_lock_enabled, move || {
                        button()
                            .accessibility_label("Lock Vault")
                            .on_press(move || {
                                store.touch_activity();
                                store.vault_locked.set(true);
                            })
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded(px(10.0))
                            .items_center()
                            .justify_center()
                            .hover(move |s| s.bg(move || theme.get().palette().card))
                            .active(|s| s.opacity(0.82))
                            .child(icon(IconKind::Lock, 16.0, move || {
                                theme.get().palette().ink_55
                            }))
                    }))
                    .child(
                        button()
                            .accessibility_label("Rail Settings")
                            .on_press(move || {
                                store.touch_activity();
                                store.open_settings();
                            })
                            .w(px(36.0))
                            .h(px(36.0))
                            .rounded(px(10.0))
                            .items_center()
                            .justify_center()
                            .hover(move |s| s.bg(move || theme.get().palette().card))
                            .active(|s| s.opacity(0.82))
                            .child(icon(IconKind::Settings, 18.0, move || {
                                theme.get().palette().ink_55
                            })),
                    ),
            )
    })
}

fn nav_button(store: AppStore, sec: NavSection, icon_px: f32) -> impl IntoElement {
    let theme = store.theme;
    let row_h = (icon_px + 12.0).max(34.0);
    button()
        .accessibility_label(sec.label())
        .selected(move || store.section.get() == sec)
        .on_press(move || {
            store.touch_activity();
            store.section.set(sec);
        })
        .min_h(px(row_h))
        .px(px(10.0))
        .py(px(5.0))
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
        .child(view().w(px(3.0)).h(px(18.0)).rounded(px(2.0)).bg(move || {
            let p = theme.get().palette();
            if store.section.get() == sec {
                p.accent
            } else {
                p.card.opacity(0.0)
            }
        }))
        .child(icon(section_icon(sec), icon_px, move || {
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
    dynamic(move || {
        let icon_px = f32::from(store.sidebar_icon_size_px.get()).clamp(14.0, 36.0);
        let settings_row_h = (icon_px + 12.0).max(34.0);
        let projects: Vec<(u64, String, usize)> = store.task_graph.with(|g| {
            g.projects()
                .map(|p| {
                    let open_cnt = g
                        .tasks()
                        .filter(|t| t.status.is_open() && t.project_id == Some(p.id))
                        .count();
                    (p.id, p.title.clone(), open_cnt)
                })
                .collect()
        });

        view()
            .w(px(214.0))
            .p(px(10.0))
            .gap(px(4.0))
            .bg(move || theme.get().palette().card)
            .border_r_1()
            .border_color(move || theme.get().palette().line)
            .child(
                scroll().flex_1().child(
                    view()
                        .gap(px(2.0))
                        .child(rail_group_caption(store, "PLANNER"))
                        .children(
                            NavSection::planner_sections()
                                .into_iter()
                                .map(move |sec| nav_button(store, sec, icon_px)),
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
                                .map(move |sec| nav_button(store, sec, icon_px)),
                        )
                        .child(
                            view()
                                .my(px(6.0))
                                .mx(px(8.0))
                                .h(px(1.0))
                                .bg(move || theme.get().palette().line),
                        )
                        .child(rail_group_caption(store, "PROJECTS"))
                        .children(projects.into_iter().map(move |(_pid, title, open_cnt)| {
                            button()
                                .accessibility_label(format!("Sidebar Project {title}"))
                                .on_press(move || {
                                    store.touch_activity();
                                    store.section.set(NavSection::Tasks);
                                })
                                .h(px(30.0))
                                .px(px(10.0))
                                .rounded(px(radius::CONTROL))
                                .hover(move |s| s.bg(move || theme.get().palette().well))
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .child(
                                            view()
                                                .size(px(8.0))
                                                .flex_shrink(0.0)
                                                .rounded(px(3.0))
                                                .bg(move || theme.get().palette().accent),
                                        )
                                        .child(
                                            text(title)
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .truncate()
                                                .text_size(fpx(12.0))
                                                .text_color(move || theme.get().palette().ink_70),
                                        ),
                                )
                                .child(
                                    text(format!("{open_cnt}"))
                                        .text_size(fpx(11.0))
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                        })),
                ),
            )
            .child(
                view()
                    .pt(px(8.0))
                    .gap(px(4.0))
                    .border_t_1()
                    .border_color(move || theme.get().palette().line)
                    .child(dynamic(move || {
                        // Live Work Clock indicator appears ONLY while a work shift is active.
                        let shift = store.active_shift.get()?;
                        let paused = shift.is_paused();
                        Some(
                            button()
                                .accessibility_label("Jump to Active Work Clock")
                                .on_press(move || {
                                    store.touch_activity();
                                    store.section.set(NavSection::WorkTime);
                                })
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(radius::WELL))
                                .bg(move || theme.get().palette().accent_soft)
                                .border_1()
                                .border_color(move || theme.get().palette().accent)
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .active(|s| s.opacity(0.82))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(icon(IconKind::Briefcase, 14.0, move || {
                                            let p = theme.get().palette();
                                            if paused { p.danger } else { p.accent }
                                        }))
                                        .child(
                                            text(if paused { "On Break" } else { "Working" })
                                                .text_size(fpx(11.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        ),
                                )
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        store
                                            .active_shift
                                            .get()
                                            .map(|s| {
                                                format_hh_mm_ss(s.elapsed_net_secs(now.utc_ms()))
                                            })
                                            .unwrap_or_else(|| "00:00:00".to_owned())
                                    })
                                    .text_size(fpx(11.5))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().accent),
                                ),
                        )
                    }))
                    .child(nav_button(store, NavSection::VaultSync, icon_px))
                    .child(
                        button()
                            .accessibility_label("Settings")
                            .on_press(move || {
                                store.touch_activity();
                                store.open_settings();
                            })
                            .min_h(px(settings_row_h))
                            .px(px(10.0))
                            .py(px(5.0))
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
                                    .child(view().w(px(3.0)).h(px(18.0)))
                                    .child(icon(IconKind::Settings, icon_px, move || {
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
                    ),
            )
    })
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

/// Sends a privacy-aware native OS notification and requests taskbar attention (NSH 0.8+).
/// When `vault_locked` is `true`, sensitive alarm/timer labels are redacted per D10.
fn dispatch_os_alert(id: &str, title: &str, body: &str, vault_locked: bool) {
    let notif = if vault_locked {
        Notification::new(id, "Ecclesia Time Planner", "Scheduled alert").silent(true)
    } else {
        Notification::new(id, title, body).silent(true)
    };
    spawn(async move {
        let _ = show_notification(notif).await;
    });
    main_window().request_attention(false);
}

/// Builds the reactive native OS Application Menu Bar (`File`, `Edit`, `View`, `Workspaces`, `Window`).
fn build_application_menu(
    store: AppStore,
    settings_window: SettingsWindow,
    active_theme: ThemeId,
    active_section: NavSection,
    locked: bool,
    vault_lock_enabled: bool,
) -> Vec<MenuItem> {
    let file_menu = MenuItem::submenu(
        "File",
        [
            MenuItem::new("Command Palette & Time Math...")
                .shortcut("mod+k")
                .disabled(locked)
                .on_select(move || {
                    store.touch_activity();
                    if !store.vault_locked.get_untracked() {
                        if settings_window.is_fallback_open() {
                            settings_window.close();
                        }
                        store.command_open.update(|open| *open = !*open);
                    }
                }),
            MenuItem::new("Settings...")
                .shortcut("mod+,")
                .disabled(locked)
                .on_select(move || {
                    store.touch_activity();
                    if !store.vault_locked.get_untracked() {
                        store.command_open.set(false);
                        store.open_settings();
                    }
                }),
            MenuItem::separator(),
            MenuItem::new(if locked { "Unlock Vault" } else { "Lock Vault" })
                .shortcut("mod+shift+l")
                .disabled(!locked && !vault_lock_enabled)
                .on_select(move || {
                    store.touch_activity();
                    let currently_locked = store.vault_locked.get_untracked();
                    if !currently_locked && !store.vault_lock_enabled.get_untracked() {
                        return;
                    }
                    let next_locked = !currently_locked;
                    if next_locked {
                        store.command_open.set(false);
                        settings_window.close();
                    }
                    store.vault_locked.set(next_locked);
                }),
            MenuItem::separator(),
            MenuItem::role(MenuRole::Quit),
        ],
    );

    let edit_menu = MenuItem::submenu(
        "Edit",
        [
            MenuItem::role(MenuRole::Undo),
            MenuItem::role(MenuRole::Redo),
            MenuItem::separator(),
            MenuItem::role(MenuRole::Cut),
            MenuItem::role(MenuRole::Copy),
            MenuItem::role(MenuRole::Paste),
            MenuItem::separator(),
            MenuItem::role(MenuRole::SelectAll),
        ],
    );

    let theme_items: Vec<MenuItem> = ThemeId::all()
        .into_iter()
        .map(move |candidate| {
            MenuItem::new(candidate.label())
                .checked(active_theme == candidate)
                .on_select(move || {
                    store.touch_activity();
                    store.theme.set(candidate);
                })
        })
        .collect();

    let view_menu = MenuItem::submenu(
        "View",
        [
            MenuItem::submenu("Theme", theme_items),
            MenuItem::separator(),
            MenuItem::new("Zoom Overall UI In (+5%)")
                .shortcut("mod+=")
                .on_select(move || {
                    store.touch_activity();
                    store.ui_scale_pct.update(|pct| {
                        *pct = pct
                            .saturating_add(5)
                            .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
                    });
                    store.persist_settings();
                }),
            MenuItem::new("Zoom Overall UI Out (−5%)")
                .shortcut("mod+-")
                .on_select(move || {
                    store.touch_activity();
                    store.ui_scale_pct.update(|pct| {
                        *pct = pct
                            .saturating_sub(5)
                            .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
                    });
                    store.persist_settings();
                }),
            MenuItem::new("Reset Overall UI Scale (100%)")
                .shortcut("mod+0")
                .on_select(move || {
                    store.touch_activity();
                    store.ui_scale_pct.set(DEFAULT_UI_SCALE_PCT);
                    store.persist_settings();
                }),
            MenuItem::separator(),
            MenuItem::new("Increase Font Size (+1 pt)")
                .shortcut("mod+alt+=")
                .on_select(move || {
                    store.touch_activity();
                    let next = store
                        .font_size_px
                        .get_untracked()
                        .saturating_add(1)
                        .clamp(MIN_FONT_PX, MAX_FONT_PX);
                    set_current_font_px(next);
                    store.font_size_px.set(next);
                    store.persist_settings();
                }),
            MenuItem::new("Decrease Font Size (−1 pt)")
                .shortcut("mod+alt+-")
                .on_select(move || {
                    store.touch_activity();
                    let next = store
                        .font_size_px
                        .get_untracked()
                        .saturating_sub(1)
                        .clamp(MIN_FONT_PX, MAX_FONT_PX);
                    set_current_font_px(next);
                    store.font_size_px.set(next);
                    store.persist_settings();
                }),
            MenuItem::new("Reset Font Size (14 pt)")
                .shortcut("mod+alt+0")
                .on_select(move || {
                    store.touch_activity();
                    set_current_font_px(DEFAULT_FONT_PX);
                    store.font_size_px.set(DEFAULT_FONT_PX);
                    store.persist_settings();
                }),
        ],
    );

    let workspace_item = move |target: NavSection, shortcut: Option<&'static str>| {
        let mut item = MenuItem::new(target.label())
            .checked(active_section == target)
            .disabled(locked)
            .on_select(move || {
                store.touch_activity();
                if !store.vault_locked.get_untracked() {
                    if settings_window.is_fallback_open() {
                        settings_window.close();
                    }
                    store.command_open.set(false);
                    store.section.set(target);
                }
            });
        if let Some(keys) = shortcut {
            item = item.shortcut(keys);
        }
        item
    };

    let workspaces_menu = MenuItem::submenu(
        "Workspaces",
        [
            workspace_item(NavSection::Overview, Some("mod+shift+o")),
            workspace_item(NavSection::Today, Some("mod+1")),
            workspace_item(NavSection::Tasks, Some("mod+2")),
            workspace_item(NavSection::WorkTime, Some("mod+shift+w")),
            workspace_item(NavSection::Focus, Some("mod+3")),
            workspace_item(NavSection::Habits, Some("mod+4")),
            workspace_item(NavSection::Analytics, Some("mod+5")),
            MenuItem::separator(),
            workspace_item(NavSection::Timers, Some("mod+6")),
            workspace_item(NavSection::Alarms, Some("mod+7")),
            workspace_item(NavSection::Reminders, Some("mod+shift+r")),
            workspace_item(NavSection::Stopwatch, Some("mod+8")),
            workspace_item(NavSection::WorldClock, Some("mod+9")),
            MenuItem::separator(),
            workspace_item(NavSection::VaultSync, None),
        ],
    );

    let window_menu = MenuItem::submenu(
        "Window",
        [
            MenuItem::role(MenuRole::Minimize),
            MenuItem::role(MenuRole::Zoom),
            MenuItem::role(MenuRole::ToggleFullScreen),
            MenuItem::separator(),
            MenuItem::role(MenuRole::Close),
        ],
    );

    vec![
        file_menu,
        edit_menu,
        view_menu,
        workspaces_menu,
        window_menu,
    ]
}
