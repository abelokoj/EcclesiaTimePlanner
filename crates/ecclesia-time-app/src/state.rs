//! Central reactive v3 application store (`AppStore`), seed data, date/time
//! helpers, NLP quick-task parser, and reminder recurrence/notification engine.

use std::collections::BTreeSet;
use std::sync::Mutex;

use ecclesia_audio::ChimePreset;
use ecclesia_crypto::{RecoveryMnemonic, WordCount};
use ecclesia_temporal::{
    AbsoluteInstant, CivilDate, CivilTime, Weekday, convert_instant, days_in_month,
    instant_to_local, resolve_floating, system_timezone_id,
};
use ecclesia_time_platform::{
    AppIconId, apply_app_icon, load_saved_app_icon, save_app_icon_choice,
};
use nsh_core::file_dialog::{FileFilter, OpenDialog};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::audio_playback::play_chime_preset;
use crate::data::world_cities::{
    ExtendedAtlasStatus, available_place_count, download_part1_atlas, install_part1_from_file,
    is_part1_loaded, part1_installed_path, remove_part1_atlas,
};
use crate::data::{FocusSceneId, SceneLoopScope, format_loop_interval, next_loop_interval};
use crate::persistence::{
    V3_SCHEMA_VERSION, V3WorkspaceSnapshot, clear_workspace_snapshot, is_ephemeral_test_process,
    load_workspace_snapshot, save_workspace_snapshot,
};
use crate::ui::icons::{IconKind, TickmarkStyle, set_current_tickmark_style};
use crate::ui::theme::{ProjectTone, ThemeId};

/// All 11 top-level v3 navigation sections matching the prototype sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum NavSection {
    #[default]
    Today,
    Tasks,
    Calendar,
    Habits,
    Focus,
    TimeLog,
    Timers,
    WorldClock,
    Reminders,
    Reports,
    Settings,
}

impl NavSection {
    /// Returns all 11 navigation sections in sidebar order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 11] {
        [
            Self::Today,
            Self::Tasks,
            Self::Calendar,
            Self::Habits,
            Self::Focus,
            Self::TimeLog,
            Self::Timers,
            Self::WorldClock,
            Self::Reminders,
            Self::Reports,
            Self::Settings,
        ]
    }

    /// Four primary planner views in the top sidebar section.
    #[must_use]
    pub(crate) const fn planner_items() -> [Self; 4] {
        [Self::Today, Self::Tasks, Self::Calendar, Self::Habits]
    }

    /// Six time tool views under the `TIME TOOLS` sidebar heading.
    #[must_use]
    pub(crate) const fn time_tool_items() -> [Self; 6] {
        [
            Self::Focus,
            Self::TimeLog,
            Self::Timers,
            Self::WorldClock,
            Self::Reminders,
            Self::Reports,
        ]
    }

    /// Display label matching prototype `nav`.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Tasks => "Tasks",
            Self::Calendar => "Calendar",
            Self::Habits => "Habits",
            Self::Focus => "Focus",
            Self::TimeLog => "Time log",
            Self::Timers => "Timers",
            Self::WorldClock => "World clock",
            Self::Reminders => "Reminders",
            Self::Reports => "Reports",
            Self::Settings => "Settings",
        }
    }

    /// Lucide icon matching prototype `nav`.
    #[must_use]
    pub(crate) const fn icon(self) -> IconKind {
        match self {
            Self::Today => IconKind::Sun,
            Self::Tasks => IconKind::ListChecks,
            Self::Calendar => IconKind::CalendarDays,
            Self::Habits => IconKind::Sprout,
            Self::Focus => IconKind::Scan,
            Self::TimeLog => IconKind::ChartNoAxesGantt,
            Self::Timers => IconKind::Timer,
            Self::WorldClock => IconKind::Globe2,
            Self::Reminders => IconKind::BellRing,
            Self::Reports => IconKind::ChartColumn,
            Self::Settings => IconKind::Settings2,
        }
    }
}

/// Workspace project category shown in the sidebar rail and task badges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProjectItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) tone: ProjectTone,
    pub(crate) icon: String,
}

/// Single planner task or scheduled time block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TaskItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) project_id: String,
    pub(crate) day: String,
    pub(crate) start_min: Option<u16>,
    pub(crate) len_min: u16,
    pub(crate) done: bool,
    #[serde(default)]
    pub(crate) icon: String,
    #[serde(default)]
    pub(crate) note: String,
}

/// Daily habit with checked ISO date history (`YYYY-MM-DD`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HabitItem {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) checks: Vec<String>,
}

impl HabitItem {
    /// Returns `true` if this habit was completed on `day_iso`.
    #[must_use]
    pub(crate) fn is_checked(&self, day_iso: &str) -> bool {
        self.checks.iter().any(|d| d == day_iso)
    }

    /// Computes the consecutive daily streak ending on `today_iso` (or yesterday).
    #[must_use]
    pub(crate) fn streak(&self, today_iso: &str) -> u32 {
        let mut count = 0_u32;
        let mut cursor = if self.is_checked(today_iso) {
            today_iso.to_owned()
        } else {
            add_days_iso(today_iso, -1)
        };
        while self.is_checked(&cursor) {
            count = count.saturating_add(1);
            cursor = add_days_iso(&cursor, -1);
        }
        count
    }
}

/// Ambient focus background sound option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum FocusSound {
    #[default]
    Off,
    BrownNoise,
    WhiteNoise,
}

impl FocusSound {
    /// All selectable focus sound options.
    #[must_use]
    pub(crate) const fn all() -> [Self; 3] {
        [Self::Off, Self::BrownNoise, Self::WhiteNoise]
    }

    /// Display label matching prototype `focusSound`.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::BrownNoise => "Brown noise",
            Self::WhiteNoise => "White noise",
        }
    }
}

/// Reactive Focus timer state (`mode`: `0` = Focus, `1` = Short break, `2` = Long break).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FocusState {
    pub(crate) mode: u8,
    pub(crate) task_id: String,
    pub(crate) length_secs: u64,
    pub(crate) left_ms: i64,
    pub(crate) running_since_ms: Option<i64>,
    #[serde(skip)]
    pub(crate) full_focus: bool,
    #[serde(default)]
    pub(crate) sound: FocusSound,
}

impl Default for FocusState {
    fn default() -> Self {
        Self {
            mode: 0,
            task_id: String::new(),
            length_secs: 1_500,
            left_ms: 1_500_000,
            running_since_ms: None,
            full_focus: false,
            sound: FocusSound::Off,
        }
    }
}

impl FocusState {
    /// Returns the mode caption (`Focus`, `Short break`, `Long break`).
    #[must_use]
    pub(crate) const fn mode_label(&self) -> &'static str {
        match self.mode {
            1 => "Short break",
            2 => "Long break",
            _ => "Focus",
        }
    }

    /// Returns remaining milliseconds at `now_ms`.
    #[must_use]
    pub(crate) fn remaining_ms(&self, now_ms: i64) -> i64 {
        let delta = self
            .running_since_ms
            .map_or(0, |since| now_ms.saturating_sub(since).max(0));
        self.left_ms.saturating_sub(delta).max(0)
    }

    /// Returns elapsed milliseconds at `now_ms`.
    #[must_use]
    pub(crate) fn elapsed_ms(&self, now_ms: i64) -> i64 {
        let total = (self.length_secs as i64).saturating_mul(1_000);
        total.saturating_sub(self.remaining_ms(now_ms)).max(0)
    }

    /// Returns `true` while actively ticking.
    #[must_use]
    pub(crate) const fn is_running(&self) -> bool {
        self.running_since_ms.is_some()
    }

    /// Returns `true` if started or partially consumed.
    #[must_use]
    pub(crate) fn is_used(&self) -> bool {
        self.running_since_ms.is_some()
            || self.left_ms < (self.length_secs as i64).saturating_mul(1_000)
    }

    /// Returns normalized elapsed progress in `0.0..=1.0`.
    #[must_use]
    pub(crate) fn progress(&self, now_ms: i64) -> f32 {
        let total = (self.length_secs as f64) * 1000.0;
        if total <= 0.0 {
            return 1.0;
        }
        (1.0 - (self.remaining_ms(now_ms) as f64) / total).clamp(0.0, 1.0) as f32
    }
}

/// Active concurrent time-log counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RunningCounter {
    pub(crate) task_id: String,
    pub(crate) title: String,
    pub(crate) project_id: String,
    pub(crate) bank_ms: i64,
    pub(crate) running_since_ms: Option<i64>,
    pub(crate) started_ms: i64,
}

impl RunningCounter {
    /// Returns total elapsed milliseconds at `now_ms`.
    #[must_use]
    pub(crate) fn elapsed_ms(&self, now_ms: i64) -> i64 {
        let delta = self
            .running_since_ms
            .map_or(0, |since| now_ms.saturating_sub(since).max(0));
        self.bank_ms.saturating_add(delta).max(0)
    }

    /// Returns `true` if actively counting up.
    #[must_use]
    pub(crate) const fn is_running(&self) -> bool {
        self.running_since_ms.is_some()
    }
}

/// Saved historical time log entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TimeLogItem {
    pub(crate) id: String,
    pub(crate) day: String,
    pub(crate) project_id: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) task_id: String,
    pub(crate) start_min: u16,
    pub(crate) duration_ms: i64,
}

/// Independent countdown timer card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CountdownTimer {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) length_secs: u64,
    pub(crate) left_ms: i64,
    pub(crate) running_since_ms: Option<i64>,
}

impl CountdownTimer {
    /// Returns remaining milliseconds at `now_ms`.
    #[must_use]
    pub(crate) fn remaining_ms(&self, now_ms: i64) -> i64 {
        let delta = self
            .running_since_ms
            .map_or(0, |since| now_ms.saturating_sub(since).max(0));
        self.left_ms.saturating_sub(delta).max(0)
    }

    /// Returns `true` while counting down.
    #[must_use]
    pub(crate) const fn is_running(&self) -> bool {
        self.running_since_ms.is_some()
    }
}

/// Centisecond stopwatch state with lap history.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct StopwatchState {
    pub(crate) bank_ms: i64,
    pub(crate) running_since_ms: Option<i64>,
    pub(crate) laps: Vec<i64>,
}

impl StopwatchState {
    /// Returns total elapsed milliseconds at `now_ms`.
    #[must_use]
    pub(crate) fn elapsed_ms(&self, now_ms: i64) -> i64 {
        let delta = self
            .running_since_ms
            .map_or(0, |since| now_ms.saturating_sub(since).max(0));
        self.bank_ms.saturating_add(delta).max(0)
    }

    /// Returns `true` while ticking.
    #[must_use]
    pub(crate) const fn is_running(&self) -> bool {
        self.running_since_ms.is_some()
    }
}

/// Pinned World Clock city with geographic coordinates for the offline atlas map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct WorldCity {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) region: String,
    pub(crate) zone: String,
    pub(crate) lat: f32,
    pub(crate) lon: f32,
}

/// Six reminder categories matching v3 prototype `reminderTypes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum ReminderType {
    #[default]
    Reminder,
    Alarm,
    Event,
    Birthday,
    Task,
    Anniversary,
}

impl ReminderType {
    /// All six reminder types in picker order.
    #[must_use]
    pub(crate) const fn all() -> [Self; 6] {
        [
            Self::Reminder,
            Self::Alarm,
            Self::Event,
            Self::Birthday,
            Self::Task,
            Self::Anniversary,
        ]
    }

    /// Human-readable display label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Reminder => "Reminder",
            Self::Alarm => "Alarm",
            Self::Event => "Event",
            Self::Birthday => "Birthday",
            Self::Task => "Task",
            Self::Anniversary => "Anniversary",
        }
    }

    /// Matching Lucide icon.
    #[must_use]
    pub(crate) const fn icon(self) -> IconKind {
        match self {
            Self::Reminder => IconKind::Bell,
            Self::Alarm => IconKind::AlarmClock,
            Self::Event => IconKind::CalendarDays,
            Self::Birthday => IconKind::Cake,
            Self::Task => IconKind::ListTodo,
            Self::Anniversary => IconKind::Heart,
        }
    }

    /// Matching v3 semantic color tone.
    #[must_use]
    pub(crate) const fn tone(self) -> ProjectTone {
        match self {
            Self::Reminder => ProjectTone::Sky,
            Self::Alarm => ProjectTone::Clay,
            Self::Event => ProjectTone::Iris,
            Self::Birthday => ProjectTone::Rose,
            Self::Task => ProjectTone::Sea,
            Self::Anniversary => ProjectTone::Gold,
        }
    }

    /// Field label prompt used inside the New/Edit Reminder dialog.
    #[must_use]
    pub(crate) const fn title_prompt(self) -> &'static str {
        match self {
            Self::Reminder => "Remind me about",
            Self::Alarm => "Alarm label",
            Self::Event => "Event name",
            Self::Birthday => "Whose birthday?",
            Self::Task => "Task name",
            Self::Anniversary => "Anniversary name",
        }
    }

    /// Returns `true` for annual date milestones (`Birthday` and `Anniversary`).
    #[must_use]
    pub(crate) const fn is_annual(self) -> bool {
        matches!(self, Self::Birthday | Self::Anniversary)
    }
}

/// Recurrence cadence for reminders and alarms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum RepeatRule {
    #[default]
    Once,
    Daily,
    Weekdays,
    Weekly,
    Monthly,
    Yearly,
}

impl RepeatRule {
    /// All six repeat cadences.
    #[must_use]
    pub(crate) const fn all() -> [Self; 6] {
        [
            Self::Once,
            Self::Daily,
            Self::Weekdays,
            Self::Weekly,
            Self::Monthly,
            Self::Yearly,
        ]
    }

    /// Display label matching prototype `repeatLabels`.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Once => "Does not repeat",
            Self::Daily => "Every day",
            Self::Weekdays => "Weekdays",
            Self::Weekly => "Every week",
            Self::Monthly => "Every month",
            Self::Yearly => "Every year",
        }
    }

    /// Returns `true` when this rule repeats beyond its anchor date.
    #[must_use]
    pub(crate) const fn repeats(self) -> bool {
        !matches!(self, Self::Once)
    }
}

/// Notification lead/offset unit for [`NoticeRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub(crate) enum NoticeUnit {
    #[default]
    At,
    On,
    Minutes,
    Hours,
    Days,
    Weeks,
    After,
    Custom,
}

/// Single notification trigger attached to a [`ReminderItem`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NoticeRule {
    pub(crate) unit: NoticeUnit,
    pub(crate) amount: u32,
    pub(crate) time_hm: String,
    #[serde(default)]
    pub(crate) custom_date: Option<String>,
}

impl NoticeRule {
    /// Fires at the exact scheduled time (`At`).
    #[must_use]
    pub(crate) fn at() -> Self {
        Self {
            unit: NoticeUnit::At,
            amount: 0,
            time_hm: "09:00".to_owned(),
            custom_date: None,
        }
    }

    /// Fires on the day of an annual milestone at `time_hm`.
    #[must_use]
    pub(crate) fn on(time_hm: &str) -> Self {
        Self {
            unit: NoticeUnit::On,
            amount: 0,
            time_hm: time_hm.to_owned(),
            custom_date: None,
        }
    }

    /// Fires `n` minutes before.
    #[must_use]
    pub(crate) fn before_minutes(n: u32) -> Self {
        Self {
            unit: NoticeUnit::Minutes,
            amount: n,
            time_hm: "09:00".to_owned(),
            custom_date: None,
        }
    }

    /// Fires `n` hours before.
    #[must_use]
    pub(crate) fn before_hours(n: u32) -> Self {
        Self {
            unit: NoticeUnit::Hours,
            amount: n,
            time_hm: "09:00".to_owned(),
            custom_date: None,
        }
    }

    /// Fires `n` days before at `time_hm`.
    #[must_use]
    pub(crate) fn before_days(n: u32, time_hm: &str) -> Self {
        Self {
            unit: NoticeUnit::Days,
            amount: n,
            time_hm: time_hm.to_owned(),
            custom_date: None,
        }
    }

    /// Fires `n` weeks before at `time_hm`.
    #[must_use]
    pub(crate) fn before_weeks(n: u32, time_hm: &str) -> Self {
        Self {
            unit: NoticeUnit::Weeks,
            amount: n,
            time_hm: time_hm.to_owned(),
            custom_date: None,
        }
    }

