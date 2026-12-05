//! Local-only time tracking, idle-time recovery, local-timezone productivity analytics,
//! 365-day activity heatmaps, focus quality scoring, and CSV / JSON / Markdown exporters.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use ecclesia_temporal::{AbsoluteInstant, days_in_month};
use serde::{Deserialize, Serialize};

use crate::date::NaiveDay;
use crate::tasks::{DomainError, TaskGraph};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_MINUTE: i64 = 60_000;
const MILLIS_PER_HOUR: i64 = 3_600_000;
const MILLIS_PER_DAY: i64 = 86_400_000;
const SECONDS_PER_HOUR: u64 = 3_600;
const HEATMAP_DAYS: usize = 365;
const DEEP_WORK_THRESHOLD_SECS: u64 = 25 * 60;
const DAILY_BURNOUT_SECS: u64 = 10 * 3_600;
const UNBROKEN_BURNOUT_SECS: u64 = 3 * 3_600;

/// Origin of a recorded [`TimeLogEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TimeLogSource {
    /// Manually entered by the user.
    #[default]
    Manual,
    /// Recorded automatically from a Pomodoro focus session.
    Pomodoro,
    /// Recorded from an open-ended stopwatch.
    Stopwatch,
    /// Recorded from a Flowtime session.
    Flowtime,
    /// Imported from a local calendar block.
    CalendarImport,
    /// Recorded from the dedicated punch-in / punch-out work clock.
    WorkClock,
    /// Converted from opt-in local passive activity timeline blocks.
    ActivityConvert,
}

impl TimeLogSource {
    /// Returns a compact lowercase machine identifier for exports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Pomodoro => "pomodoro",
            Self::Stopwatch => "stopwatch",
            Self::Flowtime => "flowtime",
            Self::CalendarImport => "calendar_import",
            Self::WorkClock => "work_clock",
            Self::ActivityConvert => "activity_convert",
        }
    }

    /// Returns a human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::Pomodoro => "Pomodoro",
            Self::Stopwatch => "Stopwatch",
            Self::Flowtime => "Flowtime",
            Self::CalendarImport => "Calendar",
            Self::WorkClock => "Work Clock",
            Self::ActivityConvert => "Activity Timeline",
        }
    }
}

/// An unpaid or recorded pause interval inside a [`TimeLogEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BreakInterval {
    /// Break start in UTC milliseconds since the Unix epoch.
    pub start_utc_ms: i64,
    /// Break end in UTC milliseconds since the Unix epoch.
    pub end_utc_ms: i64,
}

impl BreakInterval {
    /// Constructs a [`BreakInterval`] from UTC millisecond timestamps.
    #[must_use]
    pub const fn new(start_utc_ms: i64, end_utc_ms: i64) -> Self {
        Self {
            start_utc_ms,
            end_utc_ms,
        }
    }

    /// Validates that `end_utc_ms >= start_utc_ms`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if `end_utc_ms < start_utc_ms`.
    pub const fn validate(&self) -> Result<(), DomainError> {
        if self.end_utc_ms < self.start_utc_ms {
            return Err(DomainError::InvalidTimeLog {
                start_utc_ms: self.start_utc_ms,
                end_utc_ms: self.end_utc_ms,
            });
        }
        Ok(())
    }

    /// Returns break duration in whole milliseconds (saturating to `0`).
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        if self.end_utc_ms <= self.start_utc_ms {
            0
        } else {
            u64::try_from(self.end_utc_ms.saturating_sub(self.start_utc_ms)).unwrap_or(u64::MAX)
        }
    }

    /// Returns break duration in whole seconds (saturating to `0`).
    #[must_use]
    pub fn duration_secs(&self) -> u64 {
        self.duration_ms() / 1_000
    }
}

/// Duration rounding increment for billing and reporting rollups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RoundingIncrement {
    /// No rounding (exact seconds).
    #[default]
    None,
    /// 1-minute increments (`60` seconds).
    Min1,
    /// 5-minute increments (`300` seconds).
    Min5,
    /// 6-minute increments (`0.1` hour / `360` seconds).
    Min6,
    /// 10-minute increments (`600` seconds).
    Min10,
    /// 15-minute increments (`900` seconds).
    Min15,
    /// 30-minute increments (`1,800` seconds).
    Min30,
}

impl RoundingIncrement {
    /// All supported rounding increments in ascending step order.
    pub const ALL: [Self; 7] = [
        Self::None,
        Self::Min1,
        Self::Min5,
        Self::Min6,
        Self::Min10,
        Self::Min15,
        Self::Min30,
    ];

    /// Returns the rounding step size in seconds (`0` for [`Self::None`]).
    #[must_use]
    pub const fn step_secs(self) -> u64 {
        match self {
            Self::None => 0,
            Self::Min1 => 60,
            Self::Min5 => 300,
            Self::Min6 => 360,
            Self::Min10 => 600,
            Self::Min15 => 900,
            Self::Min30 => 1_800,
        }
    }

    /// Returns a compact UI label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Exact",
            Self::Min1 => "1m",
            Self::Min5 => "5m",
            Self::Min6 => "6m (0.1h)",
            Self::Min10 => "10m",
            Self::Min15 => "15m",
            Self::Min30 => "30m",
        }
    }
}

/// Direction applied when rounding durations to a [`RoundingIncrement`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RoundingDirection {
    /// Always round upward to the next multiple of the increment.
    Up,
    /// Round to the nearest multiple (exact midpoint rounds up).
    #[default]
    Nearest,
    /// Always truncate downward to the previous multiple.
    Down,
}

