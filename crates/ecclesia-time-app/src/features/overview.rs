//! v2 Prototype Overview Command Center fusing Toggl's dark-contrast Hero Live Shift Tracker,
//! embedded daily timeline scrubber, Weekly Goal semi-circular arc, Week-at-a-Glance Gantt,
//! 2×2 KPI metrics, Projects share bars, Rung Focus Studio launcher, and Needs Attention cards
//!: backed 100% by live local-first `AppStore` state.

use std::collections::BTreeMap;
use std::f32::consts::PI;

use ecclesia_temporal::{AbsoluteInstant, instant_to_local};
use ecclesia_time_core::{
    ActiveWorkShift, NaiveDay, Priority, TaskStatus, TimeLogEntry, compute_entry_billing,
    resolve_effective_rate_cents,
};
use nsh_base::button;
use nsh_core::{canvas::LineCap, geometry::percentage, prelude::*};

use crate::features::work_time::format_hh_mm_ss;
use crate::state::{AppStore, NavSection, local_tz_offset_minutes, now_instant};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_input, ec_pill_tab, ec_progress_bar,
    },
    format_clock_hm, format_hour_short, fpx,
    theme::radius,
};

const WEEKDAY_SHORT: [&str; 5] = ["Mon", "Tue", "Wed", "Thu", "Fri"];
const MILLIS_PER_MINUTE: i64 = 60_000;

/// Formats minutes concisely as `2h 45m` or `45m`.
fn format_hm(total_minutes: u64) -> String {
    let h = total_minutes / 60;
    let m = total_minutes % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}

/// Formats minutes as compact `H:MM` for right-aligned Gantt & sidebar totals.
fn format_h_mm_colon(total_minutes: u64) -> String {
    let h = total_minutes / 60;
    let m = total_minutes % 60;
    format!("{h}:{m:02}")
}

/// Computes Monday of the week containing `today`.
fn monday_of_week(today: NaiveDay) -> NaiveDay {
    let days_from_mon = i64::from(today.weekday().index_mon0());
    today.add_days(-days_from_mon)
}

/// Resolves a project's display title from `store.task_graph`.
fn project_title(store: AppStore, project_id: Option<u64>) -> String {
    match project_id {
        Some(pid) => store.task_graph.with(|g| {
            g.project(pid)
                .map(|p| p.title.clone())
                .unwrap_or_else(|| format!("Project #{pid}"))
        }),
        None => "No project".to_owned(),
    }
}

/// Computes `(week_total_mins, billable_mins, total_cents, daily_mins_mon_fri, active_days)`.
fn compute_week_metrics(store: AppStore) -> (u64, u64, i64, [u64; 5], u64) {
    let today = store.today.get();
    let mon = monday_of_week(today);
    let sun = mon.add_days(6);
    let tz_offset = local_tz_offset_minutes(store.clock_now.get());
    let tz_offset_ms = i64::from(tz_offset).saturating_mul(MILLIS_PER_MINUTE);

    let logs = store.time_logs.get();
    let clients = store.clients.get();
    let cfgs = store.project_billing.get();
    let mods = store.tag_modifiers.get();
    let rounding = store.rounding_rule.get();

    let mut week_total_mins = 0_u64;
    let mut billable_mins = 0_u64;
    let mut total_cents = 0_i64;
    let mut daily_mon_fri = [0_u64; 5];
    let mut active_day_flags = [false; 7];

    for entry in &logs {
        let local_day = NaiveDay::from_utc_instant(AbsoluteInstant::from_utc_ms(
            entry.start_utc_ms.saturating_add(tz_offset_ms),
        ));
        if local_day < mon || local_day > sun {
            continue;
        }
        let mins = entry.rounded_minutes();
        week_total_mins = week_total_mins.saturating_add(mins);
        let idx = usize::from(local_day.weekday().index_mon0());
        if idx < 7 {
            active_day_flags[idx] = true;
        }
        if idx < 5 {
            daily_mon_fri[idx] = daily_mon_fri[idx].saturating_add(mins);
        }
        if entry.billable {
            billable_mins = billable_mins.saturating_add(mins);
            let client = entry
                .client_id
                .and_then(|cid| clients.iter().find(|c| c.id == cid));
            let proj_cfg = entry
                .project_id
                .and_then(|pid| cfgs.iter().find(|c| c.project_id == pid));
            let eff_rate = resolve_effective_rate_cents(entry, None, proj_cfg, client, None);
            let billing = compute_entry_billing(entry, eff_rate, &mods, rounding);
            total_cents = total_cents.saturating_add(billing.total_cents);
        }
    }

    let active_days = active_day_flags.into_iter().filter(|&v| v).count() as u64;
    (
        week_total_mins,
        billable_mins,
        total_cents,
        daily_mon_fri,
        active_days,
    )
}

/// Top-level Overview command-center workspace (`NavSection::Overview`).
pub(crate) fn overview_view(store: AppStore) -> impl IntoElement {
    view()
        .w_full()
        .gap(px(20.0))
        .child(overview_header(store))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(18.0))
                .items_stretch()
                .child(hero_live_tracker_card(store))
                .child(weekly_goal_arc_card(store)),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(18.0))
                .items_stretch()
                .child(week_at_a_glance_card(store))
                .child(kpi_quad_grid(store)),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(18.0))
                .items_stretch()
                .child(projects_share_card(store))
                .child(rung_focus_launcher_card(store))
                .child(needs_attention_card(store)),
        )
}

