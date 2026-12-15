//! Central reactive application store (`AppStore`) wiring every Ecclesia domain
//! crate into the Pure Rust NSH v0.7.2 interface.

use std::time::Duration;

use ecclesia_audio::{BrainwaveBand, NoiseKind, SoundscapePreset};
use ecclesia_clocks::{
    FocusPreset, FocusSessionLog, FocusTimer, GardenSpecies,
    alarm::{AlarmSpec, DismissalMission, MathDifficulty, TimeOfDay, WeekdaySet},
    milestone::{CalendarDate, DayCountMode, Milestone},
    multi_timer::{MultiTimerBoard, TimerColor, TimerPresetLibrary},
    routine::{AdvanceMode, CueKind, RoutineChain, RoutineRunner, RoutineStep},
    stopwatch::Stopwatch,
};
use ecclesia_crypto::{RecoveryMnemonic, VaultKeyring, WordCount};
use ecclesia_sync::BackendKind;
use ecclesia_temporal::{
    AbsoluteInstant, CivilDate, convert_instant, instant_to_local, system_timezone_id,
};
use ecclesia_time_core::{
    ActiveWorkShift, ActivityCategoryKind, ActivityCrumb, ActivityPrivacyPolicy, ActivityRule,
    Area, BudgetKind, ChecklistItem, Client, CurrencyCode, DayBucket, EnergyLevel, ExpenseEntry,
    Habit, HabitKind, HabitSchedule, HabitTracker, LeaveAllowance, LeaveEntry, LeaveKind, NaiveDay,
    Priority, Project, ProjectBillingConfig, ProjectMode, RichTask, RoundingRule, TagModifier,
    TagModifierRule, TaskGraph, TaskStatus, TimeBlock, TimeLogEntry, TimeLogSource, WorkFavorite,
    WorkSchedule, resolve_effective_rate_cents,
};
use ecclesia_time_platform::{
    AppIconId, NotificationPrivacy, load_saved_app_icon, local_app_data_dir,
};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::persistence::{
    DEFAULT_IDLE_THRESHOLD_MINUTES, WorkspaceSnapshot, clear_workspace_snapshot,
    is_ephemeral_test_process, load_workspace_snapshot, save_workspace_snapshot,
};
use crate::ui::{
    DEFAULT_FONT_PX, DEFAULT_SIDEBAR_ICON_SIZE_PX, DEFAULT_UI_SCALE_PCT, MAX_FONT_PX,
    MAX_SIDEBAR_ICON_SIZE_PX, MAX_UI_SCALE_PCT, MIN_FONT_PX, MIN_SIDEBAR_ICON_SIZE_PX,
    MIN_UI_SCALE_PCT, TickmarkShape, set_current_font_px, set_current_tickmark_shape,
    theme::ThemeId,
};

/// Top-level workspace navigation sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum NavSection {
    /// v2 Command Center: Dark Hero Live Shift Tracker, Weekly Goal Arc, Week-at-a-Glance Gantt & KPIs.
    #[default]
    Overview,
    /// Today's Morning/Afternoon/Evening slate + 24h Visual Day Timeline + NLP Quick-Add.
    Today,
    /// Full GTD Tasks workspace (Available, Eisenhower 2x2, Kanban, Perspectives, Weekly Review).
    Tasks,
    /// Dedicated Work-Time & Shift Tracker (Clock In/Out, Timesheet Grid, Overtime, Billing, Activity).
    WorkTime,
    /// Deep Focus studio: Pomodoro/Flowtime dial, Focus Garden, Ambient Soundscape Mixer.
    Focus,
    /// Multi-Timer Grid & Chained Routines / HIIT.
    Timers,
    /// Alarms, 6 Wake-Up Dismissal Missions, Sleep Cycle Advisor & Nag Cascade.
    Alarms,
    /// Event Reminders with exact scheduled date/time and live "Time left to <event>" countdowns.
    Reminders,
    /// Centisecond Precision Stopwatch & Lap Analytics.
    Stopwatch,
    /// Offline IANA World Clock, 24h Overlap Scrubber, Desk Clock & Milestones.
    WorldClock,
    /// Streakpaper-grade Habits & Fixed-Period Challenges.
    Habits,
    /// Local Time Analytics & CSV/JSON/Markdown Reports.
    Analytics,
    /// Zero-Knowledge Vault, ECSP v1 Multi-Backend Sync & Network/Crypto Inspector.
    VaultSync,
}

impl NavSection {
    /// Planner workspaces displayed in the primary sidebar group.
    #[must_use]
    pub(crate) const fn planner_sections() -> [Self; 7] {
        [
            Self::Overview,
            Self::Today,
            Self::Tasks,
            Self::WorkTime,
            Self::Focus,
            Self::Habits,
            Self::Analytics,
        ]
    }

    /// Direct Clock & Time workspaces displayed in the secondary sidebar group
    /// (matching Windows Clock's first-class sidebar access: Timers, Alarm, Reminders, Stopwatch, World Clock).
    #[must_use]
    pub(crate) const fn clock_sections() -> [Self; 5] {
        [
            Self::Timers,
            Self::Alarms,
            Self::Reminders,
            Self::Stopwatch,
            Self::WorldClock,
        ]
    }

    /// All navigation sections in Command Palette traversal order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 13] {
        [
            Self::Overview,
            Self::Today,
            Self::Tasks,
            Self::WorkTime,
            Self::Focus,
            Self::Timers,
            Self::Alarms,
            Self::Reminders,
            Self::Stopwatch,
            Self::WorldClock,
            Self::Habits,
            Self::Analytics,
            Self::VaultSync,
        ]
    }

    /// Display label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Today => "Today",
            Self::Tasks => "Tasks",
            Self::WorkTime => "Work Time",
            Self::Focus => "Focus",
            Self::Timers => "Timers",
            Self::Alarms => "Alarm",
            Self::Reminders => "Reminders",
            Self::Stopwatch => "Stopwatch",
            Self::WorldClock => "World Clock",
            Self::Habits => "Habits",
            Self::Analytics => "Analytics",
            Self::VaultSync => "Vault & Sync",
        }
    }
}

/// Configured encrypted sync target shown in the Vault & Sync workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncTargetCard {
    /// Backend type.
    pub(crate) kind: BackendKind,
    /// Human-friendly label.
    pub(crate) title: String,
    /// Detail line describing security/protocol mode.
    pub(crate) subtitle: String,
    /// Whether this target is attached for simultaneous multi-backend sync.
    pub(crate) attached: bool,
    /// Number of encrypted sync cycles completed in this session.
    pub(crate) synced_cycles: u32,
}

/// Pinned World Clock city entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorldCityPin {
    /// Display city name.
    pub(crate) city: String,
    /// IANA timezone identifier.
    pub(crate) tz_id: String,
}

/// Global live alert displayed at the top of the shell when an alarm fires or a timer finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ActiveClockAlert {
    /// An enabled wall-clock alarm reached its scheduled local minute.
    Alarm {
        alarm_id: u64,
        label: String,
        hour: u8,
        minute: u8,
    },
    /// A countdown timer on the Multi-Timer board finished and is ringing.
    Timer { timer_id: u64, label: String },
    /// A scheduled event reminder reached its alert trigger time.
    Reminder {
        reminder_id: u64,
        event_name: String,
    },
}

/// Scheduled event reminder persisted inside the encrypted local vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EventReminder {
    /// Unique identifier.
    pub(crate) id: u64,
    /// Human-readable name of the event (e.g. `"Board Architecture Review"`).
    pub(crate) event_name: String,
    /// Optional notes, agenda, or location.
    #[serde(default)]
    pub(crate) notes: String,
    /// Exact UTC epoch milliseconds when the event takes place.
    pub(crate) scheduled_utc_ms: i64,
    /// Optional pre-event alert lead time in minutes (`0` = alert at event time).
    #[serde(default)]
    pub(crate) lead_alert_minutes: u16,
    /// Category label (`General`, `Meeting`, `Deadline`, `Travel`, `Personal`).
    #[serde(default)]
    pub(crate) category: String,
    /// Whether the user has acknowledged / completed this reminder.
    #[serde(default)]
    pub(crate) acknowledged: bool,
    /// Optional snooze override timestamp in UTC milliseconds.
    #[serde(default)]
    pub(crate) snoozed_until_utc_ms: Option<i64>,
    /// UTC epoch milliseconds when the reminder was recorded (for countdown progress bar).
    #[serde(default)]
    pub(crate) created_utc_ms: i64,
}