impl RoundingDirection {
    /// All supported rounding directions.
    pub const ALL: [Self; 3] = [Self::Up, Self::Nearest, Self::Down];

    /// Returns a compact UI label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Nearest => "Nearest",
            Self::Down => "Down",
        }
    }
}

/// Combined duration rounding policy (increment and direction).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct RoundingRule {
    /// Target rounding increment.
    #[serde(default)]
    pub increment: RoundingIncrement,
    /// Rounding direction applied when not already on a boundary.
    #[serde(default)]
    pub direction: RoundingDirection,
}

impl RoundingRule {
    /// Constructs a [`RoundingRule`] from an increment and direction.
    #[must_use]
    pub const fn new(increment: RoundingIncrement, direction: RoundingDirection) -> Self {
        Self {
            increment,
            direction,
        }
    }

    /// Applies this rounding policy to a duration in seconds.
    #[must_use]
    pub const fn apply_secs(self, secs: u64) -> u64 {
        let step = self.increment.step_secs();
        if secs == 0 || step == 0 {
            return secs;
        }
        let rem = secs % step;
        if rem == 0 {
            return secs;
        }
        match self.direction {
            RoundingDirection::Up => secs.saturating_add(step - rem),
            RoundingDirection::Down => secs - rem,
            RoundingDirection::Nearest => {
                if rem.saturating_mul(2) >= step {
                    secs.saturating_add(step - rem)
                } else {
                    secs - rem
                }
            }
        }
    }
}

/// A recorded focus or work session anchored to physical UTC timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct TimeLogEntry {
    /// Stable entry identifier.
    pub id: u64,
    /// Optional linked task ID.
    pub task_id: Option<u64>,
    /// Optional linked project ID.
    pub project_id: Option<u64>,
    /// Free-form tags attached to this work log.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Session start in UTC milliseconds since the Unix epoch.
    pub start_utc_ms: i64,
    /// Session end in UTC milliseconds since the Unix epoch.
    pub end_utc_ms: i64,
    /// Optional local-only hourly billing rate in minor currency units (cents/hour).
    #[serde(default)]
    pub billable_cents_per_hour: Option<u32>,
    /// How this entry was captured.
    #[serde(default)]
    pub source: TimeLogSource,
    /// Free-form session notes stored locally inside the encrypted vault.
    #[serde(default)]
    pub notes: String,
    /// Whether this entry counts as billable work.
    #[serde(default)]
    pub billable: bool,
    /// Optional linked client ID for rate cascades and client reporting.
    #[serde(default)]
    pub client_id: Option<u64>,
    /// Optional invoice reference locking this entry against edits (e.g., `"INV-2026-014"`).
    #[serde(default)]
    pub invoiced_ref: Option<String>,
    /// Recorded pause/break intervals subtracted from gross shift duration.
    #[serde(default)]
    pub breaks: Vec<BreakInterval>,
}

impl TimeLogEntry {
    /// Validates that `end_utc_ms >= start_utc_ms` and every recorded break interval is valid.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if `end_utc_ms < start_utc_ms` or any break
    /// interval has `end_utc_ms < start_utc_ms`.
    pub fn validate(&self) -> Result<(), DomainError> {
        if self.end_utc_ms < self.start_utc_ms {
            return Err(DomainError::InvalidTimeLog {
                start_utc_ms: self.start_utc_ms,
                end_utc_ms: self.end_utc_ms,
            });
        }
        for brk in &self.breaks {
            brk.validate()?;
        }
        Ok(())
    }

    /// Returns the start instant as an [`AbsoluteInstant`].
    #[must_use]
    pub const fn start_instant(&self) -> AbsoluteInstant {
        AbsoluteInstant::from_utc_ms(self.start_utc_ms)
    }

    /// Returns the end instant as an [`AbsoluteInstant`].
    #[must_use]
    pub const fn end_instant(&self) -> AbsoluteInstant {
        AbsoluteInstant::from_utc_ms(self.end_utc_ms)
    }

