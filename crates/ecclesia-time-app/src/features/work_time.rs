//! Dedicated Work-Time & Shift Tracker workspace (W1–W4):
//!
//! 1. **Work Clock & Log**: Live Punch In / Pause Break / Resume / Clock Out shift clock,
//!    1-click Favorites strip, manual Add Time Entry form, and interactive Work Log with
//!    Resume / Split / Toggle Billable / Delete / Invoiced-lock immutability.
//! 2. **Timesheet Grid**: Weekly `Project × Mon–Sun` matrix with prev/next week navigation,
//!    quick `+30m` / `+1h` cell buttons, daily totals vs. target schedule, and weekly overtime delta.
//! 3. **Overtime & Leave**: Overtime Balance Bank KPIs (Today / Week / Month / Cumulative),
//!    editable Mon–Sun target hours + Auto-Break Deduction rule, PTO / Sick / Comp-Time /
//!    Public Holiday manager with annual allowance bar, and Milestone Work-Pace Calculator.
//! 4. **Clients, Budgets & Invoices**: Clients CRUD + Currency picker, Project Budgets & Retainers
//!    with live burn bars & 80%/100% badges, Tag Modifiers (`1.5x`, `+$50`, `-30m`), Expenses CRUD,
//!    Billing Rounding selector, "Lock Unbilled as Invoice", and Save/Copy HTML Timesheet & CSV.
//! 5. **Activity Timeline & Focus Quality**: Opt-in local Activity Watcher (strictly OFF by default
//!    with privacy blocklist & retention pruning), Categorization Rules CRUD, Parallel Planned vs.
//!    Logged vs. Activity Crumbs timeline with 1-click "Convert to Time Entry", and Focus Quality
//!    Score (0–100) + burnout indicator.

use ecclesia_clocks::milestone::MilestoneDirection;
use ecclesia_temporal::{AbsoluteInstant, instant_to_local};
use ecclesia_time_core::{
    ActiveWorkShift, ActivityCategoryKind, ActivityCrumb, ActivityRule, BillingContext, BudgetKind,
    Client, CurrencyCode, ExpenseEntry, LeaveEntry, LeaveKind, NaiveDay, ProjectBillingConfig,
    RoundingDirection, RoundingIncrement, TagModifier, TagModifierRule, TaskStatus, TimeLogEntry,
    TimeLogSource, WorkFavorite, classify_activity_crumbs, cluster_activity_blocks,
    compute_budget_burn, compute_entry_billing, compute_focus_quality, compute_overtime_summary,
    export_entries_csv, export_timesheet_html, lock_entries_for_invoice, milestone_work_pace,
    prune_expired_crumbs, resolve_effective_rate_cents,
};
use ecclesia_time_platform::{foreground_window_sample, is_excluded_window};
use nsh_core::file_dialog::{FileFilter, SaveDialog};
use nsh_core::prelude::*;

use crate::state::{AppStore, local_tz_offset_minutes, now_instant};
use crate::ui::{
    controls::{
        BadgeTone, ButtonTone, ec_badge, ec_button, ec_card, ec_dropdown, ec_input,
        ec_number_field, ec_pill_tab, ec_progress_bar,
    },
    format_clock_hm, format_minute_clock, fpx,
    icons::{IconKind, icon},
    theme::{ThemeId, radius},
};

const WEEKDAY_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MILLIS_PER_MINUTE: i64 = 60_000;

/// Active tab inside the Work Time workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WorkTimeTab {
    #[default]
    ClockAndLog,
    TimesheetGrid,
    OvertimeAndLeave,
    ClientsAndBilling,
    ActivityAndQuality,
}

impl WorkTimeTab {
    const ALL: [Self; 5] = [
        Self::ClockAndLog,
        Self::TimesheetGrid,
        Self::OvertimeAndLeave,
        Self::ClientsAndBilling,
        Self::ActivityAndQuality,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::ClockAndLog => "Work Clock & Log",
            Self::TimesheetGrid => "Timesheet Grid",
            Self::OvertimeAndLeave => "Overtime & Leave",
            Self::ClientsAndBilling => "Clients & Billing",
            Self::ActivityAndQuality => "Activity & Focus",
        }
    }
}

/// Tag modifier preset choices for the quick Tag Modifiers form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ModifierPreset {
    #[default]
    Mult150,
    Mult200,
    FlatPlus50,
    Minus30Min,
}

impl ModifierPreset {
    const ALL: [Self; 4] = [
        Self::Mult150,
        Self::Mult200,
        Self::FlatPlus50,
        Self::Minus30Min,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Mult150 => "1.5x Rate",
            Self::Mult200 => "2.0x Rate",
            Self::FlatPlus50 => "+$50 Flat",
            Self::Minus30Min => "-30m Time",
        }
    }

    const fn to_modifier(self) -> TagModifier {
        match self {
            Self::Mult150 => TagModifier::RateMultiplierBps(15_000),
            Self::Mult200 => TagModifier::RateMultiplierBps(20_000),
            Self::FlatPlus50 => TagModifier::FlatCents(5_000),
            Self::Minus30Min => TagModifier::TimeDeltaMinutes(-30),
        }
    }
}

/// Formats seconds as `HH:MM:SS` for live horological shift clocks.
#[must_use]
pub(crate) fn format_hh_mm_ss(total_secs: u64) -> String {
    let hrs = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    format!("{hrs:02}:{mins:02}:{secs:02}")
}

/// Formats whole minutes as `Xh YYm` or `Ym`.
fn format_hm(total_minutes: u64) -> String {
    let hrs = total_minutes / 60;
    let mins = total_minutes % 60;
    if hrs > 0 {
        format!("{hrs}h {mins:02}m")
    } else {
        format!("{mins}m")
    }
}

/// Formats a signed minute delta as `+Xh YYm` or `-Xh YYm`.
fn format_signed_hm(delta_minutes: i64) -> String {
    let sign = if delta_minutes < 0 { "-" } else { "+" };
    let abs = delta_minutes.unsigned_abs();
    let hrs = abs / 60;
    let mins = abs % 60;
    format!("{sign}{hrs}h {mins:02}m")
}

/// Formats a [`TagModifier`] cleanly for badges.
fn format_tag_modifier(modifier: TagModifier, currency: CurrencyCode) -> String {
    match modifier {
        TagModifier::RateMultiplierBps(bps) => {
            format!("{:.2}x rate", f64::from(bps) / 10_000.0)
        }
        TagModifier::FlatCents(flat) => {
            if flat >= 0 {
                format!("+{}", currency.format_minor(flat))
            } else {
                currency.format_minor(flat)
            }
        }
        TagModifier::TimeDeltaMinutes(delta) => {
            if delta >= 0 {
                format!("+{delta}m")
            } else {
                format!("{delta}m")
            }
        }
    }
}

/// Computes local [`NaiveDay`] from a UTC millisecond timestamp using `tz_offset_minutes`.
fn local_day_for_ms(utc_ms: i64, tz_offset_minutes: i32) -> NaiveDay {
    let shifted = utc_ms.saturating_add(i64::from(tz_offset_minutes) * MILLIS_PER_MINUTE);
    NaiveDay::from_utc_instant(AbsoluteInstant::from_utc_ms(shifted))
}

/// Parses comma- or whitespace-separated tag strings cleanly.
fn parse_tags(raw: &str) -> Vec<String> {
    raw.split([',', ' ', ';'])
        .map(|tok| tok.trim().trim_start_matches('#').to_owned())
        .filter(|tok| !tok.is_empty())
        .collect()
}

/// Top-level Work Time workspace view.
pub(crate) fn work_time_view(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let active_tab = signal(WorkTimeTab::ClockAndLog);
    let week_offset = signal(0_i64);

    view()
        .w_full()
        .gap(px(22.0))
        .child(work_time_header(store))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(WorkTimeTab::ALL.into_iter().map(move |tab| {
                    ec_pill_tab(
                        theme,
                        tab.label(),
                        move || active_tab.get() == tab,
                        move || active_tab.set(tab),
                    )
                })),
        )
        .child(dynamic(move || match active_tab.get() {
            WorkTimeTab::ClockAndLog => clock_and_log_tab(store).into_element(),
            WorkTimeTab::TimesheetGrid => timesheet_grid_tab(store, week_offset).into_element(),
            WorkTimeTab::OvertimeAndLeave => overtime_and_leave_tab(store).into_element(),
            WorkTimeTab::ClientsAndBilling => clients_and_billing_tab(store).into_element(),
            WorkTimeTab::ActivityAndQuality => activity_and_quality_tab(store).into_element(),
        }))
}

fn work_time_header(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    view()
        .w_full()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .child(
            view()
                .gap(px(4.0))
                .child(
                    text("Work Time")
                        .text_size(fpx(28.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(
                    text("Local-first shift clock, timesheets, overtime bank, client billing, and opt-in activity timeline.")
                        .text_size(fpx(14.0))
                        .text_color(move || theme.get().palette().ink_55),
                ),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("Idle recovery: {}m", store.idle_threshold_minutes.get())
                }))
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let now = store.clock_now.get();
                    match store.active_shift.get() {
                        Some(shift) if shift.is_paused() => {
                            format!("On Break | {}", format_hh_mm_ss(shift.elapsed_net_secs(now.utc_ms())))
                        }
                        Some(shift) => {
                            format!("Clocked In | {}", format_hh_mm_ss(shift.elapsed_net_secs(now.utc_ms())))
                        }
                        None => {
                            let count = store.time_logs.with(Vec::len);
                            format!("Standby | {count} logs")
                        }
                    }
                })),
        )
}

// ============================================================================
// Tab 1: Work Clock & Log
// ============================================================================

fn clock_and_log_tab(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    // Draft signals for punch-in / manual entry
    let selected_project: Signal<Option<u64>> = signal(Some(10));
    let selected_client: Signal<Option<u64>> = signal(Some(1));
    let draft_billable = signal(true);
    let draft_rate_cents: Signal<Option<u32>> = signal(Some(12_000));
    let draft_duration_min = signal(60_u32);
    let draft_tags = signal(String::new());
    let draft_notes = signal(String::new());
    let fav_label = signal(String::new());
    let status_note: Signal<Option<String>> = signal(None);

    view()
        .w_full()
        .gap(px(20.0))
        .child(live_shift_card(
            store,
            selected_project,
            selected_client,
            draft_billable,
            draft_rate_cents,
            draft_notes,
            status_note,
        ))
        .child(favorites_strip_card(
            store,
            selected_project,
            selected_client,
            draft_billable,
            draft_rate_cents,
            fav_label,
            status_note,
        ))
        .child(manual_entry_form_card(
            store,
            selected_project,
            selected_client,
            draft_billable,
            draft_rate_cents,
            draft_duration_min,
            draft_tags,
            draft_notes,
            status_note,
        ))
        .child(work_log_list_card(store, status_note))
        .child(dynamic(move || {
            status_note.get().map(|msg| {
                view()
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().accent_soft)
                    .border_1()
                    .border_color(move || theme.get().palette().accent)
                    .child(
                        text(msg)
                            .text_size(fpx(12.5))
                            .text_color(move || theme.get().palette().ink),
                    )
            })
        }))
}