fn overview_header(store: AppStore) -> impl IntoElement {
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
                .gap(px(3.0))
                .child(
                    text("Overview")
                        .text_size(fpx(26.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text(move || {
                        let today = store.today.get();
                        let mon = monday_of_week(today);
                        let sun = mon.add_days(6);
                        format!("Week {mon} – {sun} | Local-First Command Center")
                    })
                    .text_size(fpx(13.0))
                    .tabular_nums()
                    .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Today's Slate",
                    move || {
                        store.touch_activity();
                        store.section.set(NavSection::Today);
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Export Report",
                    move || {
                        store.touch_activity();
                        store.section.set(NavSection::Analytics);
                    },
                )),
        )
}

/// Dark contrast Hero Live Tracker Card (Toggl pattern) with embedded horizontal daily timeline scrubber.
fn hero_live_tracker_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let toggle_shift = move || {
        store.touch_activity();
        let now = now_instant();
        store.clock_now.set(now);
        if let Some(shift) = store.active_shift.get_untracked() {
            let entry_id = store.alloc_id();
            let rule = store.work_schedule.with_untracked(|s| s.break_deduction);
            if let Ok(entry) = shift.clock_out(now.utc_ms(), entry_id, Some(&rule)) {
                store.time_logs.update(|logs| logs.push(entry));
            }
            store.active_shift.set(None);
        } else {
            let fav = store.work_favorites.with_untracked(|f| f.first().cloned());
            let (pid, cid, bill, rate, notes) = match fav {
                Some(f) => {
                    let (b, resolved_c, r) =
                        store.resolve_project_billable_rate(f.project_id, f.client_id);
                    (
                        f.project_id,
                        resolved_c,
                        f.billable || b,
                        r,
                        f.label.clone(),
                    )
                }
                None => {
                    let (b, resolved_c, r) = store.resolve_project_billable_rate(Some(10), None);
                    (Some(10), resolved_c, b, r, "Deep Focus Shift".to_owned())
                }
            };
            let mut next = ActiveWorkShift::punch_in(now.utc_ms(), None, pid, cid);
            next.billable = bill;
            next.billable_cents_per_hour = rate;
            next.notes = notes;
            store.active_shift.set(Some(next));
        }
    };

    let switch_task = move || {
        store.touch_activity();
        let now = now_instant();
        store.clock_now.set(now);
        let favs = store.work_favorites.get_untracked();
        if favs.is_empty() {
            return;
        }
        let current_notes = store
            .active_shift
            .with_untracked(|s| s.as_ref().map(|x| x.notes.clone()).unwrap_or_default());
        let next_idx = favs
            .iter()
            .position(|f| f.label == current_notes)
            .map_or(0, |i| (i + 1) % favs.len());
        let chosen = &favs[next_idx];
        let (bill, cid, rate) =
            store.resolve_project_billable_rate(chosen.project_id, chosen.client_id);

        if let Some(prev) = store.active_shift.get_untracked() {
            let entry_id = store.alloc_id();
            let rule = store.work_schedule.with_untracked(|s| s.break_deduction);
            if let Ok(entry) = prev.clock_out(now.utc_ms(), entry_id, Some(&rule)) {
                store.time_logs.update(|logs| logs.push(entry));
            }
        }
        let mut next = ActiveWorkShift::punch_in(now.utc_ms(), None, chosen.project_id, cid);
        next.billable = chosen.billable || bill;
        next.billable_cents_per_hour = rate;
        next.notes = chosen.label.clone();
        store.active_shift.set(Some(next));
    };

    view()
        .flex_1()
        .flex_grow(2.0)
        .min_w(px(440.0))
        .p(px(22.0))
        .gap(px(16.0))
        .rounded(px(radius::CARD))
        .bg(move || theme.get().palette().hero_bg)
        .border_1()
        .border_color(move || theme.get().palette().hero_line)
        .justify_between()
        .child(
            // Top status bar inside Hero
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            view()
                                .px(px(10.0))
                                .py(px(3.0))
                                .rounded(px(radius::PILL))
                                .bg(move || {
                                    let p = theme.get().palette();
                                    if store.active_shift.with(Option::is_some) {
                                        p.rung_vermilion_soft
                                    } else {
                                        p.hero_surface
                                    }
                                })
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(view().size(px(7.0)).rounded(px(4.0)).bg(move || {
                                    let p = theme.get().palette();
                                    match store.active_shift.get() {
                                        Some(s) if s.is_paused() => p.danger,
                                        Some(_) => p.rung_vermilion,
                                        None => p.success,
                                    }
                                }))
                                .child(
                                    text(move || match store.active_shift.get() {
                                        Some(s) if s.is_paused() => "On Break",
                                        Some(_) => "Tracking now",
                                        None => "Ready to track",
                                    })
                                    .text_size(fpx(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().hero_ink),
                                ),
                        )
                        .child(
                            text("Local-first work shift")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().hero_ink_70),
                        ),
                )
                .child(
                    text(move || {
                        let local = instant_to_local(store.clock_now.get());
                        let today = store.today.get();
                        format!(
                            "{today} | {}",
                            format_clock_hm(local.hour, local.minute, store.use_24h_clock.get())
                        )
                    })
                    .text_size(fpx(12.0))
                    .tabular_nums()
                    .text_color(move || theme.get().palette().hero_ink_70),
                ),
        )
        .child(
            // Middle Hero body: Task + Big Monospace Clock on left, Action pills on right
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    view()
                        .gap(px(6.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(move || match store.active_shift.get() {
                                        Some(s) if !s.notes.trim().is_empty() => s.notes,
                                        Some(_) => "Active Work Shift".to_owned(),
                                        None => "Start your next focus shift".to_owned(),
                                    })
                                    .text_size(fpx(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme.get().palette().hero_ink),
                                )
                                .child(
                                    view()
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .bg(move || theme.get().palette().hero_surface)
                                        .child(
                                            text(move || {
                                                let pid = store
                                                    .active_shift
                                                    .with(|s| s.as_ref().and_then(|x| x.project_id))
                                                    .or(Some(10));
                                                project_title(store, pid)
                                            })
                                            .text_size(fpx(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(move || theme.get().palette().hero_ink),
                                        ),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_baseline()
                                .gap(px(2.0))
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        match store.active_shift.get() {
                                            Some(shift) => format_hh_mm_ss(
                                                shift.elapsed_net_secs(now.utc_ms()),
                                            ),
                                            None => "00:00:00".to_owned(),
                                        }
                                    })
                                    .text_size(fpx(42.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().hero_ink),
                                )
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        match store.active_shift.get() {
                                            Some(shift) => {
                                                store.shift_micros_suffix(&shift, now.utc_ms())
                                            }
                                            None => store.format_subsec_suffix(0),
                                        }
                                    })
                                    .text_size(fpx(42.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().hero_ink_70),
                                ),
                        ),
                )
                .child(
                    view()
                        .items_end()
                        .gap(px(8.0))
                        .child(
                            text(move || {
                                let today = store.today.get();
                                let tz_ms =
                                    i64::from(local_tz_offset_minutes(store.clock_now.get()))
                                        .saturating_mul(MILLIS_PER_MINUTE);
                                let today_mins: u64 = store.time_logs.with(|logs| {
                                    logs.iter()
                                        .filter(|e| {
                                            NaiveDay::from_utc_instant(
                                                AbsoluteInstant::from_utc_ms(
                                                    e.start_utc_ms.saturating_add(tz_ms),
                                                ),
                                            ) == today
                                        })
                                        .map(TimeLogEntry::rounded_minutes)
                                        .sum()
                                });
                                format!("Today {} logged", format_hm(today_mins))
                            })
                            .text_size(fpx(12.0))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().hero_ink_70),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    button()
                                        .accessibility_label("Switch Task")
                                        .on_press(switch_task)
                                        .h(px(36.0))
                                        .px(px(14.0))
                                        .rounded(px(radius::PILL))
                                        .bg(move || theme.get().palette().hero_surface)
                                        .border_1()
                                        .border_color(move || theme.get().palette().hero_line)
                                        .items_center()
                                        .justify_center()
                                        .active(|s| s.opacity(0.8))
                                        .child(
                                            text("Switch task")
                                                .text_size(fpx(12.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(move || theme.get().palette().hero_ink),
                                        ),
                                )
                                .child(
                                    button()
                                        .accessibility_label("Hero Shift Toggle")
                                        .on_press(toggle_shift)
                                        .h(px(36.0))
                                        .px(px(16.0))
                                        .rounded(px(radius::PILL))
                                        .bg(move || theme.get().palette().hero_ink)
                                        .flex_row()
                                        .items_center()
                                        .gap(px(7.0))
                                        .active(|s| s.opacity(0.84))
                                        .child(view().size(px(8.0)).rounded(px(4.0)).bg(
                                            move || {
                                                let p = theme.get().palette();
                                                if store.active_shift.with(Option::is_some) {
                                                    p.rung_vermilion
                                                } else {
                                                    p.success
                                                }
                                            },
                                        ))
                                        .child(
                                            text(move || {
                                                if store.active_shift.with(Option::is_some) {
                                                    "Stop"
                                                } else {
                                                    "Punch In"
                                                }
                                            })
                                            .text_size(fpx(12.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(move || theme.get().palette().hero_bg),
                                        ),
                                ),
                        ),
                ),
        )
        .child(hero_concurrent_items_bar(store))
        .child(hero_daily_scrubber(store))
}