    /// Returns `true` if this entry is locked by an invoice reference.
    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.invoiced_ref
            .as_deref()
            .is_some_and(|r| !r.trim().is_empty())
    }

    /// Returns gross elapsed duration in whole seconds (saturating to `0`), before breaks.
    #[must_use]
    pub fn duration_secs(&self) -> u64 {
        self.end_instant()
            .saturating_elapsed_since(self.start_instant())
            .as_secs()
    }

    /// Returns total merged break duration clamped inside `[start_utc_ms, end_utc_ms]` in seconds.
    #[must_use]
    pub fn break_duration_secs(&self) -> u64 {
        if self.breaks.is_empty() || self.end_utc_ms <= self.start_utc_ms {
            return 0;
        }
        if self.breaks.len() == 1 {
            let brk = self.breaks[0];
            let s = brk.start_utc_ms.max(self.start_utc_ms);
            let e = brk.end_utc_ms.min(self.end_utc_ms);
            if e <= s {
                return 0;
            }
            return u64::try_from(e.saturating_sub(s)).unwrap_or(0) / 1_000;
        }

        let merged = self.merged_clamped_breaks();
        let mut total_ms = 0_u64;
        for (s, e) in merged {
            total_ms = total_ms.saturating_add(u64::try_from(e.saturating_sub(s)).unwrap_or(0));
        }
        total_ms / 1_000
    }

    /// Returns net work duration in whole seconds after subtracting recorded breaks.
    #[must_use]
    pub fn net_duration_secs(&self) -> u64 {
        self.duration_secs()
            .saturating_sub(self.break_duration_secs())
    }

    /// Returns net elapsed duration in fractional minutes.
    #[must_use]
    pub fn duration_minutes(&self) -> f64 {
        (self.net_duration_secs() as f64) / 60.0
    }

    /// Returns whole rounded minutes for reporting rollups (half-up on net work duration).
    #[must_use]
    pub fn rounded_minutes(&self) -> u64 {
        self.net_duration_secs().saturating_add(30) / 60
    }

    /// Returns net duration in seconds after applying a [`RoundingRule`].
    #[must_use]
    pub fn rounded_secs_with_rule(&self, rule: RoundingRule) -> u64 {
        rule.apply_secs(self.net_duration_secs())
    }

    /// Computes billable value in minor currency units using integer half-up rounding.
    ///
    /// Returns `0` when `billable` is `false` or `billable_cents_per_hour` is `None`.
    #[must_use]
    pub fn billable_cents(&self) -> u64 {
        self.billable_cents_with_rounding(RoundingRule::default())
    }

    /// Computes billable value in minor currency units after applying `rule` to net duration.
    ///
    /// Returns `0` when `billable` is `false` or `billable_cents_per_hour` is `None`.
    #[must_use]
    pub fn billable_cents_with_rounding(&self, rule: RoundingRule) -> u64 {
        if !self.billable {
            return 0;
        }
        let Some(rate) = self.billable_cents_per_hour else {
            return 0;
        };
        let secs = u128::from(self.rounded_secs_with_rule(rule));
        let rate_u128 = u128::from(rate);
        let cents = (secs.saturating_mul(rate_u128) + u128::from(SECONDS_PER_HOUR / 2))
            / u128::from(SECONDS_PER_HOUR);
        u64::try_from(cents).unwrap_or(u64::MAX)
    }

    /// Returns active work sub-intervals `[start_ms, end_ms)` with clamped breaks subtracted.
    fn active_work_intervals_ms(&self) -> Vec<(i64, i64)> {
        if self.end_utc_ms <= self.start_utc_ms {
            return Vec::new();
        }
        if self.breaks.is_empty() {
            return vec![(self.start_utc_ms, self.end_utc_ms)];
        }
        let merged = self.merged_clamped_breaks();
        if merged.is_empty() {
            return vec![(self.start_utc_ms, self.end_utc_ms)];
        }
        let mut active = Vec::with_capacity(merged.len() + 1);
        let mut cursor = self.start_utc_ms;
        for (bs, be) in merged {
            if bs > cursor {
                active.push((cursor, bs));
            }
            if be > cursor {
                cursor = be;
            }
        }
        if cursor < self.end_utc_ms {
            active.push((cursor, self.end_utc_ms));
        }
        active
    }

    fn merged_clamped_breaks(&self) -> Vec<(i64, i64)> {
        let mut intervals: Vec<(i64, i64)> = self
            .breaks
            .iter()
            .filter_map(|b| {
                let s = b.start_utc_ms.max(self.start_utc_ms);
                let e = b.end_utc_ms.min(self.end_utc_ms);
                (e > s).then_some((s, e))
            })
            .collect();
        intervals.sort_unstable_by_key(|&(s, _)| s);
        let mut merged: Vec<(i64, i64)> = Vec::with_capacity(intervals.len());
        for (s, e) in intervals {
            if let Some(last) = merged.last_mut()
                && s <= last.1
            {
                if e > last.1 {
                    last.1 = e;
                }
            } else {
                merged.push((s, e));
            }
        }
        merged
    }
}

/// User choice when recovering detected idle time at the tail of an active session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IdleDisposition {
    /// Keep the full session duration unchanged.
    Keep,
    /// Discard the idle tail by trimming `end_utc_ms` to `idle_start_utc_ms`.
    Discard,
    /// Trim the work session and record the idle tail as a separate non-billable break entry.
    ReassignBreak,
}

/// Outcome of applying [`recover_idle_time`] to a [`TimeLogEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleRecoveryResult {
    /// Updated primary work entry, or `None` if discarding idle time left zero duration.
    pub updated_entry: Option<TimeLogEntry>,
    /// Newly created break entry when [`IdleDisposition::ReassignBreak`] is chosen.
    pub break_entry: Option<TimeLogEntry>,
}

/// Splits or trims a [`TimeLogEntry`] when the user returns from an idle period starting
/// at `idle_start_utc_ms`.
///
/// # Errors
/// Returns [`DomainError::InvalidTimeLog`] if the entry is invalid or `idle_start_utc_ms`
/// falls outside `[entry.start_utc_ms, entry.end_utc_ms]`.
pub fn recover_idle_time(
    entry: &TimeLogEntry,
    idle_start_utc_ms: i64,
    disposition: IdleDisposition,
    break_entry_id: u64,
) -> Result<IdleRecoveryResult, DomainError> {
    entry.validate()?;
    if idle_start_utc_ms < entry.start_utc_ms || idle_start_utc_ms > entry.end_utc_ms {
        return Err(DomainError::InvalidTimeLog {
            start_utc_ms: entry.start_utc_ms,
            end_utc_ms: idle_start_utc_ms,
        });
    }

    match disposition {
        IdleDisposition::Keep => Ok(IdleRecoveryResult {
            updated_entry: Some(entry.clone()),
            break_entry: None,
        }),
        IdleDisposition::Discard => {
            let updated_entry = trim_entry_to(entry, idle_start_utc_ms);
            Ok(IdleRecoveryResult {
                updated_entry,
                break_entry: None,
            })
        }
        IdleDisposition::ReassignBreak => {
            let updated_entry = trim_entry_to(entry, idle_start_utc_ms);
            let break_entry = if entry.end_utc_ms > idle_start_utc_ms {
                Some(TimeLogEntry {
                    id: break_entry_id,
                    task_id: None,
                    project_id: None,
                    tags: vec!["break".to_owned()],
                    start_utc_ms: idle_start_utc_ms,
                    end_utc_ms: entry.end_utc_ms,
                    billable_cents_per_hour: None,
                    source: entry.source,
                    notes: String::new(),
                    billable: false,
                    client_id: None,
                    invoiced_ref: None,
                    breaks: Vec::new(),
                })
            } else {
                None
            };
            Ok(IdleRecoveryResult {
                updated_entry,
                break_entry,
            })
        }
    }
}