fn live_shift_card(
    store: AppStore,
    selected_project: Signal<Option<u64>>,
    selected_client: Signal<Option<u64>>,
    draft_billable: Signal<bool>,
    draft_rate_cents: Signal<Option<u32>>,
    draft_notes: Signal<String>,
    status_note: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(16.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(icon(IconKind::Briefcase, 18.0, move || {
                            theme.get().palette().accent
                        }))
                        .child(
                            text("Live Work Shift Clock")
                                .text_size(fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_badge(theme, BadgeTone::Neutral, move || {
                            let rule = store.work_schedule.with(|s| s.break_deduction);
                            if rule.enabled {
                                format!(
                                    "Auto-break: {}m > {}m",
                                    rule.deduct_minutes, rule.threshold_minutes
                                )
                            } else {
                                "Auto-break: Off".to_owned()
                            }
                        }))
                        .child(dynamic(move || {
                            let (tone, label) = match store.active_shift.get() {
                                Some(s) if s.is_paused() => (BadgeTone::Danger, "On Break"),
                                Some(_) => (BadgeTone::Success, "Shift Active"),
                                None => (BadgeTone::Neutral, "Ready"),
                            };
                            ec_badge(theme, tone, label)
                        })),
                ),
        )
        .child(
            view()
                .w_full()
                .px(px(18.0))
                .py(px(16.0))
                .rounded(px(radius::WELL))
                .bg(move || theme.get().palette().well)
                .border_1()
                .border_color(move || theme.get().palette().line)
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(16.0))
                .child(
                    view()
                        .gap(px(4.0))
                        .child(
                            view()
                                .flex_row()
                                .items_baseline()
                                .gap(px(2.0))
                                .child(
                                    text(move || {
                                        let now = store.clock_now.get();
                                        match store.active_shift.get() {
                                            Some(shift) => {
                                                format_hh_mm_ss(shift.elapsed_net_secs(now.utc_ms()))
                                            }
                                            None => "00:00:00".to_owned(),
                                        }
                                    })
                                    .text_size(fpx(40.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink),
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
                                    .text_size(fpx(40.0))
                                    .font_weight(FontWeight::BOLD)
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(
                            text(move || {
                                let now = store.clock_now.get();
                                match store.active_shift.get() {
                                    Some(shift) => {
                                        let brk =
                                            format_hh_mm_ss(shift.elapsed_break_secs(now.utc_ms()));
                                        let proj = project_name_for(store, shift.project_id);
                                        let bill = if shift.billable {
                                            "Billable"
                                        } else {
                                            "Non-billable"
                                        };
                                        let start_loc = instant_to_local(
                                            AbsoluteInstant::from_utc_ms(shift.started_utc_ms),
                                        );
                                        let started = format_clock_hm(
                                            start_loc.hour,
                                            start_loc.minute,
                                            store.use_24h_clock.get(),
                                        );
                                        format!("Started {started} | {proj} | {bill} | Break {brk}")
                                    }
                                    None => {
                                        let proj = project_name_for(store, selected_project.get());
                                        format!("Next shift: {proj}")
                                    }
                                }
                            })
                            .text_size(fpx(12.5))
                            .tabular_nums()
                            .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(dynamic(move || {
                    let shift = store.active_shift.get();
                    match shift {
                        None => view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(ec_button(
                                theme,
                                ButtonTone::Primary,
                                "Punch In",
                                move || {
                                    let now = now_instant();
                                    store.clock_now.set(now);
                                    let pid = selected_project.get_untracked();
                                    let cid = selected_client.get_untracked();
                                    let mut next =
                                        ActiveWorkShift::punch_in(now.utc_ms(), None, pid, cid);
                                    next.billable = draft_billable.get_untracked();
                                    next.billable_cents_per_hour = draft_rate_cents.get_untracked();
                                    next.notes = draft_notes.get_untracked().trim().to_owned();
                                    store.active_shift.set(Some(next));
                                    status_note.set(Some(
                                        "Punched in. Live work shift started.".to_owned(),
                                    ));
                                },
                            ))
                            .into_element(),
                        Some(active) => {
                            let paused = active.is_paused();
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_button(
                                    theme,
                                    if paused {
                                        ButtonTone::Primary
                                    } else {
                                        ButtonTone::Secondary
                                    },
                                    if paused { "Resume Work" } else { "Pause Break" },
                                    move || {
                                        let now = now_instant();
                                        store.clock_now.set(now);
                                        store.active_shift.update(|slot| {
                                            if let Some(s) = slot {
                                                if s.is_paused() {
                                                    let _ = s.resume_break(now.utc_ms());
                                                    status_note.set(Some(
                                                        "Break ended. Work shift resumed."
                                                            .to_owned(),
                                                    ));
                                                } else {
                                                    let _ = s.pause_break(now.utc_ms());
                                                    status_note.set(Some(
                                                        "Shift paused for break.".to_owned(),
                                                    ));
                                                }
                                            }
                                        });
                                    },
                                ))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Primary,
                                    "Clock Out",
                                    move || {
                                        let now = now_instant();
                                        store.clock_now.set(now);
                                        let taken = store.active_shift.get_untracked();
                                        if let Some(s) = taken {
                                            let rule = store
                                                .work_schedule
                                                .with_untracked(|ws| ws.break_deduction);
                                            let entry_id = store.alloc_id();
                                            if let Ok(entry) =
                                                s.clock_out(now.utc_ms(), entry_id, Some(&rule))
                                            {
                                                let mins = entry.rounded_minutes();
                                                store.time_logs.update(|logs| logs.push(entry));
                                                store.active_shift.set(None);
                                                status_note.set(Some(format!(
                                                    "Clocked out and logged {mins}m to Work Log."
                                                )));
                                            }
                                        }
                                    },
                                ))
                                .child(
                                    (!store.parallel_shifts.with(Vec::is_empty)).then(|| {
                                        ec_button(
                                            theme,
                                            ButtonTone::Secondary,
                                            "Clock Out All",
                                            move || {
                                                let n = store.clock_out_all_shifts();
                                                status_note.set(Some(format!(
                                                    "Clocked out and logged {n} concurrent shifts to Work Log."
                                                )));
                                            },
                                        )
                                    }),
                                )
                                .into_element()
                        }
                    }
                })),
        )
        .child(work_time_concurrent_shifts_panel(
            store,
            selected_project,
            selected_client,
            draft_billable,
            draft_rate_cents,
            status_note,
        ))
        .child(dynamic(move || {
            if store.active_shift.with(Option::is_none) {
                return view().into_element();
            }
            let projects = store.task_graph.with(|g| {
                g.projects()
                    .map(|p| (p.id, p.title.clone()))
                    .collect::<Vec<_>>()
            });
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    text("Switch active project:")
                        .text_size(fpx(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().ink_55),
                )
                .children(projects.into_iter().map(move |(pid, title)| {
                    ec_button(
                        theme,
                        ButtonTone::Secondary,
                        format!("Switch -> {title}"),
                        move || {
                            let now = now_instant();
                            store.clock_now.set(now);
                            let finished_id = store.alloc_id();
                            let (billable, resolved_cid, rate) =
                                store.resolve_project_billable_rate(Some(pid), None);
                            let mut emitted = None;
                            store.active_shift.update(|slot| {
                                if let Some(s) = slot {
                                    if let Ok(done) = s.switch_task(
                                        now.utc_ms(),
                                        finished_id,
                                        None,
                                        Some(pid),
                                        resolved_cid,
                                    ) {
                                        emitted = Some(done);
                                    }
                                    s.billable = billable;
                                    s.billable_cents_per_hour = rate;
                                }
                            });
                            if let Some(done) = emitted {
                                store.time_logs.update(|logs| logs.push(done));
                                status_note.set(Some(format!("Switched active shift to {title}.")));
                            }
                        },
                    )
                }))
                .into_element()
        }))
}

fn favorites_strip_card(
    store: AppStore,
    selected_project: Signal<Option<u64>>,
    selected_client: Signal<Option<u64>>,
    draft_billable: Signal<bool>,
    draft_rate_cents: Signal<Option<u32>>,
    fav_label: Signal<String>,
    status_note: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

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
                    text("1-Click Work Favorites")
                        .text_size(fpx(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("{} pinned", store.work_favorites.with(Vec::len))
                })),
        )
        .child(dynamic(move || {
            let favs = store.work_favorites.get();
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(favs.into_iter().map(move |fav| {
                    let label = fav.label.clone();
                    ec_button(
                        theme,
                        ButtonTone::Secondary,
                        format!("Start: {label}"),
                        move || {
                            let now = now_instant();
                            store.clock_now.set(now);
                            // Clock out any running shift first so no tracked time is lost.
                            if let Some(prev) = store.active_shift.get_untracked() {
                                let rule =
                                    store.work_schedule.with_untracked(|ws| ws.break_deduction);
                                let id = store.alloc_id();
                                if let Ok(done) = prev.clock_out(now.utc_ms(), id, Some(&rule)) {
                                    store.time_logs.update(|logs| logs.push(done));
                                }
                            }
                            let next = fav.start_shift(now.utc_ms());
                            store.active_shift.set(Some(next));
                            status_note
                                .set(Some(format!("Started shift from favorite: {}", fav.label)));
                        },
                    )
                }))
        }))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().flex_1().min_w(px(200.0)).child(ec_input(
                    theme,
                    "New favorite preset label (e.g. Client Standup)...",
                    fav_label,
                    |_| {},
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Pin Favorite",
                    move || {
                        let raw = fav_label.get_untracked();
                        let trimmed = raw.trim();
                        if trimmed.is_empty() {
                            return;
                        }
                        let id = store.alloc_id();
                        let item = WorkFavorite {
                            id,
                            label: trimmed.to_owned(),
                            task_id: None,
                            project_id: selected_project.get_untracked(),
                            client_id: selected_client.get_untracked(),
                            tags: Vec::new(),
                            billable: draft_billable.get_untracked(),
                            billable_cents_per_hour: draft_rate_cents.get_untracked(),
                        };
                        store.work_favorites.update(|list| list.push(item));
                        fav_label.set(String::new());
                        status_note.set(Some("Pinned new 1-click work favorite.".to_owned()));
                    },
                )),
        )
}

#[expect(
    clippy::too_many_arguments,
    reason = "reactive draft signals scoped to the manual time entry form"
)]
fn manual_entry_form_card(
    store: AppStore,
    selected_project: Signal<Option<u64>>,
    selected_client: Signal<Option<u64>>,
    draft_billable: Signal<bool>,
    draft_rate_cents: Signal<Option<u32>>,
    draft_duration_min: Signal<u32>,
    draft_tags: Signal<String>,
    draft_notes: Signal<String>,
    status_note: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let submit_manual_entry = move || {
        let now = now_instant();
        store.clock_now.set(now);
        let mins = draft_duration_min.get_untracked().max(5);
        let end_ms = now.utc_ms();
        let start_ms = end_ms.saturating_sub(i64::from(mins) * MILLIS_PER_MINUTE);
        let pid = selected_project.get_untracked();
        let cid = selected_client.get_untracked();
        let billable = draft_billable.get_untracked();
        let rate = if billable {
            draft_rate_cents
                .get_untracked()
                .or_else(|| store.resolve_project_billable_rate(pid, cid).2)
        } else {
            None
        };
        let entry = TimeLogEntry {
            id: store.alloc_id(),
            task_id: None,
            project_id: pid,
            tags: parse_tags(&draft_tags.get_untracked()),
            start_utc_ms: start_ms,
            end_utc_ms: end_ms,
            billable_cents_per_hour: rate,
            source: TimeLogSource::Manual,
            notes: draft_notes.get_untracked().trim().to_owned(),
            billable,
            client_id: cid,
            ..TimeLogEntry::default()
        };
        store.time_logs.update(|logs| logs.push(entry));
        draft_notes.set(String::new());
        draft_tags.set(String::new());
        status_note.set(Some(format!("Added manual {mins}m time entry.")));
    };

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Add Manual Time Entry")
                        .text_size(fpx(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let mins = draft_duration_min.get();
                    let now = store.clock_now.get();
                    let start = AbsoluteInstant::from_utc_ms(
                        now.utc_ms()
                            .saturating_sub(i64::from(mins) * MILLIS_PER_MINUTE),
                    );
                    let use_24h = store.use_24h_clock.get();
                    let s_loc = instant_to_local(start);
                    let e_loc = instant_to_local(now);
                    format!(
                        "{} – {} ({})",
                        format_clock_hm(s_loc.hour, s_loc.minute, use_24h),
                        format_clock_hm(e_loc.hour, e_loc.minute, use_24h),
                        format_hm(u64::from(mins)),
                    )
                })),
        )
        .child(
            // Project & Client pickers
            view()
                .w_full()
                .gap(px(8.0))
                .child(dynamic(move || {
                    let projects = store.task_graph.with(|g| {
                        g.projects()
                            .map(|p| (p.id, p.title.clone()))
                            .collect::<Vec<_>>()
                    });
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Project:")
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .children(projects.into_iter().map(move |(pid, title)| {
                            ec_pill_tab(
                                theme,
                                title,
                                move || selected_project.get() == Some(pid),
                                move || {
                                    selected_project.set(Some(pid));
                                    let (bill, cid, rate) =
                                        store.resolve_project_billable_rate(Some(pid), None);
                                    selected_client.set(cid);
                                    draft_billable.set(bill);
                                    draft_rate_cents.set(rate);
                                },
                            )
                        }))
                        .child(ec_pill_tab(
                            theme,
                            "Unassigned",
                            move || selected_project.get().is_none(),
                            move || selected_project.set(None),
                        ))
                }))
                .child(dynamic(move || {
                    let clients = store.clients.get();
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Client:")
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .children(clients.into_iter().filter(|c| !c.archived).map(move |c| {
                            let cid = c.id;
                            let rate = c.default_rate_cents_per_hour;
                            ec_pill_tab(
                                theme,
                                c.name,
                                move || selected_client.get() == Some(cid),
                                move || {
                                    selected_client.set(Some(cid));
                                    if rate.is_some() {
                                        draft_rate_cents.set(rate);
                                    }
                                },
                            )
                        }))
                        .child(ec_pill_tab(
                            theme,
                            "No Client",
                            move || selected_client.get().is_none(),
                            move || selected_client.set(None),
                        ))
                })),
        )
        .child(
            // Duration, Billable, and Rate row
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(
                    [
                        (15_u32, "15m"),
                        (30, "30m"),
                        (45, "45m"),
                        (60, "1h"),
                        (120, "2h"),
                    ]
                    .into_iter()
                    .map(move |(mins, label)| {
                        ec_pill_tab(
                            theme,
                            label,
                            move || draft_duration_min.get() == mins,
                            move || draft_duration_min.set(mins),
                        )
                    }),
                )
                .child(ec_button(theme, ButtonTone::Secondary, "-15m", move || {
                    draft_duration_min.update(|m| *m = m.saturating_sub(15).max(5));
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+15m", move || {
                    draft_duration_min.update(|m| *m = m.saturating_add(15).min(720));
                }))
                .child(ec_pill_tab(
                    theme,
                    "Billable",
                    move || draft_billable.get(),
                    move || draft_billable.update(|b| *b = !*b),
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "-$10/h",
                    move || {
                        draft_rate_cents.update(|r| {
                            let cur = r.unwrap_or(10_000);
                            *r = Some(cur.saturating_sub(1_000));
                        });
                    },
                ))
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let cur = store.currency.get();
                    match draft_rate_cents.get() {
                        Some(r) => format!("{}/h", cur.format_minor(i64::from(r))),
                        None => "No rate".to_owned(),
                    }
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "+$10/h",
                    move || {
                        draft_rate_cents.update(|r| {
                            let cur = r.unwrap_or(10_000);
                            *r = Some(cur.saturating_add(1_000));
                        });
                    },
                )),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().flex_1().min_w(px(220.0)).child(ec_input(
                    theme,
                    "Work notes (e.g. Client architecture review)...",
                    draft_notes,
                    move |_| submit_manual_entry(),
                )))
                .child(view().w(px(190.0)).child(ec_input(
                    theme,
                    "Tags (e.g. dev, overtime)",
                    draft_tags,
                    move |_| submit_manual_entry(),
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Time Entry",
                    submit_manual_entry,
                )),
        )
}