impl EventReminder {
    /// Returns the UTC millisecond timestamp at which the alert should trigger.
    #[must_use]
    pub(crate) fn effective_alert_utc_ms(&self) -> i64 {
        if let Some(snooze_ms) = self.snoozed_until_utc_ms {
            return snooze_ms;
        }
        let lead_ms = i64::from(self.lead_alert_minutes).saturating_mul(60_000);
        self.scheduled_utc_ms.saturating_sub(lead_ms)
    }
}

/// Trigger anchor mode for a Rung tactile intermediate countdown step cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum RungStepAnchor {
    /// Fires `minutes` after the countdown begins.
    AfterStart,
    /// Fires `minutes` remaining before the countdown ends.
    BeforeEnd,
}

impl RungStepAnchor {
    /// Uppercase badge label matching the Rung rotary dial step cards.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::AfterStart => "AFTER START",
            Self::BeforeEnd => "BEFORE END",
        }
    }
}

/// Visual dial style for the Rung Focus Chronometer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum FocusDialVariant {
    /// Signature Rung 60-tick illuminated ring with raised tactile center cap.
    #[default]
    TickRing,
    /// Swiss horological variant with a live vermilion sweep second hand & counterweight.
    SweepHand,
}

impl FocusDialVariant {
    /// Human-readable toggle label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::TickRing => "60-Tick Ring",
            Self::SweepHand => "Sweep Second Hand",
        }
    }
}

/// Curved-arc connector trail style shown on the 3D Rung Focus & Timer dial
/// from `0` to the moving red tracker dot and on to the target red endstop button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum DialTrailStyle {
    /// Option 1 (Default): Solid glowing vermilion trail + dashed runway to ringed endstop.
    #[default]
    SolidTrail,
    /// Option 2: Tapered comet-fade trail + hairline guide to radial pinned endstop.
    CometGlow,
    /// Option 3: Recessed 3D track groove filling smoothly behind a raised tracker knob.
    SculptedChannel,
}

impl DialTrailStyle {
    /// Human-readable label for Settings -> Schedule & Clocks.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::SolidTrail => "Solid Trail + Dashed Runway",
            Self::CometGlow => "Comet Glow + Pin Endstop",
            Self::SculptedChannel => "Sculpted Track Channel",
        }
    }
}

/// Intermediate step cue placed on the Rung 60-tick Focus rotary dial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RungStepCue {
    /// Unique cue identifier.
    pub(crate) id: u64,
    /// Offset in minutes (`1..=59`).
    pub(crate) minutes: u16,
    /// Whether `minutes` is measured after start or before end.
    pub(crate) anchor: RungStepAnchor,
}

/// Active OS idle-time recovery prompt raised when a running work shift or focus timer
/// crosses the configured idle threshold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingIdleRecovery {
    /// UTC milliseconds when OS inactivity began.
    pub(crate) idle_start_utc_ms: i64,
    /// UTC milliseconds when the recovery prompt was captured.
    pub(crate) detected_at_utc_ms: i64,
    /// Whole idle minutes detected.
    pub(crate) idle_minutes: u32,
    /// Label of the running timer (`"Work Shift"` or `"Focus Session"`).
    pub(crate) target_label: String,
    /// `true` if recovering an [`ActiveWorkShift`], `false` for a running [`FocusTimer`].
    pub(crate) is_work_shift: bool,
}

/// Reactive state container shared across all screens of Ecclesia Time Planner.
#[derive(Clone, Copy)]
pub(crate) struct AppStore {
    /// Active runtime theme (8 editorial/horological palettes).
    pub(crate) theme: Signal<ThemeId>,
    /// Overall application UI scale percentage (`80..=140`, default `100%`).
    pub(crate) ui_scale_pct: Signal<u16>,
    /// Separate base app font size in logical points (`11..=22`, default `14 pt`).
    pub(crate) font_size_px: Signal<u16>,
    /// Sidebar & chrome navigation icon size in logical points (`14..=36`, default `24 px`, matching EcclesiaPDF).
    pub(crate) sidebar_icon_size_px: Signal<u16>,
    /// App-wide checkmark/checkbox container shape (`RoundedBox` or `Circular`).
    pub(crate) tickmark_shape: Signal<TickmarkShape>,
    /// Monotonic trigger incremented whenever any surface asks to open the Settings window.
    pub(crate) settings_open_tick: Signal<u64>,
    /// Selected desktop/mobile app icon preset (12 bundled horological & Tango icons, device-local).
    pub(crate) app_icon: Signal<AppIconId>,
    /// Honest platform status message returned after applying an app icon change.
    pub(crate) app_icon_status: Signal<Option<String>>,
    /// Active sidebar section.
    pub(crate) section: Signal<NavSection>,
    /// Whether the `Ctrl/Cmd+K` Command Palette & Time Math overlay is open.
    pub(crate) command_open: Signal<bool>,
    /// Current query inside the Command Palette.
    pub(crate) command_query: Signal<String>,
    /// Current wall-clock instant (tracks `Clock::manual()` cleanly in tests).
    pub(crate) clock_now: Signal<AbsoluteInstant>,
    /// Reference civil date for Today views (`2026-11-28`).
    pub(crate) today: Signal<NaiveDay>,
    /// NLP Quick-Add draft text on the Today view.
    pub(crate) quick_add_text: Signal<String>,
    /// Unified GTD task graph.
    pub(crate) task_graph: Signal<TaskGraph>,
    /// Today's 24-hour visual timeline blocks.
    pub(crate) time_blocks: Signal<Vec<TimeBlock>>,
    /// Daily work capacity budget in minutes.
    pub(crate) daily_capacity_min: Signal<u32>,
    /// Live drift-free Focus / Pomodoro / Flowtime timer.
    pub(crate) focus_timer: Signal<FocusTimer>,
    /// Pre-session intention draft.
    pub(crate) focus_intention: Signal<String>,
    /// Completed focus session logs (for Focus Garden & Analytics).
    pub(crate) focus_logs: Signal<Vec<FocusSessionLog>>,
    /// Selected ambient focus soundscape preset & active audio state.
    pub(crate) soundscape_preset: Signal<SoundscapePreset>,
    /// Whether ambient focus audio mixer is active.
    pub(crate) soundscape_playing: Signal<bool>,
    /// Active procedural noise channel kind.
    pub(crate) active_noise: Signal<NoiseKind>,
    /// Active binaural band.
    pub(crate) active_band: Signal<BrainwaveBand>,
    /// Multi-Timer concurrent countdown board.
    pub(crate) multi_timers: Signal<MultiTimerBoard>,
    /// Active chained Routine / HIIT runner.
    pub(crate) routine_runner: Signal<RoutineRunner>,
    /// Precision stopwatch with laps.
    pub(crate) stopwatch: Signal<Stopwatch>,
    /// Pinned World Clock cities.
    pub(crate) world_cities: Signal<Vec<WorldCityPin>>,
    /// Selected UTC hour (`0..=23`) on the World Time Buddy overlap scrubber.
    pub(crate) scrubber_hour_utc: Signal<u8>,
    /// Configured alarms.
    pub(crate) alarms: Signal<Vec<AlarmSpec>>,
    /// Scheduled event reminders with live countdowns (`Time left to <eventname>`).
    pub(crate) reminders: Signal<Vec<EventReminder>>,
    /// Milestones ("Days Until" / "Days Since").
    pub(crate) milestones: Signal<Vec<Milestone>>,
    /// Streakpaper-grade Habit Tracker.
    pub(crate) habits: Signal<HabitTracker>,
    /// Local time tracking log entries for Analytics.
    pub(crate) time_logs: Signal<Vec<TimeLogEntry>>,
    /// Notification lock-screen privacy level.
    pub(crate) notification_privacy: Signal<NotificationPrivacy>,
    /// Whether clock displays use 24-hour (`14:30`) rather than 12-hour (`2:30 PM`) format.
    pub(crate) use_24h_clock: Signal<bool>,
    /// Whether calendars and habit grids begin the week on Monday (`true`) or Sunday (`false`).
    pub(crate) week_starts_monday: Signal<bool>,
    /// Strict Offline Mode (`AGENTS.md` D9): prevents initializing any outbound network stacks.
    pub(crate) strict_offline_mode: Signal<bool>,
    /// Inactivity auto-lock timeout in minutes (`None` disables automatic vault locking).
    pub(crate) auto_lock_minutes: Signal<Option<u16>>,
    /// Whether synthesized focus/timer chimes are enabled.
    pub(crate) chimes_enabled: Signal<bool>,
    /// Reduced motion accessibility preference (`DESIGN.md` §4).
    pub(crate) reduced_motion: Signal<bool>,
    /// Whether Vault Lock (manual & inactivity lock curtain) is enabled (`false` by default).
    pub(crate) vault_lock_enabled: Signal<bool>,
    /// Whether the zero-knowledge vault screen lock curtain is engaged.
    pub(crate) vault_locked: Signal<bool>,
    /// Vault identity fingerprint hex (derived from real BIP-39 + HKDF-SHA256).
    pub(crate) vault_id_short: Signal<String>,
    /// Generated or active recovery phrase preview (hidden behind reveal toggle).
    pub(crate) recovery_phrase_preview: Signal<String>,
    /// Configured BYOS encrypted sync backends.
    pub(crate) sync_targets: Signal<Vec<SyncTargetCard>>,
    /// Zero-plaintext Network & Crypto Inspector audit lines.
    pub(crate) sync_audit_lines: Signal<Vec<String>>,
    /// Timestamp (`utc_ms`) of the most recent user interaction for auto-lock enforcement.
    pub(crate) last_activity_ms: Signal<i64>,
    /// Active global ringing alert banner (finished timer or triggered alarm).
    pub(crate) active_alert: Signal<Option<ActiveClockAlert>>,
    /// Per-weekday work schedule, overtime thresholds, carry-over, and auto-break deduction rule.
    pub(crate) work_schedule: Signal<WorkSchedule>,
    /// Currently running work shift (Punch In / Pause Break / Resume / Clock Out).
    pub(crate) active_shift: Signal<Option<ActiveWorkShift>>,
    /// Concurrent parallel work-time items running alongside `active_shift` (either synced to
    /// the main shift's start timestamp or running their own independent counter).
    pub(crate) parallel_shifts: Signal<Vec<ActiveWorkShift>>,
    /// Pinned 1-click work-shift favorites.
    pub(crate) work_favorites: Signal<Vec<WorkFavorite>>,
    /// Planned or recorded PTO, sick, personal, comp-time, and public holiday entries.
    pub(crate) leaves: Signal<Vec<LeaveEntry>>,
    /// Annual PTO allowance & carry-over configuration.
    pub(crate) leave_allowance: Signal<LeaveAllowance>,
    /// Local encrypted billable clients list.
    pub(crate) clients: Signal<Vec<Client>>,
    /// Project billing rates, client links, and budgets/retainers.
    pub(crate) project_billing: Signal<Vec<ProjectBillingConfig>>,
    /// Tag rate/flat/duration modifier rules (`1.5x`, `+$50`, `-30m`).
    pub(crate) tag_modifiers: Signal<Vec<TagModifierRule>>,
    /// Non-time project/client expenses.
    pub(crate) expenses: Signal<Vec<ExpenseEntry>>,
    /// Workspace billing duration rounding rule.
    pub(crate) rounding_rule: Signal<RoundingRule>,
    /// Workspace display and billing currency.
    pub(crate) currency: Signal<CurrencyCode>,
    /// Opt-in local passive activity privacy policy (strictly OFF by default).
    pub(crate) activity_policy: Signal<ActivityPrivacyPolicy>,
    /// Deterministic local app/window categorization rules.
    pub(crate) activity_rules: Signal<Vec<ActivityRule>>,
    /// Local encrypted passive activity crumbs (pruned per `activity_policy.retention_days`).
    pub(crate) activity_crumbs: Signal<Vec<ActivityCrumb>>,
    /// Idle recovery prompt threshold in minutes (`5` by default).
    pub(crate) idle_threshold_minutes: Signal<u16>,
    /// Pending OS idle-time recovery banner state.
    pub(crate) pending_idle_recovery: Signal<Option<PendingIdleRecovery>>,
    /// Sequential intermediate step cues shown on the Rung 60-tick rotary Focus dial.
    pub(crate) rung_steps: Signal<Vec<RungStepCue>>,
    /// Active Rung Focus dial style (`TickRing` vs. `SweepHand` with live sweep second hand).
    pub(crate) focus_dial_variant: Signal<FocusDialVariant>,
    /// Curved-arc connector trail style (`SolidTrail` default, `CometGlow`, `SculptedChannel`).
    pub(crate) dial_trail_style: Signal<DialTrailStyle>,
    /// Whether stylish Braun/Swiss Hour & Minute hands are overlaid on the 3D Rung dial.
    pub(crate) show_hour_minute_hands: Signal<bool>,
    /// Number of fractional microsecond digits shown on live counters (`0..=6`, default `2`).
    pub(crate) microsecond_digits: Signal<u8>,
    /// Whether the left navigation sidebars are expanded (`true`) or collapsed to the left (`false`).
    pub(crate) sidebar_open: Signal<bool>,
    /// Live sub-millisecond microsecond sample (`0..=999_999`) for the Focus timer readout & sweep hand.
    pub(crate) focus_subsec_micros: Signal<u32>,
    /// Monotonic counter for allocating fresh task/block/timer IDs.
    pub(crate) next_id: Signal<u64>,
}