fn trim_entry_to(entry: &TimeLogEntry, new_end_utc_ms: i64) -> Option<TimeLogEntry> {
    if new_end_utc_ms <= entry.start_utc_ms {
        return None;
    }
    let mut trimmed = entry.clone();
    trimmed.end_utc_ms = new_end_utc_ms;
    trimmed.breaks.retain_mut(|brk| {
        if brk.start_utc_ms >= new_end_utc_ms {
            return false;
        }
        if brk.end_utc_ms > new_end_utc_ms {
            brk.end_utc_ms = new_end_utc_ms;
        }
        brk.end_utc_ms > brk.start_utc_ms
    });
    Some(trimmed)
}

/// Date-range presets for filtering analytics reports and exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DateRangePreset {
    /// Only `as_of`.
    Today,
    /// Only `as_of - 1 day`.
    Yesterday,
    /// ISO week containing `as_of` (Monday through Sunday).
    ThisWeek,
    /// Previous ISO week (Monday through Sunday).
    LastWeek,
    /// Calendar month containing `as_of`.
    ThisMonth,
    /// Previous calendar month.
    LastMonth,
    /// Calendar quarter (`Q1..Q4`) containing `as_of`.
    ThisQuarter,
    /// January 1 of `as_of.year` through `as_of`.
    YearToDate,
    /// Unbounded all-time range.
    #[default]
    AllTime,
}

impl DateRangePreset {
    /// All date-range presets in UI selector order.
    pub const ALL: [Self; 9] = [
        Self::Today,
        Self::Yesterday,
        Self::ThisWeek,
        Self::LastWeek,
        Self::ThisMonth,
        Self::LastMonth,
        Self::ThisQuarter,
        Self::YearToDate,
        Self::AllTime,
    ];

    /// Returns a human-readable preset label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::ThisWeek => "This Week",
            Self::LastWeek => "Last Week",
            Self::ThisMonth => "This Month",
            Self::LastMonth => "Last Month",
            Self::ThisQuarter => "This Quarter",
            Self::YearToDate => "Year to Date",
            Self::AllTime => "All Time",
        }
    }

    /// Returns the inclusive `(start_day, end_day)` bounds for `as_of`, or `None` for [`Self::AllTime`].
    #[must_use]
    pub fn bounds(self, as_of: NaiveDay) -> Option<(NaiveDay, NaiveDay)> {
        match self {
            Self::Today => Some((as_of, as_of)),
            Self::Yesterday => {
                let y = as_of.add_days(-1);
                Some((y, y))
            }
            Self::ThisWeek => {
                let mon = as_of.week_start_monday();
                Some((mon, mon.add_days(6)))
            }
            Self::LastWeek => {
                let mon = as_of.week_start_monday().add_days(-7);
                Some((mon, mon.add_days(6)))
            }
            Self::ThisMonth => {
                let last_day = days_in_month(as_of.year, as_of.month).max(1);
                Some((
                    NaiveDay {
                        year: as_of.year,
                        month: as_of.month,
                        day: 1,
                    },
                    NaiveDay {
                        year: as_of.year,
                        month: as_of.month,
                        day: last_day,
                    },
                ))
            }
            Self::LastMonth => {
                let (year, month) = if as_of.month <= 1 {
                    (as_of.year - 1, 12_u8)
                } else {
                    (as_of.year, as_of.month - 1)
                };
                let last_day = days_in_month(year, month).max(1);
                Some((
                    NaiveDay {
                        year,
                        month,
                        day: 1,
                    },
                    NaiveDay {
                        year,
                        month,
                        day: last_day,
                    },
                ))
            }
            Self::ThisQuarter => {
                let q_start_month = ((as_of.month.saturating_sub(1)) / 3) * 3 + 1;
                let q_end_month = q_start_month + 2;
                let last_day = days_in_month(as_of.year, q_end_month).max(1);
                Some((
                    NaiveDay {
                        year: as_of.year,
                        month: q_start_month,
                        day: 1,
                    },
                    NaiveDay {
                        year: as_of.year,
                        month: q_end_month,
                        day: last_day,
                    },
                ))
            }
            Self::YearToDate => Some((
                NaiveDay {
                    year: as_of.year,
                    month: 1,
                    day: 1,
                },
                as_of,
            )),
            Self::AllTime => None,
        }
    }

    /// Returns `true` if `day` falls inside this preset window relative to `as_of`.
    #[must_use]
    pub fn contains(self, day: NaiveDay, as_of: NaiveDay) -> bool {
        match self.bounds(as_of) {
            Some((start, end)) => day >= start && day <= end,
            None => true,
        }
    }
}