fn work_log_list_card(store: AppStore, status_note: Signal<Option<String>>) -> impl IntoElement {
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
                    text("Work Log Entries")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("{} entries", store.time_logs.with(Vec::len))
                })),
        )
        .child(dynamic(move || {
            let logs = store.time_logs.get();
            let currency = store.currency.get();
            let rounding = store.rounding_rule.get();
            let modifiers = store.tag_modifiers.get();
            let proj_cfgs = store.project_billing.get();
            let clients = store.clients.get();
            let use_24h = store.use_24h_clock.get();

            if logs.is_empty() {
                return view()
                    .w_full()
                    .p(px(14.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().well)
                    .child(
                        text("No time entries logged yet. Punch in above or add a manual entry.")
                            .text_size(fpx(13.0))
                            .text_color(move || theme.get().palette().ink_55),
                    )
                    .into_element();
            }

            view()
                .w_full()
                .gap(px(10.0))
                .children(logs.into_iter().rev().map(move |entry| {
                    let entry_id = entry.id;
                    let locked = entry.is_locked();
                    let inv_label = entry.invoiced_ref.clone();
                    let proj_label = project_name_for(store, entry.project_id);
                    let client_opt = entry
                        .client_id
                        .and_then(|cid| clients.iter().find(|c| c.id == cid));
                    let client_label = client_opt.map(|c| c.name.clone());
                    let proj_cfg = entry
                        .project_id
                        .and_then(|pid| proj_cfgs.iter().find(|p| p.project_id == pid));
                    let base_rate =
                        resolve_effective_rate_cents(&entry, None, proj_cfg, client_opt, None);
                    let billing = compute_entry_billing(&entry, base_rate, &modifiers, rounding);

                    let start_loc = instant_to_local(entry.start_instant());
                    let end_loc = instant_to_local(entry.end_instant());
                    let span_label = format!(
                        "{:04}-{:02}-{:02} | {} – {}",
                        start_loc.year,
                        start_loc.month,
                        start_loc.day,
                        format_clock_hm(start_loc.hour, start_loc.minute, use_24h),
                        format_clock_hm(end_loc.hour, end_loc.minute, use_24h),
                    );
                    let dur_label = format_hm(entry.rounded_minutes());
                    let brk_secs = entry.break_duration_secs();
                    let brk_suffix = if brk_secs > 0 {
                        format!(" (break {}m)", brk_secs / 60)
                    } else {
                        String::new()
                    };
                    let amount_label = if entry.billable {
                        currency.format_minor(billing.total_cents)
                    } else {
                        "Non-billable".to_owned()
                    };
                    let heading = if entry.notes.trim().is_empty() {
                        proj_label.clone()
                    } else {
                        format!("{proj_label}: {}", entry.notes)
                    };
                    let tags_text = if entry.tags.is_empty() {
                        String::new()
                    } else {
                        entry
                            .tags
                            .iter()
                            .map(|t| format!("#{t}"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    let entry_for_resume = entry.clone();

                    view()
                        .w_full()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(8.0))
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
                                        .flex_1()
                                        .min_w(px(220.0))
                                        .gap(px(2.0))
                                        .child(
                                            text(heading)
                                                .text_size(fpx(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(
                                            text(format!(
                                                "{span_label}{}{}{}",
                                                client_label
                                                    .map(|c| format!(" | {c}"))
                                                    .unwrap_or_default(),
                                                brk_suffix,
                                                if tags_text.is_empty() {
                                                    String::new()
                                                } else {
                                                    format!(" | {tags_text}")
                                                }
                                            ))
                                            .text_size(fpx(12.0))
                                            .tabular_nums()
                                            .text_color(move || theme.get().palette().ink_55),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(ec_badge(theme, BadgeTone::Neutral, entry.source.label()))
                                        .child(ec_badge(theme, BadgeTone::Accent, dur_label))
                                        .child(ec_badge(
                                            theme,
                                            if entry.billable {
                                                BadgeTone::Success
                                            } else {
                                                BadgeTone::Neutral
                                            },
                                            amount_label,
                                        ))
                                        .child(inv_label.map(|inv| {
                                            ec_badge(theme, BadgeTone::Danger, format!("Locked | {inv}"))
                                        })),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    "Resume",
                                    move || {
                                        let now = now_instant();
                                        store.clock_now.set(now);
                                        let mut shift = ActiveWorkShift::punch_in(
                                            now.utc_ms(),
                                            entry_for_resume.task_id,
                                            entry_for_resume.project_id,
                                            entry_for_resume.client_id,
                                        );
                                        shift.tags = entry_for_resume.tags.clone();
                                        shift.notes = entry_for_resume.notes.clone();
                                        shift.billable = entry_for_resume.billable;
                                        shift.billable_cents_per_hour =
                                            entry_for_resume.billable_cents_per_hour;
                                        store.active_shift.set(Some(shift));
                                        status_note.set(Some("Resumed work shift from logged entry.".to_owned()));
                                    },
                                ))
                                .child((!locked).then(|| {
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(ec_button(
                                            theme,
                                            ButtonTone::Secondary,
                                            "Split",
                                            move || {
                                                let new_id = store.alloc_id();
                                                store.time_logs.update(|list| {
                                                    if let Some(pos) =
                                                        list.iter().position(|e| e.id == entry_id && !e.is_locked())
                                                    {
                                                        let orig = list[pos].clone();
                                                        let span = orig.end_utc_ms.saturating_sub(orig.start_utc_ms);
                                                        if span >= 2_000 {
                                                            let mid = orig.start_utc_ms + span / 2;
                                                            let mut first = orig.clone();
                                                            first.end_utc_ms = mid;
                                                            let mut second = orig;
                                                            second.id = new_id;
                                                            second.start_utc_ms = mid;
                                                            second.breaks.clear();
                                                            list[pos] = first;
                                                            list.insert(pos + 1, second);
                                                            status_note.set(Some(
                                                                "Split time entry 50/50 into two segments.".to_owned(),
                                                            ));
                                                        }
                                                    }
                                                });
                                            },
                                        ))
                                        .child(ec_button(
                                            theme,
                                            ButtonTone::Secondary,
                                            if entry.billable {
                                                "Mark Non-Billable"
                                            } else {
                                                "Mark Billable"
                                            },
                                            move || {
                                                store.time_logs.update(|list| {
                                                    if let Some(item) =
                                                        list.iter_mut().find(|e| e.id == entry_id && !e.is_locked())
                                                    {
                                                        item.billable = !item.billable;
                                                        if item.billable && item.billable_cents_per_hour.is_none() {
                                                            item.billable_cents_per_hour = store
                                                                .resolve_project_billable_rate(
                                                                    item.project_id,
                                                                    item.client_id,
                                                                )
                                                                .2;
                                                        }
                                                    }
                                                });
                                            },
                                        ))
                                        .child(ec_button(
                                            theme,
                                            ButtonTone::Danger,
                                            "Delete",
                                            move || {
                                                store.time_logs.update(|list| {
                                                    list.retain(|e| e.id != entry_id || e.is_locked());
                                                });
                                                status_note.set(Some("Deleted unlocked time entry.".to_owned()));
                                            },
                                        ))
                                })),
                        )
                }))
                .into_element()
        }))
}

// ============================================================================
// Tab 2: Weekly Timesheet Grid (Project x Mon-Sun)
// ============================================================================

fn timesheet_grid_tab(store: AppStore, week_offset: Signal<i64>) -> impl IntoElement {
    let theme = store.theme;

    // Prototype parity: Dark 4-KPI Summary Banner + 3-Step Approval Workflow Strip
    let dark_summary_banner = dynamic(move || {
        let today = store.today.get();
        let tz_offset = local_tz_offset_minutes(store.clock_now.get());
        let week_mon = today.week_start_monday().add_days(week_offset.get() * 7);
        let week_sun = week_mon.add_days(6);
        let logs = store.time_logs.get();
        let clients = store.clients.get();
        let billings = store.project_billing.get();
        let mods = store.tag_modifiers.get();
        let rounding = store.rounding_rule.get();
        let currency = store.currency.get();

        let mut week_mins = 0_u64;
        let mut bill_mins = 0_u64;
        let mut est_cents = 0_i64;
        let mut locked_count = 0_usize;
        let mut week_count = 0_usize;
        for entry in &logs {
            let day = NaiveDay::from_utc_instant(AbsoluteInstant::from_utc_ms(
                entry
                    .start_utc_ms
                    .saturating_add(i64::from(tz_offset) * 60_000),
            ));
            if day < week_mon || day > week_sun {
                continue;
            }
            week_count += 1;
            let m = entry.rounded_minutes();
            week_mins = week_mins.saturating_add(m);
            if entry.is_locked() {
                locked_count += 1;
            }
            if entry.billable {
                bill_mins = bill_mins.saturating_add(m);
                let client = entry
                    .client_id
                    .and_then(|cid| clients.iter().find(|c| c.id == cid));
                let proj_cfg = entry
                    .project_id
                    .and_then(|pid| billings.iter().find(|p| p.project_id == pid));
                let rate = resolve_effective_rate_cents(entry, None, proj_cfg, client, None);
                let br = compute_entry_billing(entry, rate, &mods, rounding);
                est_cents = est_cents.saturating_add(br.total_cents);
            }
        }
        let bill_pct = (bill_mins * 100)
            .checked_div(week_mins)
            .unwrap_or(0)
            .min(100);
        let status_label = if week_count > 0 && locked_count == week_count {
            "Invoiced".to_owned()
        } else if locked_count > 0 {
            format!("Partial ({locked_count}/{week_count})")
        } else {
            "Draft".to_owned()
        };

        let tile = |label: &'static str, value: String, sub: String| {
            view()
                .flex_1()
                .min_w(px(160.0))
                .p(px(14.0))
                .rounded(px(12.0))
                .bg(move || theme.get().palette().hero_surface)
                .border_1()
                .border_color(move || theme.get().palette().hero_line)
                .gap(px(4.0))
                .child(
                    text(label)
                        .text_size(fpx(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme.get().palette().hero_ink_70),
                )
                .child(
                    text(value)
                        .text_size(fpx(22.0))
                        .font_weight(FontWeight::BOLD)
                        .tabular_nums()
                        .text_color(move || theme.get().palette().hero_ink),
                )
                .child(
                    text(sub)
                        .text_size(fpx(11.0))
                        .tabular_nums()
                        .text_color(move || theme.get().palette().hero_ink_70),
                )
        };

        view()
            .w_full()
            .p(px(16.0))
            .rounded(px(radius::CARD))
            .bg(move || theme.get().palette().hero_bg)
            .border_1()
            .border_color(move || theme.get().palette().hero_line)
            .gap(px(12.0))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(tile(
                        "Total Week",
                        format_hh_mm_ss(week_mins * 60),
                        format!("{week_count} logged entries"),
                    ))
                    .child(tile(
                        "Billable",
                        format!("{bill_pct}%"),
                        format!("{} billable", format_hh_mm_ss(bill_mins * 60)),
                    ))
                    .child(tile(
                        "Est. Value",
                        currency.format_minor(est_cents),
                        format!("{} local billing", currency.code()),
                    ))
                    .child(tile(
                        "Status",
                        status_label,
                        "1 Tracked -> 2 Reviewed -> 3 Invoiced".to_owned(),
                    )),
            )
    });

    view()
        .w_full()
        .gap(px(18.0))
        .child(dark_summary_banner)
        .child(
            ec_card(theme)
                .w_full()
                .gap(px(16.0))
                .child(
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
                                    text("Weekly Timesheet Grid")
                                        .text_size(fpx(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(move || {
                                        let base_mon = store
                                            .today
                                            .get()
                                            .week_start_monday()
                                            .add_days(week_offset.get() * 7);
                                        let sun = base_mon.add_days(6);
                                        format!("Week of {base_mon} through {sun}")
                                    })
                                    .text_size(fpx(12.5))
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
                                    "Prev Week",
                                    move || week_offset.update(|w| *w -= 1),
                                ))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    "This Week",
                                    move || week_offset.set(0),
                                ))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    "Next Week",
                                    move || week_offset.update(|w| *w += 1),
                                )),
                        ),
                )
                .child(dynamic(move || {
                    let today = store.today.get();
                    let tz_offset = local_tz_offset_minutes(store.clock_now.get());
                    let week_mon = today.week_start_monday().add_days(week_offset.get() * 7);
                    let days: [NaiveDay; 7] = std::array::from_fn(|i| week_mon.add_days(i as i64));
                    let logs = store.time_logs.get();
                    let schedule = store.work_schedule.get();
                    let leaves = store.leaves.get();
                    let projects: Vec<(Option<u64>, String)> = store.task_graph.with(|g| {
                        let mut list: Vec<(Option<u64>, String)> = g
                            .projects()
                            .map(|p| (Some(p.id), p.title.clone()))
                            .collect();
                        list.push((None, "Unassigned".to_owned()));
                        list
                    });

                    let mut daily_totals = [0_u64; 7];
                    let mut daily_targets = [0_u64; 7];
                    for (idx, &day) in days.iter().enumerate() {
                        let base_target = u64::from(schedule.target_minutes_for_day(day));
                        let waived = leaves
                            .iter()
                            .any(|l| l.covers_day(day) && l.kind.waives_daily_target());
                        daily_targets[idx] = if waived { 0 } else { base_target };
                    }

                    let rows_data: Vec<(Option<u64>, String, [u64; 7], u64)> = projects
                        .into_iter()
                        .map(|(pid, title)| {
                            let mut cells = [0_u64; 7];
                            for entry in &logs {
                                if entry.project_id != pid {
                                    continue;
                                }
                                let d = local_day_for_ms(entry.start_utc_ms, tz_offset);
                                if let Some(pos) = days.iter().position(|&wd| wd == d) {
                                    let mins = entry.rounded_minutes();
                                    cells[pos] = cells[pos].saturating_add(mins);
                                    daily_totals[pos] = daily_totals[pos].saturating_add(mins);
                                }
                            }
                            let row_sum: u64 = cells.iter().sum();
                            (pid, title, cells, row_sum)
                        })
                        .collect();

                    let week_total: u64 = daily_totals.iter().sum();
                    let week_target: u64 = daily_targets.iter().sum();
                    let week_delta = (week_total as i64).saturating_sub(week_target as i64);

                    view()
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            // Column headers
                            view()
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(radius::CONTROL))
                                .bg(move || theme.get().palette().well)
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    view().w(px(160.0)).child(
                                        text("Project")
                                            .text_size(fpx(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || theme.get().palette().ink_70),
                                    ),
                                )
                                .children((0..7).map(move |idx| {
                                    let day = days[idx];
                                    view().flex_1().min_w(px(74.0)).items_center().child(
                                        text(format!("{} {:02}", WEEKDAY_SHORT[idx], day.day))
                                            .text_size(fpx(11.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .tabular_nums()
                                            .text_color(move || {
                                                let p = theme.get().palette();
                                                if day == today { p.accent } else { p.ink_70 }
                                            }),
                                    )
                                }))
                                .child(
                                    view().w(px(78.0)).items_end().child(
                                        text("Total")
                                            .text_size(fpx(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || theme.get().palette().ink_70),
                                    ),
                                ),
                        )
                        .children(
                            rows_data
                                .into_iter()
                                .map(move |(pid, title, cells, row_sum)| {
                                    view()
                                        .w_full()
                                        .px(px(10.0))
                                        .py(px(10.0))
                                        .rounded(px(radius::WELL))
                                        .bg(move || theme.get().palette().paper)
                                        .border_1()
                                        .border_color(move || theme.get().palette().line)
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            view().w(px(160.0)).child(
                                                text(title)
                                                    .text_size(fpx(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(move || theme.get().palette().ink),
                                            ),
                                        )
                                        .children((0..7).map(move |idx| {
                                            let mins = cells[idx];
                                            let target_day = days[idx];
                                            let day_start_utc_ms = target_day
                                                .to_epoch_days()
                                                .saturating_mul(86_400_000)
                                                .saturating_add(9 * 3_600_000)
                                                .saturating_sub(
                                                    i64::from(tz_offset) * MILLIS_PER_MINUTE,
                                                );

                                            let add_quick = move |add_mins: u32| {
                                                let (billable, cid, rate) =
                                                    store.resolve_project_billable_rate(pid, None);
                                                let entry = TimeLogEntry {
                                                    id: store.alloc_id(),
                                                    task_id: None,
                                                    project_id: pid,
                                                    tags: vec!["timesheet".to_owned()],
                                                    start_utc_ms: day_start_utc_ms,
                                                    end_utc_ms: day_start_utc_ms
                                                        + i64::from(add_mins) * MILLIS_PER_MINUTE,
                                                    billable_cents_per_hour: rate,
                                                    source: TimeLogSource::Manual,
                                                    notes: format!("Timesheet quick +{add_mins}m"),
                                                    billable,
                                                    client_id: cid,
                                                    ..TimeLogEntry::default()
                                                };
                                                store.time_logs.update(|list| list.push(entry));
                                            };

                                            view()
                                                .flex_1()
                                                .min_w(px(74.0))
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(
                                                    text(if mins > 0 {
                                                        format_hm(mins)
                                                    } else {
                                                        "-".to_owned()
                                                    })
                                                    .text_size(fpx(12.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .tabular_nums()
                                                    .text_color(move || {
                                                        let p = theme.get().palette();
                                                        if mins > 0 { p.ink } else { p.ink_40 }
                                                    }),
                                                )
                                                .child(
                                                    view()
                                                        .flex_row()
                                                        .gap(px(3.0))
                                                        .child(ec_button(
                                                            theme,
                                                            ButtonTone::Secondary,
                                                            "+30m",
                                                            move || add_quick(30),
                                                        ))
                                                        .child(ec_button(
                                                            theme,
                                                            ButtonTone::Secondary,
                                                            "+1h",
                                                            move || add_quick(60),
                                                        )),
                                                )
                                        }))
                                        .child(
                                            view().w(px(78.0)).items_end().child(
                                                text(format_hm(row_sum))
                                                    .text_size(fpx(13.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .tabular_nums()
                                                    .text_color(move || {
                                                        theme.get().palette().accent
                                                    }),
                                            ),
                                        )
                                }),
                        )
                        .child(
                            // Daily Totals vs Target Schedule + Weekly Overtime Delta footer
                            view()
                                .w_full()
                                .p(px(12.0))
                                .rounded(px(radius::WELL))
                                .bg(move || theme.get().palette().well)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .w_full()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            view().w(px(160.0)).child(
                                                text("Daily Logged / Target")
                                                    .text_size(fpx(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(move || theme.get().palette().ink),
                                            ),
                                        )
                                        .children((0..7).map(move |idx| {
                                            let logged = daily_totals[idx];
                                            let target = daily_targets[idx];
                                            view().flex_1().min_w(px(74.0)).items_center().child(
                                                text(format!(
                                                    "{}/{}",
                                                    format_hm(logged),
                                                    format_hm(target)
                                                ))
                                                .text_size(fpx(11.0))
                                                .tabular_nums()
                                                .text_color(move || theme.get().palette().ink_70),
                                            )
                                        }))
                                        .child(
                                            view().w(px(78.0)).items_end().child(
                                                text(format_hm(week_total))
                                                    .text_size(fpx(13.0))
                                                    .font_weight(FontWeight::BOLD)
                                                    .tabular_nums()
                                                    .text_color(move || theme.get().palette().ink),
                                            ),
                                        ),
                                )
                                .child(
                                    view()
                                        .w_full()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            text(format!(
                                                "Weekly Target: {} | Logged: {}",
                                                format_hm(week_target),
                                                format_hm(week_total),
                                            ))
                                            .text_size(fpx(12.5))
                                            .tabular_nums()
                                            .text_color(move || theme.get().palette().ink_70),
                                        )
                                        .child(ec_badge(
                                            theme,
                                            if week_delta >= 0 {
                                                BadgeTone::Success
                                            } else {
                                                BadgeTone::Danger
                                            },
                                            format!(
                                                "Weekly Overtime Delta: {}",
                                                format_signed_hm(week_delta)
                                            ),
                                        )),
                                ),
                        )
                })),
        )
}

/// Concurrent / Parallel multi-task time logging panel inside Work Time -> Live Work Shift Clock:
/// lets the user add additional items to a currently running work log, choosing either to start
/// from when the main shift started (`Sync w/ Main Start`) or start an independent counter (`Own Counter`).
fn work_time_concurrent_shifts_panel(
    store: AppStore,
    selected_project: Signal<Option<u64>>,
    selected_client: Signal<Option<u64>>,
    draft_billable: Signal<bool>,
    draft_rate_cents: Signal<Option<u32>>,
    status_note: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;
    let draft_label = signal(String::new());
    let sync_main_start = signal(true);

    let add_concurrent = move |raw: &str| {
        let trimmed = raw.trim();
        let label = if trimmed.is_empty() {
            format!(
                "Parallel Task #{}",
                store.parallel_shifts.with_untracked(Vec::len) + 1
            )
        } else {
            trimmed.to_owned()
        };
        let pid = selected_project.get_untracked();
        let cid = selected_client.get_untracked();
        let bill = draft_billable.get_untracked();
        let rate = draft_rate_cents.get_untracked();
        let synced = sync_main_start.get_untracked();
        let _ = draft_label.try_set(String::new());
        store.add_parallel_shift(label.clone(), pid, cid, bill, rate, synced);
        status_note.set(Some(if synced {
            format!("Added concurrent item '{label}' synced with main shift start.")
        } else {
            format!("Added concurrent item '{label}' with its own independent counter.")
        }));
    };

    dynamic(move || {
        let main_opt = store.active_shift.get();
        let parallels = store.parallel_shifts.get();
        if main_opt.is_none() && parallels.is_empty() {
            return view().into_element();
        }
        let main_started_ms = main_opt.as_ref().map(|m| m.started_utc_ms);

        let mut card = view()
            .w_full()
            .p(px(14.0))
            .rounded(px(radius::WELL))
            .bg(move || theme.get().palette().well)
            .border_1()
            .border_color(move || theme.get().palette().line)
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
                        text(format!("Concurrent Running Items ({})", parallels.len()))
                            .text_size(fpx(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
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
                            )),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(view().flex_1().min_w(px(200.0)).child(ec_input(
                        theme,
                        "Add concurrent item to this running log...",
                        draft_label,
                        add_concurrent,
                    )))
                    .child(ec_button(
                        theme,
                        ButtonTone::Primary,
                        "+ Add Concurrent",
                        move || {
                            let raw = draft_label.get_untracked();
                            add_concurrent(&raw);
                        },
                    )),
            );

        if !parallels.is_empty() {
            let mut rows = view().w_full().gap(px(8.0));
            for (idx, item) in parallels.into_iter().enumerate() {
                let item_label = if item.notes.trim().is_empty() {
                    format!("Parallel Item #{}", idx + 1)
                } else {
                    item.notes.clone()
                };
                let synced = main_started_ms == Some(item.started_utc_ms);
                let paused = item.is_paused();
                let proj_name = project_name_for(store, item.project_id);
                rows = rows.child(
                    view()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(move || theme.get().palette().card)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(item_label.clone())
                                        .text_size(fpx(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(ec_badge(theme, BadgeTone::Neutral, proj_name))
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
                                .flex_wrap()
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
                                            .text_size(fpx(17.0))
                                            .font_weight(FontWeight::BOLD)
                                            .tabular_nums()
                                            .text_color(move || theme.get().palette().ink),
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
                                            .text_size(fpx(17.0))
                                            .font_weight(FontWeight::BOLD)
                                            .tabular_nums()
                                            .text_color(move || theme.get().palette().ink_55),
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
                                        if store.clock_out_parallel_shift(idx) {
                                            status_note.set(Some(
                                                "Logged concurrent item to Work Log.".to_owned(),
                                            ));
                                        }
                                    },
                                )),
                        ),
                );
            }
            card = card.child(rows);
        }

        card.into_element()
    })
}