/// Reads the current engine clock as an [`AbsoluteInstant`] (obeys `Clock::manual()`).
#[must_use]
pub(crate) fn now_instant() -> AbsoluteInstant {
    AbsoluteInstant::from_utc_ms(nsh_core::time::unix_ms() as i64)
}

/// Derives the local calendar day (`NaiveDay`) from `instant` using the host OS timezone.
#[must_use]
pub(crate) fn local_today(instant: AbsoluteInstant) -> NaiveDay {
    let local = instant_to_local(instant);
    NaiveDay::try_new(local.year, local.month, local.day)
        .unwrap_or_else(|_| NaiveDay::try_new(2026, 11, 28).expect("2026-11-28 is valid"))
}

/// Returns the host OS local UTC offset in signed minutes at `instant`.
#[must_use]
pub(crate) fn local_tz_offset_minutes(instant: AbsoluteInstant) -> i32 {
    let tz_id = system_timezone_id();
    convert_instant(instant, &tz_id)
        .map(|reading| reading.utc_offset_seconds / 60)
        .unwrap_or(0)
}

/// Converts a [`NaiveDay`] to an [`ecclesia_temporal::CivilDate`].
#[must_use]
pub(crate) fn to_civil_date(day: NaiveDay) -> CivilDate {
    CivilDate::try_new(day.year, day.month, day.day)
        .unwrap_or_else(|_| CivilDate::try_new(2026, 11, 28).expect("2026-11-28 is valid"))
}