/// Filter criteria applied when computing a filtered [`AnalyticsReport`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct AnalyticsFilter {
    /// Restrict to entries belonging to a specific client ID.
    #[serde(default)]
    pub client_id: Option<u64>,
    /// Restrict to entries belonging to a specific project ID (direct or resolved via task).
    #[serde(default)]
    pub project_id: Option<u64>,
    /// Restrict to entries containing this tag (case-insensitive, leading `#` ignored).
    #[serde(default)]
    pub tag: Option<String>,
    /// Restrict to billable entries only (`entry.billable == true`).
    #[serde(default)]
    pub billable_only: bool,
    /// Restrict to entries captured from a specific [`TimeLogSource`].
    #[serde(default)]
    pub source: Option<TimeLogSource>,
}

impl AnalyticsFilter {
    /// Returns `true` when `entry` satisfies all active filter criteria.
    #[must_use]
    pub fn matches(&self, entry: &TimeLogEntry, resolved_project: Option<u64>) -> bool {
        if let Some(cid) = self.client_id
            && entry.client_id != Some(cid)
        {
            return false;
        }
        if let Some(pid) = self.project_id
            && resolved_project != Some(pid)
        {
            return false;
        }
        if self.billable_only && !entry.billable {
            return false;
        }
        if let Some(src) = self.source
            && entry.source != src
        {
            return false;
        }
        if let Some(ref want_tag) = self.tag {
            let needle = want_tag.trim().trim_start_matches('#');
            if !needle.is_empty() {
                let has_tag = entry.tags.iter().any(|t| {
                    t.trim()
                        .trim_start_matches('#')
                        .eq_ignore_ascii_case(needle)
                });
                if !has_tag {
                    return false;
                }
            }
        }
        true
    }
}

/// On-device cognitive focus quality and burnout risk indicators.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FocusQualityMetrics {
    /// Composite focus quality score in `0..=100`.
    pub score_0_100: u8,
    /// Average uninterrupted work session length in minutes.
    pub avg_session_minutes: f64,
    /// Fraction (`0.0..=1.0`) of work time spent in deep-work sessions (`>= 25m`) or productive apps.
    pub deep_work_ratio: f64,
    /// Estimated context switches per active hour.
    pub switches_per_hour: f64,
    /// `true` when long daily totals (`> 10h`) or unbroken stretches (`> 3h`) indicate burnout risk.
    pub burnout_warning: bool,
}

/// Comparison between planned task estimates and actual tracked focus minutes.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct EstimateAccuracy {
    /// Total estimated minutes across tasks that have both estimates and logged time.
    pub estimated_minutes: u64,
    /// Total actual logged minutes for those same tasks.
    pub actual_minutes: u64,
    /// `actual_minutes / estimated_minutes` (`1.0` = exact, `> 1.0` = underestimated).
    pub ratio: Option<f64>,
}

/// One day's aggregated activity cell in the 365-day contribution heatmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityHeatmapDay {
    /// Local calendar day (using the report's `tz_offset_minutes`).
    pub day: NaiveDay,
    /// Total focused minutes logged on `day`.
    pub total_minutes: u32,
    /// Number of time-log sessions starting on `day`.
    pub session_count: u32,
}

/// Local-only productivity analytics report generated purely in-memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsReport {
    /// Reference local calendar day (`as_of`) for daily, weekly, and 365-day windows.
    pub as_of: NaiveDay,
    /// Focused minutes logged on `as_of` (in local time).
    pub daily_total_minutes: u64,
    /// Focused minutes logged across the trailing 7 days (`as_of - 6 ..= as_of`, in local time).
    pub weekly_total_minutes: u64,
    /// Focused minutes across all supplied entries matching the active filter and date range.
    pub total_logged_minutes: u64,
    /// Estimated vs. actual effort accuracy across matched tasks.
    pub estimate_accuracy: EstimateAccuracy,
    /// 24-hour peak productivity histogram (`hourly_histogram[hour]` = minutes in local hour `0..24`).
    pub hourly_histogram: [u32; 24],
    /// Focused minutes grouped by `project_id` (`None` = unassigned).
    pub project_minutes: BTreeMap<Option<u64>, u64>,
    /// Focused minutes grouped by tag.
    pub tag_minutes: BTreeMap<String, u64>,
    /// 365-day chronological activity heatmap ending on `as_of` (in local time).
    pub heatmap_365: Vec<ActivityHeatmapDay>,
    /// Total local-only billable sum in minor currency units.
    pub total_billable_cents: u64,
    /// Local timezone offset from UTC in minutes used when computing this report.
    #[serde(default)]
    pub tz_offset_minutes: i32,
    /// Total focused minutes within the selected [`DateRangePreset`] and [`AnalyticsFilter`].
    #[serde(default)]
    pub range_total_minutes: u64,
    /// Total billable minutes in the selected range and filter.
    #[serde(default)]
    pub billable_minutes: u64,
    /// Total non-billable minutes in the selected range and filter.
    #[serde(default)]
    pub non_billable_minutes: u64,
    /// On-device focus quality metrics for the selected range and filter.
    #[serde(default)]
    pub focus_quality: FocusQualityMetrics,
}