    /// Fires `n` minutes after.
    #[must_use]
    pub(crate) fn after_minutes(n: u32) -> Self {
        Self {
            unit: NoticeUnit::After,
            amount: n,
            time_hm: "09:00".to_owned(),
            custom_date: None,
        }
    }

    /// Fires on a manually chosen calendar date (`YYYY-MM-DD`) and local time (`HH:MM`).
    #[must_use]
    pub(crate) fn custom(date_iso: impl Into<String>, time_hm: impl Into<String>) -> Self {
        Self {
            unit: NoticeUnit::Custom,
            amount: 0,
            time_hm: time_hm.into(),
            custom_date: Some(date_iso.into()),
        }
    }

    /// Human-readable description matching prototype `ruleText`.
    #[must_use]
    pub(crate) fn label(&self, kind: ReminderType) -> String {
        match self.unit {
            NoticeUnit::Custom => "Custom date & time".to_owned(),
            NoticeUnit::On => "On the day".to_owned(),
            NoticeUnit::At => match kind {
                ReminderType::Alarm => "At alarm time",
                ReminderType::Event => "At the start",
                ReminderType::Task => "At the deadline",
                _ => "At the set time",
            }
            .to_owned(),
            NoticeUnit::Minutes => format!(
                "{} minute{} before",
                self.amount,
                if self.amount == 1 { "" } else { "s" }
            ),
            NoticeUnit::Hours => format!(
                "{} hour{} before",
                self.amount,
                if self.amount == 1 { "" } else { "s" }
            ),
            NoticeUnit::Days => format!(
                "{} day{} before",
                self.amount,
                if self.amount == 1 { "" } else { "s" }
            ),
            NoticeUnit::Weeks => format!(
                "{} week{} before",
                self.amount,
                if self.amount == 1 { "" } else { "s" }
            ),
            NoticeUnit::After => format!(
                "{} minute{} after",
                self.amount,
                if self.amount == 1 { "" } else { "s" }
            ),
        }
    }
}

/// Default notification schedule for a newly created reminder type.
#[must_use]
pub(crate) fn notification_defaults(kind: ReminderType) -> Vec<NoticeRule> {
    match kind {
        ReminderType::Birthday => {
            vec![NoticeRule::before_days(7, "09:00"), NoticeRule::on("09:00")]
        }
        ReminderType::Anniversary => {
            vec![NoticeRule::before_days(1, "09:00"), NoticeRule::on("09:00")]
        }
        ReminderType::Event => vec![NoticeRule::before_minutes(30), NoticeRule::at()],
        ReminderType::Task => vec![NoticeRule::before_hours(1), NoticeRule::at()],
        ReminderType::Reminder | ReminderType::Alarm => vec![NoticeRule::at()],
    }
}

/// Scheduled reminder, alarm, event, birthday, task deadline, or anniversary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ReminderItem {
    pub(crate) id: String,
    pub(crate) kind: ReminderType,
    pub(crate) title: String,
    pub(crate) date: String,
    pub(crate) time_hm: String,
    #[serde(default)]
    pub(crate) duration_min: Option<u16>,
    #[serde(default)]
    pub(crate) location: String,
    #[serde(default)]
    pub(crate) year: Option<i32>,
    #[serde(default)]
    pub(crate) repeat: RepeatRule,
    #[serde(default)]
    pub(crate) rules: Vec<NoticeRule>,
    #[serde(default)]
    pub(crate) done: bool,
    #[serde(default)]
    pub(crate) task_id: Option<String>,
    #[serde(default)]
    pub(crate) skips: Vec<String>,
    #[serde(default)]
    pub(crate) snooze_at_ms: Option<i64>,
    #[serde(default)]
    pub(crate) snooze_day: Option<String>,
    #[serde(default)]
    pub(crate) cursor_ms: i64,
}

/// Workspace preferences persisted inside the encrypted vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Settings {
    #[serde(default)]
    pub(crate) theme: ThemeId,
    #[serde(default)]
    pub(crate) tickmark_style: TickmarkStyle,
    #[serde(default)]
    pub(crate) app_icon: AppIconId,
    #[serde(default)]
    pub(crate) focus_scene: FocusSceneId,
    #[serde(default)]
    pub(crate) scene_loop_secs: u16,
    #[serde(default)]
    pub(crate) scene_loop_scope: SceneLoopScope,
    #[serde(default)]
    pub(crate) h24: bool,
    #[serde(default = "default_true")]
    pub(crate) sound_enabled: bool,
    #[serde(default = "default_focus_minutes")]
    pub(crate) focus_minutes: u16,
    #[serde(default = "default_weekly_goal")]
    pub(crate) weekly_goal_hours: u16,
}

const fn default_true() -> bool {
    true
}

const fn default_focus_minutes() -> u16 {
    25
}

const fn default_weekly_goal() -> u16 {
    30
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeId::Paper,
            tickmark_style: TickmarkStyle::Original,
            app_icon: AppIconId::default(),
            focus_scene: FocusSceneId::default(),
            scene_loop_secs: 0,
            scene_loop_scope: SceneLoopScope::All,
            h24: false,
            sound_enabled: true,
            focus_minutes: 25,
            weekly_goal_hours: 30,
        }
    }
}

/// Filter tabs inside Tasks view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum TaskFilter {
    #[default]
    All,
    Today,
    Unscheduled,
    Done,
}

/// Mode toggle inside Calendar view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum CalendarMode {
    #[default]
    Week,
    Month,
}

/// Sub-tab inside Time log view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum LogTab {
    #[default]
    Entries,
    Timesheet,
}

/// Sub-tab inside Timers view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum TimersTab {
    #[default]
    Countdowns,
    Stopwatch,
}

/// Filter tab inside Reminders view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum RemindersTab {
    #[default]
    Upcoming,
    Completed,
}

/// Action deferred behind a confirmation modal dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConfirmAction {
    SwitchFocusTask(String),
    FinishFocusSession { can_complete_task: bool },
    ChangeFocusMode(u8),
    ClearSampleData,
    ClearTasks,
    ClearReminders,
    ClearHabits,
    ClearLogs,
    ClearTimers,
    RestoreDemoData,
}

/// Modal dialogs rendered in the centered shell overlay host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DialogKind {
    Task {
        task_id: Option<String>,
        day: String,
        start_min: Option<u16>,
        len_min: u16,
        schedule_mode: bool,
    },
    Project,
    Habit {
        habit_id: Option<String>,
    },
    TrackTime {
        preselect_task_id: Option<String>,
    },
    TimeEntry {
        log_id: Option<String>,
        project_id: Option<String>,
        day: Option<String>,
    },
    Timer,
    Reminder {
        reminder_id: Option<String>,
        default_date: Option<String>,
    },
    FocusDuration,
    DefaultFocusMinutes,
    WeeklyGoal,
    PickFocusTask,
    GoToDate,
    AmbientSound,
    SearchPalette,
    Confirm {
        title: String,
        message: String,
        ok_label: String,
        action: ConfirmAction,
    },
    RingingAlert {
        title: String,
        subtitle: String,
        detail: String,
        countdown: String,
        reminder_id: Option<String>,
        reminder_day: Option<String>,
        icon: IconKind,
        tone: Option<ProjectTone>,
    },
    ExportEncrypted,
    ImportEncrypted,
}

/// Bottom floating snackbar notification state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToastState {
    pub(crate) message: String,
    pub(crate) can_undo: bool,
    pub(crate) expires_at_ms: i64,
}

/// Result of parsing a natural-language quick task string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedQuickTask {
    pub(crate) title: String,
    pub(crate) day: String,
    pub(crate) start_min: Option<u16>,
    pub(crate) len_min: u16,
    pub(crate) project_id: String,
}

/// Central `Clone + Copy` reactive application store shared across the shell and all views.
#[derive(Clone, Copy)]
pub(crate) struct AppStore {
    pub(crate) nav: Signal<NavSection>,
    pub(crate) selected_day: Signal<String>,
    pub(crate) today: Signal<String>,
    pub(crate) now_ms: Signal<i64>,
    pub(crate) sidebar_collapsed: Signal<bool>,
    pub(crate) project_filter: Signal<Option<String>>,
    pub(crate) task_filter: Signal<TaskFilter>,
    pub(crate) calendar_mode: Signal<CalendarMode>,
    pub(crate) log_tab: Signal<LogTab>,
    pub(crate) timers_tab: Signal<TimersTab>,
    pub(crate) reminders_tab: Signal<RemindersTab>,
    pub(crate) reminders_type_filter: Signal<Option<ReminderType>>,
    pub(crate) reminders_date_filter: Signal<Option<String>>,
    pub(crate) reminders_cal_month: Signal<String>,
    pub(crate) projects: Signal<Vec<ProjectItem>>,
    pub(crate) tasks: Signal<Vec<TaskItem>>,
    pub(crate) logs: Signal<Vec<TimeLogItem>>,
    pub(crate) habits: Signal<Vec<HabitItem>>,
    pub(crate) reminders: Signal<Vec<ReminderItem>>,
    pub(crate) timers: Signal<Vec<CountdownTimer>>,
    pub(crate) running: Signal<Vec<RunningCounter>>,
    pub(crate) world_cities: Signal<Vec<WorldCity>>,
    pub(crate) map_zoom: Signal<f32>,
    pub(crate) map_pan: Signal<(f32, f32)>,
    pub(crate) map_day_night: Signal<bool>,
    pub(crate) map_active_city: Signal<Option<String>>,
    pub(crate) focus: Signal<FocusState>,
    pub(crate) stopwatch: Signal<StopwatchState>,
    pub(crate) settings: Signal<Settings>,
    pub(crate) theme: Signal<ThemeId>,
    pub(crate) tickmark_style: Signal<TickmarkStyle>,
    pub(crate) active_scene: Signal<FocusSceneId>,
    pub(crate) scene_last_swap_ms: Signal<i64>,
    pub(crate) dialog: Signal<Option<DialogKind>>,
    pub(crate) toast: Signal<Option<ToastState>>,
    pub(crate) undo_snapshot: Signal<Option<V3WorkspaceSnapshot>>,
    pub(crate) recovery_phrase: Signal<String>,
    pub(crate) next_id: Signal<u64>,
    pub(crate) app_icon_status: Signal<Option<String>>,
    pub(crate) extended_atlas: Signal<ExtendedAtlasStatus>,
}

static ATLAS_DOWNLOAD_PROGRESS: Mutex<Option<ExtendedAtlasStatus>> = Mutex::new(None);

impl AppStore {
    /// Initializes the store from encrypted `vault.ecbin` if available, or seeds fresh v3 demo data.
    #[must_use]
    pub(crate) fn create() -> Self {
        let now = now_ms();
        let today = today_iso_at(now);
        let mut snap = load_workspace_snapshot().unwrap_or_else(|| seed_snapshot(&today, now));

        if !is_ephemeral_test_process() {
            snap.settings.app_icon = load_saved_app_icon();
        }
        set_current_tickmark_style(snap.settings.tickmark_style);

        let month_anchor = format!("{}-01", &today[..7]);
        let theme = snap.settings.theme;
        let tick = snap.settings.tickmark_style;
        let initial_scene = snap.settings.focus_scene;

        let initial_atlas = if !is_ephemeral_test_process() && is_part1_loaded() {
            ExtendedAtlasStatus::Installed {
                path: part1_installed_path().unwrap_or_default(),
                places: available_place_count(),
            }
        } else {
            ExtendedAtlasStatus::NotInstalled
        };

        Self {
            nav: signal(NavSection::Today),
            selected_day: signal(today.clone()),
            today: signal(today),
            now_ms: signal(now),
            sidebar_collapsed: signal(false),
            project_filter: signal(None),
            task_filter: signal(TaskFilter::All),
            calendar_mode: signal(CalendarMode::Week),
            log_tab: signal(LogTab::Entries),
            timers_tab: signal(TimersTab::Countdowns),
            reminders_tab: signal(RemindersTab::Upcoming),
            reminders_type_filter: signal(None),
            reminders_date_filter: signal(None),
            reminders_cal_month: signal(month_anchor),
            projects: signal(snap.projects),
            tasks: signal(snap.tasks),
            logs: signal(snap.logs),
            habits: signal(snap.habits),
            reminders: signal(snap.reminders),
            timers: signal(snap.timers),
            running: signal(snap.running),
            world_cities: signal(snap.world_cities),
            map_zoom: signal(1.0),
            map_pan: signal((0.0, 0.0)),
            map_day_night: signal(true),
            map_active_city: signal(None),
            focus: signal(snap.focus),
            stopwatch: signal(snap.stopwatch),
            settings: signal(snap.settings),
            theme: signal(theme),
            tickmark_style: signal(tick),
            active_scene: signal(initial_scene),
            scene_last_swap_ms: signal(now),
            dialog: signal(None),
            toast: signal(None),
            undo_snapshot: signal(None),
            recovery_phrase: signal(snap.recovery_phrase),
            next_id: signal(snap.next_id),
            app_icon_status: signal(None),
            extended_atlas: signal(initial_atlas),
        }
    }

    /// Allocates a unique string identifier with `prefix`.
    #[must_use]
    pub(crate) fn alloc_id(&self, prefix: &str) -> String {
        let mut id_num = 1_u64;
        self.next_id.update(|n| {
            *n = n.saturating_add(1);
            id_num = *n;
        });
        format!("{prefix}-{id_num}")
    }

    /// Captures a serializable [`V3WorkspaceSnapshot`] of current state.
    #[must_use]
    pub(crate) fn snapshot(&self) -> V3WorkspaceSnapshot {
        V3WorkspaceSnapshot {
            schema_version: V3_SCHEMA_VERSION,
            recovery_phrase: self.recovery_phrase.get_untracked(),
            projects: self.projects.get_untracked(),
            tasks: self.tasks.get_untracked(),
            logs: self.logs.get_untracked(),
            habits: self.habits.get_untracked(),
            reminders: self.reminders.get_untracked(),
            timers: self.timers.get_untracked(),
            running: self.running.get_untracked(),
            world_cities: self.world_cities.get_untracked(),
            focus: self.focus.get_untracked(),
            stopwatch: self.stopwatch.get_untracked(),
            settings: self.settings.get_untracked(),
            next_id: self.next_id.get_untracked(),
        }
    }

    /// Replaces workspace state with `snap` (used by Undo, Restore Demo, and Import Encrypted Copy).
    pub(crate) fn restore_snapshot(&self, snap: V3WorkspaceSnapshot) {
        set_current_tickmark_style(snap.settings.tickmark_style);
        self.theme.set(snap.settings.theme);
        self.tickmark_style.set(snap.settings.tickmark_style);
        self.active_scene.set(snap.settings.focus_scene);
        self.scene_last_swap_ms.set(self.now_ms.get_untracked());
        self.settings.set(snap.settings);
        self.projects.set(snap.projects);
        self.tasks.set(snap.tasks);
        self.logs.set(snap.logs);
        self.habits.set(snap.habits);
        self.reminders.set(snap.reminders);
        self.timers.set(snap.timers);
        self.running.set(snap.running);
        self.world_cities.set(snap.world_cities);
        self.focus.set(snap.focus);
        self.stopwatch.set(snap.stopwatch);
        self.recovery_phrase.set(snap.recovery_phrase);
        self.next_id.set(snap.next_id);
        self.save_workspace();
    }

    /// Persists the current state into encrypted `vault.ecbin` (no-op in ephemeral test processes).
    pub(crate) fn save_workspace(&self) {
        save_workspace_snapshot(&self.snapshot());
    }

    /// Navigates to `section`, clearing project filter and immersive focus (matching prototype `go()`).
    pub(crate) fn go(&self, section: NavSection) {
        let prev = self.nav.get_untracked();
        if section == NavSection::TimeLog && prev != NavSection::TimeLog {
            self.log_tab.set(LogTab::Entries);
            self.selected_day.set(self.today.get_untracked());
        }
        if section == NavSection::Today {
            self.selected_day.set(self.today.get_untracked());
        }
        self.focus.update(|f| f.full_focus = false);
        self.project_filter.set(None);
        self.task_filter.set(TaskFilter::All);
        self.nav.set(section);
    }