// ============================================================================
// Tab 3: Overtime & Leave + Milestone Work-Pace Calculator
// ============================================================================

fn overtime_and_leave_tab(store: AppStore) -> impl IntoElement {
    let draft_leave_kind = signal(LeaveKind::VacationPto);
    let draft_leave_offset_days = signal(1_i64);
    let draft_leave_span_days = signal(1_i64);
    let draft_leave_half = signal(false);
    let draft_leave_note = signal(String::new());

    view()
        .w_full()
        .gap(px(20.0))
        .child(overtime_kpis_row(store))
        .child(schedule_and_break_rule_card(store))
        .child(leave_manager_card(
            store,
            draft_leave_kind,
            draft_leave_offset_days,
            draft_leave_span_days,
            draft_leave_half,
            draft_leave_note,
        ))
        .child(milestone_pace_card(store))
}

fn overtime_kpis_row(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    dynamic(move || {
        let logs = store.time_logs.get();
        let schedule = store.work_schedule.get();
        let leaves = store.leaves.get();
        let today = store.today.get();
        let tz_offset = local_tz_offset_minutes(store.clock_now.get());
        let summary = compute_overtime_summary(&logs, &schedule, &leaves, today, tz_offset);

        view()
            .w_full()
            .flex_row()
            .flex_wrap()
            .gap(px(14.0))
            .child(overtime_kpi_card(
                theme,
                "Today Balance",
                format_signed_hm(summary.today_delta_minutes),
                format!(
                    "{} worked / {} target",
                    format_hm(summary.today_worked_minutes),
                    format_hm(summary.today_target_minutes)
                ),
                summary.today_delta_minutes >= 0,
            ))
            .child(overtime_kpi_card(
                theme,
                "Week Balance",
                format_signed_hm(summary.week_delta_minutes),
                format!(
                    "{} / {} | Daily OT {}m",
                    format_hm(summary.week_worked_minutes),
                    format_hm(summary.week_target_minutes),
                    summary.daily_overtime_minutes
                ),
                summary.week_delta_minutes >= 0,
            ))
            .child(overtime_kpi_card(
                theme,
                "Month Balance",
                format_signed_hm(summary.month_delta_minutes),
                format!(
                    "{} worked / {} target",
                    format_hm(summary.month_worked_minutes),
                    format_hm(summary.month_target_minutes)
                ),
                summary.month_delta_minutes >= 0,
            ))
            .child(overtime_kpi_card(
                theme,
                "Cumulative Bank",
                format_signed_hm(summary.cumulative_balance_minutes),
                format!(
                    "Includes {} carry-over",
                    format_signed_hm(schedule.carry_over_minutes)
                ),
                summary.cumulative_balance_minutes >= 0,
            ))
    })
}