impl AnalyticsReport {
    /// Computes an [`AnalyticsReport`] in UTC across all entries (backward-compatible wrapper).
    ///
    /// Delegates to [`Self::compute_with_filter`] with `tz_offset_minutes = 0`,
    /// [`DateRangePreset::AllTime`], and [`AnalyticsFilter::default`].
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if any entry has `end_utc_ms < start_utc_ms`.
    pub fn compute(
        entries: &[TimeLogEntry],
        graph: Option<&TaskGraph>,
        as_of: NaiveDay,
    ) -> Result<Self, DomainError> {
        Self::compute_with_filter(
            entries,
            graph,
            as_of,
            0,
            DateRangePreset::AllTime,
            &AnalyticsFilter::default(),
        )
    }

    /// Computes a local-timezone [`AnalyticsReport`] with date-range and attribute filtering.
    ///
    /// All daily, weekly, range, 24-hour peak histogram, and 365-day heatmap buckets shift
    /// UTC timestamps by `tz_offset_minutes * 60_000` milliseconds before attribution.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if any entry or break interval is invalid.
    pub fn compute_with_filter(
        entries: &[TimeLogEntry],
        graph: Option<&TaskGraph>,
        as_of: NaiveDay,
        tz_offset_minutes: i32,
        range: DateRangePreset,
        filter: &AnalyticsFilter,
    ) -> Result<Self, DomainError> {
        let tz_offset_ms = i64::from(tz_offset_minutes).saturating_mul(MILLIS_PER_MINUTE);
        let week_start = as_of.add_days(-6);
        let heatmap_start = as_of.add_days(-((HEATMAP_DAYS as i64) - 1));

        let mut daily_secs = 0_u64;
        let mut weekly_secs = 0_u64;
        let mut range_secs = 0_u64;
        let mut billable_secs = 0_u64;
        let mut non_billable_secs = 0_u64;
        let mut total_billable_cents = 0_u64;
        let mut hourly_secs = [0_u64; 24];
        let mut project_secs: BTreeMap<Option<u64>, u64> = BTreeMap::new();
        let mut tag_secs: BTreeMap<String, u64> = BTreeMap::new();
        let mut task_actual_secs: BTreeMap<u64, u64> = BTreeMap::new();
        let mut heatmap_secs: BTreeMap<NaiveDay, (u64, u32)> = BTreeMap::new();
        let mut range_entries: Vec<&TimeLogEntry> = Vec::new();

        for entry in entries {
            entry.validate()?;

            let resolved_project = entry.project_id.or_else(|| {
                entry
                    .task_id
                    .and_then(|tid| graph.and_then(|g| g.task(tid)).and_then(|t| t.project_id))
            });

            if !filter.matches(entry, resolved_project) {
                continue;
            }

            let secs = entry.net_duration_secs();
            let start_day = local_day_from_utc_ms(entry.start_utc_ms, tz_offset_ms);

            if start_day == as_of {
                daily_secs = daily_secs.saturating_add(secs);
            }
            if start_day >= week_start && start_day <= as_of {
                weekly_secs = weekly_secs.saturating_add(secs);
            }
            if start_day >= heatmap_start && start_day <= as_of {
                let slot = heatmap_secs.entry(start_day).or_insert((0, 0));
                slot.0 = slot.0.saturating_add(secs);
                slot.1 = slot.1.saturating_add(1);
            }

            if !range.contains(start_day, as_of) {
                continue;
            }

            range_entries.push(entry);
            range_secs = range_secs.saturating_add(secs);
            if entry.billable {
                billable_secs = billable_secs.saturating_add(secs);
            } else {
                non_billable_secs = non_billable_secs.saturating_add(secs);
            }
            total_billable_cents = total_billable_cents.saturating_add(entry.billable_cents());

            // Attribute exact active work seconds to each local hour bucket crossed by the session.
            for (seg_start, seg_end) in entry.active_work_intervals_ms() {
                accumulate_hourly_secs(
                    seg_start.saturating_add(tz_offset_ms),
                    seg_end.saturating_add(tz_offset_ms),
                    &mut hourly_secs,
                );
            }

            *project_secs.entry(resolved_project).or_insert(0) += secs;

            for tag in &entry.tags {
                let norm = tag.trim().trim_start_matches('#').to_owned();
                if !norm.is_empty() {
                    *tag_secs.entry(norm).or_insert(0) += secs;
                }
            }

            if let Some(tid) = entry.task_id {
                *task_actual_secs.entry(tid).or_insert(0) += secs;
            }
        }

        let mut hourly_histogram = [0_u32; 24];
        for (idx, &secs) in hourly_secs.iter().enumerate() {
            hourly_histogram[idx] = u32::try_from(secs.saturating_add(30) / 60).unwrap_or(u32::MAX);
        }

        let project_minutes: BTreeMap<Option<u64>, u64> = project_secs
            .into_iter()
            .map(|(k, s)| (k, s.saturating_add(30) / 60))
            .collect();

        let tag_minutes: BTreeMap<String, u64> = tag_secs
            .into_iter()
            .map(|(k, s)| (k, s.saturating_add(30) / 60))
            .collect();

        let estimate_accuracy = compute_estimate_accuracy(&task_actual_secs, graph);
        let focus_quality = compute_entry_focus_quality(&range_entries, tz_offset_ms);

        let mut heatmap_365 = Vec::with_capacity(HEATMAP_DAYS);
        for offset in 0..HEATMAP_DAYS {
            let day = heatmap_start.add_days(offset as i64);
            let (secs, count) = heatmap_secs.get(&day).copied().unwrap_or((0, 0));
            let mins = u32::try_from(secs.saturating_add(30) / 60).unwrap_or(u32::MAX);
            heatmap_365.push(ActivityHeatmapDay {
                day,
                total_minutes: mins,
                session_count: count,
            });
        }

        let range_total_minutes = range_secs.saturating_add(30) / 60;

        Ok(Self {
            as_of,
            daily_total_minutes: daily_secs.saturating_add(30) / 60,
            weekly_total_minutes: weekly_secs.saturating_add(30) / 60,
            total_logged_minutes: range_total_minutes,
            estimate_accuracy,
            hourly_histogram,
            project_minutes,
            tag_minutes,
            heatmap_365,
            total_billable_cents,
            tz_offset_minutes,
            range_total_minutes,
            billable_minutes: billable_secs.saturating_add(30) / 60,
            non_billable_minutes: non_billable_secs.saturating_add(30) / 60,
            focus_quality,
        })
    }