    /// Switches to Tasks filtered by a specific project id (or clears the filter).
    pub(crate) fn filter_project(&self, project_id: Option<String>) {
        self.focus.update(|f| f.full_focus = false);
        self.project_filter.set(project_id);
        self.task_filter.set(TaskFilter::All);
        self.nav.set(NavSection::Tasks);
    }

    /// Applies a new active [`ThemeId`].
    pub(crate) fn set_theme(&self, theme: ThemeId) {
        self.theme.set(theme);
        self.settings.update(|s| s.theme = theme);
        self.save_workspace();
    }

    /// Toggles between the active theme and its light/dark counterpart.
    pub(crate) fn toggle_light_dark(&self) {
        let next = self.theme.get_untracked().toggled_counterpart();
        self.set_theme(next);
    }

    /// Applies one of the six v3 [`TickmarkStyle`] variants across the entire app.
    pub(crate) fn set_tickmark_style(&self, style: TickmarkStyle) {
        set_current_tickmark_style(style);
        self.tickmark_style.set(style);
        self.settings.update(|s| s.tickmark_style = style);
        self.save_workspace();
    }

    /// Switches the bundled application icon live via `ecclesia-time-platform`.
    pub(crate) fn set_app_icon(&self, icon: AppIconId) {
        self.settings.update(|s| s.app_icon = icon);
        if is_ephemeral_test_process() {
            self.app_icon_status
                .set(Some(format!("Selected {}", icon.label())));
        } else {
            let _ = save_app_icon_choice(icon);
            match apply_app_icon(icon) {
                Ok(report) => self
                    .app_icon_status
                    .set(Some(report.note.message().to_owned())),
                Err(err) => self.app_icon_status.set(Some(err.to_string())),
            }
        }
        self.save_workspace();
    }

    /// Selects the active Focus / Home scene and saves it as the preferred scene.
    pub(crate) fn set_focus_scene(&self, scene: FocusSceneId) {
        self.settings.update(|s| s.focus_scene = scene);
        self.active_scene.set(scene);
        self.scene_last_swap_ms.set(self.now_ms.get_untracked());
        self.save_workspace();
    }

    /// Sets the automatic Home/Today scene slideshow loop interval in seconds (`0` = Off).
    pub(crate) fn set_scene_loop_secs(&self, secs: u16) {
        self.settings.update(|s| s.scene_loop_secs = secs);
        self.scene_last_swap_ms.set(self.now_ms.get_untracked());
        self.save_workspace();
    }

    /// Quick-cycles the scene slideshow loop interval (`Off -> 5s -> 10s -> 15s -> 30s -> 1m -> 5m -> Off`).
    pub(crate) fn cycle_scene_loop_secs(&self) {
        let cur = self.settings.with_untracked(|s| s.scene_loop_secs);
        let next = next_loop_interval(cur);
        self.set_scene_loop_secs(next);
        let msg = if next == 0 {
            "Scene loop paused".to_owned()
        } else {
            format!("Scene loop every {}", format_loop_interval(next))
        };
        self.notify(msg, false);
    }

    /// Sets which category pool the automatic scene loop cycles through.
    pub(crate) fn set_scene_loop_scope(&self, scope: SceneLoopScope) {
        self.settings.update(|s| s.scene_loop_scope = scope);
        let cur = self.active_scene.get_untracked();
        if !scope.scenes().contains(&cur)
            && let Some(&first) = scope.scenes().first()
        {
            self.active_scene.set(first);
            self.settings.update(|s| s.focus_scene = first);
        }
        self.scene_last_swap_ms.set(self.now_ms.get_untracked());
        self.save_workspace();
    }

    /// Manually steps to the next or previous scene in the active loop category.
    pub(crate) fn step_scene(&self, forward: bool) {
        let scope = self.settings.with_untracked(|s| s.scene_loop_scope);
        let next = self
            .active_scene
            .get_untracked()
            .step_in_scope(scope, forward);
        self.active_scene.set(next);
        self.settings.update(|s| s.focus_scene = next);
        self.scene_last_swap_ms.set(self.now_ms.get_untracked());
        self.save_workspace();
    }

    /// Sets 12-hour vs 24-hour clock display.
    pub(crate) fn set_h24(&self, h24: bool) {
        self.settings.update(|s| s.h24 = h24);
        self.save_workspace();
    }

    /// Toggles alert chime playback on or off.
    pub(crate) fn toggle_sound(&self) {
        let enabled = !self.settings.with_untracked(|s| s.sound_enabled);
        self.settings.update(|s| s.sound_enabled = enabled);
        if enabled {
            self.play_chime();
        }
        self.save_workspace();
    }

    /// Updates default Focus session length in minutes.
    pub(crate) fn set_focus_minutes(&self, minutes: u16) {
        let clamped = minutes.clamp(1, 240);
        self.mutate(Some("Saved"), || {
            self.settings.update(|s| s.focus_minutes = clamped);
            let should_reset = self.focus.with_untracked(|f| !f.is_used() && f.mode == 0);
            if should_reset {
                let secs = u64::from(clamped) * 60;
                self.focus.update(|f| {
                    f.length_secs = secs;
                    f.left_ms = (secs as i64) * 1_000;
                });
            }
        });
    }

    /// Updates weekly time-logged goal in hours.
    pub(crate) fn set_weekly_goal_hours(&self, hours: u16) {
        let clamped = hours.clamp(1, 168);
        self.mutate(Some("Saved"), || {
            self.settings.update(|s| s.weekly_goal_hours = clamped);
        });
    }

    /// Plays the soft horological alert chime when sound is enabled.
    pub(crate) fn play_chime(&self) {
        if self.settings.with_untracked(|s| s.sound_enabled) {
            play_chime_preset(ChimePreset::BreakBell, 0.85);
        }
    }

    /// Looks up a project by id, falling back to the first project.
    #[must_use]
    pub(crate) fn project_by_id(&self, id: &str) -> ProjectItem {
        self.projects.with(|list| {
            list.iter()
                .find(|p| p.id == id)
                .or_else(|| list.first())
                .cloned()
                .unwrap_or_else(|| ProjectItem {
                    id: "work".to_owned(),
                    title: "Work".to_owned(),
                    tone: ProjectTone::Sky,
                    icon: "BriefcaseBusiness".to_owned(),
                })
        })
    }

    /// Looks up a task by id.
    #[must_use]
    pub(crate) fn task_by_id(&self, id: &str) -> Option<TaskItem> {
        self.tasks
            .with(|list| list.iter().find(|t| t.id == id).cloned())
    }

    /// Returns scheduled tasks for `day_iso`, sorted by start minute.
    #[must_use]
    pub(crate) fn planned_tasks(&self, day_iso: &str) -> Vec<TaskItem> {
        self.tasks.with(|list| {
            let mut items: Vec<TaskItem> = list
                .iter()
                .filter(|t| t.day == day_iso && t.start_min.is_some())
                .cloned()
                .collect();
            items.sort_by_key(|t| t.start_min.unwrap_or(1440));
            items
        })
    }

    /// Returns unscheduled tasks for `day_iso`, open items before completed items.
    #[must_use]
    pub(crate) fn backlog_tasks(&self, day_iso: &str) -> Vec<TaskItem> {
        self.tasks.with(|list| {
            let mut items: Vec<TaskItem> = list
                .iter()
                .filter(|t| t.day == day_iso && t.start_min.is_none())
                .cloned()
                .collect();
            items.sort_by_key(|t| t.done);
            items
        })
    }

    /// Count of open tasks scheduled or due today (shown as the badge on `Tasks` in the rail).
    #[must_use]
    pub(crate) fn open_today_count(&self) -> usize {
        let today = self.today.get();
        self.tasks
            .with(|list| list.iter().filter(|t| t.day == today && !t.done).count())
    }

    /// Finds the next non-overlapping free time slot on `day_iso` starting at 9:00 AM (`540`).
    #[must_use]
    pub(crate) fn next_free_slot(&self, day_iso: &str, len_min: u16) -> u16 {
        let len = len_min.clamp(1, 1440);
        let mut cursor = 540_u16;
        for t in self.planned_tasks(day_iso) {
            let start = t.start_min.unwrap_or(0);
            if start >= cursor.saturating_add(len) {
                break;
            }
            cursor = cursor.max(start.saturating_add(t.len_min));
        }
        if cursor.saturating_add(len) <= 1440 {
            cursor
        } else {
            1440_u16.saturating_sub(len)
        }
    }

    /// Wraps a user mutation with Undo snapshot capture, vault persistence, and optional snackbar toast.
    pub(crate) fn mutate(&self, message: Option<&str>, f: impl FnOnce()) {
        self.undo_snapshot.set(Some(self.snapshot()));
        f();
        self.save_workspace();
        if let Some(msg) = message
            && !msg.is_empty()
        {
            self.notify(msg, true);
        }
    }

    /// Restores the last Undo snapshot and clears the snackbar.
    pub(crate) fn undo(&self) {
        if let Some(prev) = self.undo_snapshot.get_untracked() {
            self.undo_snapshot.set(None);
            self.restore_snapshot(prev);
            self.toast.set(None);
        }
    }

    /// Displays a transient bottom snackbar toast (auto-hides after 4.8 seconds).
    pub(crate) fn notify(&self, message: impl Into<String>, can_undo: bool) {
        let expires = self.now_ms.get_untracked().saturating_add(4_800);
        self.toast.set(Some(ToastState {
            message: message.into(),
            can_undo,
            expires_at_ms: expires,
        }));
    }

    /// Opens a centered modal dialog.
    pub(crate) fn open_dialog(&self, kind: DialogKind) {
        self.dialog.set(Some(kind));
    }

    /// Closes any currently open modal dialog.
    pub(crate) fn close_dialog(&self) {
        self.dialog.set(None);
    }

    /// Toggles completion state of a task.
    pub(crate) fn toggle_task_done(&self, task_id: &str) {
        let mut became_done = false;
        self.mutate(None, || {
            self.tasks.update(|list| {
                if let Some(t) = list.iter_mut().find(|t| t.id == task_id) {
                    t.done = !t.done;
                    became_done = t.done;
                }
            });
        });
        self.notify(
            if became_done {
                "Task completed"
            } else {
                "Task reopened"
            },
            true,
        );
    }