/// Concurrent multi-task time logging bar embedded inside the Hero Live Tracker:
/// lets the user add extra tasks/items to a running log either synced to the main shift's
/// start time or running their own independent counter (with live microseconds).
fn hero_concurrent_items_bar(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let draft_item = signal(String::new());
    let sync_main_start = signal(true);

    let add_concurrent = move |raw: &str| {
        let trimmed = raw.trim();
        let label = if trimmed.is_empty() {
            format!(
                "Parallel Item #{}",
                store.parallel_shifts.with_untracked(Vec::len) + 1
            )
        } else {
            trimmed.to_owned()
        };
        let pid = store
            .active_shift
            .with_untracked(|s| s.as_ref().and_then(|m| m.project_id))
            .or(Some(10));
        let (bill, cid, rate) = store.resolve_project_billable_rate(pid, None);
        let _ = draft_item.try_set(String::new());
        store.add_parallel_shift(label, pid, cid, bill, rate, sync_main_start.get_untracked());
    };

    dynamic(move || {
        let main_opt = store.active_shift.get();
        let parallels = store.parallel_shifts.get();
        if main_opt.is_none() && parallels.is_empty() {
            return view().into_element();
        }
        let main_started_ms = main_opt.as_ref().map(|m| m.started_utc_ms);

        let mut panel = view()
            .w_full()
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(move || theme.get().palette().hero_surface)
            .border_1()
            .border_color(move || theme.get().palette().hero_line)
            .gap(px(10.0))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        text(format!("Concurrent Running Logs ({})", parallels.len()))
                            .text_size(fpx(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().hero_ink),
                    )
                    .child(
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(ec_pill_tab(
                                theme,
                                "Sync w/ Main Start",
                                move || sync_main_start.get(),
                                move || sync_main_start.set(true),
                            ))
                            .child(ec_pill_tab(
                                theme,
                                "Own Counter",
                                move || !sync_main_start.get(),
                                move || sync_main_start.set(false),
                            ))
                            .child((!parallels.is_empty()).then(|| {
                                ec_button(theme, ButtonTone::Secondary, "Stop All", move || {
                                    store.clock_out_all_shifts();
                                })
                            })),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(view().flex_1().min_w(px(180.0)).child(ec_input(
                        theme,
                        "Add concurrent task/item to this running log...",
                        draft_item,
                        add_concurrent,
                    )))
                    .child(ec_button(
                        theme,
                        ButtonTone::Primary,
                        "+ Add Concurrent",
                        move || {
                            let raw = draft_item.get_untracked();
                            add_concurrent(&raw);
                        },
                    )),
            );

        if !parallels.is_empty() {
            let mut rows = view().w_full().gap(px(6.0));
            for (idx, item) in parallels.into_iter().enumerate() {
                let item_label = if item.notes.trim().is_empty() {
                    format!("Parallel Task #{}", idx + 1)
                } else {
                    item.notes.clone()
                };
                let synced = main_started_ms == Some(item.started_utc_ms);
                let paused = item.is_paused();
                rows = rows.child(
                    view()
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(9.0))
                        .bg(move || theme.get().palette().hero_bg)
                        .border_1()
                        .border_color(move || theme.get().palette().hero_line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(view().size(px(7.0)).rounded(px(4.0)).bg(move || {
                                    let p = theme.get().palette();
                                    if paused { p.danger } else { p.highlight }
                                }))
                                .child(
                                    text(item_label.clone())
                                        .text_size(fpx(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().hero_ink),
                                )
                                .child(ec_badge(
                                    theme,
                                    if synced {
                                        BadgeTone::Accent
                                    } else {
                                        BadgeTone::Neutral
                                    },
                                    if synced {
                                        "Synced w/ Main"
                                    } else {
                                        "Own Counter"
                                    },
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_baseline()
                                        .child(
                                            text(move || {
                                                let now = store.clock_now.get();
                                                store.parallel_shifts.with(|list| {
                                                    list.get(idx).map_or_else(
                                                        || "00:00:00".to_owned(),
                                                        |s| {
                                                            format_hh_mm_ss(
                                                                s.elapsed_net_secs(now.utc_ms()),
                                                            )
                                                        },
                                                    )
                                                })
                                            })
                                            .text_size(fpx(15.0))
                                            .font_weight(FontWeight::BOLD)
                                            .tabular_nums()
                                            .text_color(move || theme.get().palette().hero_ink),
                                        )
                                        .child(
                                            text(move || {
                                                let now = store.clock_now.get();
                                                store.parallel_shifts.with(|list| {
                                                    list.get(idx).map_or_else(
                                                        || store.format_subsec_suffix(0),
                                                        |s| {
                                                            store.shift_micros_suffix(
                                                                s,
                                                                now.utc_ms(),
                                                            )
                                                        },
                                                    )
                                                })
                                            })
                                            .text_size(fpx(15.0))
                                            .font_weight(FontWeight::BOLD)
                                            .tabular_nums()
                                            .text_color(move || theme.get().palette().hero_ink_70),
                                        ),
                                )
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    if paused { "Resume" } else { "Pause" },
                                    move || {
                                        let now = now_instant();
                                        store.clock_now.set(now);
                                        store.parallel_shifts.update(|list| {
                                            if let Some(s) = list.get_mut(idx) {
                                                if s.is_paused() {
                                                    let _ = s.resume_break(now.utc_ms());
                                                } else {
                                                    let _ = s.pause_break(now.utc_ms());
                                                }
                                            }
                                        });
                                    },
                                ))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Primary,
                                    "Log Item",
                                    move || {
                                        store.clock_out_parallel_shift(idx);
                                    },
                                )),
                        ),
                );
            }
            panel = panel.child(rows);
        }

        panel.into_element()
    })
}