    /// Returns the local hour (`0..24`) with the highest focused minutes, or `None` if empty.
    #[must_use]
    pub fn peak_hour(&self) -> Option<u8> {
        self.hourly_histogram
            .iter()
            .enumerate()
            .filter(|&(_, &mins)| mins > 0)
            .max_by(|(ha, ma), (hb, mb)| ma.cmp(mb).then_with(|| hb.cmp(ha)))
            .map(|(hour, _)| hour as u8)
    }

    /// Serializes this report to pretty-printed JSON.
    ///
    /// # Errors
    /// Returns [`serde_json::Error`] if serialization fails.
    pub fn export_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Renders a clean local-only GitHub-Flavored Markdown weekly analytics report in 24-hour notation.
    #[must_use]
    pub fn export_weekly_markdown(&self, graph: Option<&TaskGraph>) -> String {
        self.export_weekly_markdown_with_clock(graph, true)
    }

    /// Renders a clean local-only GitHub-Flavored Markdown weekly analytics report, honoring
    /// either 24-hour (`14:00`) or 12-hour (`2:00 PM`) clock formatting.
    #[must_use]
    pub fn export_weekly_markdown_with_clock(
        &self,
        graph: Option<&TaskGraph>,
        use_24h: bool,
    ) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Weekly Productivity Report ({})", self.as_of);
        let _ = writeln!(out);
        let _ = writeln!(out, "- **Daily Total:** {} min", self.daily_total_minutes);
        let _ = writeln!(
            out,
            "- **Weekly Total (7d):** {} min",
            self.weekly_total_minutes
        );
        let _ = writeln!(
            out,
            "- **All-Time Logged:** {} min",
            self.total_logged_minutes
        );

        if let Some(ratio) = self.estimate_accuracy.ratio {
            let _ = writeln!(
                out,
                "- **Estimate Accuracy:** {:.2}x ({}m actual vs {}m estimated)",
                ratio,
                self.estimate_accuracy.actual_minutes,
                self.estimate_accuracy.estimated_minutes
            );
        }
        if let Some(hour) = self.peak_hour() {
            let tz_label = if self.tz_offset_minutes == 0 {
                "UTC"
            } else {
                "Local"
            };
            let hour_label = if use_24h {
                format!("{hour:02}:00")
            } else {
                let h = hour % 24;
                let period = if h < 12 { "AM" } else { "PM" };
                let h12 = match h % 12 {
                    0 => 12,
                    v => v,
                };
                format!("{h12}:00 {period}")
            };
            let _ = writeln!(
                out,
                "- **Peak Productivity Hour ({tz_label}):** {hour_label} ({} min)",
                self.hourly_histogram[usize::from(hour)]
            );
        }
        if self.total_billable_cents > 0 {
            let dollars = self.total_billable_cents / 100;
            let cents = self.total_billable_cents % 100;
            let _ = writeln!(out, "- **Local Billable Total:** ${dollars}.{cents:02}");
        }

        if !self.project_minutes.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Project Breakdown");
            let _ = writeln!(out);
            let _ = writeln!(out, "| Project | Minutes |");
            let _ = writeln!(out, "| --- | ---: |");
            for (&project_id, &minutes) in &self.project_minutes {
                let label = match project_id {
                    Some(pid) => graph
                        .and_then(|g| g.project(pid))
                        .map_or_else(|| format!("Project #{pid}"), |p| p.title.clone()),
                    None => "Unassigned".to_owned(),
                };
                let _ = writeln!(out, "| {label} | {minutes} |");
            }
        }

        if !self.tag_minutes.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Tag Breakdown");
            let _ = writeln!(out);
            let _ = writeln!(out, "| Tag | Minutes |");
            let _ = writeln!(out, "| --- | ---: |");
            for (tag, &minutes) in &self.tag_minutes {
                let _ = writeln!(out, "| #{tag} | {minutes} |");
            }
        }

        out
    }
}