impl AppStore {
    /// Creates a new reactive [`AppStore`] populated with realistic, immediately
    /// interactive data across every feature surface.
    #[must_use]
    pub(crate) fn create() -> Self {
        let saved_prefs = PersistedPrefs::load();
        let initial_theme = saved_prefs
            .theme
            .unwrap_or_else(|| if dark() { ThemeId::Ink } else { ThemeId::Paper });
        let initial_scale = saved_prefs
            .ui_scale_pct
            .clamp(MIN_UI_SCALE_PCT, MAX_UI_SCALE_PCT);
        let initial_font = saved_prefs.font_size_px.clamp(MIN_FONT_PX, MAX_FONT_PX);
        set_current_font_px(initial_font);

        let now = now_instant();
        let today = local_today(now);

        let saved_workspace = load_workspace_snapshot();

        // Reuse persisted BIP-39 vault identity if present, otherwise generate a fresh 24-word one.
        let recovery_phrase = saved_workspace
            .as_ref()
            .map(|s| s.recovery_phrase.clone())
            .filter(|p| RecoveryMnemonic::parse(p).is_ok())
            .unwrap_or_else(|| {
                RecoveryMnemonic::generate(WordCount::Words24)
                    .map(|m| m.phrase().to_owned())
                    .unwrap_or_else(|_| {
                        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                            .to_owned()
                    })
            });
        let vault_id_short = RecoveryMnemonic::parse(&recovery_phrase)
            .and_then(|m| VaultKeyring::from_mnemonic(&m, None))
            .map(|kr| {
                let full = kr.vault_id().to_hex();
                format!("{}…{}", &full[..8], &full[full.len() - 6..])
            })
            .unwrap_or_else(|_| "00000000…000000".to_owned());

        let (
            task_graph,
            time_blocks,
            world_cities,
            alarms,
            reminders,
            milestones,
            habits,
            focus_logs,
            time_logs,
            attached_override,
            next_id,
            work_schedule,
            active_shift,
            parallel_shifts,
            work_favorites,
            leaves,
            leave_allowance,
            clients,
            project_billing,
            tag_modifiers,
            expenses,
            rounding_rule,
            currency,
            activity_policy,
            activity_rules,
            activity_crumbs,
            idle_threshold_minutes,
        ) = match saved_workspace {
            Some(snap) => (
                snap.task_graph,
                snap.time_blocks,
                snap.world_cities,
                snap.alarms,
                snap.reminders,
                snap.milestones,
                snap.habits,
                snap.focus_logs,
                snap.time_logs,
                Some(snap.attached_backends),
                snap.next_id.max(100),
                snap.work_schedule,
                snap.active_shift,
                snap.parallel_shifts,
                snap.work_favorites,
                snap.leaves,
                snap.leave_allowance,
                snap.clients,
                snap.project_billing,
                snap.tag_modifiers,
                snap.expenses,
                snap.rounding_rule,
                snap.currency,
                snap.activity_policy,
                snap.activity_rules,
                snap.activity_crumbs,
                snap.idle_threshold_minutes.clamp(1, 120),
            ),
            None => (
                build_initial_task_graph(today),
                build_initial_time_blocks(),
                default_world_cities(),
                build_initial_alarms(),
                build_initial_reminders(now),
                build_initial_milestones(),
                build_initial_habits(today),
                build_initial_focus_logs(now),
                build_initial_time_logs(now),
                None,
                100,
                WorkSchedule::default(),
                None,
                Vec::new(),
                build_initial_work_favorites(),
                build_initial_leaves(today),
                LeaveAllowance {
                    year: today.year,
                    annual_pto_days: 20.0,
                    carry_over_pto_days: 2.0,
                },
                build_initial_clients(),
                build_initial_project_billing(),
                build_initial_tag_modifiers(),
                build_initial_expenses(today),
                RoundingRule::default(),
                CurrencyCode::Usd,
                ActivityPrivacyPolicy::default(),
                build_initial_activity_rules(),
                Vec::new(),
                DEFAULT_IDLE_THRESHOLD_MINUTES,
            ),
        };

        let mut sync_targets = default_sync_targets();
        if let Some(attached) = attached_override {
            for target in &mut sync_targets {
                target.attached = attached.contains(&target.kind);
            }
        }

        set_current_tickmark_shape(saved_prefs.tickmark_shape);
        Self {
            theme: signal(initial_theme),
            ui_scale_pct: signal(initial_scale),
            font_size_px: signal(initial_font),
            sidebar_icon_size_px: signal(
                saved_prefs
                    .sidebar_icon_size_px
                    .clamp(MIN_SIDEBAR_ICON_SIZE_PX, MAX_SIDEBAR_ICON_SIZE_PX),
            ),
            tickmark_shape: signal(saved_prefs.tickmark_shape),
            settings_open_tick: signal(0),
            app_icon: signal(load_saved_app_icon()),
            app_icon_status: signal(None),
            section: signal(NavSection::Overview),
            command_open: signal(false),
            command_query: signal(String::new()),
            clock_now: signal(now),
            today: signal(today),
            quick_add_text: signal(String::new()),
            task_graph: signal(task_graph),
            time_blocks: signal(time_blocks),
            daily_capacity_min: signal(saved_prefs.daily_capacity_min.clamp(120, 720)),
            focus_timer: signal(FocusTimer::new(FocusPreset::Pomodoro)),
            focus_intention: signal(
                "Ship zero-knowledge encrypted sync & horological UI".to_owned(),
            ),
            focus_logs: signal(focus_logs),
            soundscape_preset: signal(SoundscapePreset::deep_focus()),
            soundscape_playing: signal(false),
            active_noise: signal(NoiseKind::Pink),
            active_band: signal(BrainwaveBand::Alpha),
            multi_timers: signal(build_initial_multi_timers()),
            routine_runner: signal(build_initial_routine()),
            stopwatch: signal(Stopwatch::new()),
            world_cities: signal(world_cities),
            scrubber_hour_utc: signal(14),
            alarms: signal(alarms),
            reminders: signal(reminders),
            milestones: signal(milestones),
            habits: signal(habits),
            time_logs: signal(time_logs),
            notification_privacy: signal(saved_prefs.notification_privacy),
            use_24h_clock: signal(saved_prefs.use_24h_clock),
            week_starts_monday: signal(saved_prefs.week_starts_monday),
            strict_offline_mode: signal(saved_prefs.strict_offline_mode),
            auto_lock_minutes: signal(saved_prefs.auto_lock_minutes),
            chimes_enabled: signal(saved_prefs.chimes_enabled),
            reduced_motion: signal(saved_prefs.reduced_motion),
            vault_lock_enabled: signal(saved_prefs.vault_lock_enabled),
            vault_locked: signal(false),
            vault_id_short: signal(vault_id_short),
            recovery_phrase_preview: signal(recovery_phrase),
            sync_targets: signal(sync_targets),
            sync_audit_lines: signal(vec![
                "ECSP v1 | Zero-Knowledge Mode Active | 0 plaintext bytes on disk".to_owned(),
                "PUT fast/a94f…c102.clock | 4,096 B (PADMÉ) | Ed25519 verified".to_owned(),
                "PUT packs/7e/3b81…d920.pack | 4,096 B (PADMÉ) | AAD bound".to_owned(),
            ]),
            last_activity_ms: signal(now.utc_ms()),
            active_alert: signal(None),
            work_schedule: signal(work_schedule),
            active_shift: signal(active_shift),
            parallel_shifts: signal(parallel_shifts),
            work_favorites: signal(work_favorites),
            leaves: signal(leaves),
            leave_allowance: signal(leave_allowance),
            clients: signal(clients),
            project_billing: signal(project_billing),
            tag_modifiers: signal(tag_modifiers),
            expenses: signal(expenses),
            rounding_rule: signal(rounding_rule),
            currency: signal(currency),
            activity_policy: signal(activity_policy),
            activity_rules: signal(activity_rules),
            activity_crumbs: signal(activity_crumbs),
            idle_threshold_minutes: signal(idle_threshold_minutes),
            pending_idle_recovery: signal(None),
            rung_steps: signal(vec![
                RungStepCue {
                    id: 1,
                    minutes: 5,
                    anchor: RungStepAnchor::AfterStart,
                },
                RungStepCue {
                    id: 2,
                    minutes: 2,
                    anchor: RungStepAnchor::BeforeEnd,
                },
            ]),
            focus_dial_variant: signal(saved_prefs.focus_dial_variant),
            dial_trail_style: signal(saved_prefs.dial_trail_style),
            show_hour_minute_hands: signal(saved_prefs.show_hour_minute_hands),
            microsecond_digits: signal(saved_prefs.microsecond_digits.min(6)),
            sidebar_open: signal(saved_prefs.sidebar_open),
            focus_subsec_micros: signal(0),
            next_id: signal(next_id),
        }
    }

    /// Resolves `(billable, resolved_client_id, hourly_rate_cents)` for a project/client
    /// combination using the W3 rate cascade (`ProjectBillingConfig -> Client -> None`).
    #[must_use]
    pub(crate) fn resolve_project_billable_rate(
        &self,
        project_id: Option<u64>,
        client_id: Option<u64>,
    ) -> (bool, Option<u64>, Option<u32>) {
        let proj_cfg = project_id.and_then(|pid| {
            self.project_billing
                .with_untracked(|list| list.iter().find(|cfg| cfg.project_id == pid).cloned())
        });
        let resolved_client_id = client_id.or_else(|| proj_cfg.as_ref().and_then(|p| p.client_id));
        let client = resolved_client_id.and_then(|cid| {
            self.clients
                .with_untracked(|list| list.iter().find(|c| c.id == cid).cloned())
        });
        let probe = TimeLogEntry {
            project_id,
            client_id: resolved_client_id,
            ..TimeLogEntry::default()
        };
        let rate =
            resolve_effective_rate_cents(&probe, None, proj_cfg.as_ref(), client.as_ref(), None);
        let default_billable = proj_cfg
            .as_ref()
            .map_or(rate.is_some(), |cfg| cfg.default_billable);
        (default_billable, resolved_client_id, rate)
    }

    /// Adds a concurrent parallel task/item to the currently running work shift.
    ///
    /// When `sync_with_main_start` is `true` and a main shift is active, the new item inherits
    /// the main shift's exact `started_utc_ms`; otherwise it starts its own independent counter
    /// at `now`.
    pub(crate) fn add_parallel_shift(
        &self,
        label: String,
        project_id: Option<u64>,
        client_id: Option<u64>,
        billable: bool,
        rate_cents: Option<u32>,
        sync_with_main_start: bool,
    ) {
        let now = now_instant();
        self.clock_now.set(now);
        let start_ms = if sync_with_main_start {
            self.active_shift
                .with_untracked(|s| s.as_ref().map(|m| m.started_utc_ms))
                .unwrap_or_else(|| now.utc_ms())
        } else {
            now.utc_ms()
        };
        let mut item = ActiveWorkShift::punch_in(start_ms, None, project_id, client_id);
        item.billable = billable;
        item.billable_cents_per_hour = rate_cents;
        item.notes = label;
        self.parallel_shifts.update(|list| list.push(item));
    }