/// Embedded horizontal daily timeline scrubber (`08:00 – 18:00` / `8a – 6p`) inside the dark Hero card.
fn hero_daily_scrubber(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let axis_hours: [u8; 6] = [8, 10, 12, 14, 16, 18];

    view()
        .w_full()
        .pt(px(6.0))
        .gap(px(6.0))
        .child(
            view()
                .w_full()
                .h(px(14.0))
                .relative()
                .justify_center()
                .child(
                    view()
                        .w_full()
                        .h(px(6.0))
                        .rounded(px(radius::PILL))
                        .bg(move || theme.get().palette().hero_surface)
                        .overflow_hidden()
                        .relative()
                        .child(dynamic(move || {
                            let blocks = store.time_blocks.get();
                            let win_start = 8.0 * 60.0_f32;
                            let win_span = 10.0 * 60.0_f32;
                            view().absolute().inset_0().children(
                                blocks
                                    .into_iter()
                                    .enumerate()
                                    .filter_map(move |(idx, blk)| {
                                        let s = f32::from(blk.start_minute)
                                            .clamp(win_start, win_start + win_span);
                                        let e = f32::from(blk.end_minute)
                                            .clamp(win_start, win_start + win_span);
                                        if e <= s {
                                            return None;
                                        }
                                        let left_frac = (s - win_start) / win_span;
                                        let width_frac = ((e - s) / win_span).max(0.025);
                                        Some(
                                            view()
                                                .absolute()
                                                .top_0()
                                                .bottom_0()
                                                .left(percentage(left_frac))
                                                .w(percentage(width_frac))
                                                .rounded(px(radius::PILL))
                                                .bg(move || {
                                                    let p = theme.get().palette();
                                                    match idx % 3 {
                                                        0 => p.success,
                                                        1 => p.highlight,
                                                        _ => p.rung_vermilion,
                                                    }
                                                }),
                                        )
                                    }),
                            )
                        })),
                )
                .child(
                    // Crisp white vertical "Now" marker on the scrubber
                    view()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(move || {
                            let local = instant_to_local(store.clock_now.get());
                            let mins = f32::from(local.hour) * 60.0 + f32::from(local.minute);
                            let frac = ((mins - 480.0) / 600.0).clamp(0.02, 0.98);
                            percentage(frac)
                        })
                        .w(px(2.0))
                        .rounded(px(1.0))
                        .bg(move || theme.get().palette().hero_ink),
                ),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .children(axis_hours.into_iter().map(move |hr| {
                    text(move || format_hour_short(hr, store.use_24h_clock.get()))
                        .text_size(fpx(10.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().hero_ink_70)
                })),
        )
}

/// Semi-circular Weekly Goal Progress Arc card rendered natively on NSH `Canvas`.
fn weekly_goal_arc_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let arc_w = 196.0_f32;
    let arc_h = 108.0_f32;

    ec_card(theme)
        .flex_1()
        .min_w(px(280.0))
        .justify_between()
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("Weekly goal")
                                .text_size(fpx(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let target_mins =
                                    store.work_schedule.with(|s| s.weekly_target_minutes());
                                format!("{} target", format_hm(u64::from(target_mins)))
                            })
                            .text_size(fpx(12.0))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    button()
                        .accessibility_label("Edit Weekly Target")
                        .on_press(move || {
                            store.touch_activity();
                            store.section.set(NavSection::WorkTime);
                        })
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .hover(move |s| s.bg(move || theme.get().palette().well))
                        .child(
                            text("Edit")
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().highlight),
                        ),
                ),
        )
        .child(
            view()
                .w_full()
                .items_center()
                .justify_center()
                .relative()
                .child(
                    canvas(move || {
                        let p = theme.get().palette();
                        let (week_mins, _, _, _, _) = compute_week_metrics(store);
                        let target_mins =
                            u64::from(store.work_schedule.with(|s| s.weekly_target_minutes()))
                                .max(60);
                        let frac = (week_mins as f32 / target_mins as f32).clamp(0.0, 1.0);
                        let cx = arc_w * 0.5;
                        let cy = arc_h - 14.0;
                        let r = 74.0_f32;

                        let mut painter = Painter::new()
                            .line_cap(LineCap::Round)
                            .stroke_color(p.well)
                            .line_width(13.0)
                            .begin_path()
                            .arc(cx, cy, r, PI, PI * 2.0)
                            .stroke();

                        if frac > 0.005 {
                            painter = painter
                                .stroke_color(p.highlight)
                                .line_width(13.0)
                                .begin_path()
                                .arc(cx, cy, r, PI, PI + PI * frac)
                                .stroke();
                        }
                        painter
                    })
                    .w(px(arc_w))
                    .h(px(arc_h)),
                )
                .child(
                    view()
                        .absolute()
                        .bottom(px(8.0))
                        .items_center()
                        .gap(px(2.0))
                        .child(
                            text(move || {
                                let (week_mins, _, _, _, _) = compute_week_metrics(store);
                                let target_mins = u64::from(
                                    store.work_schedule.with(|s| s.weekly_target_minutes()),
                                )
                                .max(60);
                                let pct = ((week_mins as f32 / target_mins as f32) * 100.0)
                                    .round()
                                    .min(999.0) as u32;
                                format!("{pct}%")
                            })
                            .text_size(fpx(24.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let (week_mins, _, _, _, _) = compute_week_metrics(store);
                                let target_mins = u64::from(
                                    store.work_schedule.with(|s| s.weekly_target_minutes()),
                                );
                                format!("{} of {}", format_hm(week_mins), format_hm(target_mins))
                            })
                            .text_size(fpx(11.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                ),
        )
        .child(
            // 5-day Mon-Fri mini progress bars
            view()
                .w_full()
                .flex_row()
                .gap(px(6.0))
                .children((0..5_usize).map(move |idx| {
                    view()
                        .flex_1()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            view()
                                .w_full()
                                .h(px(5.0))
                                .rounded(px(radius::PILL))
                                .bg(move || theme.get().palette().well)
                                .overflow_hidden()
                                .child(
                                    view()
                                        .h_full()
                                        .w(move || {
                                            let (_, _, _, daily, _) = compute_week_metrics(store);
                                            let target = u64::from(
                                                store
                                                    .work_schedule
                                                    .with(|s| s.target_minutes_mon_sun[idx]),
                                            )
                                            .max(60);
                                            percentage(
                                                (daily[idx] as f32 / target as f32).clamp(0.0, 1.0),
                                            )
                                        })
                                        .rounded(px(radius::PILL))
                                        .bg(move || {
                                            let p = theme.get().palette();
                                            let today_idx = usize::from(
                                                store.today.get().weekday().index_mon0(),
                                            );
                                            if idx == today_idx {
                                                p.rung_vermilion
                                            } else {
                                                p.highlight
                                            }
                                        }),
                                ),
                        )
                        .child(
                            text(move || {
                                let (_, _, _, daily, _) = compute_week_metrics(store);
                                format!("{} {}", WEEKDAY_SHORT[idx], format_h_mm_colon(daily[idx]))
                            })
                            .text_size(fpx(10.0))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        )
                })),
        )
}

/// Week at a Glance Mon-Fri horizontal Gantt card honoring 12h/24h time format.
fn week_at_a_glance_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let axis_hours: [u8; 6] = [8, 10, 12, 14, 16, 18];

    ec_card(theme)
        .flex_1()
        .flex_grow(2.0)
        .min_w(px(440.0))
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("Week at a glance")
                                .text_size(fpx(15.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Mon–Fri horizontal work timeline with live daily totals")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Open Timesheet",
                    move || {
                        store.touch_activity();
                        store.section.set(NavSection::WorkTime);
                    },
                )),
        )
        .child(dynamic(move || {
            let today = store.today.get();
            let mon = monday_of_week(today);
            let tz_ms = i64::from(local_tz_offset_minutes(store.clock_now.get()))
                .saturating_mul(MILLIS_PER_MINUTE);
            let logs = store.time_logs.get();
            let (_, _, _, daily_mins, _) = compute_week_metrics(store);

            let mut rows = view().w_full().gap(px(8.0));
            for idx in 0..5_usize {
                let day = mon.add_days(idx as i64);
                let day_logs: Vec<TimeLogEntry> = logs
                    .iter()
                    .filter(|e| {
                        NaiveDay::from_utc_instant(AbsoluteInstant::from_utc_ms(
                            e.start_utc_ms.saturating_add(tz_ms),
                        )) == day
                    })
                    .cloned()
                    .collect();
                let total_label = format_h_mm_colon(daily_mins[idx]);
                let day_label = format!("{} {:02}", WEEKDAY_SHORT[idx], day.day);

                let mut track = view()
                    .flex_1()
                    .h(px(28.0))
                    .rounded(px(8.0))
                    .bg(move || theme.get().palette().well)
                    .border_1()
                    .border_color(move || theme.get().palette().line)
                    .overflow_hidden()
                    .relative();

                for (seg_idx, entry) in day_logs.into_iter().enumerate() {
                    let s_loc = instant_to_local(AbsoluteInstant::from_utc_ms(entry.start_utc_ms));
                    let e_loc = instant_to_local(AbsoluteInstant::from_utc_ms(entry.end_utc_ms));
                    let s_m = (f32::from(s_loc.hour) * 60.0 + f32::from(s_loc.minute))
                        .clamp(480.0, 1080.0);
                    let e_m = (f32::from(e_loc.hour) * 60.0 + f32::from(e_loc.minute))
                        .clamp(480.0, 1080.0);
                    if e_m <= s_m {
                        continue;
                    }
                    let left = (s_m - 480.0) / 600.0;
                    let width = ((e_m - s_m) / 600.0).max(0.06);
                    let label = if entry.notes.trim().is_empty() {
                        project_title(store, entry.project_id)
                    } else {
                        entry.notes.clone()
                    };
                    track = track.child(
                        view()
                            .absolute()
                            .top(px(3.0))
                            .bottom(px(3.0))
                            .left(percentage(left))
                            .w(percentage(width))
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .justify_center()
                            .bg(move || {
                                let p = theme.get().palette();
                                match seg_idx % 3 {
                                    0 => p.accent_soft,
                                    1 => p.highlight_soft,
                                    _ => p.success_soft,
                                }
                            })
                            .border_1()
                            .border_color(move || {
                                let p = theme.get().palette();
                                match seg_idx % 3 {
                                    0 => p.accent,
                                    1 => p.highlight,
                                    _ => p.success,
                                }
                            })
                            .child(
                                text(label)
                                    .truncate()
                                    .text_size(fpx(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(move || theme.get().palette().ink),
                            ),
                    );
                }

                // Live "Now" vertical needle
                track = track.child(
                    view()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(move || {
                            let local = instant_to_local(store.clock_now.get());
                            let mins = f32::from(local.hour) * 60.0 + f32::from(local.minute);
                            percentage(((mins - 480.0) / 600.0).clamp(0.02, 0.98))
                        })
                        .w(px(1.5))
                        .bg(move || theme.get().palette().rung_vermilion),
                );

                rows = rows.child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            text(day_label)
                                .w(px(54.0))
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink_70),
                        )
                        .child(track)
                        .child(
                            text(total_label)
                                .w(px(40.0))
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        ),
                );
            }
            rows
        }))
        .child(
            view()
                .w_full()
                .pl(px(64.0))
                .pr(px(50.0))
                .flex_row()
                .items_center()
                .justify_between()
                .children(axis_hours.into_iter().map(move |hr| {
                    text(move || format_hour_short(hr, store.use_24h_clock.get()))
                        .text_size(fpx(10.5))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().ink_55)
                })),
        )
}