    /// Creates or updates a task.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upsert_task(
        &self,
        task_id: Option<&str>,
        title: String,
        project_id: String,
        day: String,
        start_min: Option<u16>,
        len_min: u16,
        note: String,
    ) {
        let is_edit = task_id.is_some();
        let has_start = start_min.is_some();
        let msg = if is_edit {
            "Changes saved"
        } else if has_start {
            "Time block added"
        } else {
            "Task added"
        };
        let new_id = if is_edit {
            String::new()
        } else {
            self.alloc_id("task")
        };
        self.mutate(Some(msg), || {
            self.tasks.update(|list| {
                if let Some(existing_id) = task_id
                    && let Some(t) = list.iter_mut().find(|t| t.id == existing_id)
                {
                    if t.project_id != project_id {
                        t.icon.clear();
                    }
                    t.title = title;
                    t.project_id = project_id;
                    t.day = day.clone();
                    t.start_min = start_min;
                    t.len_min = len_min;
                    t.note = note;
                } else {
                    list.insert(
                        0,
                        TaskItem {
                            id: new_id,
                            title,
                            project_id,
                            day: day.clone(),
                            start_min,
                            len_min,
                            done: false,
                            icon: String::new(),
                            note,
                        },
                    );
                }
            });
            let active_nav = self.nav.get_untracked();
            if matches!(active_nav, NavSection::Today | NavSection::Calendar) {
                self.selected_day.set(day);
            } else if active_nav == NavSection::Tasks {
                self.task_filter.set(TaskFilter::All);
            }
        });
    }

    /// Permanently removes a task (undoable via toast).
    pub(crate) fn delete_task(&self, task_id: &str) {
        self.mutate(Some("Task deleted"), || {
            self.tasks.update(|list| list.retain(|t| t.id != task_id));
            self.focus.update(|f| {
                if f.task_id == task_id {
                    f.task_id.clear();
                }
            });
        });
    }

    /// Parses natural-language quick input (`Review draft tomorrow at 2pm for 45m`) and adds a task.
    pub(crate) fn add_quick_task(&self, input: &str) -> Result<(), String> {
        let default_day = self.selected_day.get_untracked();
        let default_proj = self
            .project_filter
            .get_untracked()
            .unwrap_or_else(|| "work".to_owned());
        let parsed = parse_quick_task(input, &default_day, &default_proj)?;
        let h24 = self.settings.with_untracked(|s| s.h24);
        let msg = match parsed.start_min {
            Some(m) => format!(
                "Added for {} at {}",
                format_short_date(&parsed.day),
                format_time_of_day(Some(m), h24)
            ),
            None => format!("Added for {}", format_short_date(&parsed.day)),
        };
        let new_id = self.alloc_id("task");
        self.mutate(Some(&msg), || {
            self.tasks.update(|list| {
                list.insert(
                    0,
                    TaskItem {
                        id: new_id,
                        title: parsed.title,
                        project_id: parsed.project_id,
                        day: parsed.day,
                        start_min: parsed.start_min,
                        len_min: parsed.len_min,
                        done: false,
                        icon: String::new(),
                        note: String::new(),
                    },
                );
            });
        });
        Ok(())
    }

    /// Creates a new project and navigates to its filtered task list.
    pub(crate) fn add_project(&self, title: String, tone: ProjectTone) -> Result<(), String> {
        let trimmed = title.trim().to_owned();
        if trimmed.is_empty() {
            return Err("Enter a name.".to_owned());
        }
        let exists = self
            .projects
            .with_untracked(|list| list.iter().any(|p| p.title.eq_ignore_ascii_case(&trimmed)));
        if exists {
            return Err("Use a different project name.".to_owned());
        }
        let pid = self.alloc_id("proj");
        self.mutate(Some("Project created"), || {
            self.projects.update(|list| {
                list.push(ProjectItem {
                    id: pid.clone(),
                    title: trimmed,
                    tone,
                    icon: "Folder".to_owned(),
                });
            });
            self.nav.set(NavSection::Tasks);
            self.project_filter.set(Some(pid));
            self.task_filter.set(TaskFilter::All);
        });
        Ok(())
    }

    /// Toggles a habit completion check for `day_iso` (ignoring future dates).
    pub(crate) fn toggle_habit_check(&self, habit_id: &str, day_iso: &str) {
        let today = self.today.get_untracked();
        if day_iso > today.as_str() {
            return;
        }
        self.mutate(None, || {
            self.habits.update(|list| {
                if let Some(h) = list.iter_mut().find(|h| h.id == habit_id) {
                    if let Some(pos) = h.checks.iter().position(|d| d == day_iso) {
                        h.checks.remove(pos);
                    } else {
                        h.checks.push(day_iso.to_owned());
                        h.checks.sort();
                    }
                }
            });
        });
    }

    /// Creates or renames a daily habit.
    pub(crate) fn upsert_habit(&self, habit_id: Option<&str>, title: String) {
        let new_id = if habit_id.is_some() {
            String::new()
        } else {
            self.alloc_id("hab")
        };
        self.mutate(Some("Saved"), || {
            self.habits.update(|list| {
                if let Some(existing_id) = habit_id
                    && let Some(h) = list.iter_mut().find(|h| h.id == existing_id)
                {
                    h.title = title;
                } else {
                    list.push(HabitItem {
                        id: new_id,
                        title,
                        checks: Vec::new(),
                    });
                }
            });
        });
    }

    /// Removes a daily habit.
    pub(crate) fn delete_habit(&self, habit_id: &str) {
        self.mutate(Some("Habit deleted"), || {
            self.habits.update(|list| list.retain(|h| h.id != habit_id));
        });
    }

    /// Switches Focus Studio mode (`0` = Focus, `1` = Short break, `2` = Long break).
    pub(crate) fn set_focus_mode(&self, mode: u8) {
        let default_focus = self.settings.with_untracked(|s| s.focus_minutes);
        let mins = match mode {
            1 => 5_u64,
            2 => 15_u64,
            _ => u64::from(default_focus),
        };
        let secs = mins * 60;
        self.focus.update(|f| {
            f.mode = mode.min(2);
            f.length_secs = secs;
            f.left_ms = (secs as i64) * 1_000;
            f.running_since_ms = None;
        });
        self.save_workspace();
    }

    /// Applies an explicit Focus timer duration in minutes (resets current countdown).
    pub(crate) fn set_focus_duration_minutes(&self, minutes: u16) {
        let secs = u64::from(minutes.clamp(1, 240)) * 60;
        self.mutate(Some("Saved"), || {
            self.focus.update(|f| {
                f.length_secs = secs;
                f.left_ms = (secs as i64) * 1_000;
                f.running_since_ms = None;
            });
        });
    }

    /// Selects the active Focus task (logging elapsed time first if switching mid-session).
    pub(crate) fn set_focus_task(&self, task_id: String) {
        let (used, same, active) = self
            .focus
            .with_untracked(|f| (f.is_used(), f.task_id == task_id, f.is_running()));
        if used && !same {
            self.finish_focus(false);
            let now = self.now_ms.get_untracked();
            self.focus.update(|f| {
                f.task_id = task_id;
                f.mode = 0;
                if active {
                    f.running_since_ms = Some(now);
                }
            });
        } else {
            self.focus.update(|f| f.task_id = task_id);
        }
        self.save_workspace();
    }

    /// Updates the Focus ambient sound (`Off`, `Brown noise`, `White noise`).
    pub(crate) fn set_focus_sound(&self, sound: FocusSound) {
        self.focus.update(|f| f.sound = sound);
        self.save_workspace();
    }

    /// Starts, resumes, or pauses the active Focus timer.
    pub(crate) fn toggle_focus_play(&self) {
        let now = self.now_ms.get_untracked();
        self.focus.update(|f| {
            if f.running_since_ms.is_some() {
                f.left_ms = f.remaining_ms(now);
                f.running_since_ms = None;
            } else {
                if f.left_ms <= 0 {
                    f.left_ms = (f.length_secs as i64) * 1_000;
                }
                f.running_since_ms = Some(now);
            }
        });
        self.save_workspace();
    }

    /// Resets the current Focus countdown back to its configured duration.
    pub(crate) fn reset_focus(&self) {
        self.focus.update(|f| {
            f.left_ms = (f.length_secs as i64) * 1_000;
            f.running_since_ms = None;
        });
        self.save_workspace();
    }

    /// Prompts to finish & log the active Focus session (with optional task completion).
    pub(crate) fn request_finish_focus(&self) {
        let now = self.now_ms.get_untracked();
        let f = self.focus.get_untracked();
        let can_complete_task = f.mode == 0 && self.task_by_id(&f.task_id).is_some();
        let message = if f.mode != 0 {
            "End this break now.".to_owned()
        } else {
            let elapsed = if f.is_used() { f.elapsed_ms(now) } else { 0 };
            format!("Save {} to your time log.", format_clock_ms(elapsed, true))
        };
        let ok_label = if f.mode != 0 {
            "End break"
        } else {
            "Save time"
        };
        self.open_dialog(DialogKind::Confirm {
            title: "Finish session?".to_owned(),
            message,
            ok_label: ok_label.to_owned(),
            action: ConfirmAction::FinishFocusSession { can_complete_task },
        });
    }

    /// Switches Focus mode (`Focus`, `Short break`, `Long break`), prompting first if time has elapsed.
    pub(crate) fn request_focus_mode(&self, mode: u8) {
        let current = self.focus.get_untracked();
        if current.mode == mode {
            return;
        }
        if current.is_used() {
            self.open_dialog(DialogKind::Confirm {
                title: "Change timer?".to_owned(),
                message: "This saves the elapsed work and starts a fresh countdown.".to_owned(),
                ok_label: "Change".to_owned(),
                action: ConfirmAction::ChangeFocusMode(mode),
            });
            return;
        }
        self.set_focus_mode(mode);
    }

    /// Finishes the Focus session, logging elapsed focus time into `logs` and resetting the dial.
    pub(crate) fn finish_focus(&self, mark_task_done: bool) {
        let now = self.now_ms.get_untracked();
        let f = self.focus.get_untracked();
        let elapsed_ms = f.elapsed_ms(now);
        let task = self.task_by_id(&f.task_id);
        let default_focus = self.settings.with_untracked(|s| s.focus_minutes);
        let reset_secs = u64::from(default_focus) * 60;
        let label = if f.mode != 0 {
            "Break ended".to_owned()
        } else {
            format!("Logged {}", format_clock_ms(elapsed_ms, true))
        };

        self.mutate(Some(&label), || {
            if f.mode == 0 && elapsed_ms > 0 {
                let title = task
                    .as_ref()
                    .map_or_else(|| "Focus session".to_owned(), |t| t.title.clone());
                let project_id = task
                    .as_ref()
                    .map_or_else(|| "work".to_owned(), |t| t.project_id.clone());
                let task_id = task.as_ref().map_or_else(String::new, |t| t.id.clone());
                self.push_log_at(
                    title,
                    project_id,
                    elapsed_ms,
                    task_id,
                    now.saturating_sub(elapsed_ms),
                );
            }
            if mark_task_done
                && f.mode == 0
                && let Some(ref t) = task
            {
                let tid = t.id.clone();
                self.tasks.update(|list| {
                    if let Some(item) = list.iter_mut().find(|x| x.id == tid) {
                        item.done = true;
                    }
                });
            }
            self.focus.update(|st| {
                st.mode = 0;
                st.task_id = if mark_task_done {
                    String::new()
                } else {
                    f.task_id.clone()
                };
                st.length_secs = reset_secs;
                st.left_ms = (reset_secs as i64) * 1_000;
                st.running_since_ms = None;
                st.sound = FocusSound::Off;
            });
        });
    }

    /// Starts Focus for `task_id`, prompting to log & switch if another focus session is underway.
    pub(crate) fn start_focus_for_task(&self, task_id: &str) {
        let f = self.focus.get_untracked();
        if f.task_id == task_id && f.is_used() {
            self.go(NavSection::Focus);
            return;
        }
        if f.is_used() {
            self.open_dialog(DialogKind::Confirm {
                title: "Switch tasks?".to_owned(),
                message: "The time already spent in focus will go into your time log.".to_owned(),
                ok_label: "Switch task".to_owned(),
                action: ConfirmAction::SwitchFocusTask(task_id.to_owned()),
            });
            return;
        }
        self.switch_focus_to_task(task_id);
    }

    /// Immediately logs any prior focus progress and starts focusing on `task_id`.
    pub(crate) fn switch_focus_to_task(&self, task_id: &str) {
        if self.focus.with_untracked(FocusState::is_used) {
            self.finish_focus(false);
        }
        let now = self.now_ms.get_untracked();
        let secs = u64::from(self.settings.with_untracked(|s| s.focus_minutes)) * 60;
        self.focus.update(|f| {
            f.task_id = task_id.to_owned();
            f.mode = 0;
            f.length_secs = secs;
            f.left_ms = (secs as i64) * 1_000;
            f.running_since_ms = Some(now);
        });
        self.go(NavSection::Focus);
        self.save_workspace();
    }

    /// Toggles Focus Studio Immersive fullscreen view.
    pub(crate) fn toggle_full_focus(&self) {
        self.focus.update(|f| f.full_focus = !f.full_focus);
    }

    /// Starts a concurrent time-log counter (optionally synced to the first running counter's elapsed start).
    pub(crate) fn start_running_counter(
        &self,
        task_id: Option<String>,
        title: String,
        project_id: String,
        sync_with_first: bool,
    ) -> Result<(), String> {
        let key = task_id.unwrap_or_else(|| self.alloc_id("act"));
        let already = self
            .running
            .with_untracked(|list| list.iter().any(|r| r.task_id == key));
        if already {
            return Err("Already tracking this task.".to_owned());
        }
        let now = self.now_ms.get_untracked();
        let (bank_ms, started_ms) = if sync_with_first {
            self.running.with_untracked(|list| {
                list.first()
                    .map_or((0, now), |first| (first.elapsed_ms(now), first.started_ms))
            })
        } else {
            (0, now)
        };
        self.mutate(Some("Counter started"), || {
            self.running.update(|list| {
                list.push(RunningCounter {
                    task_id: key,
                    title,
                    project_id,
                    bank_ms,
                    running_since_ms: Some(now),
                    started_ms,
                });
            });
            self.nav.set(NavSection::TimeLog);
            self.selected_day.set(self.today.get_untracked());
            self.project_filter.set(None);
        });
        Ok(())
    }

    /// Pauses or resumes one active running counter.
    pub(crate) fn toggle_running_counter(&self, task_id: &str) {
        let now = self.now_ms.get_untracked();
        self.running.update(|list| {
            if let Some(c) = list.iter_mut().find(|r| r.task_id == task_id) {
                if c.running_since_ms.is_some() {
                    c.bank_ms = c.elapsed_ms(now);
                    c.running_since_ms = None;
                } else {
                    c.running_since_ms = Some(now);
                }
            }
        });
        self.save_workspace();
    }

    /// Stops one running counter and commits its duration to `logs`.
    pub(crate) fn stop_running_counter(&self, task_id: &str) {
        let now = self.now_ms.get_untracked();
        let found = self
            .running
            .with_untracked(|list| list.iter().find(|r| r.task_id == task_id).cloned());
        let Some(counter) = found else {
            return;
        };
        let ms = counter.elapsed_ms(now);
        self.mutate(Some("Logged time"), || {
            self.push_log_at(
                counter.title,
                counter.project_id,
                ms,
                counter.task_id.clone(),
                counter.started_ms,
            );
            self.running
                .update(|list| list.retain(|r| r.task_id != task_id));
        });
    }

    /// Stops all concurrent running counters and commits every entry to `logs`.
    pub(crate) fn stop_all_running_counters(&self) {
        let now = self.now_ms.get_untracked();
        let active = self.running.get_untracked();
        if active.is_empty() {
            return;
        }
        self.mutate(Some("All counters stopped"), || {
            for counter in active {
                let ms = counter.elapsed_ms(now);
                self.push_log_at(
                    counter.title,
                    counter.project_id,
                    ms,
                    counter.task_id,
                    counter.started_ms,
                );
            }
            self.running.set(Vec::new());
        });
    }

    /// Creates or edits a manual time log entry.
    pub(crate) fn upsert_time_log(
        &self,
        log_id: Option<&str>,
        title: String,
        project_id: String,
        day: String,
        start_min: u16,
        minutes: u16,
    ) {
        let ms = i64::from(minutes.max(1)).saturating_mul(60_000);
        let new_id = if log_id.is_some() {
            String::new()
        } else {
            self.alloc_id("log")
        };
        self.mutate(Some("Saved"), || {
            self.logs.update(|list| {
                if let Some(existing_id) = log_id
                    && let Some(item) = list.iter_mut().find(|x| x.id == existing_id)
                {
                    item.title = title;
                    item.project_id = project_id;
                    item.day = day.clone();
                    item.start_min = start_min;
                    item.duration_ms = ms;
                } else {
                    list.push(TimeLogItem {
                        id: new_id,
                        day: day.clone(),
                        project_id,
                        title,
                        task_id: String::new(),
                        start_min,
                        duration_ms: ms,
                    });
                }
            });
            self.selected_day.set(day);
        });
    }

    /// Deletes a logged time entry.
    pub(crate) fn delete_time_log(&self, log_id: &str) {
        self.mutate(Some("Entry deleted"), || {
            self.logs.update(|list| list.retain(|l| l.id != log_id));
        });
    }

    /// Adds a new countdown timer card.
    pub(crate) fn add_countdown_timer(&self, title: String, total_secs: u64) {
        let secs = total_secs.max(1);
        let tid = self.alloc_id("tmr");
        self.mutate(Some("Saved"), || {
            self.timers.update(|list| {
                list.push(CountdownTimer {
                    id: tid,
                    title,
                    length_secs: secs,
                    left_ms: (secs as i64) * 1_000,
                    running_since_ms: None,
                });
            });
            self.timers_tab.set(TimersTab::Countdowns);
        });
    }

    /// Starts, pauses, or restarts a countdown timer.
    pub(crate) fn toggle_countdown_timer(&self, timer_id: &str) {
        let now = self.now_ms.get_untracked();
        self.timers.update(|list| {
            if let Some(t) = list.iter_mut().find(|x| x.id == timer_id) {
                if t.running_since_ms.is_some() {
                    t.left_ms = t.remaining_ms(now);
                    t.running_since_ms = None;
                } else {
                    if t.left_ms <= 0 {
                        t.left_ms = (t.length_secs as i64) * 1_000;
                    }
                    t.running_since_ms = Some(now);
                }
            }
        });
        self.save_workspace();
    }

    /// Resets a countdown timer back to its full length.
    pub(crate) fn reset_countdown_timer(&self, timer_id: &str) {
        self.timers.update(|list| {
            if let Some(t) = list.iter_mut().find(|x| x.id == timer_id) {
                t.left_ms = (t.length_secs as i64) * 1_000;
                t.running_since_ms = None;
            }
        });
        self.save_workspace();
    }

    /// Deletes a countdown timer card.
    pub(crate) fn delete_countdown_timer(&self, timer_id: &str) {
        self.mutate(Some("Timer removed"), || {
            self.timers.update(|list| list.retain(|x| x.id != timer_id));
        });
    }

    /// Starts or pauses the stopwatch.
    pub(crate) fn toggle_stopwatch(&self) {
        let now = self.now_ms.get_untracked();
        self.stopwatch.update(|sw| {
            if sw.running_since_ms.is_some() {
                sw.bank_ms = sw.elapsed_ms(now);
                sw.running_since_ms = None;
            } else {
                sw.running_since_ms = Some(now);
            }
        });
        self.save_workspace();
    }

    /// Records a lap timestamp on the running stopwatch.
    pub(crate) fn lap_stopwatch(&self) {
        let now = self.now_ms.get_untracked();
        self.stopwatch.update(|sw| {
            if sw.running_since_ms.is_some() {
                let t = sw.elapsed_ms(now);
                sw.laps.push(t);
            }
        });
        self.save_workspace();
    }

    /// Resets the stopwatch and clears recorded laps.
    pub(crate) fn reset_stopwatch(&self) {
        self.stopwatch.set(StopwatchState::default());
        self.save_workspace();
    }

    /// Returns `true` when two [`WorldCity`] entries represent the same city
    /// (matching ID, or matching city name and IANA timezone for seeded cities).
    #[must_use]
    pub(crate) fn same_world_city(a: &WorldCity, b: &WorldCity) -> bool {
        a.id == b.id || (a.zone == b.zone && a.name.eq_ignore_ascii_case(&b.name))
    }

    /// Adds a city to the World Clock shelf if that exact city is not already pinned.
    pub(crate) fn add_world_city(&self, city: WorldCity) {
        let existing_id = self.world_cities.with_untracked(|list| {
            list.iter()
                .find(|c| Self::same_world_city(c, &city))
                .map(|c| c.id.clone())
        });
        if let Some(id) = existing_id {
            self.map_active_city.set(Some(id));
            self.notify("City already added", false);
            return;
        }
        let cid = city.id.clone();
        self.mutate(Some("City added"), || {
            self.world_cities.update(|list| list.push(city));
            self.map_active_city.set(Some(cid));
        });
    }

    /// Removes a city from the World Clock shelf.
    pub(crate) fn remove_world_city(&self, city_id: &str) {
        self.mutate(Some("City removed"), || {
            self.world_cities
                .update(|list| list.retain(|c| c.id != city_id));
            if self.map_active_city.get_untracked().as_deref() == Some(city_id) {
                self.map_active_city.set(None);
            }
        });
    }

    /// Starts downloading (or assembling from local repo shards) the verified 5.09M-place
    /// Part 1 extended world atlas into the app's working directory on a background thread.
    pub(crate) fn start_download_part1_atlas(&self) {
        if matches!(
            self.extended_atlas.get_untracked(),
            ExtendedAtlasStatus::Downloading { .. }
        ) {
            return;
        }
        let initial = ExtendedAtlasStatus::Downloading {
            percent: 0,
            detail: "Preparing extended world atlas download...".to_owned(),
        };
        self.extended_atlas.set(initial.clone());
        if let Ok(mut slot) = ATLAS_DOWNLOAD_PROGRESS.lock() {
            *slot = Some(initial);
        }

        std::thread::spawn(|| {
            let outcome = download_part1_atlas(|percent, detail| {
                if let Ok(mut slot) = ATLAS_DOWNLOAD_PROGRESS.lock() {
                    *slot = Some(ExtendedAtlasStatus::Downloading { percent, detail });
                }
            });
            let final_status = match outcome {
                Ok(path) => ExtendedAtlasStatus::Installed {
                    path,
                    places: available_place_count(),
                },
                Err(err) => ExtendedAtlasStatus::Error(err),
            };
            if let Ok(mut slot) = ATLAS_DOWNLOAD_PROGRESS.lock() {
                *slot = Some(final_status);
            }
        });
    }

    /// Prompts for a local `.ecatlas` file, verifies SHA-256, and installs it into the app directory.
    pub(crate) fn import_part1_atlas_from_dialog(&self) {
        let store = *self;
        spawn(async move {
            let dialog = OpenDialog::files()
                .title("Select Ecclesia Extended World Atlas (.ecatlas)")
                .filter(FileFilter::new("Ecclesia World Atlas", ["ecatlas"]));
            match pick_paths(dialog).await {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.first() {
                        match install_part1_from_file(path) {
                            Ok(dest) => {
                                let places = available_place_count();
                                store
                                    .extended_atlas
                                    .set(ExtendedAtlasStatus::Installed { path: dest, places });
                                store.notify(
                                    format!("Extended atlas loaded ({places} places offline)"),
                                    false,
                                );
                            }
                            Err(msg) => {
                                store
                                    .extended_atlas
                                    .set(ExtendedAtlasStatus::Error(msg.clone()));
                                store.notify(msg, false);
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(msg) => {
                    store.notify(msg, false);
                }
            }
        });
    }

    /// Removes the downloaded Part 1 extended world atlas from disk and reverts to built-in 81,943 cities.
    pub(crate) fn remove_extended_atlas(&self) {
        match remove_part1_atlas() {
            Ok(()) => {
                self.extended_atlas.set(ExtendedAtlasStatus::NotInstalled);
                self.notify("Extended world atlas removed", false);
            }
            Err(msg) => {
                self.notify(msg, false);
            }
        }
    }

    /// Creates or updates a reminder item.
    pub(crate) fn upsert_reminder(&self, mut rem: ReminderItem) {
        if rem.id.is_empty() {
            rem.id = self.alloc_id("rem");
        }
        if rem.rules.is_empty() {
            rem.rules = notification_defaults(rem.kind);
        }
        self.mutate(Some("Reminder saved"), || {
            self.reminders.update(|list| {
                if let Some(existing) = list.iter_mut().find(|r| r.id == rem.id) {
                    *existing = rem;
                } else {
                    list.push(rem);
                }
            });
        });
    }

    /// Toggles completion state of a reminder (and linked task if present).
    pub(crate) fn toggle_reminder_done(&self, reminder_id: &str) {
        let linked_task = self.reminders.with_untracked(|list| {
            list.iter()
                .find(|r| r.id == reminder_id)
                .and_then(|r| r.task_id.clone())
        });
        if let Some(tid) = linked_task {
            self.toggle_task_done(&tid);
            return;
        }
        self.mutate(Some("Reminder updated"), || {
            self.reminders.update(|list| {
                if let Some(r) = list.iter_mut().find(|x| x.id == reminder_id) {
                    r.done = !r.done;
                    if r.done {
                        r.snooze_at_ms = None;
                        r.snooze_day = None;
                    }
                }
            });
        });
    }

    /// Skips a single occurrence of a repeating reminder.
    pub(crate) fn skip_reminder_occurrence(&self, reminder_id: &str, day_iso: &str) {
        self.mutate(Some("Occurrence skipped"), || {
            self.reminders.update(|list| {
                if let Some(r) = list.iter_mut().find(|x| x.id == reminder_id) {
                    if !r.skips.iter().any(|d| d == day_iso) {
                        r.skips.push(day_iso.to_owned());
                    }
                    r.snooze_at_ms = None;
                    r.snooze_day = None;
                }
            });
        });
    }

    /// Snoozes a reminder by `minutes` minutes.
    pub(crate) fn snooze_reminder(&self, reminder_id: &str, day_iso: &str, minutes: u32) {
        let target_ms = self
            .now_ms
            .get_untracked()
            .saturating_add(i64::from(minutes).saturating_mul(60_000));
        self.reminders.update(|list| {
            if let Some(r) = list.iter_mut().find(|x| x.id == reminder_id) {
                r.snooze_at_ms = Some(target_ms);
                r.snooze_day = Some(day_iso.to_owned());
            }
        });
        self.close_dialog();
        self.notify(format!("Snoozed {minutes} min"), false);
        self.save_workspace();
    }

    /// Deletes a reminder.
    pub(crate) fn delete_reminder(&self, reminder_id: &str) {
        self.mutate(Some("Reminder deleted"), || {
            self.reminders
                .update(|list| list.retain(|x| x.id != reminder_id));
        });
    }

    /// Clears all sample tasks, logs, habits, reminders, and timers (keeping default projects & preferences).
    pub(crate) fn clear_sample_data(&self) {
        let settings = self.settings.get_untracked();
        let phrase = self.recovery_phrase.get_untracked();
        let fresh = empty_snapshot(phrase, settings);
        self.undo_snapshot.set(Some(self.snapshot()));
        self.restore_snapshot(fresh);
        clear_workspace_snapshot();
        self.save_workspace();
        self.notify("Sample data cleared", true);
    }

    /// Clears all tasks (and linked task reminders' task references) with Undo support.
    pub(crate) fn clear_tasks(&self) {
        self.undo_snapshot.set(Some(self.snapshot()));
        self.tasks.set(Vec::new());
        self.focus.update(|f| f.task_id.clear());
        self.save_workspace();
        self.notify("All tasks cleared", true);
    }

    /// Clears all reminders with Undo support.
    pub(crate) fn clear_reminders(&self) {
        self.undo_snapshot.set(Some(self.snapshot()));
        self.reminders.set(Vec::new());
        self.save_workspace();
        self.notify("All reminders cleared", true);
    }

    /// Clears all habits with Undo support.
    pub(crate) fn clear_habits(&self) {
        self.undo_snapshot.set(Some(self.snapshot()));
        self.habits.set(Vec::new());
        self.save_workspace();
        self.notify("All habits cleared", true);
    }

    /// Clears all time logs and active running counters with Undo support.
    pub(crate) fn clear_logs(&self) {
        self.undo_snapshot.set(Some(self.snapshot()));
        self.logs.set(Vec::new());
        self.running.set(Vec::new());
        self.save_workspace();
        self.notify("All time logs cleared", true);
    }

    /// Clears all countdown timers with Undo support.
    pub(crate) fn clear_timers(&self) {
        self.undo_snapshot.set(Some(self.snapshot()));
        self.timers.set(Vec::new());
        self.save_workspace();
        self.notify("All timers cleared", true);
    }

    /// Restores the full v3 demo dataset.
    pub(crate) fn restore_demo_data(&self) {
        let now = self.now_ms.get_untracked();
        let today = self.today.get_untracked();
        let mut demo = seed_snapshot(&today, now);
        demo.settings = self.settings.get_untracked();
        demo.recovery_phrase = self.recovery_phrase.get_untracked();
        self.undo_snapshot.set(Some(self.snapshot()));
        self.restore_snapshot(demo);
        self.notify("Demo data restored", true);
    }

    /// Exports the currently selected week's time logs as RFC 4180 CSV with formula-injection protection.
    #[must_use]
    pub(crate) fn export_week_csv(&self) -> String {
        let start = monday_of_iso(&self.selected_day.get_untracked());
        let dates = week_days_iso(&start);
        let mut out = String::from("Date,Task,Project,Start,Seconds\r\n");
        let logs = self.logs.get_untracked();
        for entry in logs.iter().filter(|l| dates.contains(&l.day)) {
            let proj = self.project_by_id(&entry.project_id).title;
            let start_s = format_hm(entry.start_min);
            let secs = (entry.duration_ms.max(0) / 1_000).to_string();
            let fields = [
                entry.day.as_str(),
                entry.title.as_str(),
                proj.as_str(),
                start_s.as_str(),
                secs.as_str(),
            ];
            for (idx, field) in fields.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push('"');
                let trimmed = field.trim_start();
                if trimmed.starts_with(['=', '+', '-', '@']) {
                    out.push('\'');
                }
                out.push_str(&field.replace('"', "\"\""));
                out.push('"');
            }
            out.push_str("\r\n");
        }
        out
    }

    /// Executes the deferred action from a confirmation modal dialog.
    pub(crate) fn execute_confirm(&self, action: ConfirmAction) {
        self.close_dialog();
        match action {
            ConfirmAction::SwitchFocusTask(tid) => self.switch_focus_to_task(&tid),
            ConfirmAction::FinishFocusSession { .. } => self.finish_focus(false),
            ConfirmAction::ChangeFocusMode(mode) => {
                self.finish_focus(false);
                self.set_focus_mode(mode);
            }
            ConfirmAction::ClearSampleData => self.clear_sample_data(),
            ConfirmAction::ClearTasks => self.clear_tasks(),
            ConfirmAction::ClearReminders => self.clear_reminders(),
            ConfirmAction::ClearHabits => self.clear_habits(),
            ConfirmAction::ClearLogs => self.clear_logs(),
            ConfirmAction::ClearTimers => self.clear_timers(),
            ConfirmAction::RestoreDemoData => self.restore_demo_data(),
        }
    }

    /// Periodic live clock tick (invoked from `shell.rs` interval):
    /// updates `now_ms`, handles midnight rollover, auto-expires toast, completes finished
    /// focus / countdown timers, and triggers due reminder notifications.
    pub(crate) fn tick(&self) {
        let now = now_ms();
        self.now_ms.set(now);

        // Automatic Home / Focus scene slideshow loop (5s, 10s, 15s, 30s, 1m, 5m)
        let loop_secs = self.settings.with_untracked(|s| s.scene_loop_secs);
        if loop_secs > 0 {
            let interval_ms = i64::from(loop_secs) * 1_000;
            let last = self.scene_last_swap_ms.get_untracked();
            if now.saturating_sub(last) >= interval_ms {
                let scope = self.settings.with_untracked(|s| s.scene_loop_scope);
                let next = self.active_scene.get_untracked().step_in_scope(scope, true);
                self.active_scene.set(next);
                self.scene_last_swap_ms.set(now);
            }
        }

        // Sync background Part 1 world atlas download progress onto the reactive UI thread
        if let Ok(mut slot) = ATLAS_DOWNLOAD_PROGRESS.try_lock()
            && let Some(status) = slot.take()
        {
            match &status {
                ExtendedAtlasStatus::Installed { places, .. } => {
                    self.notify(
                        format!("Extended world atlas ready ({places} places offline)"),
                        false,
                    );
                }
                ExtendedAtlasStatus::Error(msg) => {
                    self.notify(msg.clone(), false);
                }
                _ => {}
            }
            self.extended_atlas.set(status);
        }

        // Midnight date rollover
        let current_today = today_iso_at(now);
        let prev_today = self.today.get_untracked();
        if current_today != prev_today {
            if self.selected_day.get_untracked() == prev_today {
                self.selected_day.set(current_today.clone());
            }
            self.today.set(current_today);
        }

        // Auto-hide snackbar toast
        if let Some(t) = self.toast.get_untracked()
            && now >= t.expires_at_ms
        {
            self.toast.set(None);
        }

        // Focus timer completion
        let focus_finished = self
            .focus
            .with_untracked(|f| f.is_running() && f.remaining_ms(now) == 0);
        if focus_finished {
            let label = self.focus.with_untracked(|f| f.mode_label());
            self.finish_focus(false);
            self.ring_simple(format!("{label} finished"));
        }

        // Countdown timer completions
        let finished_timer: Option<(String, String)> = self.timers.with_untracked(|list| {
            list.iter()
                .find(|t| t.is_running() && t.remaining_ms(now) == 0)
                .map(|t| (t.id.clone(), t.title.clone()))
        });
        if let Some((tid, title)) = finished_timer {
            self.timers.update(|list| {
                if let Some(t) = list.iter_mut().find(|x| x.id == tid) {
                    t.left_ms = 0;
                    t.running_since_ms = None;
                }
            });
            self.save_workspace();
            self.ring_simple(title);
        }

        // Due reminder delivery
        self.deliver_due_reminders(now);
    }

    fn ring_simple(&self, title: String) {
        self.play_chime();
        if self.dialog.with_untracked(Option::is_none) {
            self.open_dialog(DialogKind::RingingAlert {
                title: "Time is up".to_owned(),
                subtitle: title,
                detail: String::new(),
                countdown: String::new(),
                reminder_id: None,
                reminder_day: None,
                icon: IconKind::BellRing,
                tone: None,
            });
        } else {
            self.notify(title, false);
        }
    }

    fn deliver_due_reminders(&self, now: i64) {
        let tasks = self.tasks.get_untracked();
        let h24 = self.settings.with_untracked(|s| s.h24);
        let mut fired: Option<(ReminderItem, String, String, i64, bool)> = None;

        self.reminders.update(|list| {
            for rem in list.iter_mut() {
                if reminder_is_done(rem, &tasks) {
                    continue;
                }
                let notices = reminder_due_notices(rem, now);
                if let Some((ms, target_day, label, is_snooze)) = notices.first()
                    && *ms <= now
                {
                    if rem.snooze_at_ms.is_some_and(|s| s <= now) {
                        rem.snooze_at_ms = None;
                        rem.snooze_day = None;
                    }
                    rem.cursor_ms = now;
                    if fired.is_none() {
                        fired = Some((
                            rem.clone(),
                            target_day.clone(),
                            label.clone(),
                            *ms,
                            *is_snooze,
                        ));
                    }
                }
            }
        });

        if let Some((rem, day_iso, label, notice_ms, is_snooze)) = fired {
            self.play_chime();
            self.save_workspace();
            if self.dialog.with_untracked(Option::is_none) {
                let kind_title = if is_snooze {
                    format!("Snoozed {}", rem.kind.label().to_lowercase())
                } else {
                    rem.kind.label().to_owned()
                };
                let subtitle = reminder_display_title(&rem, &tasks);
                let detail = format!(
                    "{} | {}",
                    format_long_date(&day_iso),
                    reminder_detail(&rem, &day_iso, h24)
                );
                let countdown = format!(
                    "{} | {} | {}",
                    label,
                    format_date_clock(notice_ms, h24),
                    time_to_reminder(&rem, &day_iso, now, false)
                );
                self.open_dialog(DialogKind::RingingAlert {
                    title: kind_title,
                    subtitle,
                    detail,
                    countdown,
                    reminder_id: Some(rem.id),
                    reminder_day: Some(day_iso),
                    icon: rem.kind.icon(),
                    tone: Some(rem.kind.tone()),
                });
            }
        }
    }

    fn push_log_at(
        &self,
        title: String,
        project_id: String,
        duration_ms: i64,
        task_id: String,
        started_ms: i64,
    ) {
        if duration_ms <= 0 {
            return;
        }
        let local = instant_to_local(AbsoluteInstant::from_utc_ms(started_ms));
        let day = format!("{:04}-{:02}-{:02}", local.year, local.month, local.day);
        let start_min = u16::from(local.hour) * 60 + u16::from(local.minute);
        let id = self.alloc_id("log");
        self.logs.update(|list| {
            list.push(TimeLogItem {
                id,
                day,
                project_id,
                title,
                task_id,
                start_min,
                duration_ms,
            });
        });
    }
}

// ============================================================================
// Seed & Default Workspace Builders (1:1 parity with v3 prototype seed())
// ============================================================================

fn generate_recovery_phrase() -> String {
    RecoveryMnemonic::generate(WordCount::Words24)
        .map(|m| m.phrase().to_owned())
        .unwrap_or_else(|_| {
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about".to_owned()
        })
}

fn default_projects() -> Vec<ProjectItem> {
    vec![
        ProjectItem {
            id: "research".to_owned(),
            title: "Research".to_owned(),
            tone: ProjectTone::Iris,
            icon: "FlaskConical".to_owned(),
        },
        ProjectItem {
            id: "work".to_owned(),
            title: "Work".to_owned(),
            tone: ProjectTone::Sky,
            icon: "BriefcaseBusiness".to_owned(),
        },
        ProjectItem {
            id: "writing".to_owned(),
            title: "Writing".to_owned(),
            tone: ProjectTone::Clay,
            icon: "PenLine".to_owned(),
        },
        ProjectItem {
            id: "personal".to_owned(),
            title: "Personal".to_owned(),
            tone: ProjectTone::Sea,
            icon: "Leaf".to_owned(),
        },
    ]
}

fn default_world_cities() -> Vec<WorldCity> {
    vec![
        WorldCity {
            id: "new-york".to_owned(),
            name: "New York".to_owned(),
            region: "United States".to_owned(),
            zone: "America/New_York".to_owned(),
            lat: 40.7128,
            lon: -74.0060,
        },
        WorldCity {
            id: "london".to_owned(),
            name: "London".to_owned(),
            region: "United Kingdom".to_owned(),
            zone: "Europe/London".to_owned(),
            lat: 51.5074,
            lon: -0.1278,
        },
        WorldCity {
            id: "lagos".to_owned(),
            name: "Lagos".to_owned(),
            region: "Nigeria".to_owned(),
            zone: "Africa/Lagos".to_owned(),
            lat: 6.5244,
            lon: 3.3792,
        },
        WorldCity {
            id: "tokyo".to_owned(),
            name: "Tokyo".to_owned(),
            region: "Japan".to_owned(),
            zone: "Asia/Tokyo".to_owned(),
            lat: 35.6762,
            lon: 139.6503,
        },
    ]
}

fn empty_snapshot(recovery_phrase: String, settings: Settings) -> V3WorkspaceSnapshot {
    let focus_secs = u64::from(settings.focus_minutes) * 60;
    V3WorkspaceSnapshot {
        schema_version: V3_SCHEMA_VERSION,
        recovery_phrase,
        projects: default_projects(),
        tasks: Vec::new(),
        logs: Vec::new(),
        habits: Vec::new(),
        reminders: Vec::new(),
        timers: Vec::new(),
        running: Vec::new(),
        world_cities: default_world_cities(),
        focus: FocusState {
            mode: 0,
            task_id: String::new(),
            length_secs: focus_secs,
            left_ms: (focus_secs as i64) * 1_000,
            running_since_ms: None,
            full_focus: false,
            sound: FocusSound::Off,
        },
        stopwatch: StopwatchState::default(),
        settings,
        next_id: 100,
    }
}

/// Builds the complete v3 prototype seed workspace anchored at `(anchor_iso, now_ms)`.
#[must_use]
pub(crate) fn seed_snapshot(anchor_iso: &str, now_ms: i64) -> V3WorkspaceSnapshot {
    let mut seq = 1_u64;
    let mut next_id = |prefix: &str| {
        let id = format!("{prefix}-{seq}");
        seq += 1;
        id
    };

    let mut tasks = Vec::new();
    let mut push_task = |title: &str,
                         proj: &str,
                         start: Option<u16>,
                         len: u16,
                         off: i64,
                         done: bool,
                         icon: &str| {
        tasks.push(TaskItem {
            id: next_id("task"),
            title: title.to_owned(),
            project_id: proj.to_owned(),
            day: add_days_iso(anchor_iso, off),
            start_min: start,
            len_min: len,
            done,
            icon: icon.to_owned(),
            note: String::new(),
        });
    };

    // Today's 7 scheduled blocks (lines 460-466)
    push_task(
        "Morning planning",
        "personal",
        Some(480),
        30,
        0,
        true,
        "Coffee",
    );
    push_task(
        "Literature review",
        "research",
        Some(540),
        90,
        0,
        false,
        "BookOpen",
    );
    push_task("Project check-in", "work", Some(660), 45, 0, false, "Video");
    push_task(
        "Lunch & a walk",
        "personal",
        Some(720),
        60,
        0,
        false,
        "Utensils",
    );
    push_task(
        "Draft methodology section",
        "writing",
        Some(810),
        90,
        0,
        false,
        "PenLine",
    );
    push_task(
        "Review simulation results",
        "research",
        Some(930),
        60,
        0,
        false,
        "ChartSpline",
    );
    push_task(
        "Evening run",
        "personal",
        Some(1050),
        40,
        0,
        false,
        "Footprints",
    );

    // Today's 5 unscheduled tasks (lines 467-468)
    push_task(
        "Organize research notes",
        "research",
        None,
        20,
        0,
        false,
        "",
    );
    push_task("Send meeting summary", "work", None, 15, 0, false, "");
    push_task("Review chapter outline", "writing", None, 30, 0, false, "");
    push_task("Pick up groceries", "personal", None, 25, 0, false, "");
    push_task("Check lab bookings", "work", None, 10, 0, true, "");

    // Surrounding 28 days (-14..=14, excluding 0; lines 469-473)
    let weekday_titles = [
        "Reading group",
        "Model calibration",
        "Office hours",
        "Review citations",
        "Plan next week",
    ];
    for offset in -14_i64..=14 {
        if offset == 0 {
            continue;
        }
        let d_iso = add_days_iso(anchor_iso, offset);
        let wd = parse_iso_date(&d_iso)
            .map(CivilDate::weekday)
            .unwrap_or(Weekday::Monday);
        let is_weekend = wd.is_weekend();
        let dow_idx = usize::from(wd.iso_number()); // 1..=7
        let first_title = if is_weekend {
            "Morning walk"
        } else {
            weekday_titles[dow_idx - 1]
        };
        let first_proj = if is_weekend {
            "personal"
        } else if dow_idx % 2 == 1 {
            "work"
        } else {
            "research"
        };
        push_task(
            first_title,
            first_proj,
            Some(if is_weekend { 570 } else { 540 }),
            60,
            offset,
            offset < 0,
            "",
        );
        if !is_weekend {
            let odd = dow_idx % 2 == 1;
            push_task(
                if odd {
                    "Manuscript revisions"
                } else {
                    "Research seminar"
                },
                if odd { "writing" } else { "research" },
                Some(795),
                75,
                offset,
                offset < 0,
                "",
            );
            push_task(
                "Process inbox",
                "work",
                Some(990),
                30,
                offset,
                offset < 0,
                "",
            );
            push_task(
                "Read a journal article",
                "research",
                None,
                35,
                offset,
                offset < 0,
                "",
            );
        }
    }

    let focus_task_id = tasks.get(1).map_or_else(String::new, |t| t.id.clone());

    // 3 seeded habits with 13-day history (line 475)
    let habit_days = days_from_iso(&add_days_iso(anchor_iso, -12), 13);
    let habit_titles = ["Read for 20 minutes", "Take a walk", "Daily reflection"];
    let habits: Vec<HabitItem> = habit_titles
        .iter()
        .enumerate()
        .map(|(j, title)| {
            let checks = habit_days
                .iter()
                .enumerate()
                .filter(|(i, _)| if *i == 12 { j == 0 } else { (*i + j) % 5 != 0 })
                .map(|(_, d)| d.clone())
                .collect();
            HabitItem {
                id: next_id("hab"),
                title: (*title).to_owned(),
                checks,
            }
        })
        .collect();

    // Seeded time logs (lines 476-477)
    let mut logs = Vec::new();
    for i in 1_i64..=10 {
        for j in 0..2 {
            let mins = if j == 1 {
                45 + (i % 4) * 20
            } else {
                80 + (i % 5) * 15
            };
            logs.push(TimeLogItem {
                id: next_id("log"),
                day: add_days_iso(anchor_iso, -i),
                project_id: if j == 1 { "writing" } else { "research" }.to_owned(),
                title: if j == 1 {
                    "Manuscript revisions"
                } else {
                    "Literature review"
                }
                .to_owned(),
                task_id: String::new(),
                start_min: if j == 1 { 810 } else { 540 },
                duration_ms: mins * 60_000,
            });
        }
    }
    logs.push(TimeLogItem {
        id: next_id("log"),
        day: anchor_iso.to_owned(),
        project_id: "personal".to_owned(),
        title: "Morning planning".to_owned(),
        task_id: String::new(),
        start_min: 480,
        duration_ms: 1_800_000,
    });

    // 7 demo reminders (lines 431-442)
    let next_local = instant_to_local(AbsoluteInstant::from_utc_ms(now_ms + 75 * 60_000));
    let stretch_date = format!(
        "{:04}-{:02}-{:02}",
        next_local.year, next_local.month, next_local.day
    );
    let stretch_hm = format!("{:02}:{:02}", next_local.hour, next_local.minute);
    let maya_day = add_days_iso(anchor_iso, 5);
    let anniv_day = add_days_iso(anchor_iso, 20);

    let reminders = vec![
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Alarm,
            title: "Stretch break".to_owned(),
            date: stretch_date,
            time_hm: stretch_hm,
            duration_min: None,
            location: String::new(),
            year: None,
            repeat: RepeatRule::Weekdays,
            rules: notification_defaults(ReminderType::Alarm),
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Event,
            title: "Research group meeting".to_owned(),
            date: add_days_iso(anchor_iso, 1),
            time_hm: "10:00".to_owned(),
            duration_min: Some(60),
            location: "Conference room".to_owned(),
            year: None,
            repeat: RepeatRule::Once,
            rules: notification_defaults(ReminderType::Event),
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Task,
            title: "Submit chapter draft".to_owned(),
            date: add_days_iso(anchor_iso, 2),
            time_hm: "17:00".to_owned(),
            duration_min: None,
            location: String::new(),
            year: None,
            repeat: RepeatRule::Once,
            rules: notification_defaults(ReminderType::Task),
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Event,
            title: "Department seminar".to_owned(),
            date: add_days_iso(anchor_iso, 3),
            time_hm: "14:30".to_owned(),
            duration_min: Some(90),
            location: "Lecture hall".to_owned(),
            year: None,
            repeat: RepeatRule::Once,
            rules: vec![
                NoticeRule::before_days(1, "14:30"),
                NoticeRule::before_minutes(30),
                NoticeRule::at(),
            ],
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Birthday,
            title: "Maya".to_owned(),
            date: format!("2000-{}", &maya_day[5..]),
            time_hm: "00:00".to_owned(),
            duration_min: None,
            location: String::new(),
            year: Some(1996),
            repeat: RepeatRule::Yearly,
            rules: notification_defaults(ReminderType::Birthday),
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Reminder,
            title: "Renew library books".to_owned(),
            date: add_days_iso(anchor_iso, 9),
            time_hm: "11:00".to_owned(),
            duration_min: None,
            location: String::new(),
            year: None,
            repeat: RepeatRule::Once,
            rules: notification_defaults(ReminderType::Reminder),
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
        ReminderItem {
            id: next_id("rem"),
            kind: ReminderType::Anniversary,
            title: "Wedding anniversary".to_owned(),
            date: format!("2000-{}", &anniv_day[5..]),
            time_hm: "00:00".to_owned(),
            duration_min: None,
            location: String::new(),
            year: Some(2018),
            repeat: RepeatRule::Yearly,
            rules: notification_defaults(ReminderType::Anniversary),
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: now_ms,
        },
    ];

    // 2 default countdown timers (line 479)
    let timers = vec![
        CountdownTimer {
            id: next_id("tmr"),
            title: "Tea break".to_owned(),
            length_secs: 300,
            left_ms: 300_000,
            running_since_ms: None,
        },
        CountdownTimer {
            id: next_id("tmr"),
            title: "Reading".to_owned(),
            length_secs: 1_200,
            left_ms: 1_200_000,
            running_since_ms: None,
        },
    ];

    V3WorkspaceSnapshot {
        schema_version: V3_SCHEMA_VERSION,
        recovery_phrase: generate_recovery_phrase(),
        projects: default_projects(),
        tasks,
        logs,
        habits,
        reminders,
        timers,
        running: Vec::new(),
        world_cities: default_world_cities(),
        focus: FocusState {
            mode: 0,
            task_id: focus_task_id,
            length_secs: 1_500,
            left_ms: 1_500_000,
            running_since_ms: None,
            full_focus: false,
            sound: FocusSound::Off,
        },
        stopwatch: StopwatchState::default(),
        settings: Settings::default(),
        next_id: seq + 10,
    }
}

// ============================================================================
// Date, Time, Timezone & NLP Quick-Task Helpers
// ============================================================================

/// Current UTC Unix timestamp in milliseconds (obeys `Clock::manual()` in NSH headless tests).
#[must_use]
pub(crate) fn now_ms() -> i64 {
    nsh_core::time::unix_ms() as i64
}

/// Today's local ISO date (`YYYY-MM-DD`).
#[must_use]
pub(crate) fn today_iso() -> String {
    today_iso_at(now_ms())
}

/// Local ISO date (`YYYY-MM-DD`) at UTC `ms`.
#[must_use]
pub(crate) fn today_iso_at(ms: i64) -> String {
    let local = instant_to_local(AbsoluteInstant::from_utc_ms(ms));
    format!("{:04}-{:02}-{:02}", local.year, local.month, local.day)
}

/// Local 24-hour time (`HH:MM`) at UTC `ms`.
#[must_use]
pub(crate) fn local_hm_at(ms: i64) -> String {
    let local = instant_to_local(AbsoluteInstant::from_utc_ms(ms));
    format!("{:02}:{:02}", local.hour, local.minute)
}

/// Parses `YYYY-MM-DD` into a [`CivilDate`].
#[must_use]
pub(crate) fn parse_iso_date(iso: &str) -> Option<CivilDate> {
    let mut parts = iso.split('-');
    let year = parts.next()?.parse::<i32>().ok()?;
    let month = parts.next()?.parse::<u8>().ok()?;
    let day = parts.next()?.parse::<u8>().ok()?;
    CivilDate::try_new(year, month, day).ok()
}

/// Formats a [`CivilDate`] as `YYYY-MM-DD`.
#[must_use]
pub(crate) fn format_iso_date(date: CivilDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

/// Shifts an ISO date by `delta_days`.
#[must_use]
pub(crate) fn add_days_iso(iso: &str, delta_days: i64) -> String {
    parse_iso_date(iso).map_or_else(
        || iso.to_owned(),
        |d| format_iso_date(d.add_days(delta_days)),
    )
}

/// Signed calendar day difference (`end_iso - start_iso`).
#[must_use]
pub(crate) fn day_diff_iso(end_iso: &str, start_iso: &str) -> i64 {
    match (parse_iso_date(start_iso), parse_iso_date(end_iso)) {
        (Some(s), Some(e)) => s.days_until(e),
        _ => 0,
    }
}

/// Returns the Monday of the ISO week containing `iso`.
#[must_use]
pub(crate) fn monday_of_iso(iso: &str) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    let back = i64::from(d.weekday().iso_number() - 1);
    format_iso_date(d.add_days(-back))
}

/// Returns 7 consecutive ISO dates starting from `start_iso`.
#[must_use]
pub(crate) fn week_days_iso(start_iso: &str) -> Vec<String> {
    days_from_iso(start_iso, 7)
}

/// Returns `count` consecutive ISO dates starting from `start_iso`.
#[must_use]
pub(crate) fn days_from_iso(start_iso: &str, count: usize) -> Vec<String> {
    (0..count)
        .map(|i| add_days_iso(start_iso, i as i64))
        .collect()
}

/// Returns the number of calendar days in `(year, month)` (`1..=12`).
#[must_use]
pub(crate) fn month_days(year: i32, month: u8) -> u8 {
    days_in_month(year, month.clamp(1, 12))
}

/// Full English month name (`1..=12`).
#[must_use]
pub(crate) const fn month_name(month: u8) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Month",
    }
}