    /// Clocks out a single parallel shift at `idx`, logging its completed [`TimeLogEntry`].
    pub(crate) fn clock_out_parallel_shift(&self, idx: usize) -> bool {
        let now = now_instant();
        self.clock_now.set(now);
        let mut removed = None;
        self.parallel_shifts.update(|list| {
            if idx < list.len() {
                removed = Some(list.remove(idx));
            }
        });
        let Some(shift) = removed else {
            return false;
        };
        let entry_id = self.alloc_id();
        let rule = self.work_schedule.with_untracked(|s| s.break_deduction);
        if let Ok(entry) = shift.clock_out(now.utc_ms(), entry_id, Some(&rule)) {
            self.time_logs.update(|logs| logs.push(entry));
        }
        true
    }

    /// Clocks out the main active shift AND every running parallel shift into `time_logs`.
    pub(crate) fn clock_out_all_shifts(&self) -> usize {
        let now = now_instant();
        self.clock_now.set(now);
        let rule = self.work_schedule.with_untracked(|s| s.break_deduction);
        let mut logged = 0_usize;
        if let Some(main) = self.active_shift.get_untracked() {
            let entry_id = self.alloc_id();
            if let Ok(entry) = main.clock_out(now.utc_ms(), entry_id, Some(&rule)) {
                self.time_logs.update(|logs| logs.push(entry));
                logged += 1;
            }
            self.active_shift.set(None);
        }
        let parallels = self.parallel_shifts.get_untracked();
        if !parallels.is_empty() {
            self.parallel_shifts.set(Vec::new());
            for shift in parallels {
                let entry_id = self.alloc_id();
                if let Ok(entry) = shift.clock_out(now.utc_ms(), entry_id, Some(&rule)) {
                    self.time_logs.update(|logs| logs.push(entry));
                    logged += 1;
                }
            }
        }
        logged
    }

    /// Formats `total_micros` (`0..=999_999`) according to the user's `microsecond_digits` setting
    /// (`0..=6`; returns empty string when set to `0`).
    #[must_use]
    pub(crate) fn format_subsec_suffix(&self, total_micros: u32) -> String {
        let digits = usize::from(self.microsecond_digits.get().min(6));
        if digits == 0 {
            return String::new();
        }
        let full = format!("{:06}", total_micros.min(999_999));
        format!(".{}", &full[..digits])
    }

    /// Formats the configurable microsecond suffix (`.000000`, or empty when `0` digits) for an active shift.
    #[must_use]
    pub(crate) fn shift_micros_suffix(&self, shift: &ActiveWorkShift, now_ms: i64) -> String {
        if shift.is_paused() {
            return self.format_subsec_suffix(0);
        }
        let gross_ms = now_ms.saturating_sub(shift.started_utc_ms).max(0);
        let subsec_ms = u32::try_from(gross_ms % 1_000).unwrap_or(0);
        let fine_us = self.focus_subsec_micros.get() % 1_000;
        let micros = subsec_ms.saturating_mul(1_000).saturating_add(fine_us);
        self.format_subsec_suffix(micros)
    }

    /// Marks recent user interaction so inactivity auto-lock timers reset cleanly.
    pub(crate) fn touch_activity(&self) {
        self.last_activity_ms.set(now_instant().utc_ms());
    }

    /// Encrypts and persists all workspace data atomically to `vault.ecbin`.
    pub(crate) fn save_workspace(&self) {
        let attached_backends = self.sync_targets.with_untracked(|targets| {
            targets
                .iter()
                .filter(|t| t.attached)
                .map(|t| t.kind)
                .collect()
        });
        let snapshot = WorkspaceSnapshot {
            schema_version: 2,
            recovery_phrase: self.recovery_phrase_preview.get_untracked(),
            task_graph: self.task_graph.get_untracked(),
            time_blocks: self.time_blocks.get_untracked(),
            world_cities: self.world_cities.get_untracked(),
            alarms: self.alarms.get_untracked(),
            reminders: self.reminders.get_untracked(),
            milestones: self.milestones.get_untracked(),
            habits: self.habits.get_untracked(),
            focus_logs: self.focus_logs.get_untracked(),
            time_logs: self.time_logs.get_untracked(),
            attached_backends,
            next_id: self.next_id.get_untracked(),
            work_schedule: self.work_schedule.get_untracked(),
            active_shift: self.active_shift.get_untracked(),
            parallel_shifts: self.parallel_shifts.get_untracked(),
            work_favorites: self.work_favorites.get_untracked(),
            leaves: self.leaves.get_untracked(),
            leave_allowance: self.leave_allowance.get_untracked(),
            clients: self.clients.get_untracked(),
            project_billing: self.project_billing.get_untracked(),
            tag_modifiers: self.tag_modifiers.get_untracked(),
            expenses: self.expenses.get_untracked(),
            rounding_rule: self.rounding_rule.get_untracked(),
            currency: self.currency.get_untracked(),
            activity_policy: self.activity_policy.get_untracked(),
            activity_rules: self.activity_rules.get_untracked(),
            activity_crumbs: self.activity_crumbs.get_untracked(),
            idle_threshold_minutes: self.idle_threshold_minutes.get_untracked(),
        };
        save_workspace_snapshot(&snapshot);
    }

    /// Clears persisted vault snapshot and restores fresh sample workspace data for today.
    pub(crate) fn reset_workspace_to_demo(&self) {
        clear_workspace_snapshot();
        let now = now_instant();
        let today = local_today(now);
        self.today.set(today);
        self.task_graph.set(build_initial_task_graph(today));
        self.time_blocks.set(build_initial_time_blocks());
        self.world_cities.set(default_world_cities());
        self.alarms.set(build_initial_alarms());
        self.reminders.set(build_initial_reminders(now));
        self.milestones.set(build_initial_milestones());
        self.habits.set(build_initial_habits(today));
        self.focus_logs.set(build_initial_focus_logs(now));
        self.time_logs.set(build_initial_time_logs(now));
        self.multi_timers.set(build_initial_multi_timers());
        self.routine_runner.set(build_initial_routine());
        self.stopwatch.set(Stopwatch::new());
        self.sync_targets.set(default_sync_targets());
        self.work_schedule.set(WorkSchedule::default());
        self.active_shift.set(None);
        self.parallel_shifts.set(Vec::new());
        self.work_favorites.set(build_initial_work_favorites());
        self.leaves.set(build_initial_leaves(today));
        self.leave_allowance.set(LeaveAllowance {
            year: today.year,
            annual_pto_days: 20.0,
            carry_over_pto_days: 2.0,
        });
        self.clients.set(build_initial_clients());
        self.project_billing.set(build_initial_project_billing());
        self.tag_modifiers.set(build_initial_tag_modifiers());
        self.expenses.set(build_initial_expenses(today));
        self.rounding_rule.set(RoundingRule::default());
        self.currency.set(CurrencyCode::Usd);
        self.activity_policy.set(ActivityPrivacyPolicy::default());
        self.activity_rules.set(build_initial_activity_rules());
        self.activity_crumbs.set(Vec::new());
        self.idle_threshold_minutes
            .set(DEFAULT_IDLE_THRESHOLD_MINUTES);
        self.pending_idle_recovery.set(None);
        self.next_id.set(100);
        self.save_workspace();
    }

    /// Requests opening (or focusing) the dedicated EcclesiaPDF-style Settings window.
    pub(crate) fn open_settings(&self) {
        self.settings_open_tick
            .update(|tick| *tick = tick.saturating_add(1));
    }

    /// Saves non-sensitive UI & schedule preferences immediately to local `settings.json`.
    pub(crate) fn persist_settings(&self) {
        let prefs = PersistedPrefs {
            theme: Some(self.theme.get_untracked()),
            ui_scale_pct: self.ui_scale_pct.get_untracked(),
            font_size_px: self.font_size_px.get_untracked(),
            sidebar_icon_size_px: self.sidebar_icon_size_px.get_untracked(),
            tickmark_shape: self.tickmark_shape.get_untracked(),
            daily_capacity_min: self.daily_capacity_min.get_untracked(),
            use_24h_clock: self.use_24h_clock.get_untracked(),
            week_starts_monday: self.week_starts_monday.get_untracked(),
            notification_privacy: self.notification_privacy.get_untracked(),
            strict_offline_mode: self.strict_offline_mode.get_untracked(),
            vault_lock_enabled: self.vault_lock_enabled.get_untracked(),
            auto_lock_minutes: self.auto_lock_minutes.get_untracked(),
            chimes_enabled: self.chimes_enabled.get_untracked(),
            reduced_motion: self.reduced_motion.get_untracked(),
            focus_dial_variant: self.focus_dial_variant.get_untracked(),
            dial_trail_style: self.dial_trail_style.get_untracked(),
            show_hour_minute_hands: self.show_hour_minute_hands.get_untracked(),
            microsecond_digits: self.microsecond_digits.get_untracked().min(6),
            sidebar_open: self.sidebar_open.get_untracked(),
        };
        prefs.save();
    }