fn overtime_kpi_card(
    theme: Signal<ThemeId>,
    title: &'static str,
    value: String,
    detail: String,
    positive: bool,
) -> impl IntoElement {
    ec_card(theme)
        .flex_1()
        .min_w(px(195.0))
        .gap(px(8.0))
        .child(
            text(title)
                .text_size(fpx(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink_70),
        )
        .child(
            text(value)
                .text_size(fpx(24.0))
                .font_weight(FontWeight::BOLD)
                .tabular_nums()
                .text_color(move || {
                    let p = theme.get().palette();
                    if positive { p.success } else { p.danger }
                }),
        )
        .child(
            text(detail)
                .text_size(fpx(11.5))
                .tabular_nums()
                .text_color(move || theme.get().palette().ink_55),
        )
}

fn schedule_and_break_rule_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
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
                    text("Target Work Schedule & Auto-Break Deduction")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let mins = store.work_schedule.with(|s| s.weekly_target_minutes());
                    format!("Weekly Target: {}", format_hm(u64::from(mins)))
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .children((0..7_usize).map(move |idx| {
                    view()
                        .w(px(126.0))
                        .p(px(10.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text(WEEKDAY_SHORT[idx])
                                .text_size(fpx(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text(move || {
                                let m = store.work_schedule.with(|s| s.target_minutes_mon_sun[idx]);
                                format_hm(u64::from(m))
                            })
                            .text_size(fpx(14.0))
                            .font_weight(FontWeight::BOLD)
                            .tabular_nums()
                            .text_color(move || theme.get().palette().accent),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(4.0))
                                .child(ec_button(theme, ButtonTone::Secondary, "-30m", move || {
                                    store.work_schedule.update(|s| {
                                        s.target_minutes_mon_sun[idx] =
                                            s.target_minutes_mon_sun[idx].saturating_sub(30);
                                    });
                                }))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    "+30m",
                                    move || {
                                        store.work_schedule.update(|s| {
                                            s.target_minutes_mon_sun[idx] = s
                                                .target_minutes_mon_sun[idx]
                                                .saturating_add(30)
                                                .min(720);
                                        });
                                    },
                                )),
                        )
                })),
        )
        .child(
            view()
                .w_full()
                .pt(px(12.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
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
                        .child(ec_pill_tab(
                            theme,
                            "Auto-Break Deduction",
                            move || store.work_schedule.with(|s| s.break_deduction.enabled),
                            move || {
                                store.work_schedule.update(|s| {
                                    s.break_deduction.enabled = !s.break_deduction.enabled;
                                });
                            },
                        ))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    text("After:")
                                        .text_size(fpx(12.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                                .child(ec_number_field(
                                    theme,
                                    "Auto-Break Threshold",
                                    move || {
                                        i64::from(
                                            store
                                                .work_schedule
                                                .with(|s| s.break_deduction.threshold_minutes),
                                        )
                                    },
                                    move |next| {
                                        store.work_schedule.update(|s| {
                                            s.break_deduction.threshold_minutes = next as u32;
                                        });
                                    },
                                    60,
                                    720,
                                    30,
                                    "min",
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    text("Deduct:")
                                        .text_size(fpx(12.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                                .child(ec_number_field(
                                    theme,
                                    "Auto-Break Deduct",
                                    move || {
                                        i64::from(
                                            store
                                                .work_schedule
                                                .with(|s| s.break_deduction.deduct_minutes),
                                        )
                                    },
                                    move |next| {
                                        store.work_schedule.update(|s| {
                                            s.break_deduction.deduct_minutes = next as u32;
                                        });
                                    },
                                    5,
                                    120,
                                    5,
                                    "min",
                                )),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Carry-over:")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(ec_number_field(
                            theme,
                            "Carry-Over Minutes",
                            move || store.work_schedule.with(|s| s.carry_over_minutes),
                            move |next| {
                                store.work_schedule.update(|s| s.carry_over_minutes = next);
                            },
                            -2400,
                            2400,
                            30,
                            "min",
                        )),
                ),
        )
}

fn leave_manager_card(
    store: AppStore,
    draft_leave_kind: Signal<LeaveKind>,
    draft_leave_offset_days: Signal<i64>,
    draft_leave_span_days: Signal<i64>,
    draft_leave_half: Signal<bool>,
    draft_leave_note: Signal<String>,
) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("PTO, Sick Leave, Comp-Time & Public Holidays")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Success, move || {
                    let allow = store.leave_allowance.get();
                    let leaves = store.leaves.get();
                    let used = allow.used_pto_days(&leaves);
                    let total = allow.total_available_days();
                    let rem = allow.remaining_pto_days(&leaves);
                    format!("{rem:.1} / {total:.1} PTO days left ({used:.1} used)")
                })),
        )
        .child(ec_progress_bar(
            theme,
            move || {
                let allow = store.leave_allowance.get();
                let leaves = store.leaves.get();
                let total = allow.total_available_days();
                if total <= 0.0 {
                    0.0
                } else {
                    (allow.used_pto_days(&leaves) / total).clamp(0.0, 1.0) as f32
                }
            },
            BadgeTone::Success,
        ))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .children(LeaveKind::ALL.into_iter().map(move |kind| {
                    ec_pill_tab(
                        theme,
                        kind.label(),
                        move || draft_leave_kind.get() == kind,
                        move || draft_leave_kind.set(kind),
                    )
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "-1d", move || {
                    draft_leave_offset_days.update(|d| *d -= 1);
                }))
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let start = store.today.get().add_days(draft_leave_offset_days.get());
                    format!("Start: {start}")
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+1d", move || {
                    draft_leave_offset_days.update(|d| *d += 1);
                }))
                .children(
                    [(1_i64, "1 day"), (2, "2 days"), (5, "5 days")]
                        .into_iter()
                        .map(move |(span, label)| {
                            ec_pill_tab(
                                theme,
                                label,
                                move || draft_leave_span_days.get() == span,
                                move || draft_leave_span_days.set(span),
                            )
                        }),
                )
                .child(ec_pill_tab(
                    theme,
                    "Half Day",
                    move || draft_leave_half.get(),
                    move || draft_leave_half.update(|h| *h = !*h),
                )),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().flex_1().min_w(px(220.0)).child(ec_input(
                    theme,
                    "Leave note (e.g. Family Vacation, Bank Holiday)...",
                    draft_leave_note,
                    |_| {},
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Leave",
                    move || {
                        let start = store
                            .today
                            .get_untracked()
                            .add_days(draft_leave_offset_days.get_untracked());
                        let span = draft_leave_span_days.get_untracked().max(1);
                        let end = start.add_days(span - 1);
                        let kind = draft_leave_kind.get_untracked();
                        let raw = draft_leave_note.get_untracked();
                        let note = if raw.trim().is_empty() {
                            kind.label().to_owned()
                        } else {
                            raw.trim().to_owned()
                        };
                        let entry = LeaveEntry {
                            id: store.alloc_id(),
                            kind,
                            start_day: start,
                            end_day: end,
                            day_fraction_bps: if draft_leave_half.get_untracked() {
                                5_000
                            } else {
                                10_000
                            },
                            note,
                        };
                        store.leaves.update(|list| list.push(entry));
                        draft_leave_note.set(String::new());
                    },
                )),
        )
        .child(dynamic(move || {
            let leaves = store.leaves.get();
            view()
                .w_full()
                .gap(px(8.0))
                .children(leaves.into_iter().map(move |leave| {
                    let lid = leave.id;
                    let leave_days = leave.day_count();
                    let range_text =
                        format!("{} – {} ({leave_days:.1}d)", leave.start_day, leave.end_day);
                    view()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(theme, BadgeTone::Accent, leave.kind.label()))
                                .child(
                                    text(leave.note)
                                        .text_size(fpx(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(range_text)
                                        .text_size(fpx(12.0))
                                        .tabular_nums()
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Remove",
                            move || {
                                store.leaves.update(|list| list.retain(|l| l.id != lid));
                            },
                        ))
                }))
        }))
}

fn milestone_pace_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Milestone Work-Pace Calculator")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let rem_mins = remaining_task_estimate_minutes(store);
                    format!("Remaining Tasks: {}", format_hm(rem_mins))
                })),
        )
        .child(dynamic(move || {
            let today = store.today.get();
            let schedule = store.work_schedule.get();
            let leaves = store.leaves.get();
            let rem_mins = remaining_task_estimate_minutes(store);
            let countdowns: Vec<_> = store.milestones.with(|list| {
                list.iter()
                    .filter(|m| m.direction() == MilestoneDirection::CountDown)
                    .cloned()
                    .collect()
            });

            if countdowns.is_empty() {
                return view()
                    .p(px(12.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().well)
                    .child(
                        text("Add a Countdown Milestone in World Clock -> Milestones to compute workday pacing.")
                            .text_size(fpx(13.0))
                            .text_color(move || theme.get().palette().ink_55),
                    )
                    .into_element();
            }

            view()
                .w_full()
                .gap(px(10.0))
                .children(countdowns.into_iter().map(move |ms| {
                    let td = ms.target_date();
                    let deadline = NaiveDay::try_new(td.year(), td.month(), td.day()).unwrap_or(today);
                    let pace = milestone_work_pace(today, deadline, rem_mins, &schedule, &leaves);
                    let pace_str = match pace.required_minutes_per_workday {
                        Some(m) => format!("{:.1}h/workday required", m / 60.0),
                        None => "No working days remaining".to_owned(),
                    };

                    view()
                        .w_full()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            view()
                                .gap(px(3.0))
                                .child(
                                    text(ms.title().to_owned())
                                        .text_size(fpx(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!(
                                        "Due {deadline} | {} cal days | {} workdays ({} leave/holiday excluded) | Capacity {}",
                                        pace.calendar_days_remaining,
                                        pace.working_days_remaining,
                                        pace.excluded_leave_days,
                                        format_hm(pace.available_capacity_minutes),
                                    ))
                                    .text_size(fpx(12.0))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_badge(
                            theme,
                            if pace.over_capacity {
                                BadgeTone::Danger
                            } else {
                                BadgeTone::Success
                            },
                            pace_str,
                        ))
                }))
                .into_element()
        }))
}

fn remaining_task_estimate_minutes(store: AppStore) -> u64 {
    store.task_graph.with(|g| {
        g.tasks()
            .filter(|t| t.status != TaskStatus::Completed)
            .map(|t| u64::from(t.estimate_minutes.unwrap_or(30)))
            .sum()
    })
}

// ============================================================================
// Tab 4: Clients, Budgets, Tag Modifiers, Expenses & Invoicing
// ============================================================================

fn clients_and_billing_tab(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let new_client_name = signal(String::new());
    let new_client_email = signal(String::new());
    let new_client_rate = signal(12_500_u32);
    let new_mod_tag = signal(String::new());
    let new_mod_preset = signal(ModifierPreset::Mult150);
    let new_exp_desc = signal(String::new());
    let new_exp_category = signal("Software".to_owned());
    let new_exp_cents = signal(5_000_i64);
    let new_exp_project: Signal<Option<u64>> = signal(Some(10));
    let invoice_ref = signal("INV-2026-001".to_owned());
    let billing_status: Signal<Option<String>> = signal(None);

    view()
        .w_full()
        .gap(px(20.0))
        .child(currency_and_rounding_card(store))
        .child(clients_crud_card(
            store,
            new_client_name,
            new_client_email,
            new_client_rate,
            billing_status,
        ))
        .child(project_budgets_card(store))
        .child(tag_modifiers_card(
            store,
            new_mod_tag,
            new_mod_preset,
            billing_status,
        ))
        .child(expenses_crud_card(
            store,
            new_exp_desc,
            new_exp_category,
            new_exp_cents,
            new_exp_project,
            billing_status,
        ))
        .child(invoicing_and_export_card(
            store,
            invoice_ref,
            billing_status,
        ))
        .child(dynamic(move || {
            billing_status.get().map(|msg| {
                view()
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().accent_soft)
                    .border_1()
                    .border_color(move || theme.get().palette().accent)
                    .child(
                        text(msg)
                            .text_size(fpx(12.5))
                            .text_color(move || theme.get().palette().ink),
                    )
            })
        }))
}