/// Three-letter English month abbreviation (`1..=12`).
#[must_use]
pub(crate) const fn month_short(month: u8) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "Mon",
    }
}

/// Three-letter weekday abbreviation (`Mon`..`Sun`).
#[must_use]
pub(crate) fn weekday_short(iso: &str) -> &'static str {
    parse_iso_date(iso).map_or("Mon", |d| d.weekday().short_name())
}

/// Full weekday name (`Monday`..`Sunday`).
#[must_use]
pub(crate) fn weekday_long(iso: &str) -> &'static str {
    match parse_iso_date(iso).map(CivilDate::weekday) {
        Some(Weekday::Monday) => "Monday",
        Some(Weekday::Tuesday) => "Tuesday",
        Some(Weekday::Wednesday) => "Wednesday",
        Some(Weekday::Thursday) => "Thursday",
        Some(Weekday::Friday) => "Friday",
        Some(Weekday::Saturday) => "Saturday",
        Some(Weekday::Sunday) => "Sunday",
        None => "Day",
    }
}

/// Day-of-month (`1..=31`).
#[must_use]
pub(crate) fn day_of_month(iso: &str) -> u8 {
    parse_iso_date(iso).map_or(1, |d| d.day)
}

/// Formats `YYYY-MM-DD` as `"Tuesday, December 15"`.
#[must_use]
pub(crate) fn format_long_date(iso: &str) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    format!("{}, {} {}", weekday_long(iso), month_name(d.month), d.day)
}