    /// Allocates the next monotonic entity ID.
    pub(crate) fn alloc_id(&self) -> u64 {
        let mut allocated = 0_u64;
        self.next_id.update(|id| {
            allocated = *id;
            *id = id.saturating_add(1);
        });
        allocated
    }
}

/// Non-sensitive device-local preferences persisted immediately to `settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct PersistedPrefs {
    theme: Option<ThemeId>,
    ui_scale_pct: u16,
    font_size_px: u16,
    sidebar_icon_size_px: u16,
    tickmark_shape: TickmarkShape,
    daily_capacity_min: u32,
    use_24h_clock: bool,
    week_starts_monday: bool,
    notification_privacy: NotificationPrivacy,
    strict_offline_mode: bool,
    vault_lock_enabled: bool,
    auto_lock_minutes: Option<u16>,
    chimes_enabled: bool,
    reduced_motion: bool,
    focus_dial_variant: FocusDialVariant,
    dial_trail_style: DialTrailStyle,
    show_hour_minute_hands: bool,
    microsecond_digits: u8,
    sidebar_open: bool,
}

impl Default for PersistedPrefs {
    fn default() -> Self {
        Self {
            theme: None,
            ui_scale_pct: DEFAULT_UI_SCALE_PCT,
            font_size_px: DEFAULT_FONT_PX,
            sidebar_icon_size_px: DEFAULT_SIDEBAR_ICON_SIZE_PX,
            tickmark_shape: TickmarkShape::default(),
            daily_capacity_min: 360,
            use_24h_clock: true,
            week_starts_monday: true,
            notification_privacy: NotificationPrivacy::RedactedWhenLocked,
            strict_offline_mode: false,
            vault_lock_enabled: false,
            auto_lock_minutes: None,
            chimes_enabled: true,
            reduced_motion: false,
            focus_dial_variant: FocusDialVariant::default(),
            dial_trail_style: DialTrailStyle::default(),
            show_hour_minute_hands: false,
            microsecond_digits: 2,
            sidebar_open: true,
        }
    }
}

impl PersistedPrefs {
    fn path() -> Option<std::path::PathBuf> {
        if is_ephemeral_test_process() {
            return None;
        }
        local_app_data_dir().map(|dir| dir.join("settings.json"))
    }

    fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Self>(&raw).ok())
            .unwrap_or_default()
    }

    fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

fn default_world_cities() -> Vec<WorldCityPin> {
    vec![
        WorldCityPin {
            city: "New York".to_owned(),
            tz_id: "America/New_York".to_owned(),
        },
        WorldCityPin {
            city: "London".to_owned(),
            tz_id: "Europe/London".to_owned(),
        },
        WorldCityPin {
            city: "Lagos".to_owned(),
            tz_id: "Africa/Lagos".to_owned(),
        },
        WorldCityPin {
            city: "Tokyo".to_owned(),
            tz_id: "Asia/Tokyo".to_owned(),
        },
    ]
}

fn default_sync_targets() -> Vec<SyncTargetCard> {
    vec![
        SyncTargetCard {
            kind: BackendKind::OneDrive,
            title: "Microsoft OneDrive".to_owned(),
            subtitle: "MS Graph approot | /delta | 320 KiB chunks | ECSP v1".to_owned(),
            attached: true,
            synced_cycles: 1,
        },
        SyncTargetCard {
            kind: BackendKind::GoogleDrive,
            title: "Google Drive".to_owned(),
            subtitle: "Hidden appDataFolder | 256 KiB resumable | 410 recovery".to_owned(),
            attached: false,
            synced_cycles: 0,
        },
        SyncTargetCard {
            kind: BackendKind::GitHubPublic,
            title: "GitHub (Public Hardened)".to_owned(),
            subtitle: "Blinded paths | PADMÉ >=4 KiB | Quantized commits | Orphan squash"
                .to_owned(),
            attached: true,
            synced_cycles: 1,
        },
        SyncTargetCard {
            kind: BackendKind::GitHubPrivate,
            title: "GitHub (Private Repo)".to_owned(),
            subtitle: "Single-repo Fine-Grained PAT | Atomic Git Data API commits".to_owned(),
            attached: false,
            synced_cycles: 0,
        },
        SyncTargetCard {
            kind: BackendKind::GitLabPrivate,
            title: "GitLab (Cloud & Self-Hosted)".to_owned(),
            subtitle: "Single-call multi-action Commits API | Public/Private hardened".to_owned(),
            attached: false,
            synced_cycles: 0,
        },
        SyncTargetCard {
            kind: BackendKind::LanP2p,
            title: "Local Wi-Fi LAN P2P".to_owned(),
            subtitle: "XChaCha20-Poly1305 PSK | <100 ms live timer & alarm sync".to_owned(),
            attached: true,
            synced_cycles: 4,
        },
    ]
}

fn build_initial_task_graph(today: NaiveDay) -> TaskGraph {
    let mut graph = TaskGraph::new();
    let _ = graph.add_area(Area {
        id: 1,
        name: "Engineering".to_owned(),
        color_hex: "#3B5BDB".to_owned(),
        sort_order: 0,
    });
    let _ = graph.add_area(Area {
        id: 2,
        name: "Personal".to_owned(),
        color_hex: "#0F7A5A".to_owned(),
        sort_order: 1,
    });

    let mut p1 = Project::new(10, "Ecclesia Time Planner", ProjectMode::Parallel);
    p1.area_id = Some(1);
    p1.color_hex = "#3B5BDB".to_owned();
    p1.review_interval_days = 7;
    p1.last_reviewed_date = Some(today.to_tuple());
    let _ = graph.add_project(p1);

    let mut p2 = Project::new(20, "Zero-Knowledge Security", ProjectMode::Sequential);
    p2.area_id = Some(1);
    p2.color_hex = "#0F7A5A".to_owned();
    p2.review_interval_days = 7;
    let _ = graph.add_project(p2);

    let mut p3 = Project::new(30, "Daily Rhythms", ProjectMode::SingleActions);
    p3.area_id = Some(2);
    p3.color_hex = "#B3903F".to_owned();
    let _ = graph.add_project(p3);

    let mut t1 = RichTask::new(1, "Design horological clock dial & 6-theme tokens");
    t1.project_id = Some(10);
    t1.priority = Priority::P1;
    t1.energy = EnergyLevel::High;
    t1.estimate_minutes = Some(75);
    t1.do_date = Some(today.to_tuple());
    t1.bucket = DayBucket::Morning;
    t1.tags = vec!["design".to_owned(), "ui".to_owned()];
    t1.status = TaskStatus::Completed;
    let _ = graph.add_task(t1);

    let mut t2 = RichTask::new(2, "Verify zero-knowledge BIP-39 & HKDF key vectors");
    t2.project_id = Some(20);
    t2.priority = Priority::P1;
    t2.energy = EnergyLevel::High;
    t2.estimate_minutes = Some(60);
    t2.do_date = Some(today.to_tuple());
    t2.hard_deadline = Some(today.to_tuple());
    t2.bucket = DayBucket::Morning;
    t2.tags = vec!["security".to_owned(), "crypto".to_owned()];
    t2.status = TaskStatus::Active;
    t2.checklist = vec![
        ChecklistItem {
            id: 201,
            title: "Validate 24-word BIP-39 mnemonic checksum".to_owned(),
            completed: true,
        },
        ChecklistItem {
            id: 202,
            title: "Verify HKDF-SHA256 vault & sync subkey separation".to_owned(),
            completed: false,
        },
        ChecklistItem {
            id: 203,
            title: "Confirm zero plaintext bytes in vault.ecbin".to_owned(),
            completed: false,
        },
    ];
    let _ = graph.add_task(t2);

    let mut t3 = RichTask::new(3, "Review RFC 5545 DST spring-forward edge cases");
    t3.project_id = Some(10);
    t3.priority = Priority::P2;
    t3.energy = EnergyLevel::Medium;
    t3.estimate_minutes = Some(45);
    t3.do_date = Some(today.to_tuple());
    t3.bucket = DayBucket::Afternoon;
    t3.tags = vec!["temporal".to_owned()];
    t3.status = TaskStatus::Active;
    t3.checklist = vec![
        ChecklistItem {
            id: 301,
            title: "Verify America/New_York spring gap transition".to_owned(),
            completed: true,
        },
        ChecklistItem {
            id: 302,
            title: "Check Europe/London fall fold & Lord Howe 30m shift".to_owned(),
            completed: false,
        },
    ];
    let _ = graph.add_task(t3);

    let mut t4 = RichTask::new(4, "Evening shutdown ritual & 40-day reading streak");
    t4.project_id = Some(30);
    t4.priority = Priority::P3;
    t4.energy = EnergyLevel::Low;
    t4.estimate_minutes = Some(30);
    t4.do_date = Some(today.to_tuple());
    t4.bucket = DayBucket::Evening;
    t4.tags = vec!["habits".to_owned()];
    t4.status = TaskStatus::Active;
    let _ = graph.add_task(t4);

    let mut t5 = RichTask::new(5, "Audit public GitHub PADMÉ bucket padding");
    t5.project_id = Some(20);
    t5.priority = Priority::P2;
    t5.energy = EnergyLevel::Medium;
    t5.estimate_minutes = Some(40);
    t5.tags = vec!["sync".to_owned(), "security".to_owned()];
    t5.status = TaskStatus::Active;
    let _ = graph.add_task(t5);

    graph
}