fn currency_and_rounding_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            text("Workspace Currency & Billing Rounding")
                .text_size(fpx(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(14.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text("Currency:")
                                .text_size(fpx(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(ec_dropdown(
                            theme,
                            "Billing Currency",
                            110.0,
                            CurrencyCode::ALL
                                .into_iter()
                                .map(|cur| (cur, SharedString::from(cur.code())))
                                .collect(),
                            move || store.currency.get(),
                            move |cur| store.currency.set(cur),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text("Increment:")
                                .text_size(fpx(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(ec_dropdown(
                            theme,
                            "Rounding Increment",
                            110.0,
                            RoundingIncrement::ALL
                                .into_iter()
                                .map(|inc| (inc, SharedString::from(inc.label())))
                                .collect(),
                            move || store.rounding_rule.get().increment,
                            move |inc| {
                                store.rounding_rule.update(|r| r.increment = inc);
                            },
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            text("Direction:")
                                .text_size(fpx(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .child(ec_dropdown(
                            theme,
                            "Rounding Direction",
                            120.0,
                            RoundingDirection::ALL
                                .into_iter()
                                .map(|dir| (dir, SharedString::from(dir.label())))
                                .collect(),
                            move || store.rounding_rule.get().direction,
                            move |dir| {
                                store.rounding_rule.update(|r| r.direction = dir);
                            },
                        )),
                ),
        )
}

fn clients_crud_card(
    store: AppStore,
    new_name: Signal<String>,
    new_email: Signal<String>,
    new_rate: Signal<u32>,
    billing_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let add_client = move || {
        let raw = new_name.get_untracked();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let client = Client {
            id: store.alloc_id(),
            name: trimmed.to_owned(),
            currency: store.currency.get_untracked(),
            default_rate_cents_per_hour: Some(new_rate.get_untracked()),
            billing_email: new_email.get_untracked().trim().to_owned(),
            billing_address: String::new(),
            rounding_rule: store.rounding_rule.get_untracked(),
            archived: false,
        };
        store.clients.update(|list| list.push(client));
        new_name.set(String::new());
        new_email.set(String::new());
        billing_status.set(Some(format!(
            "Added client '{trimmed}' to encrypted vault."
        )));
    };

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Clients")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    format!("{} clients", store.clients.with(Vec::len))
                })),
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
                    "Client name (e.g. Acme Corp)...",
                    new_name,
                    move |_| add_client(),
                )))
                .child(view().w(px(190.0)).child(ec_input(
                    theme,
                    "Billing email...",
                    new_email,
                    move |_| add_client(),
                )))
                .child(ec_button(theme, ButtonTone::Secondary, "-$10", move || {
                    new_rate.update(|r| *r = r.saturating_sub(1_000));
                }))
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    format!(
                        "{}/h",
                        store.currency.get().format_minor(i64::from(new_rate.get()))
                    )
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+$10", move || {
                    new_rate.update(|r| *r = r.saturating_add(1_000));
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Client",
                    add_client,
                )),
        )
        .child(dynamic(move || {
            let clients = store.clients.get();
            view()
                .w_full()
                .gap(px(8.0))
                .children(clients.into_iter().map(move |client| {
                    let cid = client.id;
                    let rate_text = match client.default_rate_cents_per_hour {
                        Some(r) => format!("{}/h", client.currency.format_minor(i64::from(r))),
                        None => "No default rate".to_owned(),
                    };
                    view()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(client.name)
                                        .text_size(fpx(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(ec_badge(theme, BadgeTone::Neutral, client.currency.code()))
                                .child(ec_badge(theme, BadgeTone::Accent, rate_text))
                                .child((!client.billing_email.is_empty()).then(|| {
                                    text(client.billing_email)
                                        .text_size(fpx(12.0))
                                        .text_color(move || theme.get().palette().ink_55)
                                })),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Remove",
                            move || {
                                store.clients.update(|list| list.retain(|c| c.id != cid));
                            },
                        ))
                }))
        }))
}

fn project_budgets_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            text("Project Budgets & Retainers")
                .text_size(fpx(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(dynamic(move || {
            let today = store.today.get();
            let tz_offset = local_tz_offset_minutes(store.clock_now.get());
            let logs = store.time_logs.get();
            let expenses = store.expenses.get();
            let clients = store.clients.get();
            let modifiers = store.tag_modifiers.get();
            let rounding = store.rounding_rule.get();
            let currency = store.currency.get();
            let cfgs = store.project_billing.get();
            let projects: Vec<(u64, String)> = store
                .task_graph
                .with(|g| g.projects().map(|p| (p.id, p.title.clone())).collect());

            view()
                .w_full()
                .gap(px(12.0))
                .children(projects.into_iter().map(move |(pid, title)| {
                    let cfg = cfgs
                        .iter()
                        .find(|c| c.project_id == pid)
                        .cloned()
                        .unwrap_or(ProjectBillingConfig {
                            project_id: pid,
                            ..ProjectBillingConfig::default()
                        });
                    let client_opt = cfg
                        .client_id
                        .and_then(|cid| clients.iter().find(|c| c.id == cid));
                    let ctx = BillingContext {
                        client: client_opt,
                        project_billings: &cfgs,
                        workspace_default_rate_cents: None,
                        tag_modifiers: &modifiers,
                        rounding_rule: rounding,
                        tz_offset_minutes: tz_offset,
                    };
                    let burn = compute_budget_burn(&cfg, &logs, &expenses, &ctx, today);
                    let bar_tone = if burn.exceeded_100 {
                        BadgeTone::Danger
                    } else if burn.warning_80 {
                        BadgeTone::Accent
                    } else {
                        BadgeTone::Success
                    };
                    let bar_frac = (burn.burn_pct / 100.0).clamp(0.0, 1.0) as f32;
                    let limit_label = match cfg.budget_kind {
                        BudgetKind::Hours | BudgetKind::MonthlyRetainerHours => {
                            format!("{:.1}h / {}h", burn.logged_hours, cfg.budget_limit)
                        }
                        BudgetKind::MonetaryCents | BudgetKind::FixedFeeCents => format!(
                            "{} / {}",
                            currency.format_minor(burn.billed_cents),
                            currency.format_minor(cfg.budget_limit as i64)
                        ),
                    };
                    let eff_rate = burn
                        .effective_hourly_rate_cents
                        .map(|r| format!("Eff. {}/h", currency.format_minor(r as i64)));

                    view()
                        .w_full()
                        .p(px(14.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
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
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            text(title)
                                                .text_size(fpx(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(ec_badge(
                                            theme,
                                            BadgeTone::Neutral,
                                            cfg.budget_kind.label(),
                                        ))
                                        .child(
                                            eff_rate.map(|r| ec_badge(theme, BadgeTone::Accent, r)),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(ec_badge(
                                            theme,
                                            bar_tone,
                                            format!("{limit_label} ({:.0}%)", burn.burn_pct),
                                        ))
                                        .child(burn.warning_80.then(|| {
                                            ec_badge(theme, BadgeTone::Accent, "80% Burn Alert")
                                        }))
                                        .child(burn.exceeded_100.then(|| {
                                            ec_badge(
                                                theme,
                                                BadgeTone::Danger,
                                                "100% Budget Exceeded",
                                            )
                                        })),
                                ),
                        )
                        .child(ec_progress_bar(theme, move || bar_frac, bar_tone))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .children(BudgetKind::ALL.into_iter().map(move |kind| {
                                    let selected = cfg.budget_kind == kind;
                                    ec_pill_tab(
                                        theme,
                                        kind.label(),
                                        move || selected,
                                        move || {
                                            store.project_billing.update(|list| {
                                                if let Some(item) =
                                                    list.iter_mut().find(|p| p.project_id == pid)
                                                {
                                                    item.budget_kind = kind;
                                                } else {
                                                    list.push(ProjectBillingConfig {
                                                        project_id: pid,
                                                        budget_kind: kind,
                                                        ..ProjectBillingConfig::default()
                                                    });
                                                }
                                            });
                                        },
                                    )
                                }))
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Secondary,
                                    "+Limit",
                                    move || {
                                        store.project_billing.update(|list| {
                                            let step = match cfg.budget_kind {
                                                BudgetKind::Hours
                                                | BudgetKind::MonthlyRetainerHours => 5,
                                                BudgetKind::MonetaryCents
                                                | BudgetKind::FixedFeeCents => 50_000,
                                            };
                                            if let Some(item) =
                                                list.iter_mut().find(|p| p.project_id == pid)
                                            {
                                                item.budget_limit =
                                                    item.budget_limit.saturating_add(step);
                                            }
                                        });
                                    },
                                )),
                        )
                }))
        }))
}

fn tag_modifiers_card(
    store: AppStore,
    new_tag: Signal<String>,
    new_preset: Signal<ModifierPreset>,
    billing_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let add_modifier = move || {
        let raw = new_tag.get_untracked();
        let norm = raw.trim().trim_start_matches('#').to_owned();
        if norm.is_empty() {
            return;
        }
        let modifier = new_preset.get_untracked().to_modifier();
        store.tag_modifiers.update(|list| {
            list.push(TagModifierRule {
                tag: norm.clone(),
                modifier,
            });
        });
        new_tag.set(String::new());
        billing_status.set(Some(format!("Added tag billing modifier for #{norm}.")));
    };

    ec_card(theme)
        .w_full()
        .gap(px(12.0))
        .child(
            text("Tag Time & Rate Modifiers")
                .text_size(fpx(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().w(px(180.0)).child(ec_input(
                    theme,
                    "Tag (e.g. weekend)",
                    new_tag,
                    move |_| add_modifier(),
                )))
                .children(ModifierPreset::ALL.into_iter().map(move |preset| {
                    ec_pill_tab(
                        theme,
                        preset.label(),
                        move || new_preset.get() == preset,
                        move || new_preset.set(preset),
                    )
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Modifier",
                    add_modifier,
                )),
        )
        .child(dynamic(move || {
            let mods = store.tag_modifiers.get();
            let cur = store.currency.get();
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .children(mods.into_iter().enumerate().map(move |(idx, rule)| {
                    view()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(ec_badge(theme, BadgeTone::Accent, format!("#{}", rule.tag)))
                        .child(
                            text(format_tag_modifier(rule.modifier, cur))
                                .text_size(fpx(12.0))
                                .tabular_nums()
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Remove",
                            move || {
                                store.tag_modifiers.update(|list| {
                                    if idx < list.len() {
                                        list.remove(idx);
                                    }
                                });
                            },
                        ))
                }))
        }))
}

fn expenses_crud_card(
    store: AppStore,
    new_desc: Signal<String>,
    new_category: Signal<String>,
    new_cents: Signal<i64>,
    new_project: Signal<Option<u64>>,
    billing_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let add_expense = move || {
        let raw = new_desc.get_untracked();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let pid = new_project.get_untracked();
        let cid = store.resolve_project_billable_rate(pid, None).1;
        let exp = ExpenseEntry {
            id: store.alloc_id(),
            project_id: pid,
            client_id: cid,
            day: store.today.get_untracked(),
            category: new_category.get_untracked(),
            description: trimmed.to_owned(),
            amount_cents: new_cents.get_untracked(),
            currency: store.currency.get_untracked(),
            billable: true,
            invoiced_ref: None,
        };
        store.expenses.update(|list| list.push(exp));
        new_desc.set(String::new());
        billing_status.set(Some(format!("Logged expense '{trimmed}'.")));
    };

    ec_card(theme)
        .w_full()
        .gap(px(12.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Project Expenses")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Neutral, move || {
                    let cur = store.currency.get();
                    let sum: i64 = store
                        .expenses
                        .with(|list| list.iter().map(|e| e.amount_cents).sum());
                    format!("Total: {}", cur.format_minor(sum))
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().flex_1().min_w(px(200.0)).child(ec_input(
                    theme,
                    "Expense description (e.g. Cloud Hosting, Travel)...",
                    new_desc,
                    move |_| add_expense(),
                )))
                .children(
                    ["Software", "Travel", "Hardware", "Meals"]
                        .into_iter()
                        .map(move |cat| {
                            ec_pill_tab(
                                theme,
                                cat,
                                move || new_category.with(|c| c == cat),
                                move || new_category.set(cat.to_owned()),
                            )
                        }),
                )
                .child(ec_button(theme, ButtonTone::Secondary, "-$25", move || {
                    new_cents.update(|c| *c = (*c - 2_500).max(500));
                }))
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    store.currency.get().format_minor(new_cents.get())
                }))
                .child(ec_button(theme, ButtonTone::Secondary, "+$25", move || {
                    new_cents.update(|c| *c = c.saturating_add(2_500));
                }))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Add Expense",
                    add_expense,
                )),
        )
        .child(dynamic(move || {
            let exps = store.expenses.get();
            view()
                .w_full()
                .gap(px(8.0))
                .children(exps.into_iter().map(move |exp| {
                    let eid = exp.id;
                    view()
                        .w_full()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(theme, BadgeTone::Neutral, exp.category))
                                .child(
                                    text(exp.description)
                                        .text_size(fpx(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(ec_badge(
                                    theme,
                                    BadgeTone::Success,
                                    exp.currency.format_minor(exp.amount_cents),
                                )),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Remove",
                            move || {
                                store.expenses.update(|list| list.retain(|e| e.id != eid));
                            },
                        ))
                }))
        }))
}