/// Formats `YYYY-MM-DD` as `"Tuesday, December 15, 2026"`.
#[must_use]
pub(crate) fn format_long_date_with_year(iso: &str) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    format!(
        "{}, {} {}, {}",
        weekday_long(iso),
        month_name(d.month),
        d.day,
        d.year
    )
}

/// Formats `YYYY-MM-DD` as `"Dec 15"`.
#[must_use]
pub(crate) fn format_short_date(iso: &str) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    format!("{} {}", month_short(d.month), d.day)
}

/// Formats `YYYY-MM-DD` as `"December 2026"`.
#[must_use]
pub(crate) fn format_month_year(iso: &str) -> String {
    let Some(d) = parse_iso_date(iso) else {
        return iso.to_owned();
    };
    format!("{} {}", month_name(d.month), d.year)
}

/// Local minute-of-day (`0..1440`) at UTC `ms`.
#[must_use]
pub(crate) fn min_now_at(ms: i64) -> u16 {
    let local = instant_to_local(AbsoluteInstant::from_utc_ms(ms));
    u16::from(local.hour) * 60 + u16::from(local.minute)
}

/// Formats minute-of-day as `HH:MM`.
#[must_use]
pub(crate) fn format_hm(min: u16) -> String {
    let wrapped = min % 1440;
    format!("{:02}:{:02}", wrapped / 60, wrapped % 60)
}