fn build_initial_time_blocks() -> Vec<TimeBlock> {
    vec![
        TimeBlock {
            id: 1,
            title: "Morning Deep Work: Horological UI".to_owned(),
            start_minute: 9 * 60,
            end_minute: 10 * 60 + 15,
            task_id: Some(1),
            calendar_set: "Engineering".to_owned(),
            buffer_before_min: 0,
            buffer_after_min: 15,
            color_hex: "#3B5BDB".to_owned(),
        },
        TimeBlock {
            id: 2,
            title: "Crypto & ECSP v1 Security Audit".to_owned(),
            start_minute: 10 * 60 + 30,
            end_minute: 11 * 60 + 30,
            task_id: Some(2),
            calendar_set: "Engineering".to_owned(),
            buffer_before_min: 0,
            buffer_after_min: 10,
            color_hex: "#0F7A5A".to_owned(),
        },
        TimeBlock {
            id: 3,
            title: "DST & Recurrence Verification".to_owned(),
            start_minute: 14 * 60,
            end_minute: 14 * 60 + 45,
            task_id: Some(3),
            calendar_set: "Engineering".to_owned(),
            buffer_before_min: 5,
            buffer_after_min: 5,
            color_hex: "#2C8FB8".to_owned(),
        },
        TimeBlock {
            id: 4,
            title: "Evening Shutdown & Reading".to_owned(),
            start_minute: 20 * 60 + 30,
            end_minute: 21 * 60,
            task_id: Some(4),
            calendar_set: "Personal".to_owned(),
            buffer_before_min: 0,
            buffer_after_min: 0,
            color_hex: "#B3903F".to_owned(),
        },
    ]
}

fn build_initial_focus_logs(now: AbsoluteInstant) -> Vec<FocusSessionLog> {
    vec![
        FocusSessionLog {
            task_id: Some(1),
            intention: "Refine 6-theme contrast tokens".to_owned(),
            reflection: "Clean flow, zero interruptions".to_owned(),
            distraction_tags: Vec::new(),
            planned_ms: 25 * 60 * 1000,
            actual_ms: 25 * 60 * 1000,
            overtime_ms: 0,
            completed_at: now,
            garden_species: GardenSpecies::OliveTree,
        },
        FocusSessionLog {
            task_id: Some(2),
            intention: "Verify AEAD CBOR AAD tamper suite".to_owned(),
            reflection: "All 11 KAT vectors passed".to_owned(),
            distraction_tags: vec!["email".to_owned()],
            planned_ms: 50 * 60 * 1000,
            actual_ms: 52 * 60 * 1000,
            overtime_ms: 2 * 60 * 1000,
            completed_at: now,
            garden_species: GardenSpecies::CathedralArch,
        },
    ]
}

fn build_initial_multi_timers() -> MultiTimerBoard {
    let mut board = MultiTimerBoard::new();
    let presets = TimerPresetLibrary::built_in();
    for preset in presets.presets().iter().take(3) {
        let _ = board.add_from_preset(preset);
    }
    let _ = board.add_timer(
        "Deep Stretch",
        Duration::from_secs(10 * 60),
        TimerColor::Cobalt,
    );
    board
}

fn build_initial_routine() -> RoutineRunner {
    let chain = RoutineChain::new("Morning Clarity Routine")
        .with_step(RoutineStep::new(
            "Hydrate & Sunlight",
            Duration::from_secs(120),
            AdvanceMode::Auto,
            CueKind::Chime,
        ))
        .with_step(RoutineStep::new(
            "Mobility & Stretch",
            Duration::from_secs(300),
            AdvanceMode::Auto,
            CueKind::VoicePrompt,
        ))
        .with_step(RoutineStep::new(
            "Review Today's 3 Priorities",
            Duration::from_secs(300),
            AdvanceMode::Manual,
            CueKind::Chime,
        ))
        .with_linked_habit(1);
    RoutineRunner::try_new(&chain).expect("non-empty initial routine chain")
}

fn build_initial_alarms() -> Vec<AlarmSpec> {
    vec![
        AlarmSpec {
            id: 1,
            label: "Morning Rise (Math Mission)".to_owned(),
            time_of_day: TimeOfDay::try_new(6, 30).expect("06:30 is valid"),
            repeat_weekdays: WeekdaySet::WEEKDAYS,
            skip_next_date: None,
            crescendo_secs: 45,
            snooze_minutes: 9,
            max_snoozes: 3,
            wake_check_minutes: Some(5),
            mission: DismissalMission::Math {
                difficulty: MathDifficulty::Medium,
            },
            enabled: true,
        },
        AlarmSpec {
            id: 2,
            label: "Evening Wind-Down".to_owned(),
            time_of_day: TimeOfDay::try_new(21, 45).expect("21:45 is valid"),
            repeat_weekdays: WeekdaySet::EVERY_DAY,
            skip_next_date: None,
            crescendo_secs: 20,
            snooze_minutes: 10,
            max_snoozes: 2,
            wake_check_minutes: None,
            mission: DismissalMission::Standard,
            enabled: true,
        },
    ]
}

fn build_initial_reminders(now: AbsoluteInstant) -> Vec<EventReminder> {
    let now_ms = now.utc_ms();
    let hour_ms = 3_600_000_i64;
    let day_ms = 86_400_000_i64;
    vec![
        EventReminder {
            id: 41,
            event_name: "Weekly Architecture & Sync Review".to_owned(),
            notes: "Walk through local-first milestone priorities and open action items."
                .to_owned(),
            scheduled_utc_ms: now_ms.saturating_add(3 * hour_ms + 30 * 60_000),
            lead_alert_minutes: 15,
            category: "Meeting".to_owned(),
            acknowledged: false,
            snoozed_until_utc_ms: None,
            created_utc_ms: now_ms.saturating_sub(2 * hour_ms),
        },
        EventReminder {
            id: 42,
            event_name: "Quarterly Release Freeze".to_owned(),
            notes: "Final verification pass and installer sign-off.".to_owned(),
            scheduled_utc_ms: now_ms.saturating_add(3 * day_ms + 5 * hour_ms),
            lead_alert_minutes: 60,
            category: "Deadline".to_owned(),
            acknowledged: false,
            snoozed_until_utc_ms: None,
            created_utc_ms: now_ms.saturating_sub(day_ms),
        },
    ]
}

fn build_initial_milestones() -> Vec<Milestone> {
    let start = CalendarDate::try_new(2026, 10, 1).expect("valid start date");
    let launch = CalendarDate::try_new(2027, 3, 15).expect("valid launch date");
    let origin = CalendarDate::try_new(2026, 8, 12).expect("valid origin date");
    vec![
        Milestone::try_countdown(
            1,
            "Ecclesia 1.0 Public Release",
            start,
            launch,
            DayCountMode::WorkdaysOnly,
        )
        .expect("valid countdown milestone"),
        Milestone::try_countup(
            2,
            "Zero-Distraction Mornings",
            origin,
            DayCountMode::CalendarDays,
            Some(120),
        )
        .expect("valid countup milestone"),
    ]
}