fn invoicing_and_export_card(
    store: AppStore,
    invoice_ref: Signal<String>,
    billing_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let build_html = move || -> String {
        let logs = store.time_logs.get_untracked();
        let exps = store.expenses.get_untracked();
        let graph = store.task_graph.get_untracked();
        let currency = store.currency.get_untracked();
        let clients = store.clients.get_untracked();
        let cfgs = store.project_billing.get_untracked();
        let mods = store.tag_modifiers.get_untracked();
        let rounding = store.rounding_rule.get_untracked();
        let tz_offset = local_tz_offset_minutes(store.clock_now.get_untracked());
        let ctx = BillingContext {
            client: clients.first(),
            project_billings: &cfgs,
            workspace_default_rate_cents: None,
            tag_modifiers: &mods,
            rounding_rule: rounding,
            tz_offset_minutes: tz_offset,
        };
        let inv = invoice_ref.get_untracked();
        let title = if inv.trim().is_empty() {
            "Ecclesia Timesheet".to_owned()
        } else {
            format!("Ecclesia Timesheet & Invoice ({})", inv.trim())
        };
        export_timesheet_html(&title, &logs, &exps, Some(&graph), currency, &ctx)
    };

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    text("Invoicing & Portable Timesheet Export")
                        .text_size(fpx(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink),
                )
                .child(ec_badge(theme, BadgeTone::Accent, move || {
                    let locked_count = store
                        .time_logs
                        .with(|list| list.iter().filter(|e| e.is_locked()).count());
                    format!("{locked_count} invoiced & locked")
                })),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().w(px(200.0)).child(ec_input(
                    theme,
                    "Invoice reference (e.g. INV-2026-001)",
                    invoice_ref,
                    |_| {},
                )))
                .child(ec_button(
                    theme,
                    ButtonTone::Primary,
                    "Lock Unbilled as Invoice",
                    move || {
                        let inv = invoice_ref.get_untracked();
                        let ids: Vec<u64> = store.time_logs.with_untracked(|list| {
                            list.iter()
                                .filter(|e| e.billable && !e.is_locked())
                                .map(|e| e.id)
                                .collect()
                        });
                        let mut result_msg = None;
                        store.time_logs.update(|list| {
                            match lock_entries_for_invoice(list, &ids, &inv) {
                                Ok(count) => {
                                    result_msg = Some(format!(
                                        "Locked {count} unbilled billable entries under {}.",
                                        inv.trim()
                                    ));
                                }
                                Err(err) => {
                                    result_msg = Some(format!("Invoice lock failed: {err}"));
                                }
                            }
                        });
                        billing_status.set(result_msg);
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Copy HTML Timesheet",
                    move || {
                        let html = build_html();
                        let bytes = html.len();
                        drop(set_clipboard(html));
                        billing_status.set(Some(format!(
                            "Copied printable HTML timesheet ({bytes} B) to clipboard."
                        )));
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Save HTML...",
                    move || {
                        let html = build_html();
                        let inv_slug = invoice_ref.get_untracked().trim().to_owned();
                        let fname = if inv_slug.is_empty() {
                            "ecclesia-timesheet.html".to_owned()
                        } else {
                            format!("{inv_slug}.html")
                        };
                        spawn(async move {
                            let dialog = SaveDialog::new()
                                .file_name(fname)
                                .title("Save Printable HTML Timesheet")
                                .filter(FileFilter::new("HTML Document", ["html", "htm"]));
                            match pick_save_path(dialog).await {
                                Ok(Some(path)) => match std::fs::write(&path, html) {
                                    Ok(()) => billing_status.set(Some(format!(
                                        "Saved HTML timesheet to {}.",
                                        path.display()
                                    ))),
                                    Err(err) => billing_status
                                        .set(Some(format!("Failed to write file: {err}"))),
                                },
                                Ok(None) => {}
                                Err(err) => billing_status
                                    .set(Some(format!("Save dialog unavailable: {err}"))),
                            }
                        });
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Copy CSV",
                    move || {
                        let csv = export_entries_csv(&store.time_logs.get_untracked());
                        let bytes = csv.len();
                        drop(set_clipboard(csv));
                        billing_status.set(Some(format!(
                            "Copied CSV timesheet ({bytes} B) to clipboard."
                        )));
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Save CSV...",
                    move || {
                        let csv = export_entries_csv(&store.time_logs.get_untracked());
                        spawn(async move {
                            let dialog = SaveDialog::new()
                                .file_name("ecclesia-timesheet.csv")
                                .title("Save CSV Timesheet")
                                .filter(FileFilter::new("CSV Spreadsheet", ["csv"]));
                            match pick_save_path(dialog).await {
                                Ok(Some(path)) => match std::fs::write(&path, csv) {
                                    Ok(()) => billing_status
                                        .set(Some(format!("Saved CSV to {}.", path.display()))),
                                    Err(err) => billing_status
                                        .set(Some(format!("Failed to write CSV: {err}"))),
                                },
                                Ok(None) => {}
                                Err(err) => billing_status
                                    .set(Some(format!("Save dialog unavailable: {err}"))),
                            }
                        });
                    },
                )),
        )
}

// ============================================================================
// Tab 5: Opt-In Activity Timeline, Rules & Focus Quality Score
// ============================================================================

fn activity_and_quality_tab(store: AppStore) -> impl IntoElement {
    let theme = store.theme;
    let new_block_term = signal(String::new());
    let sample_app = signal("Code.exe".to_owned());
    let sample_title = signal("EcclesiaTimePlanner: work_time.rs".to_owned());
    let sample_mins = signal(30_u32);
    let rule_name = signal(String::new());
    let rule_app = signal(String::new());
    let rule_title = signal(String::new());
    let rule_cat = signal(ActivityCategoryKind::Productive);
    let activity_status: Signal<Option<String>> = signal(None);

    view()
        .w_full()
        .gap(px(20.0))
        .child(focus_quality_card(store))
        .child(activity_privacy_card(
            store,
            new_block_term,
            sample_app,
            sample_title,
            sample_mins,
            activity_status,
        ))
        .child(activity_rules_card(
            store,
            rule_name,
            rule_app,
            rule_title,
            rule_cat,
            activity_status,
        ))
        .child(parallel_timeline_card(store, activity_status))
        .child(dynamic(move || {
            activity_status.get().map(|msg| {
                view()
                    .w_full()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(radius::WELL))
                    .bg(move || theme.get().palette().accent_soft)
                    .border_1()
                    .border_color(move || theme.get().palette().accent)
                    .child(
                        text(msg)
                            .text_size(fpx(12.5))
                            .text_color(move || theme.get().palette().ink),
                    )
            })
        }))
}

fn focus_quality_card(store: AppStore) -> impl IntoElement {
    let theme = store.theme;

    dynamic(move || {
        let logs = store.time_logs.get();
        let crumbs = store.activity_crumbs.get();
        let rules = store.activity_rules.get();
        let policy = store.activity_policy.get();
        let tz_offset = local_tz_offset_minutes(store.clock_now.get());
        let classified = classify_activity_crumbs(&crumbs, &rules, &policy);
        let clustered = cluster_activity_blocks(&classified, 120);
        let metrics = compute_focus_quality(&logs, &clustered, tz_offset);

        ec_card(theme)
            .w_full()
            .gap(px(14.0))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        text("On-Device Focus Quality & Anti-Burnout Score")
                            .text_size(fpx(17.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || theme.get().palette().ink),
                    )
                    .child(ec_badge(
                        theme,
                        if metrics.burnout_warning {
                            BadgeTone::Danger
                        } else {
                            BadgeTone::Success
                        },
                        if metrics.burnout_warning {
                            "Burnout Risk Warning"
                        } else {
                            "Healthy Work Pace"
                        },
                    )),
            )
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(metric_pill_box(
                        theme,
                        "Focus Quality",
                        format!("{} / 100", metrics.score_0_100),
                        BadgeTone::Accent,
                    ))
                    .child(metric_pill_box(
                        theme,
                        "Deep-Work Ratio",
                        format!("{:.0}%", metrics.deep_work_ratio * 100.0),
                        BadgeTone::Success,
                    ))
                    .child(metric_pill_box(
                        theme,
                        "Avg Session",
                        format!("{:.0}m", metrics.avg_session_minutes),
                        BadgeTone::Neutral,
                    ))
                    .child(metric_pill_box(
                        theme,
                        "Context Switches",
                        format!("{:.1} / hr", metrics.switches_per_hour),
                        BadgeTone::Neutral,
                    )),
            )
            .child(ec_progress_bar(
                theme,
                move || f32::from(metrics.score_0_100) / 100.0,
                if metrics.burnout_warning {
                    BadgeTone::Danger
                } else {
                    BadgeTone::Accent
                },
            ))
    })
}

fn metric_pill_box(
    theme: Signal<ThemeId>,
    label: &'static str,
    value: String,
    tone: BadgeTone,
) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(150.0))
        .p(px(12.0))
        .rounded(px(radius::WELL))
        .bg(move || theme.get().palette().well)
        .border_1()
        .border_color(move || theme.get().palette().line)
        .gap(px(4.0))
        .child(
            text(label)
                .text_size(fpx(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || theme.get().palette().ink_55),
        )
        .child(
            text(value)
                .text_size(fpx(20.0))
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

fn activity_privacy_card(
    store: AppStore,
    new_block_term: Signal<String>,
    sample_app: Signal<String>,
    sample_title: Signal<String>,
    sample_mins: Signal<u32>,
    activity_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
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
                            text("Opt-In Local Activity Watcher")
                                .text_size(fpx(17.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(
                            text("Strictly OFF by default. Zero telemetry; encrypted crumbs stay exclusively inside vault.ecbin.")
                                .text_size(fpx(12.5))
                                .text_color(move || theme.get().palette().ink_55),
                        ),
                )
                .child(dynamic(move || {
                    let enabled = store.activity_policy.with(|p| p.enabled);
                    ec_badge(
                        theme,
                        if enabled {
                            BadgeTone::Success
                        } else {
                            BadgeTone::Neutral
                        },
                        if enabled {
                            "Watcher ON | 100% Local Encrypted"
                        } else {
                            "Watcher OFF | Privacy First"
                        },
                    )
                })),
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
                    move || {
                        if store.activity_policy.with(|p| p.enabled) {
                            "Disable Activity Watcher"
                        } else {
                            "Enable Activity Watcher"
                        }
                    },
                    move || {
                        store.activity_policy.update(|p| p.enabled = !p.enabled);
                        let on = store.activity_policy.with_untracked(|p| p.enabled);
                        activity_status.set(Some(if on {
                            "Local Activity Watcher enabled (encrypted on-device only).".to_owned()
                        } else {
                            "Local Activity Watcher disabled.".to_owned()
                        }));
                    },
                ))
                .child(ec_pill_tab(
                    theme,
                    "Redact Titles",
                    move || store.activity_policy.with(|p| p.redact_window_titles),
                    move || {
                        store
                            .activity_policy
                            .update(|p| p.redact_window_titles = !p.redact_window_titles);
                    },
                ))
                .children([(14_u16, "14d Retention"), (30, "30d Retention"), (90, "90d Retention")].into_iter().map(
                    move |(days, label)| {
                        ec_pill_tab(
                            theme,
                            label,
                            move || store.activity_policy.with(|p| p.retention_days == days),
                            move || {
                                store.activity_policy.update(|p| p.retention_days = days);
                            },
                        )
                    },
                ))
                .child(ec_button(
                    theme,
                    ButtonTone::Secondary,
                    "Prune Expired",
                    move || {
                        let now_ms = now_instant().utc_ms();
                        let policy = store.activity_policy.get_untracked();
                        let mut removed = 0;
                        store.activity_crumbs.update(|crumbs| {
                            removed = prune_expired_crumbs(crumbs, now_ms, &policy);
                        });
                        activity_status.set(Some(format!(
                            "Pruned {removed} expired or blocked activity crumbs."
                        )));
                    },
                )),
        )
        .child(
            // Excluded-apps blocklist display + add term
            view()
                .w_full()
                .gap(px(8.0))
                .child(dynamic(move || {
                    let terms = store.activity_policy.with(|p| p.blocklist_terms.clone());
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            text("Excluded Apps / Privacy Blocklist:")
                                .text_size(fpx(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme.get().palette().ink_55),
                        )
                        .children(terms.into_iter().map(move |term| {
                            ec_badge(theme, BadgeTone::Danger, term)
                        }))
                }))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(view().w(px(220.0)).child(ec_input(
                            theme,
                            "Exclude app/term (e.g. bank)...",
                            new_block_term,
                            |_| {},
                        )))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Add Exclusion",
                            move || {
                                let raw = new_block_term.get_untracked();
                                let trimmed = raw.trim().to_ascii_lowercase();
                                if trimmed.is_empty() {
                                    return;
                                }
                                store.activity_policy.update(|p| {
                                    if !p.blocklist_terms.iter().any(|t| t.eq_ignore_ascii_case(&trimmed)) {
                                        p.blocklist_terms.push(trimmed.clone());
                                    }
                                });
                                new_block_term.set(String::new());
                                activity_status.set(Some(format!(
                                    "Added '{trimmed}' to privacy blocklist."
                                )));
                            },
                        )),
                ),
        )
        .child(dynamic(move || {
            if !store.activity_policy.with(|p| p.enabled) {
                return view().into_element();
            }
            view()
                .w_full()
                .pt(px(12.0))
                .border_t_1()
                .border_color(move || theme.get().palette().line)
                .gap(px(8.0))
                .child(
                    text("Capture Local Activity Observation")
                        .text_size(fpx(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme.get().palette().ink_70),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(view().w(px(150.0)).child(ec_input(
                            theme,
                            "App name...",
                            sample_app,
                            |_| {},
                        )))
                        .child(view().flex_1().min_w(px(190.0)).child(ec_input(
                            theme,
                            "Window title...",
                            sample_title,
                            |_| {},
                        )))
                        .child(ec_button(
                            theme,
                            ButtonTone::Primary,
                            "Record Activity Sample",
                            move || {
                                let now = now_instant();
                                store.clock_now.set(now);
                                let policy = store.activity_policy.get_untracked();
                                let app = sample_app.get_untracked().trim().to_owned();
                                let title = sample_title.get_untracked().trim().to_owned();
                                if app.is_empty() {
                                    return;
                                }
                                if policy.is_blocked(&app, &title) {
                                    activity_status.set(Some(
                                        "Blocked by privacy exclusion list (0 bytes recorded).".to_owned(),
                                    ));
                                    return;
                                }
                                let mins = sample_mins.get_untracked().max(5);
                                let end_ms = now.utc_ms();
                                let start_ms = end_ms.saturating_sub(i64::from(mins) * MILLIS_PER_MINUTE);
                                store.activity_crumbs.update(|crumbs| {
                                    crumbs.push(ActivityCrumb {
                                        start_utc_ms: start_ms,
                                        end_utc_ms: end_ms,
                                        app_name: app.clone(),
                                        window_title: title,
                                        is_afk: false,
                                    });
                                    prune_expired_crumbs(crumbs, end_ms, &policy);
                                });
                                activity_status.set(Some(format!(
                                    "Captured {mins}m encrypted local activity sample for {app}."
                                )));
                            },
                        ))
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Sample Active OS Window",
                            move || {
                                let now = now_instant();
                                store.clock_now.set(now);
                                let policy = store.activity_policy.get_untracked();
                                match foreground_window_sample() {
                                    Some(sample) => {
                                        if is_excluded_window(&sample, &policy.blocklist_terms)
                                            || policy.is_blocked(&sample.app_name, &sample.window_title)
                                        {
                                            activity_status.set(Some(
                                                "Active OS window matched privacy blocklist and was skipped.".to_owned(),
                                            ));
                                        } else {
                                            let end_ms = now.utc_ms();
                                            let start_ms = end_ms.saturating_sub(5 * MILLIS_PER_MINUTE);
                                            store.activity_crumbs.update(|crumbs| {
                                                crumbs.push(ActivityCrumb {
                                                    start_utc_ms: start_ms,
                                                    end_utc_ms: end_ms,
                                                    app_name: sample.app_name.clone(),
                                                    window_title: sample.window_title.clone(),
                                                    is_afk: false,
                                                });
                                            });
                                            activity_status.set(Some(format!(
                                                "Sampled OS foreground window: {}",
                                                sample.app_name
                                            )));
                                        }
                                    }
                                    None => {
                                        activity_status.set(Some(
                                            "No foreground OS window available on this platform/session.".to_owned(),
                                        ));
                                    }
                                }
                            },
                        )),
                )
                .into_element()
        }))
}