/// Parses `HH:MM` into minute-of-day (`0..1440`).
/// Parses `HH:MM` (24-hour) or `H:MM AM/PM` (12-hour) into minutes since midnight (`0..1440`).
#[must_use]
pub(crate) fn parse_hm(s: &str) -> Option<u16> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let (body, meridiem) = if let Some(rest) = upper.strip_suffix("AM") {
        (rest.trim(), Some(false))
    } else if let Some(rest) = upper.strip_suffix("PM") {
        (rest.trim(), Some(true))
    } else {
        (upper.as_str(), None)
    };
    let (h_str, m_str) = body.split_once(':')?;
    let mut h = h_str.trim().parse::<u16>().ok()?;
    let m = m_str.trim().parse::<u16>().ok()?;
    if m > 59 {
        return None;
    }
    match meridiem {
        Some(is_pm) => {
            if h == 0 || h > 12 {
                return None;
            }
            if is_pm {
                if h != 12 {
                    h += 12;
                }
            } else if h == 12 {
                h = 0;
            }
            Some(h * 60 + m)
        }
        None => (h <= 23).then_some(h * 60 + m),
    }
}

/// Formats minute-of-day in 12h (`9:30 AM`) or 24h (`09:30`), or `"Unscheduled"` when `None`.
#[must_use]
pub(crate) fn format_time_of_day(min: Option<u16>, h24: bool) -> String {
    let Some(n) = min else {
        return "Unscheduled".to_owned();
    };
    let wrapped = n % 1440;
    if h24 {
        format_hm(wrapped)
    } else {
        let h24_val = wrapped / 60;
        let m = wrapped % 60;
        let h12 = match h24_val % 12 {
            0 => 12,
            v => v,
        };
        let suffix = if wrapped < 720 { "AM" } else { "PM" };
        format!("{h12}:{m:02} {suffix}")
    }
}

/// Formats live local wall clock (`2:05:12 PM` or `14:05:12`).
#[must_use]
pub(crate) fn format_live_clock(ms: i64, h24: bool) -> String {
    let local = instant_to_local(AbsoluteInstant::from_utc_ms(ms));
    if h24 {
        format!("{:02}:{:02}:{:02}", local.hour, local.minute, local.second)
    } else {
        let h12 = match local.hour % 12 {
            0 => 12,
            v => v,
        };
        let suffix = if local.hour < 12 { "AM" } else { "PM" };
        format!("{h12}:{:02}:{:02} {suffix}", local.minute, local.second)
    }
}

/// Formats a minute duration (`90` -> `"1h 30m"`, `60` -> `"1h"`, `45` -> `"45m"`).
#[must_use]
pub(crate) fn format_duration_min(min: u32) -> String {
    if min >= 60 {
        let h = min / 60;
        let m = min % 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    } else {
        format!("{min}m")
    }
}