/// Exports time log entries to RFC 4180 CSV.
#[must_use]
pub fn export_entries_csv(entries: &[TimeLogEntry]) -> String {
    let mut out = String::from(
        "id,task_id,project_id,tags,start_utc_ms,end_utc_ms,duration_minutes,billable_cents,source,client_id,billable,invoiced_ref,notes\n",
    );
    for entry in entries {
        let task_str = entry.task_id.map_or_else(String::new, |v| v.to_string());
        let project_str = entry.project_id.map_or_else(String::new, |v| v.to_string());
        let client_str = entry.client_id.map_or_else(String::new, |v| v.to_string());
        let invoiced_str = entry
            .invoiced_ref
            .as_deref()
            .map(escape_csv_field)
            .unwrap_or_default();
        let notes_escaped = escape_csv_field(&entry.notes);
        let tags_joined = entry.tags.join(";");
        let tags_escaped = escape_csv_field(&tags_joined);
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{:.2},{},{},{},{},{},{}",
            entry.id,
            task_str,
            project_str,
            tags_escaped,
            entry.start_utc_ms,
            entry.end_utc_ms,
            entry.duration_minutes(),
            entry.billable_cents(),
            entry.source.as_str(),
            client_str,
            entry.billable,
            invoiced_str,
            notes_escaped,
        );
    }
    out
}

pub(crate) const fn local_day_from_utc_ms(utc_ms: i64, tz_offset_ms: i64) -> NaiveDay {
    NaiveDay::from_epoch_days(
        utc_ms
            .saturating_add(tz_offset_ms)
            .div_euclid(MILLIS_PER_DAY),
    )
}

fn compute_entry_focus_quality(
    entries: &[&TimeLogEntry],
    tz_offset_ms: i64,
) -> FocusQualityMetrics {
    let mut total_secs = 0_u64;
    let mut deep_secs = 0_u64;
    let mut session_count = 0_u64;
    let mut unbroken_warning = false;
    let mut per_day_secs: BTreeMap<NaiveDay, u64> = BTreeMap::new();

    for entry in entries {
        let net = entry.net_duration_secs();
        if net == 0 {
            continue;
        }
        session_count = session_count.saturating_add(1);
        total_secs = total_secs.saturating_add(net);
        if net >= DEEP_WORK_THRESHOLD_SECS {
            deep_secs = deep_secs.saturating_add(net);
        }
        if entry.breaks.is_empty() && net > UNBROKEN_BURNOUT_SECS {
            unbroken_warning = true;
        }
        let day = local_day_from_utc_ms(entry.start_utc_ms, tz_offset_ms);
        let day_total = per_day_secs.entry(day).or_insert(0);
        *day_total = day_total.saturating_add(net);
    }

    if session_count == 0 || total_secs == 0 {
        return FocusQualityMetrics::default();
    }

    let avg_session_minutes = (total_secs as f64 / 60.0) / (session_count as f64);
    let deep_work_ratio = (deep_secs as f64 / total_secs as f64).clamp(0.0, 1.0);
    let total_hours = (total_secs as f64) / 3_600.0;
    let switches_per_hour = if session_count > 1 && total_hours > 0.0 {
        ((session_count - 1) as f64) / total_hours
    } else {
        0.0
    };
    let daily_burnout = per_day_secs.values().any(|&s| s > DAILY_BURNOUT_SECS);
    let burnout_warning = daily_burnout || unbroken_warning;

    let deep_component = deep_work_ratio * 50.0;
    let session_component = (avg_session_minutes / 45.0).min(1.0) * 30.0;
    let switch_component = (1.0 - (switches_per_hour / 20.0).min(1.0)) * 20.0;
    let score = (deep_component + session_component + switch_component)
        .round()
        .clamp(0.0, 100.0) as u8;

    FocusQualityMetrics {
        score_0_100: score,
        avg_session_minutes,
        deep_work_ratio,
        switches_per_hour,
        burnout_warning,
    }
}

fn escape_csv_field(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        let mut escaped = String::with_capacity(field.len() + 2);
        escaped.push('"');
        for ch in field.chars() {
            if ch == '"' {
                escaped.push('"');
            }
            escaped.push(ch);
        }
        escaped.push('"');
        escaped
    } else {
        field.to_owned()
    }
}

fn accumulate_hourly_secs(start_ms: i64, end_ms: i64, buckets: &mut [u64; 24]) {
    if end_ms <= start_ms {
        return;
    }
    let mut cursor = start_ms;
    while cursor < end_ms {
        let hour_floor = cursor.div_euclid(MILLIS_PER_HOUR) * MILLIS_PER_HOUR;
        let next_hour = hour_floor.saturating_add(MILLIS_PER_HOUR);
        let slice_end = end_ms.min(next_hour);
        let delta_ms = slice_end.saturating_sub(cursor);
        let hour_idx = cursor.div_euclid(MILLIS_PER_HOUR).rem_euclid(24) as usize;
        let secs = u64::try_from(delta_ms / MILLIS_PER_SECOND).unwrap_or(0);
        buckets[hour_idx] = buckets[hour_idx].saturating_add(secs);
        cursor = slice_end;
    }
}

fn compute_estimate_accuracy(
    task_actual_secs: &BTreeMap<u64, u64>,
    graph: Option<&TaskGraph>,
) -> EstimateAccuracy {
    let Some(graph) = graph else {
        return EstimateAccuracy::default();
    };
    let mut estimated_minutes = 0_u64;
    let mut actual_minutes = 0_u64;

    for (&task_id, &secs) in task_actual_secs {
        if let Some(task) = graph.task(task_id)
            && let Some(est) = task.estimate_minutes
            && est > 0
        {
            estimated_minutes = estimated_minutes.saturating_add(u64::from(est));
            actual_minutes = actual_minutes.saturating_add(secs.saturating_add(30) / 60);
        }
    }

    let ratio = if estimated_minutes == 0 {
        None
    } else {
        Some((actual_minutes as f64) / (estimated_minutes as f64))
    };

    EstimateAccuracy {
        estimated_minutes,
        actual_minutes,
        ratio,
    }
}