fn activity_rules_card(
    store: AppStore,
    rule_name: Signal<String>,
    rule_app: Signal<String>,
    rule_title: Signal<String>,
    rule_cat: Signal<ActivityCategoryKind>,
    activity_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    let add_rule = move || {
        let name_raw = rule_name.get_untracked();
        let app_raw = rule_app.get_untracked();
        let title_raw = rule_title.get_untracked();
        let app_pat = (!app_raw.trim().is_empty()).then(|| app_raw.trim().to_owned());
        let title_pat = (!title_raw.trim().is_empty()).then(|| title_raw.trim().to_owned());
        if app_pat.is_none() && title_pat.is_none() {
            return;
        }
        let name = if name_raw.trim().is_empty() {
            app_pat
                .clone()
                .or_else(|| title_pat.clone())
                .unwrap_or_else(|| "Custom Rule".to_owned())
        } else {
            name_raw.trim().to_owned()
        };
        let rule = ActivityRule {
            id: store.alloc_id(),
            name: name.clone(),
            app_contains: app_pat,
            title_contains: title_pat,
            category: rule_cat.get_untracked(),
            project_id: Some(10),
            tags: vec!["auto".to_owned()],
            priority: 25,
        };
        store.activity_rules.update(|list| list.push(rule));
        rule_name.set(String::new());
        rule_app.set(String::new());
        rule_title.set(String::new());
        activity_status.set(Some(format!("Added local categorization rule '{name}'.")));
    };

    ec_card(theme)
        .w_full()
        .gap(px(12.0))
        .child(
            text("Local Deterministic Categorization Rules")
                .text_size(fpx(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(view().w(px(160.0)).child(ec_input(
                    theme,
                    "Rule name...",
                    rule_name,
                    move |_| add_rule(),
                )))
                .child(view().w(px(150.0)).child(ec_input(
                    theme,
                    "App contains...",
                    rule_app,
                    move |_| add_rule(),
                )))
                .child(view().w(px(160.0)).child(ec_input(
                    theme,
                    "Title contains...",
                    rule_title,
                    move |_| add_rule(),
                )))
                .children(ActivityCategoryKind::ALL.into_iter().map(move |cat| {
                    ec_pill_tab(
                        theme,
                        cat.label(),
                        move || rule_cat.get() == cat,
                        move || rule_cat.set(cat),
                    )
                }))
                .child(ec_button(theme, ButtonTone::Primary, "Add Rule", add_rule)),
        )
        .child(dynamic(move || {
            let rules = store.activity_rules.get();
            view()
                .w_full()
                .gap(px(8.0))
                .children(rules.into_iter().map(move |rule| {
                    let rid = rule.id;
                    let tone = match rule.category {
                        ActivityCategoryKind::Productive => BadgeTone::Success,
                        ActivityCategoryKind::Neutral => BadgeTone::Neutral,
                        ActivityCategoryKind::Distracting => BadgeTone::Danger,
                    };
                    let match_desc = format!(
                        "app: {} | title: {}",
                        rule.app_contains.as_deref().unwrap_or("*"),
                        rule.title_contains.as_deref().unwrap_or("*"),
                    );
                    view()
                        .w_full()
                        .px(px(12.0))
                        .py(px(9.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.0))
                                .child(ec_badge(theme, tone, rule.category.label()))
                                .child(
                                    text(rule.name)
                                        .text_size(fpx(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(match_desc)
                                        .text_size(fpx(12.0))
                                        .text_color(move || theme.get().palette().ink_55),
                                ),
                        )
                        .child(ec_button(
                            theme,
                            ButtonTone::Secondary,
                            "Remove",
                            move || {
                                store
                                    .activity_rules
                                    .update(|list| list.retain(|r| r.id != rid));
                            },
                        ))
                }))
        }))
}

fn parallel_timeline_card(
    store: AppStore,
    activity_status: Signal<Option<String>>,
) -> impl IntoElement {
    let theme = store.theme;

    ec_card(theme)
        .w_full()
        .gap(px(14.0))
        .child(
            text("Parallel Timeline: Planned vs. Logged vs. Activity Crumbs")
                .text_size(fpx(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(move || theme.get().palette().ink),
        )
        .child(dynamic(move || {
            let today = store.today.get();
            let tz_offset = local_tz_offset_minutes(store.clock_now.get());
            let use_24h = store.use_24h_clock.get();
            let blocks = store.time_blocks.get();
            let today_logs: Vec<TimeLogEntry> = store.time_logs.with(|logs| {
                logs.iter()
                    .filter(|e| local_day_for_ms(e.start_utc_ms, tz_offset) == today)
                    .cloned()
                    .collect()
            });
            let crumbs = store.activity_crumbs.get();
            let rules = store.activity_rules.get();
            let policy = store.activity_policy.get();
            let classified = classify_activity_crumbs(&crumbs, &rules, &policy);
            let clustered = cluster_activity_blocks(&classified, 120);

            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(14.0))
                .child(
                    // Track 1: Planned Time Blocks
                    view()
                        .flex_1()
                        .min_w(px(240.0))
                        .p(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(8.0))
                        .child(
                            text("1. Planned (Time Blocks)")
                                .text_size(fpx(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .children(blocks.into_iter().map(move |blk| {
                            let start_str = format_minute_clock(blk.start_minute, use_24h);
                            let end_str = format_minute_clock(blk.end_minute, use_24h);
                            let title = blk.title.clone();
                            let dur_mins = blk.end_minute.saturating_sub(blk.start_minute);
                            view()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(radius::CONTROL))
                                .bg(move || theme.get().palette().card)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .gap(px(6.0))
                                .child(
                                    text(title.clone())
                                        .text_size(fpx(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            text(format!("{start_str} – {end_str}"))
                                                .text_size(fpx(11.5))
                                                .tabular_nums()
                                                .text_color(move || theme.get().palette().ink_55),
                                        )
                                        .child(ec_button(
                                            theme,
                                            ButtonTone::Secondary,
                                            "Log Block",
                                            move || {
                                                let day_base_utc = today
                                                    .to_epoch_days()
                                                    .saturating_mul(86_400_000)
                                                    .saturating_sub(i64::from(tz_offset) * MILLIS_PER_MINUTE);
                                                let start_utc = day_base_utc
                                                    + i64::from(blk.start_minute) * MILLIS_PER_MINUTE;
                                                let end_utc = start_utc
                                                    + i64::from(dur_mins.max(5)) * MILLIS_PER_MINUTE;
                                                let entry = TimeLogEntry {
                                                    id: store.alloc_id(),
                                                    task_id: blk.task_id,
                                                    project_id: Some(10),
                                                    tags: vec!["planned".to_owned()],
                                                    start_utc_ms: start_utc,
                                                    end_utc_ms: end_utc,
                                                    billable_cents_per_hour: None,
                                                    source: TimeLogSource::CalendarImport,
                                                    notes: title.clone(),
                                                    billable: false,
                                                    ..TimeLogEntry::default()
                                                };
                                                store.time_logs.update(|list| list.push(entry));
                                                activity_status.set(Some(format!(
                                                    "Converted planned block '{title}' into a time entry."
                                                )));
                                            },
                                        )),
                                )
                        })),
                )
                .child(
                    // Track 2: Logged Time Entries
                    view()
                        .flex_1()
                        .min_w(px(240.0))
                        .p(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(8.0))
                        .child(
                            text("2. Logged (Today)")
                                .text_size(fpx(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .children(today_logs.into_iter().map(move |entry| {
                            let s = instant_to_local(entry.start_instant());
                            let e = instant_to_local(entry.end_instant());
                            let dur_str = format_hm(entry.rounded_minutes());
                            let src_label = entry.source.label();
                            let label = if entry.notes.is_empty() {
                                project_name_for(store, entry.project_id)
                            } else {
                                entry.notes
                            };
                            view()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(radius::CONTROL))
                                .bg(move || theme.get().palette().card)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .gap(px(4.0))
                                .child(
                                    text(label)
                                        .text_size(fpx(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(move || theme.get().palette().ink),
                                )
                                .child(
                                    text(format!(
                                        "{} – {} ({dur_str}) | {src_label}",
                                        format_clock_hm(s.hour, s.minute, use_24h),
                                        format_clock_hm(e.hour, e.minute, use_24h),
                                    ))
                                    .text_size(fpx(11.5))
                                    .tabular_nums()
                                    .text_color(move || theme.get().palette().ink_55),
                                )
                        })),
                )
                .child(
                    // Track 3: Activity Crumbs -> 1-click Convert to Time Entry
                    view()
                        .flex_1()
                        .min_w(px(260.0))
                        .p(px(12.0))
                        .rounded(px(radius::WELL))
                        .bg(move || theme.get().palette().well)
                        .border_1()
                        .border_color(move || theme.get().palette().line)
                        .gap(px(8.0))
                        .child(
                            text("3. Local Activity Crumbs")
                                .text_size(fpx(13.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme.get().palette().ink),
                        )
                        .child(clustered.is_empty().then(|| {
                            text("Enable Activity Watcher above to capture local activity clusters.")
                                .text_size(fpx(12.0))
                                .text_color(move || theme.get().palette().ink_55)
                        }))
                        .children(clustered.into_iter().map(move |block| {
                            let tone = match block.category {
                                ActivityCategoryKind::Productive => BadgeTone::Success,
                                ActivityCategoryKind::Neutral => BadgeTone::Neutral,
                                ActivityCategoryKind::Distracting => BadgeTone::Danger,
                            };
                            let dur = format_hm(block.duration_secs().saturating_add(30) / 60);
                            let block_clone = block.clone();
                            view()
                                .w_full()
                                .p(px(10.0))
                                .rounded(px(radius::CONTROL))
                                .bg(move || theme.get().palette().card)
                                .border_1()
                                .border_color(move || theme.get().palette().line)
                                .gap(px(6.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            text(block.primary_app)
                                                .text_size(fpx(12.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(move || theme.get().palette().ink),
                                        )
                                        .child(ec_badge(theme, tone, format!("{} | {dur}", block.category.label()))),
                                )
                                .child(
                                    text(block.title)
                                        .text_size(fpx(11.5))
                                        .text_color(move || theme.get().palette().ink_55),
                                )
                                .child(ec_button(
                                    theme,
                                    ButtonTone::Primary,
                                    "Convert to Time Entry",
                                    move || {
                                        let id = store.alloc_id();
                                        let mut entry = block_clone.to_time_log_entry(id);
                                        let (bill, cid, rate) =
                                            store.resolve_project_billable_rate(entry.project_id, None);
                                        entry.billable = bill;
                                        entry.client_id = cid;
                                        entry.billable_cents_per_hour = rate;
                                        store.time_logs.update(|list| list.push(entry));
                                        activity_status.set(Some(
                                            "Converted local activity cluster to Time Log entry.".to_owned(),
                                        ));
                                    },
                                ))
                        })),
                )
        }))
}

fn project_name_for(store: AppStore, project_id: Option<u64>) -> String {
    match project_id {
        Some(pid) => store.task_graph.with(|g| {
            g.project(pid)
                .map_or_else(|| format!("Project #{pid}"), |p| p.title.clone())
        }),
        None => "Unassigned".to_owned(),
    }
}