/// 2×2 KPI Metric Grid (Week Total, Billable %, Billable Amount, Avg / Day).
fn kpi_quad_grid(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    let tile = move |title: &'static str,
                     value: Box<dyn Fn() -> SharedString>,
                     sub: Box<dyn Fn() -> SharedString>,
                     accent_kind: u8| {
        ec_card(theme)
            .flex_1()
            .min_w(px(132.0))
            .p(px(16.0))
            .justify_between()
            .gap(px(10.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .child(view().size(px(8.0)).rounded(px(4.0)).bg(move || {
                        let p = theme.get().palette();
                        match accent_kind {
                            0 => p.highlight,
                            1 => p.success,
                            2 => p.accent,
                            _ => p.rung_vermilion,
                        }
                    }))
                    .child(
                        text(title)
                            .text_size(fpx(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || theme.get().palette().ink_55),
                    ),
            )
            .child(
                view()
                    .gap(px(3.0))
                    .child(
                        text(value)
                            .text_size(fpx(21.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(
                        text(sub)
                            .text_size(fpx(11.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                    ),
            )
    };

    view()
        .flex_1()
        .min_w(px(280.0))
        .gap(px(12.0))
        .child(
            view()
                .flex_1()
                .flex_row()
                .gap(px(12.0))
                .child(tile(
                    "Week total",
                    Box::new(move || {
                        let (mins, _, _, _, _) = compute_week_metrics(store);
                        format_hh_mm_ss(mins.saturating_mul(60)).into()
                    }),
                    Box::new(move || {
                        let (_, _, _, _, active) = compute_week_metrics(store);
                        format!("{active} active days").into()
                    }),
                    0,
                ))
                .child(tile(
                    "Billable",
                    Box::new(move || {
                        let (total, bill, _, _, _) = compute_week_metrics(store);
                        let pct = if total == 0 {
                            0
                        } else {
                            ((bill as f64 / total as f64) * 100.0).round() as u64
                        };
                        format!("{pct}%").into()
                    }),
                    Box::new(move || {
                        let (_, bill, _, _, _) = compute_week_metrics(store);
                        format!("{} billable", format_hm(bill)).into()
                    }),
                    1,
                )),
        )
        .child(
            view()
                .flex_1()
                .flex_row()
                .gap(px(12.0))
                .child(tile(
                    "Amount",
                    Box::new(move || {
                        let (_, _, cents, _, _) = compute_week_metrics(store);
                        store.currency.get().format_minor(cents).into()
                    }),
                    Box::new(move || format!("{} currency", store.currency.get().code()).into()),
                    2,
                ))
                .child(tile(
                    "Avg. per day",
                    Box::new(move || {
                        let (mins, _, _, _, active) = compute_week_metrics(store);
                        let avg_h = (mins as f64 / 60.0) / (active.max(1) as f64);
                        format!("{avg_h:.2}h").into()
                    }),
                    Box::new(move || {
                        let cap = store.daily_capacity_min.get();
                        format!("of {} cap", format_hm(u64::from(cap))).into()
                    }),
                    3,
                )),
        )
}

/// Projects share breakdown card computed live from `store.time_logs`.
fn projects_share_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .flex_1()
        .min_w(px(260.0))
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Projects")
                        .text_size(fpx(15.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    button()
                        .accessibility_label("View all project analytics")
                        .on_press(move || {
                            store.touch_activity();
                            store.section.set(NavSection::Analytics);
                        })
                        .child(
                            text("View all")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                ),
        )
        .child(dynamic(move || {
            let logs = store.time_logs.get();
            let mut by_proj: BTreeMap<Option<u64>, u64> = BTreeMap::new();
            let mut total = 0_u64;
            for entry in &logs {
                let m = entry.rounded_minutes();
                *by_proj.entry(entry.project_id).or_insert(0) += m;
                total = total.saturating_add(m);
            }
            let total = total.max(1);
            let mut rows: Vec<(Option<u64>, u64)> = by_proj.into_iter().collect();
            rows.sort_by_key(|a| std::cmp::Reverse(a.1));
            rows.truncate(4);

            let mut col = view().gap(px(12.0));
            for (idx, (pid, mins)) in rows.into_iter().enumerate() {
                let name = project_title(store, pid);
                let frac = (mins as f32 / total as f32).clamp(0.0, 1.0);
                let pct = (frac * 100.0).round() as u32;
                let tone = match idx {
                    0 => BadgeTone::Success,
                    1 => BadgeTone::Accent,
                    _ => BadgeTone::Neutral,
                };
                col = col.child(
                    view()
                        .gap(px(5.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    text(name)
                                        .text_size(fpx(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!("{} | {pct}%", format_hm(mins)))
                                        .text_size(fpx(11.5))
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_progress_bar(theme, move || frac, tone)),
                );
            }
            col
        }))
}

/// Rung Focus Studio quick-launcher card with live readout & step cue preview cards.
fn rung_focus_launcher_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .flex_1()
        .min_w(px(260.0))
        .justify_between()
        .gap(px(14.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .gap(px(2.0))
                        .child(
                            text("Rung Focus Studio")
                                .text_size(fpx(15.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Tactile 60-tick rotary dial & step cues")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(
                    text(move || {
                        store
                            .focus_timer
                            .get()
                            .format_readout(store.clock_now.get())
                    })
                    .text_size(fpx(20.0))
                    .font_weight(FontWeight::BOLD)
                    .tabular_nums()
                    .text_color(move || theme.get().palette().rung_vermilion),
                ),
        )
        .child(dynamic(move || {
            let steps = store.rung_steps.get();
            view()
                .flex_row()
                .gap(px(8.0))
                .children(
                    steps
                        .into_iter()
                        .take(2)
                        .enumerate()
                        .map(move |(idx, cue)| {
                            view()
                                .flex_1()
                                .p(px(10.0))
                                .rounded(px(radius::WELL))
                                .bg(move || theme.get().palette().well)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .gap(px(3.0))
                                .child(
                                    text(format!("STEP #{}", idx + 1))
                                        .text_size(fpx(10.5))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(move || theme.get().palette().rung_vermilion),
                                )
                                .child(
                                    text(format!("{}M", cue.minutes))
                                        .text_size(fpx(16.0))
                                        .font_weight(FontWeight::BOLD)
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(cue.anchor.label())
                                        .text_size(fpx(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                        }),
                )
        }))
        .child(
            button()
                .accessibility_label("Open Rung Focus Dial")
                .on_press(move || {
                    store.touch_activity();
                    store.section.set(NavSection::Focus);
                })
                .w_full()
                .h(px(36.0))
                .rounded(px(radius::CONTROL))
                .bg(move || theme.get().palette().rung_vermilion)
                .items_center()
                .justify_center()
                .active(|s| s.opacity(0.84))
                .child(
                    text("Open Rung Focus Dial →")
                        .text_size(fpx(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().hero_ink),
                ),
        )
}

/// Needs Attention card surfacing open P1 tasks and unbilled/unassigned time logs.
fn needs_attention_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .flex_1()
        .min_w(px(260.0))
        .gap(px(12.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Needs attention")
                        .text_size(fpx(15.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Danger, move || {
                    let p1_open = store.task_graph.with(|g| {
                        g.tasks()
                            .filter(|t| {
                                t.status != TaskStatus::Completed && t.priority == Priority::P1
                            })
                            .count()
                    });
                    let unbilled = store.time_logs.with(|logs| {
                        logs.iter()
                            .filter(|e| e.billable && e.invoiced_ref.is_none())
                            .count()
                    });
                    format!("{} items", p1_open + usize::from(unbilled > 0))
                })),
        )
        .child(
            view()
                .p(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text("Uninvoiced billable entries")
                                .text_size(fpx(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let count = store.time_logs.with(|logs| {
                                    logs.iter()
                                        .filter(|e| e.billable && e.invoiced_ref.is_none())
                                        .count()
                                });
                                format!("{count} entries ready to review & lock")
                            })
                            .text_size(fpx(11.5))
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_button(theme, ButtonTone::Primary, "Review", move || {
                    store.touch_activity();
                    store.section.set(NavSection::WorkTime);
                })),
        )
        .child(
            view()
                .p(px(12.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text("Priority P1 commitments")
                                .text_size(fpx(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let open_p1 = store.task_graph.with(|g| {
                                    g.tasks()
                                        .filter(|t| {
                                            t.status != TaskStatus::Completed
                                                && t.priority == Priority::P1
                                        })
                                        .count()
                                });
                                format!("{open_p1} urgent tasks on today's slate")
                            })
                            .text_size(fpx(11.5))
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(ec_button(theme, ButtonTone::Secondary, "Open", move || {
                    store.touch_activity();
                    store.section.set(NavSection::Today);
                })),
        )
}