/// Formats a millisecond duration as `MM:SS` or `HH:MM:SS` (always `HH:MM:SS` when `full_hms || >= 1h`).
#[must_use]
pub(crate) fn format_clock_ms(ms: i64, full_hms: bool) -> String {
    let secs = ms.max(0) / 1_000;
    let h = secs / 3_600;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    if full_hms || h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Formats stopwatch milliseconds with centiseconds (`HH:MM:SS.cc`).
#[must_use]
pub(crate) fn format_stopwatch_ms(ms: i64) -> String {
    let clamped = ms.max(0);
    let cs = (clamped % 1_000) / 10;
    format!("{}.{cs:02}", format_clock_ms(clamped, true))
}

/// Formats a UTC timestamp in local time (`Dec 15 at 2:30 PM`).
#[must_use]
pub(crate) fn format_date_clock(ms: i64, h24: bool) -> String {
    let local = instant_to_local(AbsoluteInstant::from_utc_ms(ms));
    let cur_year = instant_to_local(AbsoluteInstant::from_utc_ms(now_ms())).year;
    let iso = format!("{:04}-{:02}-{:02}", local.year, local.month, local.day);
    let year_part = if local.year == cur_year {
        String::new()
    } else {
        format!(", {}", local.year)
    };
    let min = u16::from(local.hour) * 60 + u16::from(local.minute);
    format!(
        "{}{} at {}",
        format_short_date(&iso),
        year_part,
        format_time_of_day(Some(min), h24)
    )
}

/// Resolves a city's IANA zone time at UTC `ms`: `(formatted_time, short_date, (h, m, s), utc_offset_secs)`.
#[must_use]
pub(crate) fn format_zone_time(
    zone: &str,
    ms: i64,
    h24: bool,
) -> (String, String, (u8, u8, u8), i32) {
    let instant = AbsoluteInstant::from_utc_ms(ms);
    if let Ok(reading) = convert_instant(instant, zone) {
        let dt = reading.local;
        let time_s = if h24 {
            format!("{:02}:{:02}", dt.hour, dt.minute)
        } else {
            let h12 = match dt.hour % 12 {
                0 => 12,
                v => v,
            };
            let suffix = if dt.hour < 12 { "AM" } else { "PM" };
            format!("{h12}:{:02} {suffix}", dt.minute)
        };
        let iso = format!("{:04}-{:02}-{:02}", dt.year, dt.month, dt.day);
        let date_s = format!("{}, {}", weekday_short(&iso), format_short_date(&iso));
        (
            time_s,
            date_s,
            (dt.hour, dt.minute, dt.second),
            reading.utc_offset_seconds,
        )
    } else {
        let local = instant_to_local(instant);
        let iso = format!("{:04}-{:02}-{:02}", local.year, local.month, local.day);
        let min = u16::from(local.hour) * 60 + u16::from(local.minute);
        (
            format_time_of_day(Some(min), h24),
            format_short_date(&iso),
            (local.hour, local.minute, local.second),
            0,
        )
    }
}

/// Returns the local host timezone's UTC offset in seconds at `ms`.
#[must_use]
pub(crate) fn local_utc_offset_secs(ms: i64) -> i32 {
    let tz = system_timezone_id();
    convert_instant(AbsoluteInstant::from_utc_ms(ms), &tz)
        .map(|r| r.utc_offset_seconds)
        .unwrap_or(0)
}

/// Formats relative timezone difference (`Same time`, `+5h`, `-3h`, `+5h 30m`).
#[must_use]
pub(crate) fn format_zone_gap(city_offset_secs: i32, local_offset_secs: i32) -> String {
    let diff_mins = (city_offset_secs - local_offset_secs) / 60;
    if diff_mins == 0 {
        return "Same time".to_owned();
    }
    let sign = if diff_mins > 0 { "+" } else { "-" };
    let abs_m = diff_mins.unsigned_abs();
    let h = abs_m / 60;
    let m = abs_m % 60;
    if m == 0 {
        format!("{sign}{h}h")
    } else {
        format!("{sign}{h}h {m}m")
    }
}

/// Parses quick-task strings matching prototype `parseQuick`:
/// e.g. `"Review draft tomorrow at 2pm for 45m"`.
pub(crate) fn parse_quick_task(
    input: &str,
    default_day: &str,
    default_project: &str,
) -> Result<ParsedQuickTask, String> {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    if tokens.is_empty() {
        return Err("Use a task name and a time ending before midnight".to_owned());
    }
    let today = today_iso();
    let mut day = default_day.to_owned();
    let mut start_min: Option<u16> = None;
    let mut len_min: u16 = 30;
    let mut title_words: Vec<&str> = Vec::new();

    let mut i = 0_usize;
    while i < tokens.len() {
        let low = tokens[i].to_ascii_lowercase();
        if low == "today" {
            day = today.clone();
            i += 1;
            continue;
        }
        if low == "tomorrow" {
            day = add_days_iso(&today, 1);
            i += 1;
            continue;
        }
        // `at 2pm`, `at 14:30`, `at 2:15 pm`
        if low == "at"
            && i + 1 < tokens.len()
            && let Some((parsed_min, consumed)) = parse_time_tokens(&tokens[i + 1..])
        {
            start_min = Some(parsed_min);
            i += 1 + consumed;
            continue;
        }
        // `for 45m`, `for 2h`, `45m`, `2hr`
        if low == "for"
            && i + 1 < tokens.len()
            && let Some((parsed_len, consumed)) = parse_duration_tokens(&tokens[i + 1..])
        {
            len_min = parsed_len;
            i += 1 + consumed;
            continue;
        }
        if let Some((parsed_len, consumed)) = parse_duration_tokens(&tokens[i..]) {
            len_min = parsed_len;
            i += consumed;
            continue;
        }
        title_words.push(tokens[i]);
        i += 1;
    }

    let title = title_words.join(" ").trim().to_owned();
    if title.is_empty() {
        return Err("Use a task name and a time ending before midnight".to_owned());
    }
    if let Some(s) = start_min
        && u32::from(s) + u32::from(len_min) > 1440
    {
        return Err("Use a task name and a time ending before midnight".to_owned());
    }

    Ok(ParsedQuickTask {
        title,
        day,
        start_min,
        len_min,
        project_id: default_project.to_owned(),
    })
}

fn parse_time_tokens(slice: &[&str]) -> Option<(u16, usize)> {
    let first = slice.first()?.to_ascii_lowercase();
    let (core, inline_ampm) = if let Some(s) = first.strip_suffix("am") {
        (s, Some(false))
    } else if let Some(s) = first.strip_suffix("pm") {
        (s, Some(true))
    } else {
        (first.as_str(), None)
    };

    let (h, m) = if let Some((hs, ms)) = core.split_once(':') {
        (hs.parse::<u16>().ok()?, ms.parse::<u16>().ok()?)
    } else {
        (core.parse::<u16>().ok()?, 0)
    };
    if m > 59 {
        return None;
    }

    let (ampm, consumed) = if inline_ampm.is_some() {
        (inline_ampm, 1)
    } else if let Some(next) = slice.get(1) {
        let nl = next.to_ascii_lowercase();
        if nl == "am" {
            (Some(false), 2)
        } else if nl == "pm" {
            (Some(true), 2)
        } else {
            (None, 1)
        }
    } else {
        (None, 1)
    };

    let hour24 = match ampm {
        Some(is_pm) => {
            if h == 0 || h > 12 {
                return None;
            }
            (h % 12) + if is_pm { 12 } else { 0 }
        }
        None => {
            if h > 23 {
                return None;
            }
            h
        }
    };
    Some((hour24 * 60 + m, consumed))
}

fn parse_duration_tokens(slice: &[&str]) -> Option<(u16, usize)> {
    let first = slice.first()?.to_ascii_lowercase();
    let suffixes = [("min", 1_u16), ("hr", 60_u16), ("m", 1_u16), ("h", 60_u16)];
    for (suf, mult) in suffixes {
        if let Some(num_s) = first.strip_suffix(suf)
            && !num_s.is_empty()
            && let Ok(n) = num_s.parse::<u16>()
            && n > 0
        {
            return Some((n.saturating_mul(mult).clamp(1, 1440), 1));
        }
    }
    if let Ok(n) = first.parse::<u16>()
        && n > 0
        && let Some(next) = slice.get(1)
    {
        let nl = next.to_ascii_lowercase();
        let mult = match nl.as_str() {
            "m" | "min" | "mins" | "minute" | "minutes" => Some(1_u16),
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(60_u16),
            _ => None,
        };
        if let Some(mul) = mult {
            return Some((n.saturating_mul(mul).clamp(1, 1440), 2));
        }
    }
    None
}

// ============================================================================
// Reminder Recurrence, Display & Notification Helpers (lines 288-430)
// ============================================================================

/// Returns the display title of a reminder (appending `'s birthday` for Birthday type,
/// or following the linked task's title).
#[must_use]
pub(crate) fn reminder_display_title(rem: &ReminderItem, tasks: &[TaskItem]) -> String {
    let base = rem
        .task_id
        .as_deref()
        .and_then(|tid| tasks.iter().find(|t| t.id == tid))
        .map_or(rem.title.as_str(), |t| t.title.as_str());
    if rem.kind == ReminderType::Birthday {
        format!("{base}'s birthday")
    } else if base.is_empty() && rem.kind == ReminderType::Alarm {
        "Alarm".to_owned()
    } else {
        base.to_owned()
    }
}

/// Returns `true` if the reminder (or its linked task) is marked complete.
#[must_use]
pub(crate) fn reminder_is_done(rem: &ReminderItem, tasks: &[TaskItem]) -> bool {
    if let Some(tid) = rem.task_id.as_deref()
        && let Some(task) = tasks.iter().find(|t| t.id == tid)
    {
        return task.done;
    }
    rem.done
}

/// Resolves a local `YYYY-MM-DD` + `HH:MM` wall clock into UTC milliseconds using host timezone.
#[must_use]
pub(crate) fn local_date_time_ms(date_iso: &str, time_hm: &str) -> i64 {
    let date =
        parse_iso_date(date_iso).unwrap_or_else(|| CivilDate::try_new(2026, 1, 1).expect("valid"));
    let mins = parse_hm(time_hm).unwrap_or(0);
    let time = CivilTime::try_new((mins / 60) as u8, (mins % 60) as u8, 0)
        .unwrap_or_else(|_| CivilTime::try_new(0, 0, 0).expect("valid"));
    let floating = date.at_time(time);
    let tz = system_timezone_id();
    resolve_floating(floating, &tz)
        .map(|res| res.instant.utc_ms())
        .unwrap_or_else(|_| date.to_epoch_days() * 86_400_000 + i64::from(mins) * 60_000)
}

fn in_month_clamped(year: i32, month_zero_based: i32, day: u8) -> String {
    let y = year + month_zero_based.div_euclid(12);
    let m = (month_zero_based.rem_euclid(12) + 1) as u8;
    let max_d = days_in_month(y, m);
    let d = day.min(max_d).max(1);
    format!("{y:04}-{m:02}-{d:02}")
}

fn candidate_date(rem: &ReminderItem, from_iso: &str) -> Option<String> {
    let anchor = rem.date.as_str();
    let from = if from_iso < anchor { anchor } else { from_iso };
    if !rem.repeat.repeats() {
        return (from == anchor).then(|| anchor.to_owned());
    }
    let d = parse_iso_date(from)?;
    let base = parse_iso_date(anchor)?;
    match rem.repeat {
        RepeatRule::Once => (from == anchor).then(|| anchor.to_owned()),
        RepeatRule::Daily => Some(from.to_owned()),
        RepeatRule::Weekdays => {
            let add = match d.weekday() {
                Weekday::Saturday => 2,
                Weekday::Sunday => 1,
                _ => 0,
            };
            Some(add_days_iso(from, add))
        }
        RepeatRule::Weekly => {
            let diff = i64::from((7 + base.weekday().iso_number() - d.weekday().iso_number()) % 7);
            Some(add_days_iso(from, diff))
        }
        RepeatRule::Monthly => {
            let m0 = i32::from(d.month) - 1;
            let cand = in_month_clamped(d.year, m0, base.day);
            if cand.as_str() < from {
                Some(in_month_clamped(d.year, m0 + 1, base.day))
            } else {
                Some(cand)
            }
        }
        RepeatRule::Yearly => {
            let bm0 = i32::from(base.month) - 1;
            let cand = in_month_clamped(d.year, bm0, base.day);
            if cand.as_str() < from {
                Some(in_month_clamped(d.year + 1, bm0, base.day))
            } else {
                Some(cand)
            }
        }
    }
}

/// First non-skipped occurrence date on or after `from_iso`.
#[must_use]
pub(crate) fn day_on_or_after(rem: &ReminderItem, from_iso: &str) -> Option<String> {
    let mut cand = candidate_date(rem, from_iso)?;
    let mut guard = 0_u32;
    while rem.skips.iter().any(|s| s == &cand) && guard < 400 {
        cand = candidate_date(rem, &add_days_iso(&cand, 1))?;
        guard += 1;
    }
    Some(cand)
}

/// UTC milliseconds when `rem` occurs on `day_iso`.
#[must_use]
pub(crate) fn reminder_occurrence_ms(rem: &ReminderItem, day_iso: &str) -> i64 {
    local_date_time_ms(day_iso, &rem.time_hm)
}

/// Next upcoming occurrence date of `rem` relative to `now_ms`.
#[must_use]
pub(crate) fn reminder_next_day(rem: &ReminderItem, now_ms: i64) -> Option<String> {
    if !rem.repeat.repeats() {
        return Some(rem.date.clone());
    }
    let today = today_iso_at(now_ms);
    let d = day_on_or_after(rem, &today)?;
    if rem.kind.is_annual() {
        return Some(d);
    }
    let dur_mins = i64::from(rem.duration_min.unwrap_or(0).max(1));
    let end = reminder_occurrence_ms(rem, &d) + dur_mins * 60_000;
    if now_ms >= end {
        day_on_or_after(rem, &add_days_iso(&d, 1))
    } else {
        Some(d)
    }
}

fn rule_lead_days(rule: &NoticeRule) -> i64 {
    match rule.unit {
        NoticeUnit::Days => i64::from(rule.amount),
        NoticeUnit::Weeks => i64::from(rule.amount) * 7,
        _ => 0,
    }
}

fn rule_lead_ms(rule: &NoticeRule) -> i64 {
    match rule.unit {
        NoticeUnit::Minutes => i64::from(rule.amount) * 60_000,
        NoticeUnit::Hours => i64::from(rule.amount) * 3_600_000,
        NoticeUnit::After => -i64::from(rule.amount) * 60_000,
        _ => 0,
    }
}

/// Resolves a `NoticeUnit::Custom` calendar date against an occurrence day.
///
/// For annual / yearly reminders (`Birthday`, `Anniversary`, `RepeatRule::Yearly`),
/// maps the chosen `(month, day)` onto the occurrence year (wrapping to `occ_year - 1`
/// when a Nov/Dec notification precedes a Jan/Feb milestone) and clamps to valid days in month.
#[must_use]
pub(crate) fn resolve_custom_notice_date(
    rem: &ReminderItem,
    occ_day: &str,
    custom_date: &str,
) -> String {
    if (rem.kind.is_annual() || rem.repeat == RepeatRule::Yearly)
        && let Some(occ) = parse_iso_date(occ_day)
        && let Some(cd) = parse_iso_date(custom_date)
    {
        let target_year = if occ.month <= 2 && cd.month >= 11 {
            occ.year - 1
        } else {
            occ.year
        };
        let clamped_day = cd.day.clamp(1, days_in_month(target_year, cd.month));
        return format!("{target_year:04}-{:02}-{clamped_day:02}", cd.month);
    }
    custom_date.to_owned()
}

/// Computes the exact alert instant (UTC ms) for `(rem, day_iso, rule)`.
#[must_use]
pub(crate) fn reminder_alert_instant_ms(
    rem: &ReminderItem,
    day_iso: &str,
    rule: &NoticeRule,
) -> i64 {
    match rule.unit {
        NoticeUnit::Custom => {
            let raw_date = rule.custom_date.as_deref().unwrap_or(day_iso);
            let fire_day = resolve_custom_notice_date(rem, day_iso, raw_date);
            local_date_time_ms(&fire_day, &rule.time_hm)
        }
        NoticeUnit::Days | NoticeUnit::Weeks | NoticeUnit::On => {
            let fire_day = add_days_iso(day_iso, -rule_lead_days(rule));
            local_date_time_ms(&fire_day, &rule.time_hm)
        }
        NoticeUnit::At | NoticeUnit::Minutes | NoticeUnit::Hours | NoticeUnit::After => {
            reminder_occurrence_ms(rem, day_iso) - rule_lead_ms(rule)
        }
    }
}

/// Finds the next notification `(fire_ms, target_day)` after `after_ms` for one `rule`.
#[must_use]
pub(crate) fn reminder_next_notice(
    rem: &ReminderItem,
    rule: &NoticeRule,
    after_ms: i64,
) -> Option<(i64, String)> {
    if rule.unit == NoticeUnit::Custom {
        if rem.kind.is_annual() || rem.repeat == RepeatRule::Yearly {
            let mut from = today_iso_at(after_ms);
            for _ in 0..3 {
                let target = day_on_or_after(rem, &from)?;
                let ms = reminder_alert_instant_ms(rem, &target, rule);
                if ms > after_ms {
                    return Some((ms, target));
                }
                from = add_days_iso(&target, 1);
            }
            return None;
        }
        let d = rule.custom_date.as_deref().unwrap_or(&rem.date);
        let ms = local_date_time_ms(d, &rule.time_hm);
        return (ms > after_ms).then(|| (ms, rem.date.clone()));
    }
    let shifted_day = today_iso_at(after_ms + rule_lead_ms(rule));
    let from = add_days_iso(&shifted_day, rule_lead_days(rule));
    let mut target = day_on_or_after(rem, &from)?;
    if reminder_alert_instant_ms(rem, &target, rule) <= after_ms {
        target = day_on_or_after(rem, &add_days_iso(&target, 1))?;
    }
    let fire_ms = reminder_alert_instant_ms(rem, &target, rule);
    Some((fire_ms, target))
}

/// Returns all upcoming notices for `rem` sorted chronologically: `(fire_ms, target_day, label, is_snooze)`.
#[must_use]
pub(crate) fn reminder_due_notices(
    rem: &ReminderItem,
    now_ms: i64,
) -> Vec<(i64, String, String, bool)> {
    let after = if rem.cursor_ms > 0 {
        rem.cursor_ms
    } else {
        now_ms.min(reminder_occurrence_ms(rem, &rem.date) - 1)
    };
    let rules = if rem.rules.is_empty() {
        vec![NoticeRule::at()]
    } else {
        rem.rules.clone()
    };
    let mut out = Vec::new();
    for r in &rules {
        if let Some((ms, target)) = reminder_next_notice(rem, r, after) {
            out.push((ms, target, r.label(rem.kind), false));
        }
    }
    if let Some(snooze_ms) = rem.snooze_at_ms
        && snooze_ms > 0
    {
        let target = rem
            .snooze_day
            .clone()
            .or_else(|| reminder_next_day(rem, now_ms))
            .unwrap_or_else(|| rem.date.clone());
        out.push((snooze_ms, target, "Snoozed".to_owned(), true));
    }
    out.sort_by_key(|(ms, _, _, _)| *ms);
    out
}

/// Live relative countdown text matching prototype `timeToReminder`.
#[must_use]
pub(crate) fn time_to_reminder(
    rem: &ReminderItem,
    day_iso: &str,
    now_ms: i64,
    exact: bool,
) -> String {
    let occ_ms = reminder_occurrence_ms(rem, day_iso);
    let diff = occ_ms - now_ms;
    let today = today_iso_at(now_ms);
    let days_left = day_diff_iso(day_iso, &today);

    if rem.kind.is_annual() && days_left == 0 {
        return "Today".to_owned();
    }
    if diff <= 0 {
        let dur_ms = i64::from(rem.duration_min.unwrap_or(0)) * 60_000;
        if rem.kind == ReminderType::Event && diff > -dur_ms {
            return "In progress".to_owned();
        }
        if rem.kind == ReminderType::Task {
            return if days_left < 0 {
                format!("{}d overdue", days_left.abs())
            } else {
                "Overdue".to_owned()
            };
        }
        if diff > -60_000 {
            return "Due now".to_owned();
        }
        return if rem.kind == ReminderType::Event {
            "Ended".to_owned()
        } else {
            "Passed".to_owned()
        };
    }
    if exact {
        let total_secs = (diff + 999) / 1_000;
        let d = total_secs / 86_400;
        let rem_ms = (total_secs % 86_400) * 1_000;
        if d > 0 {
            return format!("{d}d {}", format_clock_ms(rem_ms, true));
        }
        return format_clock_ms(rem_ms, true);
    }
    if days_left > 0 {
        let unit = if days_left == 1 { " day" } else { " days" };
        let tail = match rem.kind {
            ReminderType::Birthday => " to birthday",
            ReminderType::Anniversary => " to anniversary",
            ReminderType::Event => " to event",
            ReminderType::Task => " left",
            ReminderType::Alarm => " to alarm",
            ReminderType::Reminder => " to go",
        };
        return format!("{days_left}{unit}{tail}");
    }
    let ceil_ms = ((diff + 999) / 1_000) * 1_000;
    format_clock_ms(ceil_ms, true)
}

/// Secondary detail line for a reminder (separated with ` | `, zero centered dots or em dashes).
#[must_use]
pub(crate) fn reminder_detail(rem: &ReminderItem, day_iso: &str, h24: bool) -> String {
    if rem.kind.is_annual() {
        let mut parts = Vec::new();
        if let Some(y) = rem.year
            && let Some(d) = parse_iso_date(day_iso)
        {
            let years = d.year - y;
            if years > 0 {
                if rem.kind == ReminderType::Birthday {
                    parts.push(format!("Turns {years}"));
                } else {
                    parts.push(format!("{years} year{}", if years == 1 { "" } else { "s" }));
                }
            }
        }
        parts.push("Yearly".to_owned());
        return parts.join(" | ");
    }

    let mut parts = Vec::new();
    let start_min = parse_hm(&rem.time_hm);
    let mut time_part = format_time_of_day(start_min, h24);
    if let Some(dur) = rem.duration_min
        && dur > 0
        && let Some(sm) = start_min
    {
        let end_min = (sm + dur) % 1440;
        time_part.push_str(&format!(" to {}", format_time_of_day(Some(end_min), h24)));
    }
    parts.push(time_part);
    if !rem.location.trim().is_empty() {
        parts.push(rem.location.trim().to_owned());
    }
    if rem.repeat.repeats() {
        parts.push(rem.repeat.label().to_owned());
    }
    parts.join(" | ")
}

/// Returns active reminders occurring on `day_iso`, sorted by time of day.
#[must_use]
pub(crate) fn reminders_for_day(
    reminders: &[ReminderItem],
    tasks: &[TaskItem],
    day_iso: &str,
) -> Vec<ReminderItem> {
    let mut list: Vec<ReminderItem> = reminders
        .iter()
        .filter(|r| {
            !reminder_is_done(r, tasks) && day_on_or_after(r, day_iso).as_deref() == Some(day_iso)
        })
        .cloned()
        .collect();
    list.sort_by(|a, b| a.time_hm.cmp(&b.time_hm));
    list
}

/// Returns up to 3 unique `(icon_name, tone)` badges for scheduled projects on `day_iso`.
#[must_use]
pub(crate) fn day_project_badges(store: AppStore, day_iso: &str) -> Vec<(String, ProjectTone)> {
    let mut seen = BTreeSet::new();
    let mut badges = Vec::new();
    for task in store.planned_tasks(day_iso) {
        if seen.insert(task.project_id.clone()) {
            let proj = store.project_by_id(&task.project_id);
            badges.push((proj.icon, proj.tone));
            if badges.len() == 3 {
                break;
            }
        }
    }
    badges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_task_parser_extracts_date_time_and_duration() {
        let parsed = parse_quick_task(
            "Review draft tomorrow at 2pm for 45m",
            "2026-12-15",
            "writing",
        )
        .expect("parse quick task");
        assert_eq!(parsed.title, "Review draft");
        assert_eq!(parsed.start_min, Some(14 * 60));
        assert_eq!(parsed.len_min, 45);
        assert_eq!(parsed.project_id, "writing");
    }

    #[test]
    fn seed_snapshot_matches_v3_prototype_counts() {
        let snap = seed_snapshot("2026-12-15", 1_797_339_600_000);
        assert_eq!(snap.projects.len(), 4);
        assert_eq!(snap.habits.len(), 3);
        assert_eq!(snap.reminders.len(), 7);
        assert_eq!(snap.timers.len(), 2);
        assert_eq!(snap.world_cities.len(), 4);
        assert_eq!(snap.logs.len(), 21);
        let today_planned: Vec<_> = snap
            .tasks
            .iter()
            .filter(|t| t.day == "2026-12-15" && t.start_min.is_some())
            .collect();
        let today_backlog: Vec<_> = snap
            .tasks
            .iter()
            .filter(|t| t.day == "2026-12-15" && t.start_min.is_none())
            .collect();
        assert_eq!(today_planned.len(), 7);
        assert_eq!(today_backlog.len(), 5);
    }

    #[test]
    fn custom_annual_notifications_and_hm_parsing() {
        assert_eq!(parse_hm("09:00"), Some(9 * 60));
        assert_eq!(parse_hm("14:30"), Some(14 * 60 + 30));
        assert_eq!(parse_hm("2:30 PM"), Some(14 * 60 + 30));
        assert_eq!(parse_hm("12:00 AM"), Some(0));
        assert_eq!(parse_hm("12:15 pm"), Some(12 * 60 + 15));
        assert_eq!(parse_hm("13:00 PM"), None);

        let bday = ReminderItem {
            id: "b1".to_owned(),
            kind: ReminderType::Birthday,
            title: "Alex".to_owned(),
            date: "2000-04-03".to_owned(),
            time_hm: "00:00".to_owned(),
            duration_min: None,
            location: String::new(),
            year: Some(1995),
            repeat: RepeatRule::Yearly,
            rules: vec![NoticeRule::custom("2027-03-25", "14:30")],
            done: false,
            task_id: None,
            skips: Vec::new(),
            snooze_at_ms: None,
            snooze_day: None,
            cursor_ms: 0,
        };
        assert_eq!(
            resolve_custom_notice_date(&bday, "2027-04-03", "2026-03-25"),
            "2027-03-25"
        );
        // Leap-year clamping for Feb 29 on non-leap year 2027
        assert_eq!(
            resolve_custom_notice_date(&bday, "2027-04-03", "2024-02-29"),
            "2027-02-28"
        );
        // Cross-year wrap: Jan 5 birthday with Dec 28 notification fires in preceding Dec
        let jan_bday = ReminderItem {
            date: "2000-01-05".to_owned(),
            ..bday.clone()
        };
        assert_eq!(
            resolve_custom_notice_date(&jan_bday, "2027-01-05", "2026-12-28"),
            "2026-12-28"
        );
        let next = reminder_next_notice(&bday, &bday.rules[0], 1_797_339_600_000)
            .expect("annual custom notice should resolve");
        assert_eq!(next.1, "2027-04-03");
        assert_eq!(today_iso_at(next.0), "2027-03-25");
        assert_eq!(local_hm_at(next.0), "14:30");
    }
}