fn build_initial_habits(today: NaiveDay) -> HabitTracker {
    let mut tracker = HabitTracker::new();
    let start = today.add_days(-18);
    let end = start.add_days(39);

    let h1 = Habit {
        id: 1,
        title: "Morning Deep Work (40-Day Challenge)".to_owned(),
        kind: HabitKind::Timed { target_minutes: 50 },
        schedule: HabitSchedule::Daily,
        start_date: start,
        end_date: Some(end),
        grace_days_per_week: 1,
        color_hex: "#3B5BDB".to_owned(),
        linked_routine_id: None,
    };
    let _ = tracker.add_habit(h1);

    let h2 = Habit {
        id: 2,
        title: "Hydration".to_owned(),
        kind: HabitKind::Count {
            target: 8,
            unit: "glasses".to_owned(),
        },
        schedule: HabitSchedule::Daily,
        start_date: start,
        end_date: None,
        grace_days_per_week: 0,
        color_hex: "#2C8FB8".to_owned(),
        linked_routine_id: None,
    };
    let _ = tracker.add_habit(h2);

    let h3 = Habit {
        id: 3,
        title: "Evening Reading".to_owned(),
        kind: HabitKind::Check,
        schedule: HabitSchedule::Daily,
        start_date: start,
        end_date: None,
        grace_days_per_week: 0,
        color_hex: "#0F7A5A".to_owned(),
        linked_routine_id: None,
    };
    let _ = tracker.add_habit(h3);

    for offset in 1..=14 {
        let d = today.add_days(-offset);
        if offset != 6 {
            let _ = tracker.log_entry(1, d, 50, None);
        }
        let _ = tracker.log_entry(2, d, 8, None);
        if offset != 9 {
            let _ = tracker.log_entry(3, d, 1, None);
        }
    }
    let _ = tracker.log_entry(2, today, 5, None);
    tracker
}

fn build_initial_time_logs(now: AbsoluteInstant) -> Vec<TimeLogEntry> {
    let base = now.utc_ms() - 4 * 3_600_000;
    vec![
        TimeLogEntry {
            id: 1,
            task_id: Some(1),
            project_id: Some(10),
            tags: vec!["design".to_owned(), "ui".to_owned()],
            start_utc_ms: base,
            end_utc_ms: base + 75 * 60_000,
            billable_cents_per_hour: Some(12_000),
            source: TimeLogSource::Pomodoro,
            notes: "Horological dial contrast tokens".to_owned(),
            billable: true,
            client_id: Some(1),
            ..TimeLogEntry::default()
        },
        TimeLogEntry {
            id: 2,
            task_id: Some(2),
            project_id: Some(20),
            tags: vec!["security".to_owned(), "crypto".to_owned()],
            start_utc_ms: base + 90 * 60_000,
            end_utc_ms: base + 142 * 60_000,
            billable_cents_per_hour: Some(15_000),
            source: TimeLogSource::Pomodoro,
            notes: "BIP-39 & HKDF key vector audit".to_owned(),
            billable: true,
            client_id: Some(2),
            ..TimeLogEntry::default()
        },
        TimeLogEntry {
            id: 3,
            task_id: Some(3),
            project_id: Some(10),
            tags: vec!["temporal".to_owned()],
            start_utc_ms: base + 160 * 60_000,
            end_utc_ms: base + 200 * 60_000,
            billable_cents_per_hour: None,
            source: TimeLogSource::Manual,
            notes: "RFC 5545 DST verification".to_owned(),
            billable: false,
            client_id: Some(1),
            ..TimeLogEntry::default()
        },
    ]
}

fn build_initial_work_favorites() -> Vec<WorkFavorite> {
    vec![
        WorkFavorite {
            id: 1,
            label: "Ecclesia Engineering".to_owned(),
            task_id: Some(1),
            project_id: Some(10),
            client_id: Some(1),
            tags: vec!["engineering".to_owned()],
            billable: true,
            billable_cents_per_hour: Some(12_000),
        },
        WorkFavorite {
            id: 2,
            label: "Security Audit".to_owned(),
            task_id: Some(2),
            project_id: Some(20),
            client_id: Some(2),
            tags: vec!["security".to_owned()],
            billable: true,
            billable_cents_per_hour: Some(15_000),
        },
        WorkFavorite {
            id: 3,
            label: "Daily Admin & Planning".to_owned(),
            task_id: None,
            project_id: Some(30),
            client_id: None,
            tags: vec!["admin".to_owned()],
            billable: false,
            billable_cents_per_hour: None,
        },
    ]
}

fn build_initial_leaves(today: NaiveDay) -> Vec<LeaveEntry> {
    let holiday = today.add_days(14);
    vec![LeaveEntry {
        id: 1,
        kind: LeaveKind::PublicHoliday,
        start_day: holiday,
        end_day: holiday,
        day_fraction_bps: 10_000,
        note: "Regional Public Holiday".to_owned(),
    }]
}

fn build_initial_clients() -> Vec<Client> {
    vec![
        Client {
            id: 1,
            name: "Ecclesia Studio".to_owned(),
            currency: CurrencyCode::Usd,
            default_rate_cents_per_hour: Some(12_000),
            billing_email: "billing@ecclesia.local".to_owned(),
            billing_address: "Local Encrypted Vault Client #1".to_owned(),
            rounding_rule: RoundingRule::default(),
            archived: false,
        },
        Client {
            id: 2,
            name: "Meridian Security".to_owned(),
            currency: CurrencyCode::Usd,
            default_rate_cents_per_hour: Some(15_000),
            billing_email: "ap@meridian.local".to_owned(),
            billing_address: "Local Encrypted Vault Client #2".to_owned(),
            rounding_rule: RoundingRule::default(),
            archived: false,
        },
    ]
}

fn build_initial_project_billing() -> Vec<ProjectBillingConfig> {
    vec![
        ProjectBillingConfig {
            project_id: 10,
            client_id: Some(1),
            default_billable: true,
            billable_rate_cents_per_hour: Some(12_000),
            cost_rate_cents_per_hour: Some(6_500),
            budget_kind: BudgetKind::Hours,
            budget_limit: 40,
            alert_threshold_pct: 80,
        },
        ProjectBillingConfig {
            project_id: 20,
            client_id: Some(2),
            default_billable: true,
            billable_rate_cents_per_hour: Some(15_000),
            cost_rate_cents_per_hour: Some(7_500),
            budget_kind: BudgetKind::FixedFeeCents,
            budget_limit: 450_000,
            alert_threshold_pct: 80,
        },
        ProjectBillingConfig {
            project_id: 30,
            client_id: None,
            default_billable: false,
            billable_rate_cents_per_hour: None,
            cost_rate_cents_per_hour: None,
            budget_kind: BudgetKind::Hours,
            budget_limit: 0,
            alert_threshold_pct: 80,
        },
    ]
}

fn build_initial_tag_modifiers() -> Vec<TagModifierRule> {
    vec![
        TagModifierRule {
            tag: "overtime".to_owned(),
            modifier: TagModifier::RateMultiplierBps(15_000),
        },
        TagModifierRule {
            tag: "callout".to_owned(),
            modifier: TagModifier::FlatCents(5_000),
        },
    ]
}

fn build_initial_expenses(today: NaiveDay) -> Vec<ExpenseEntry> {
    vec![ExpenseEntry {
        id: 1,
        project_id: Some(10),
        client_id: Some(1),
        day: today,
        category: "Software".to_owned(),
        description: "Hardware Security Key & Build Signing".to_owned(),
        amount_cents: 12_500,
        currency: CurrencyCode::Usd,
        billable: true,
        invoiced_ref: None,
    }]
}

fn build_initial_activity_rules() -> Vec<ActivityRule> {
    vec![
        ActivityRule {
            id: 1,
            name: "Rust & Code IDE".to_owned(),
            app_contains: Some("code".to_owned()),
            title_contains: None,
            category: ActivityCategoryKind::Productive,
            project_id: Some(10),
            tags: vec!["engineering".to_owned()],
            priority: 20,
        },
        ActivityRule {
            id: 2,
            name: "Terminal & Build Shell".to_owned(),
            app_contains: Some("terminal".to_owned()),
            title_contains: None,
            category: ActivityCategoryKind::Productive,
            project_id: Some(10),
            tags: vec!["dev".to_owned()],
            priority: 15,
        },
        ActivityRule {
            id: 3,
            name: "Security Docs & Specs".to_owned(),
            app_contains: None,
            title_contains: Some("security".to_owned()),
            category: ActivityCategoryKind::Productive,
            project_id: Some(20),
            tags: vec!["security".to_owned()],
            priority: 10,
        },
    ]
}
