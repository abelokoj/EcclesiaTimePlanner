//! Dedicated work-time shift tracking, overtime/flex-time balance banks, leave calendars,
//! client billing cascades, project budget burn, immutable invoice locking, printable HTML
//! timesheets, and opt-in local passive activity classification & focus quality scoring.
//!
//! Pure Rust with zero UI or OS dependencies.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use ecclesia_temporal::days_in_month;
use serde::{Deserialize, Serialize};

use crate::analytics::{
    BreakInterval, FocusQualityMetrics, IdleDisposition, IdleRecoveryResult, RoundingRule,
    TimeLogEntry, TimeLogSource, local_day_from_utc_ms, recover_idle_time,
};
use crate::date::{NaiveDay, Weekday};
use crate::tasks::{DomainError, TaskGraph};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_MINUTE: i64 = 60_000;
const MILLIS_PER_DAY: i64 = 86_400_000;
const SECONDS_PER_HOUR: u64 = 3_600;
const BPS_SCALE: u128 = 10_000;
const DEEP_WORK_THRESHOLD_SECS: u64 = 25 * 60;
const DAILY_BURNOUT_SECS: u64 = 10 * 3_600;
const UNBROKEN_BURNOUT_SECS: u64 = 3 * 3_600;

const fn default_break_threshold_minutes() -> u32 {
    360
}

const fn default_break_deduct_minutes() -> u32 {
    30
}

const fn default_weekday_target_minutes() -> [u16; 7] {
    [480, 480, 480, 480, 480, 0, 0]
}

const fn default_daily_overtime_threshold() -> u16 {
    480
}

const fn default_weekly_overtime_threshold() -> u16 {
    2_400
}

const fn default_full_day_bps() -> u16 {
    10_000
}

const fn default_allowance_year() -> i32 {
    2026
}

const fn default_annual_pto_days() -> f64 {
    20.0
}

const fn default_true() -> bool {
    true
}

const fn default_alert_threshold_pct() -> u8 {
    80
}

const fn default_activity_retention_days() -> u16 {
    30
}

fn default_activity_blocklist() -> Vec<String> {
    vec![
        "1password".to_owned(),
        "bitwarden".to_owned(),
        "keepass".to_owned(),
        "incognito".to_owned(),
        "inprivate".to_owned(),
    ]
}

// ============================================================================
// W2: Work Clock Shifts, Auto-Breaks, Schedules, Overtime Bank, Leave & Pace
// ============================================================================

/// Automatic break deduction rule for labor-law compliance (e.g., deduct 30m after 6h).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BreakDeductionRule {
    /// Whether automatic break deduction is applied on clock-out.
    #[serde(default)]
    pub enabled: bool,
    /// Gross shift duration threshold in minutes above which a break is required (default `360`).
    #[serde(default = "default_break_threshold_minutes")]
    pub threshold_minutes: u32,
    /// Minimum required break duration in minutes once threshold is exceeded (default `30`).
    #[serde(default = "default_break_deduct_minutes")]
    pub deduct_minutes: u32,
    /// Optional unbroken-work threshold in minutes before raising a break reminder (default `345`).
    #[serde(default)]
    pub warn_after_minutes: Option<u32>,
}

impl Default for BreakDeductionRule {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_minutes: default_break_threshold_minutes(),
            deduct_minutes: default_break_deduct_minutes(),
            warn_after_minutes: Some(345),
        }
    }
}

impl BreakDeductionRule {
    /// Returns additional break minutes to auto-deduct given gross shift and recorded break minutes.
    #[must_use]
    pub const fn additional_deduction_minutes(
        &self,
        gross_minutes: u32,
        recorded_break_minutes: u32,
    ) -> u32 {
        if !self.enabled || gross_minutes <= self.threshold_minutes {
            return 0;
        }
        self.deduct_minutes.saturating_sub(recorded_break_minutes)
    }

    /// Returns `true` when unbroken work minutes have reached the configured break reminder.
    #[must_use]
    pub const fn should_warn(&self, unbroken_work_minutes: u32) -> bool {
        match self.warn_after_minutes {
            Some(limit) if limit > 0 => unbroken_work_minutes >= limit,
            _ => false,
        }
    }
}

/// A live workday shift supporting inline breaks, mid-shift task switching, idle recovery,
/// and conversion into finalized [`TimeLogEntry`] records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveWorkShift {
    /// Start timestamp of the current shift segment in UTC milliseconds.
    pub started_utc_ms: i64,
    /// Optional linked task ID.
    #[serde(default)]
    pub task_id: Option<u64>,
    /// Optional linked project ID.
    #[serde(default)]
    pub project_id: Option<u64>,
    /// Optional linked client ID.
    #[serde(default)]
    pub client_id: Option<u64>,
    /// Free-form tags attached to this shift.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Notes attached to this shift.
    #[serde(default)]
    pub notes: String,
    /// Whether the emitted time log entry should be marked billable.
    #[serde(default)]
    pub billable: bool,
    /// Optional explicit hourly billing rate override in minor currency units.
    #[serde(default)]
    pub billable_cents_per_hour: Option<u32>,
    /// Completed break intervals taken during this shift.
    #[serde(default)]
    pub breaks: Vec<BreakInterval>,
    /// Start timestamp in UTC milliseconds if currently paused on a break.
    #[serde(default)]
    pub paused_since_utc_ms: Option<i64>,
}

impl ActiveWorkShift {
    /// Punches in a new live work shift at `now_utc_ms`.
    #[must_use]
    pub fn punch_in(
        now_utc_ms: i64,
        task_id: Option<u64>,
        project_id: Option<u64>,
        client_id: Option<u64>,
    ) -> Self {
        Self {
            started_utc_ms: now_utc_ms,
            task_id,
            project_id,
            client_id,
            tags: Vec::new(),
            notes: String::new(),
            billable: false,
            billable_cents_per_hour: None,
            breaks: Vec::new(),
            paused_since_utc_ms: None,
        }
    }

    /// Returns `true` if the shift is currently paused for a break.
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused_since_utc_ms.is_some()
    }

    /// Starts an inline break pause at `now_utc_ms`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if `now_utc_ms < started_utc_ms`, or
    /// [`DomainError::InvalidSchedule`] if the shift is already paused.
    pub fn pause_break(&mut self, now_utc_ms: i64) -> Result<(), DomainError> {
        if now_utc_ms < self.started_utc_ms {
            return Err(DomainError::InvalidTimeLog {
                start_utc_ms: self.started_utc_ms,
                end_utc_ms: now_utc_ms,
            });
        }
        if self.paused_since_utc_ms.is_some() {
            return Err(DomainError::InvalidSchedule(
                "work shift is already paused".to_owned(),
            ));
        }
        self.paused_since_utc_ms = Some(now_utc_ms);
        Ok(())
    }

    /// Ends the current break pause at `now_utc_ms` and records a [`BreakInterval`].
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidSchedule`] if not paused, or
    /// [`DomainError::InvalidTimeLog`] if `now_utc_ms` precedes the pause start.
    pub fn resume_break(&mut self, now_utc_ms: i64) -> Result<BreakInterval, DomainError> {
        let Some(pause_start) = self.paused_since_utc_ms else {
            return Err(DomainError::InvalidSchedule(
                "work shift is not paused".to_owned(),
            ));
        };
        if now_utc_ms < pause_start {
            return Err(DomainError::InvalidTimeLog {
                start_utc_ms: pause_start,
                end_utc_ms: now_utc_ms,
            });
        }
        let interval = BreakInterval::new(pause_start, now_utc_ms);
        self.breaks.push(interval);
        self.paused_since_utc_ms = None;
        Ok(interval)
    }

    /// Returns total break seconds elapsed as of `now_utc_ms`, including any active pause.
    #[must_use]
    pub fn elapsed_break_secs(&self, now_utc_ms: i64) -> u64 {
        let mut total_ms = 0_u64;
        for brk in &self.breaks {
            total_ms = total_ms.saturating_add(brk.duration_ms());
        }
        if let Some(pause_start) = self.paused_since_utc_ms
            && now_utc_ms > pause_start
        {
            total_ms = total_ms
                .saturating_add(u64::try_from(now_utc_ms.saturating_sub(pause_start)).unwrap_or(0));
        }
        total_ms / 1_000
    }

    /// Returns net worked seconds elapsed as of `now_utc_ms` (gross duration minus breaks).
    #[must_use]
    pub fn elapsed_net_secs(&self, now_utc_ms: i64) -> u64 {
        if now_utc_ms <= self.started_utc_ms {
            return 0;
        }
        let gross_secs =
            u64::try_from(now_utc_ms.saturating_sub(self.started_utc_ms)).unwrap_or(0) / 1_000;
        gross_secs.saturating_sub(self.elapsed_break_secs(now_utc_ms))
    }

    /// Closes the current segment into a finalized [`TimeLogEntry`] and seamlessly starts
    /// a new segment at `now_utc_ms` for a different task/project/client.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if `now_utc_ms` precedes shift or active pause start.
    pub fn switch_task(
        &mut self,
        now_utc_ms: i64,
        finished_entry_id: u64,
        next_task_id: Option<u64>,
        next_project_id: Option<u64>,
        next_client_id: Option<u64>,
    ) -> Result<TimeLogEntry, DomainError> {
        let completed = self
            .clone()
            .clock_out(now_utc_ms, finished_entry_id, None)?;
        self.started_utc_ms = now_utc_ms;
        self.task_id = next_task_id;
        self.project_id = next_project_id;
        self.client_id = next_client_id;
        self.notes.clear();
        self.breaks.clear();
        self.paused_since_utc_ms = None;
        Ok(completed)
    }

    /// Applies an [`IdleDisposition`] to an active shift when the user returns from idle.
    ///
    /// - [`IdleDisposition::Keep`]: keeps the shift untouched.
    /// - [`IdleDisposition::Discard`]: records `[idle_start_utc_ms, now_utc_ms]` as an inline
    ///   break so the idle span is excluded from net worked duration.
    /// - [`IdleDisposition::ReassignBreak`]: records the break inline and also emits a
    ///   standalone non-billable `"break"` [`TimeLogEntry`] with `break_entry_id`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if timestamps are out of order.
    pub fn recover_idle(
        &mut self,
        idle_start_utc_ms: i64,
        now_utc_ms: i64,
        disposition: IdleDisposition,
        break_entry_id: u64,
    ) -> Result<Option<TimeLogEntry>, DomainError> {
        if idle_start_utc_ms < self.started_utc_ms || now_utc_ms < idle_start_utc_ms {
            return Err(DomainError::InvalidTimeLog {
                start_utc_ms: self.started_utc_ms,
                end_utc_ms: idle_start_utc_ms.min(now_utc_ms),
            });
        }
        match disposition {
            IdleDisposition::Keep => Ok(None),
            IdleDisposition::Discard => {
                if now_utc_ms > idle_start_utc_ms {
                    self.breaks
                        .push(BreakInterval::new(idle_start_utc_ms, now_utc_ms));
                }
                Ok(None)
            }
            IdleDisposition::ReassignBreak => {
                if now_utc_ms <= idle_start_utc_ms {
                    return Ok(None);
                }
                self.breaks
                    .push(BreakInterval::new(idle_start_utc_ms, now_utc_ms));
                Ok(Some(TimeLogEntry {
                    id: break_entry_id,
                    task_id: None,
                    project_id: None,
                    tags: vec!["break".to_owned()],
                    start_utc_ms: idle_start_utc_ms,
                    end_utc_ms: now_utc_ms,
                    billable_cents_per_hour: None,
                    source: TimeLogSource::WorkClock,
                    notes: "Idle break".to_owned(),
                    billable: false,
                    client_id: None,
                    invoiced_ref: None,
                    breaks: Vec::new(),
                }))
            }
        }
    }

    /// Clocks out at `now_utc_ms` and converts the shift into a validated [`TimeLogEntry`],
    /// optionally applying an automatic [`BreakDeductionRule`].
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if `now_utc_ms` precedes shift start or active pause.
    pub fn clock_out(
        mut self,
        now_utc_ms: i64,
        entry_id: u64,
        break_rule: Option<&BreakDeductionRule>,
    ) -> Result<TimeLogEntry, DomainError> {
        if now_utc_ms < self.started_utc_ms {
            return Err(DomainError::InvalidTimeLog {
                start_utc_ms: self.started_utc_ms,
                end_utc_ms: now_utc_ms,
            });
        }
        if let Some(pause_start) = self.paused_since_utc_ms.take() {
            if now_utc_ms < pause_start {
                return Err(DomainError::InvalidTimeLog {
                    start_utc_ms: pause_start,
                    end_utc_ms: now_utc_ms,
                });
            }
            if now_utc_ms > pause_start {
                self.breaks
                    .push(BreakInterval::new(pause_start, now_utc_ms));
            }
        }

        let mut entry = TimeLogEntry {
            id: entry_id,
            task_id: self.task_id,
            project_id: self.project_id,
            tags: self.tags,
            start_utc_ms: self.started_utc_ms,
            end_utc_ms: now_utc_ms,
            billable_cents_per_hour: self.billable_cents_per_hour,
            source: TimeLogSource::WorkClock,
            notes: self.notes,
            billable: self.billable,
            client_id: self.client_id,
            invoiced_ref: None,
            breaks: self.breaks,
        };

        if let Some(rule) = break_rule {
            let gross_mins = u32::try_from(entry.duration_secs() / 60).unwrap_or(u32::MAX);
            let recorded_break_mins =
                u32::try_from(entry.break_duration_secs() / 60).unwrap_or(u32::MAX);
            let deduct_mins = rule.additional_deduction_minutes(gross_mins, recorded_break_mins);
            if deduct_mins > 0 {
                let deduct_ms = i64::from(deduct_mins).saturating_mul(MILLIS_PER_MINUTE);
                let deduct_start = now_utc_ms.saturating_sub(deduct_ms).max(entry.start_utc_ms);
                if now_utc_ms > deduct_start {
                    entry
                        .breaks
                        .push(BreakInterval::new(deduct_start, now_utc_ms));
                }
            }
        }

        entry.validate()?;
        Ok(entry)
    }

    /// Clocks out and immediately applies [`recover_idle_time`] to the finalized entry.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if timestamps are inconsistent.
    pub fn clock_out_with_idle_recovery(
        self,
        idle_start_utc_ms: i64,
        now_utc_ms: i64,
        disposition: IdleDisposition,
        entry_id: u64,
        break_entry_id: u64,
    ) -> Result<IdleRecoveryResult, DomainError> {
        let entry = self.clock_out(now_utc_ms, entry_id, None)?;
        recover_idle_time(&entry, idle_start_utc_ms, disposition, break_entry_id)
    }
}

/// Per-weekday expected work schedule, overtime thresholds, and flex-time carry-over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkSchedule {
    /// Expected work minutes per ISO weekday ordered `[Mon, Tue, Wed, Thu, Fri, Sat, Sun]`.
    #[serde(default = "default_weekday_target_minutes")]
    pub target_minutes_mon_sun: [u16; 7],
    /// Daily overtime threshold in minutes (default `480` = 8h).
    #[serde(default = "default_daily_overtime_threshold")]
    pub daily_overtime_threshold_minutes: u16,
    /// Weekly overtime threshold in minutes (default `2400` = 40h).
    #[serde(default = "default_weekly_overtime_threshold")]
    pub weekly_overtime_threshold_minutes: u16,
    /// Opening carry-over overtime balance in signed minutes (`+` credit, `-` deficit).
    #[serde(default)]
    pub carry_over_minutes: i64,
    /// Optional first calendar day from which cumulative overtime balance is tracked.
    #[serde(default)]
    pub effective_start_day: Option<NaiveDay>,
    /// Automatic break deduction policy for shifts.
    #[serde(default)]
    pub break_deduction: BreakDeductionRule,
}

impl Default for WorkSchedule {
    fn default() -> Self {
        Self {
            target_minutes_mon_sun: default_weekday_target_minutes(),
            daily_overtime_threshold_minutes: default_daily_overtime_threshold(),
            weekly_overtime_threshold_minutes: default_weekly_overtime_threshold(),
            carry_over_minutes: 0,
            effective_start_day: None,
            break_deduction: BreakDeductionRule::default(),
        }
    }
}

impl WorkSchedule {
    /// Returns the configured target work minutes for `weekday`.
    #[must_use]
    pub const fn target_minutes_for_weekday(&self, weekday: Weekday) -> u16 {
        self.target_minutes_mon_sun[weekday.index_mon0() as usize]
    }

    /// Returns the configured target work minutes for `day` (before leave/holiday adjustments).
    #[must_use]
    pub const fn target_minutes_for_day(&self, day: NaiveDay) -> u16 {
        self.target_minutes_for_weekday(day.weekday())
    }

    /// Returns the total scheduled work minutes across Monday through Sunday.
    #[must_use]
    pub fn weekly_target_minutes(&self) -> u32 {
        self.target_minutes_mon_sun
            .iter()
            .map(|&m| u32::from(m))
            .sum()
    }
}

/// Category of planned or recorded time off / non-working day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LeaveKind {
    /// Paid vacation / PTO (counts against annual PTO allowance and zeroes daily target).
    #[default]
    VacationPto,
    /// Sick or medical leave (zeroes daily target).
    Sick,
    /// Personal leave day (zeroes daily target).
    Personal,
    /// Compensatory time off redeemed from the overtime bank (keeps daily target so balance draws down).
    CompTime,
    /// Regional or company public holiday (zeroes daily target).
    PublicHoliday,
}

impl LeaveKind {
    /// All leave categories in UI selector order.
    pub const ALL: [Self; 5] = [
        Self::VacationPto,
        Self::Sick,
        Self::Personal,
        Self::CompTime,
        Self::PublicHoliday,
    ];

    /// Returns a human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VacationPto => "Vacation / PTO",
            Self::Sick => "Sick Leave",
            Self::Personal => "Personal",
            Self::CompTime => "Comp-Time",
            Self::PublicHoliday => "Public Holiday",
        }
    }

    /// Returns `true` if this leave type waives expected daily work hours in overtime calculations.
    ///
    /// [`Self::CompTime`] returns `false` because taking comp-time intentionally draws down
    /// the accumulated overtime balance bank.
    #[must_use]
    pub const fn waives_daily_target(self) -> bool {
        !matches!(self, Self::CompTime)
    }
}

/// A recorded leave or holiday span covering one or more calendar days.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaveEntry {
    /// Stable leave identifier.
    pub id: u64,
    /// Category of leave.
    pub kind: LeaveKind,
    /// First calendar day (inclusive).
    pub start_day: NaiveDay,
    /// Last calendar day (inclusive).
    pub end_day: NaiveDay,
    /// Fraction of each day covered in basis points (`10_000` = full day, `5_000` = half day).
    #[serde(default = "default_full_day_bps")]
    pub day_fraction_bps: u16,
    /// Optional description or holiday name.
    #[serde(default)]
    pub note: String,
}

impl LeaveEntry {
    /// Returns `true` if `day` falls inside `[start_day, end_day]`.
    #[must_use]
    pub const fn covers_day(&self, day: NaiveDay) -> bool {
        let lo = self.start_day.to_epoch_days();
        let hi = self.end_day.to_epoch_days();
        let cur = day.to_epoch_days();
        cur >= lo && cur <= hi
    }

    /// Returns total leave days represented by this entry (weighted by `day_fraction_bps`).
    #[must_use]
    pub fn day_count(&self) -> f64 {
        let span = self.end_day.days_since(self.start_day);
        if span < 0 {
            return 0.0;
        }
        let days = (span + 1) as f64;
        let frac = (f64::from(self.day_fraction_bps.min(10_000))) / 10_000.0;
        days * frac
    }
}

/// Annual paid time off (PTO) allowance and carry-over configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaveAllowance {
    /// Calendar year this allowance applies to.
    #[serde(default = "default_allowance_year")]
    pub year: i32,
    /// Annual PTO days granted (e.g., `20.0`).
    #[serde(default = "default_annual_pto_days")]
    pub annual_pto_days: f64,
    /// PTO days carried over from the previous year.
    #[serde(default)]
    pub carry_over_pto_days: f64,
}

impl Default for LeaveAllowance {
    fn default() -> Self {
        Self {
            year: default_allowance_year(),
            annual_pto_days: default_annual_pto_days(),
            carry_over_pto_days: 0.0,
        }
    }
}

impl LeaveAllowance {
    /// Returns total PTO days available for `self.year` (`annual_pto_days + carry_over_pto_days`).
    #[must_use]
    pub fn total_available_days(&self) -> f64 {
        (self.annual_pto_days + self.carry_over_pto_days).max(0.0)
    }

    /// Returns PTO days used in `self.year` across all [`LeaveKind::VacationPto`] entries.
    #[must_use]
    pub fn used_pto_days(&self, leaves: &[LeaveEntry]) -> f64 {
        let year_start = NaiveDay {
            year: self.year,
            month: 1,
            day: 1,
        };
        let year_end = NaiveDay {
            year: self.year,
            month: 12,
            day: 31,
        };
        let mut used = 0.0;
        for leave in leaves {
            if leave.kind != LeaveKind::VacationPto || leave.end_day < leave.start_day {
                continue;
            }
            let overlap_start = leave.start_day.max(year_start);
            let overlap_end = leave.end_day.min(year_end);
            if overlap_end >= overlap_start {
                let days = (overlap_end.days_since(overlap_start) + 1) as f64;
                let frac = f64::from(leave.day_fraction_bps.min(10_000)) / 10_000.0;
                used += days * frac;
            }
        }
        used
    }

    /// Returns remaining PTO days for `self.year` (can be negative if overdrawn).
    #[must_use]
    pub fn remaining_pto_days(&self, leaves: &[LeaveEntry]) -> f64 {
        self.total_available_days() - self.used_pto_days(leaves)
    }
}

/// One-click pinned work-time preset for rapid shift starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkFavorite {
    /// Stable favorite identifier.
    pub id: u64,
    /// Display label shown on the quick-start strip.
    pub label: String,
    /// Optional linked task ID.
    #[serde(default)]
    pub task_id: Option<u64>,
    /// Optional linked project ID.
    #[serde(default)]
    pub project_id: Option<u64>,
    /// Optional linked client ID.
    #[serde(default)]
    pub client_id: Option<u64>,
    /// Default tags applied when starting a shift from this favorite.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Default billable flag.
    #[serde(default)]
    pub billable: bool,
    /// Optional hourly rate override in minor currency units.
    #[serde(default)]
    pub billable_cents_per_hour: Option<u32>,
}

impl WorkFavorite {
    /// Starts a live [`ActiveWorkShift`] pre-populated from this favorite preset.
    #[must_use]
    pub fn start_shift(&self, now_utc_ms: i64) -> ActiveWorkShift {
        ActiveWorkShift {
            started_utc_ms: now_utc_ms,
            task_id: self.task_id,
            project_id: self.project_id,
            client_id: self.client_id,
            tags: self.tags.clone(),
            notes: self.label.clone(),
            billable: self.billable,
            billable_cents_per_hour: self.billable_cents_per_hour,
            breaks: Vec::new(),
            paused_since_utc_ms: None,
        }
    }
}

/// Flex-time and overtime balance breakdown across today, week, month, and cumulative history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OvertimeSummary {
    /// Reference local calendar day.
    pub as_of: Option<NaiveDay>,
    /// Net minutes worked on `as_of`.
    pub today_worked_minutes: u64,
    /// Effective target minutes on `as_of` (after leave/holiday adjustment).
    pub today_target_minutes: u64,
    /// Signed overtime delta on `as_of` (`worked - target`).
    pub today_delta_minutes: i64,
    /// Net minutes worked in the ISO week containing `as_of` (`Mon..=as_of`).
    pub week_worked_minutes: u64,
    /// Effective target minutes in the ISO week (`Mon..=as_of`).
    pub week_target_minutes: u64,
    /// Signed overtime delta for the current ISO week.
    pub week_delta_minutes: i64,
    /// Net minutes worked in the current calendar month (`1st..=as_of`).
    pub month_worked_minutes: u64,
    /// Effective target minutes in the current calendar month (`1st..=as_of`).
    pub month_target_minutes: u64,
    /// Signed overtime delta for the current calendar month.
    pub month_delta_minutes: i64,
    /// Cumulative net minutes worked from `effective_start_day` through `as_of`.
    pub cumulative_worked_minutes: u64,
    /// Cumulative effective target minutes from `effective_start_day` through `as_of`.
    pub cumulative_target_minutes: u64,
    /// Cumulative flex-time / overtime balance bank including `schedule.carry_over_minutes`.
    pub cumulative_balance_minutes: i64,
    /// Total minutes exceeding `schedule.daily_overtime_threshold_minutes` during the current ISO week.
    pub daily_overtime_minutes: u64,
    /// Total minutes exceeding `schedule.weekly_overtime_threshold_minutes` during the current ISO week.
    pub weekly_overtime_minutes: u64,
}

/// Computes daily, weekly, monthly, and cumulative overtime balances against `schedule` and `leaves`.
#[must_use]
pub fn compute_overtime_summary(
    entries: &[TimeLogEntry],
    schedule: &WorkSchedule,
    leaves: &[LeaveEntry],
    as_of: NaiveDay,
    tz_offset_minutes: i32,
) -> OvertimeSummary {
    let tz_offset_ms = i64::from(tz_offset_minutes).saturating_mul(MILLIS_PER_MINUTE);
    let mut worked_secs_by_day: BTreeMap<NaiveDay, u64> = BTreeMap::new();
    let mut earliest_entry_day: Option<NaiveDay> = None;

    for entry in entries {
        if entry.end_utc_ms < entry.start_utc_ms {
            continue;
        }
        let day = local_day_from_utc_ms(entry.start_utc_ms, tz_offset_ms);
        if day > as_of {
            continue;
        }
        let net = entry.net_duration_secs();
        *worked_secs_by_day.entry(day).or_insert(0) += net;
        earliest_entry_day = Some(match earliest_entry_day {
            Some(prev) => prev.min(day),
            None => day,
        });
    }

    let worked_mins_on = |day: NaiveDay| -> u64 {
        worked_secs_by_day
            .get(&day)
            .copied()
            .unwrap_or(0)
            .saturating_add(30)
            / 60
    };

    let today_worked_minutes = worked_mins_on(as_of);
    let today_target_minutes = effective_target_minutes(as_of, schedule, leaves, false);
    let today_delta_minutes =
        (today_worked_minutes as i64).saturating_sub(today_target_minutes as i64);

    let week_start = as_of.week_start_monday();
    let mut week_worked_minutes = 0_u64;
    let mut week_target_minutes = 0_u64;
    let mut daily_overtime_minutes = 0_u64;
    let daily_ot_threshold = u64::from(schedule.daily_overtime_threshold_minutes);
    let week_days = as_of.days_since(week_start).max(0);
    for offset in 0..=week_days {
        let day = week_start.add_days(offset);
        let worked = worked_mins_on(day);
        let target = effective_target_minutes(day, schedule, leaves, false);
        week_worked_minutes = week_worked_minutes.saturating_add(worked);
        week_target_minutes = week_target_minutes.saturating_add(target);
        if daily_ot_threshold > 0 {
            daily_overtime_minutes =
                daily_overtime_minutes.saturating_add(worked.saturating_sub(daily_ot_threshold));
        }
    }
    let week_delta_minutes =
        (week_worked_minutes as i64).saturating_sub(week_target_minutes as i64);
    let weekly_overtime_minutes = if schedule.weekly_overtime_threshold_minutes > 0 {
        week_worked_minutes.saturating_sub(u64::from(schedule.weekly_overtime_threshold_minutes))
    } else {
        0
    };

    let month_start = NaiveDay {
        year: as_of.year,
        month: as_of.month,
        day: 1,
    };
    let mut month_worked_minutes = 0_u64;
    let mut month_target_minutes = 0_u64;
    let month_days = as_of.days_since(month_start).max(0);
    for offset in 0..=month_days {
        let day = month_start.add_days(offset);
        month_worked_minutes = month_worked_minutes.saturating_add(worked_mins_on(day));
        month_target_minutes = month_target_minutes
            .saturating_add(effective_target_minutes(day, schedule, leaves, false));
    }
    let month_delta_minutes =
        (month_worked_minutes as i64).saturating_sub(month_target_minutes as i64);

    let cumulative_start = schedule
        .effective_start_day
        .filter(|&d| d <= as_of)
        .or(earliest_entry_day)
        .unwrap_or(as_of);
    let mut cumulative_worked_minutes = 0_u64;
    let mut cumulative_target_minutes = 0_u64;
    let cum_days = as_of.days_since(cumulative_start).max(0);
    for offset in 0..=cum_days {
        let day = cumulative_start.add_days(offset);
        cumulative_worked_minutes = cumulative_worked_minutes.saturating_add(worked_mins_on(day));
        cumulative_target_minutes = cumulative_target_minutes
            .saturating_add(effective_target_minutes(day, schedule, leaves, false));
    }
    let cumulative_balance_minutes = schedule.carry_over_minutes.saturating_add(
        (cumulative_worked_minutes as i64).saturating_sub(cumulative_target_minutes as i64),
    );

    OvertimeSummary {
        as_of: Some(as_of),
        today_worked_minutes,
        today_target_minutes,
        today_delta_minutes,
        week_worked_minutes,
        week_target_minutes,
        week_delta_minutes,
        month_worked_minutes,
        month_target_minutes,
        month_delta_minutes,
        cumulative_worked_minutes,
        cumulative_target_minutes,
        cumulative_balance_minutes,
        daily_overtime_minutes,
        weekly_overtime_minutes,
    }
}

/// Required daily work-pace calculation bridging a target deadline, work schedule, leave calendar,
/// and remaining task effort estimates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MilestoneWorkPace {
    /// Inclusive calendar days remaining from `as_of` through `deadline_day` (`0` if past).
    pub calendar_days_remaining: u32,
    /// Scheduled working days remaining after excluding weekends and leave/holiday days.
    pub working_days_remaining: u32,
    /// Scheduled working days removed due to leave or public holidays.
    pub excluded_leave_days: u32,
    /// Total scheduled working minutes available before `deadline_day`.
    pub available_capacity_minutes: u64,
    /// Remaining task effort estimate in minutes.
    pub remaining_estimate_minutes: u64,
    /// Required minutes per remaining working day (`None` if no working days remain).
    pub required_minutes_per_workday: Option<f64>,
    /// `true` when remaining estimates exceed available scheduled capacity.
    pub over_capacity: bool,
}

/// Computes the required workday pace to finish `remaining_estimate_minutes` by `deadline_day`.
#[must_use]
pub fn milestone_work_pace(
    as_of: NaiveDay,
    deadline_day: NaiveDay,
    remaining_estimate_minutes: u64,
    schedule: &WorkSchedule,
    leaves: &[LeaveEntry],
) -> MilestoneWorkPace {
    if deadline_day < as_of {
        return MilestoneWorkPace {
            calendar_days_remaining: 0,
            working_days_remaining: 0,
            excluded_leave_days: 0,
            available_capacity_minutes: 0,
            remaining_estimate_minutes,
            required_minutes_per_workday: None,
            over_capacity: remaining_estimate_minutes > 0,
        };
    }

    let span = deadline_day.days_since(as_of);
    let calendar_days_remaining = u32::try_from(span + 1).unwrap_or(u32::MAX);
    let mut working_days_remaining = 0_u32;
    let mut excluded_leave_days = 0_u32;
    let mut available_capacity_minutes = 0_u64;

    for offset in 0..=span {
        let day = as_of.add_days(offset);
        let base = u64::from(schedule.target_minutes_for_day(day));
        if base == 0 {
            continue;
        }
        // For capacity planning, ALL leave types (including CompTime) remove working availability.
        let eff = effective_target_minutes(day, schedule, leaves, true);
        if eff == 0 {
            excluded_leave_days = excluded_leave_days.saturating_add(1);
        } else {
            working_days_remaining = working_days_remaining.saturating_add(1);
            available_capacity_minutes = available_capacity_minutes.saturating_add(eff);
        }
    }

    let required_minutes_per_workday = if working_days_remaining > 0 {
        Some((remaining_estimate_minutes as f64) / f64::from(working_days_remaining))
    } else {
        None
    };

    MilestoneWorkPace {
        calendar_days_remaining,
        working_days_remaining,
        excluded_leave_days,
        available_capacity_minutes,
        remaining_estimate_minutes,
        required_minutes_per_workday,
        over_capacity: remaining_estimate_minutes > available_capacity_minutes,
    }
}

fn effective_target_minutes(
    day: NaiveDay,
    schedule: &WorkSchedule,
    leaves: &[LeaveEntry],
    include_comp_time: bool,
) -> u64 {
    let base = u64::from(schedule.target_minutes_for_day(day));
    if base == 0 {
        return 0;
    }
    let mut waived_bps = 0_u32;
    for leave in leaves {
        if !leave.covers_day(day) {
            continue;
        }
        if include_comp_time || leave.kind.waives_daily_target() {
            waived_bps = waived_bps
                .saturating_add(u32::from(leave.day_fraction_bps))
                .min(10_000);
        }
    }
    let remaining_bps = u64::from(10_000_u32.saturating_sub(waived_bps));
    (base.saturating_mul(remaining_bps) + 5_000) / 10_000
}

// ============================================================================
// W3: Currency, Clients, Tag Modifiers, Project Budgets, Expenses & Invoicing
// ============================================================================

/// Supported billing currencies for local-first time & expense tracking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CurrencyCode {
    /// United States Dollar (`$`).
    #[default]
    Usd,
    /// Euro (`€`).
    Eur,
    /// British Pound Sterling (`£`).
    Gbp,
    /// Canadian Dollar (`CA$`).
    Cad,
    /// Nigerian Naira (`₦`).
    Ngn,
    /// Australian Dollar (`A$`).
    Aud,
    /// Japanese Yen (`¥`, zero minor decimal digits).
    Jpy,
    /// Swiss Franc (`CHF `).
    Chf,
}

impl CurrencyCode {
    /// All supported currencies in selector order.
    pub const ALL: [Self; 8] = [
        Self::Usd,
        Self::Eur,
        Self::Gbp,
        Self::Cad,
        Self::Ngn,
        Self::Aud,
        Self::Jpy,
        Self::Chf,
    ];

    /// Returns the ISO-4217 3-letter currency code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Usd => "USD",
            Self::Eur => "EUR",
            Self::Gbp => "GBP",
            Self::Cad => "CAD",
            Self::Ngn => "NGN",
            Self::Aud => "AUD",
            Self::Jpy => "JPY",
            Self::Chf => "CHF",
        }
    }

    /// Returns the display currency symbol prefix.
    #[must_use]
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Usd => "$",
            Self::Eur => "\u{20AC}",
            Self::Gbp => "\u{00A3}",
            Self::Cad => "CA$",
            Self::Ngn => "\u{20A6}",
            Self::Aud => "A$",
            Self::Jpy => "\u{00A5}",
            Self::Chf => "CHF ",
        }
    }

    /// Returns the number of fractional minor digits (`0` for JPY, `2` for others).
    #[must_use]
    pub const fn minor_digits(self) -> u8 {
        match self {
            Self::Jpy => 0,
            _ => 2,
        }
    }

    /// Formats a signed minor-unit integer amount (e.g., `12_550` -> `"$125.50"`, `500` JPY -> `"¥500"`).
    #[must_use]
    pub fn format_minor(self, amount_minor: i64) -> String {
        let sign = if amount_minor < 0 { "-" } else { "" };
        let abs = amount_minor.unsigned_abs();
        let sym = self.symbol();
        if self.minor_digits() == 0 {
            format!("{sign}{sym}{abs}")
        } else {
            let major = abs / 100;
            let minor = abs % 100;
            format!("{sign}{sym}{major}.{minor:02}")
        }
    }
}

impl fmt::Display for CurrencyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// A billable client stored locally inside the encrypted workspace vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    /// Stable client identifier.
    pub id: u64,
    /// Client display name.
    pub name: String,
    /// Preferred billing currency.
    #[serde(default)]
    pub currency: CurrencyCode,
    /// Optional default hourly billing rate in minor currency units.
    #[serde(default)]
    pub default_rate_cents_per_hour: Option<u32>,
    /// Optional client billing contact email.
    #[serde(default)]
    pub billing_email: String,
    /// Optional client billing address or reference.
    #[serde(default)]
    pub billing_address: String,
    /// Optional client-specific billing rounding policy.
    #[serde(default)]
    pub rounding_rule: RoundingRule,
    /// Whether this client is archived.
    #[serde(default)]
    pub archived: bool,
}

/// Billing or duration modifier triggered by a tag on a [`TimeLogEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TagModifier {
    /// Multiplies the effective hourly rate in basis points (`10_000` = `1.0x`, `15_000` = `1.5x`).
    RateMultiplierBps(u32),
    /// Adds or subtracts a flat fee in minor currency units (`+5_000` = `+$50.00`).
    FlatCents(i64),
    /// Adds or subtracts minutes from the entry's billable duration (`-30` = `-30m`).
    TimeDeltaMinutes(i32),
}

/// Associates a normalized tag name with a [`TagModifier`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagModifierRule {
    /// Tag name matched case-insensitively (leading `#` ignored).
    pub tag: String,
    /// Adjustment applied whenever an entry carries `tag`.
    pub modifier: TagModifier,
}

/// Budget tracking model for a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BudgetKind {
    /// Time-and-materials cap in whole hours.
    #[default]
    Hours,
    /// Monetary fee cap in minor currency units.
    MonetaryCents,
    /// Fixed-fee engagement in minor currency units (tracks effective hourly rate).
    FixedFeeCents,
    /// Recurring monthly retainer in whole hours (resets every calendar month).
    MonthlyRetainerHours,
}

impl BudgetKind {
    /// All budget kinds in UI selector order.
    pub const ALL: [Self; 4] = [
        Self::Hours,
        Self::MonetaryCents,
        Self::FixedFeeCents,
        Self::MonthlyRetainerHours,
    ];

    /// Returns a human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hours => "Hours Budget",
            Self::MonetaryCents => "Monetary Cap",
            Self::FixedFeeCents => "Fixed Fee",
            Self::MonthlyRetainerHours => "Monthly Retainer (Hours)",
        }
    }
}

/// Billing, rate, and budget configuration for a project in [`TaskGraph`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBillingConfig {
    /// Linked project identifier.
    pub project_id: u64,
    /// Optional owning client ID.
    #[serde(default)]
    pub client_id: Option<u64>,
    /// Whether new entries under this project default to billable.
    #[serde(default = "default_true")]
    pub default_billable: bool,
    /// Optional project-level hourly billable rate in minor currency units.
    #[serde(default)]
    pub billable_rate_cents_per_hour: Option<u32>,
    /// Optional internal cost rate in minor currency units for profitability metrics.
    #[serde(default)]
    pub cost_rate_cents_per_hour: Option<u32>,
    /// Budget model for this project.
    #[serde(default)]
    pub budget_kind: BudgetKind,
    /// Budget cap (`hours` for hour-based budgets, minor units for monetary/fixed-fee; `0` = unlimited).
    #[serde(default)]
    pub budget_limit: u64,
    /// Warning alert threshold percentage (default `80`).
    #[serde(default = "default_alert_threshold_pct")]
    pub alert_threshold_pct: u8,
}

impl Default for ProjectBillingConfig {
    fn default() -> Self {
        Self {
            project_id: 0,
            client_id: None,
            default_billable: true,
            billable_rate_cents_per_hour: None,
            cost_rate_cents_per_hour: None,
            budget_kind: BudgetKind::Hours,
            budget_limit: 0,
            alert_threshold_pct: default_alert_threshold_pct(),
        }
    }
}

/// Real-time budget burn and profitability snapshot for a project.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BudgetBurnStatus {
    /// Linked project ID.
    pub project_id: u64,
    /// Active budget model.
    pub budget_kind: BudgetKind,
    /// Configured budget limit.
    pub budget_limit: u64,
    /// Total logged hours in the active budget period.
    pub logged_hours: f64,
    /// Total billed amount in minor units (billable time + billable expenses).
    pub billed_cents: i64,
    /// Total internal cost in minor units (when `cost_rate_cents_per_hour` is configured).
    pub cost_cents: u64,
    /// Percentage of `budget_limit` burned (`0.0` when `budget_limit == 0`).
    pub burn_pct: f64,
    /// Effective hourly rate in minor units (`fixed_fee / hours` for fixed-fee, else `billed / hours`).
    pub effective_hourly_rate_cents: Option<u64>,
    /// `true` when `burn_pct >= alert_threshold_pct` and `< 100.0`.
    pub warning_80: bool,
    /// `true` when `burn_pct >= 100.0`.
    pub exceeded_100: bool,
}

/// A non-time billable or reimbursable expense tied to a project/client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpenseEntry {
    /// Stable expense identifier.
    pub id: u64,
    /// Optional linked project ID.
    #[serde(default)]
    pub project_id: Option<u64>,
    /// Optional linked client ID.
    #[serde(default)]
    pub client_id: Option<u64>,
    /// Date incurred.
    pub day: NaiveDay,
    /// Expense category (e.g., `"Software"`, `"Travel"`, `"Hardware"`).
    #[serde(default)]
    pub category: String,
    /// Human-readable description.
    pub description: String,
    /// Signed amount in minor currency units.
    pub amount_cents: i64,
    /// Currency of `amount_cents`.
    #[serde(default)]
    pub currency: CurrencyCode,
    /// Whether this expense is billable to the client.
    #[serde(default = "default_true")]
    pub billable: bool,
    /// Optional invoice reference locking this expense.
    #[serde(default)]
    pub invoiced_ref: Option<String>,
}

/// Computed billing breakdown for a single [`TimeLogEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EntryBillingBreakdown {
    /// Net work duration in seconds before tag time deltas and rounding.
    pub net_secs: u64,
    /// Duration in seconds after tag [`TagModifier::TimeDeltaMinutes`] and [`RoundingRule`].
    pub billable_secs: u64,
    /// Effective base hourly rate in minor units before tag multipliers.
    pub base_rate_cents_per_hour: u32,
    /// Effective hourly rate in minor units after tag [`TagModifier::RateMultiplierBps`].
    pub effective_rate_cents_per_hour: u32,
    /// Sum of flat adjustments in minor units from matching [`TagModifier::FlatCents`].
    pub flat_adjustment_cents: i64,
    /// Final billable amount in minor units (`0` when `!entry.billable`).
    pub total_cents: i64,
}

/// Shared billing context passed to [`compute_budget_burn`] and [`export_timesheet_html`].
#[derive(Debug, Clone, Copy, Default)]
pub struct BillingContext<'a> {
    /// Optional owning client metadata and default rate.
    pub client: Option<&'a Client>,
    /// Optional project billing configurations for project-level rate cascade lookups.
    pub project_billings: &'a [ProjectBillingConfig],
    /// Optional workspace fallback hourly rate in minor units.
    pub workspace_default_rate_cents: Option<u32>,
    /// Tag duration/rate/flat modifier rules.
    pub tag_modifiers: &'a [TagModifierRule],
    /// Duration rounding policy applied prior to billing calculations.
    pub rounding_rule: RoundingRule,
    /// Local timezone offset from UTC in minutes.
    pub tz_offset_minutes: i32,
}

/// Resolves the effective hourly billing rate (minor currency units/hour) using the hierarchy:
/// entry override -> task rate -> project rate -> client default rate -> workspace default rate.
#[must_use]
pub fn resolve_effective_rate_cents(
    entry: &TimeLogEntry,
    task_rate_cents_per_hour: Option<u32>,
    project_billing: Option<&ProjectBillingConfig>,
    client: Option<&Client>,
    workspace_default_rate_cents: Option<u32>,
) -> Option<u32> {
    entry
        .billable_cents_per_hour
        .or(task_rate_cents_per_hour)
        .or_else(|| project_billing.and_then(|p| p.billable_rate_cents_per_hour))
        .or_else(|| client.and_then(|c| c.default_rate_cents_per_hour))
        .or(workspace_default_rate_cents)
}

/// Computes full billing for a single [`TimeLogEntry`] with rate cascade, tag modifiers, and rounding.
#[must_use]
pub fn compute_entry_billing(
    entry: &TimeLogEntry,
    effective_base_rate_cents: Option<u32>,
    tag_modifiers: &[TagModifierRule],
    rounding_rule: RoundingRule,
) -> EntryBillingBreakdown {
    let net_secs = entry.net_duration_secs();
    let mut time_delta_secs = 0_i64;
    let mut rate_multiplier_bps: u128 = BPS_SCALE;
    let mut flat_adjustment_cents = 0_i64;

    for rule in tag_modifiers {
        let needle = rule.tag.trim().trim_start_matches('#');
        if needle.is_empty() {
            continue;
        }
        let matched = entry.tags.iter().any(|t| {
            t.trim()
                .trim_start_matches('#')
                .eq_ignore_ascii_case(needle)
        });
        if !matched {
            continue;
        }
        match rule.modifier {
            TagModifier::RateMultiplierBps(bps) => {
                rate_multiplier_bps = (rate_multiplier_bps.saturating_mul(u128::from(bps))
                    + (BPS_SCALE / 2))
                    / BPS_SCALE;
            }
            TagModifier::FlatCents(flat) => {
                flat_adjustment_cents = flat_adjustment_cents.saturating_add(flat);
            }
            TagModifier::TimeDeltaMinutes(delta_mins) => {
                time_delta_secs =
                    time_delta_secs.saturating_add(i64::from(delta_mins).saturating_mul(60));
            }
        }
    }

    let adjusted_secs = u64::try_from(
        i64::try_from(net_secs)
            .unwrap_or(i64::MAX)
            .saturating_add(time_delta_secs)
            .max(0),
    )
    .unwrap_or(0);
    let billable_secs = rounding_rule.apply_secs(adjusted_secs);
    let base_rate_cents_per_hour = effective_base_rate_cents.unwrap_or(0);

    if !entry.billable {
        return EntryBillingBreakdown {
            net_secs,
            billable_secs: 0,
            base_rate_cents_per_hour,
            effective_rate_cents_per_hour: 0,
            flat_adjustment_cents: 0,
            total_cents: 0,
        };
    }

    let effective_rate_u128 = (u128::from(base_rate_cents_per_hour)
        .saturating_mul(rate_multiplier_bps)
        + (BPS_SCALE / 2))
        / BPS_SCALE;
    let effective_rate_cents_per_hour = u32::try_from(effective_rate_u128).unwrap_or(u32::MAX);

    let time_cents_u128 = (u128::from(billable_secs)
        .saturating_mul(u128::from(effective_rate_cents_per_hour))
        + u128::from(SECONDS_PER_HOUR / 2))
        / u128::from(SECONDS_PER_HOUR);
    let time_cents = i64::try_from(time_cents_u128).unwrap_or(i64::MAX);
    let total_cents = time_cents.saturating_add(flat_adjustment_cents);

    EntryBillingBreakdown {
        net_secs,
        billable_secs,
        base_rate_cents_per_hour,
        effective_rate_cents_per_hour,
        flat_adjustment_cents,
        total_cents,
    }
}

/// Computes live budget utilization, burn threshold flags, and effective hourly rate for a project.
///
/// When `config.budget_kind` is [`BudgetKind::MonthlyRetainerHours`], only entries and expenses
/// falling in the same local `(year, month)` as `as_of` are counted toward the active cycle.
#[must_use]
pub fn compute_budget_burn(
    config: &ProjectBillingConfig,
    entries: &[TimeLogEntry],
    expenses: &[ExpenseEntry],
    ctx: &BillingContext<'_>,
    as_of: NaiveDay,
) -> BudgetBurnStatus {
    let tz_offset_ms = i64::from(ctx.tz_offset_minutes).saturating_mul(MILLIS_PER_MINUTE);
    let monthly_only = config.budget_kind == BudgetKind::MonthlyRetainerHours;

    let mut total_logged_secs = 0_u64;
    let mut billed_cents = 0_i64;
    let mut cost_cents = 0_u64;

    for entry in entries {
        if entry.project_id != Some(config.project_id) || entry.end_utc_ms < entry.start_utc_ms {
            continue;
        }
        if monthly_only {
            let day = local_day_from_utc_ms(entry.start_utc_ms, tz_offset_ms);
            if day.year != as_of.year || day.month != as_of.month {
                continue;
            }
        }
        let net = entry.net_duration_secs();
        total_logged_secs = total_logged_secs.saturating_add(net);

        let base_rate = resolve_effective_rate_cents(
            entry,
            None,
            Some(config),
            ctx.client,
            ctx.workspace_default_rate_cents,
        );
        let breakdown =
            compute_entry_billing(entry, base_rate, ctx.tag_modifiers, ctx.rounding_rule);
        billed_cents = billed_cents.saturating_add(breakdown.total_cents);

        if let Some(cost_rate) = config.cost_rate_cents_per_hour {
            let entry_cost = (u128::from(net).saturating_mul(u128::from(cost_rate))
                + u128::from(SECONDS_PER_HOUR / 2))
                / u128::from(SECONDS_PER_HOUR);
            cost_cents = cost_cents.saturating_add(u64::try_from(entry_cost).unwrap_or(u64::MAX));
        }
    }

    for exp in expenses {
        if exp.project_id != Some(config.project_id) || !exp.billable {
            continue;
        }
        if monthly_only && (exp.day.year != as_of.year || exp.day.month != as_of.month) {
            continue;
        }
        billed_cents = billed_cents.saturating_add(exp.amount_cents);
    }

    let logged_hours = (total_logged_secs as f64) / 3_600.0;
    let burn_pct = if config.budget_limit == 0 {
        0.0
    } else {
        match config.budget_kind {
            BudgetKind::Hours | BudgetKind::MonthlyRetainerHours => {
                (logged_hours / (config.budget_limit as f64)) * 100.0
            }
            BudgetKind::MonetaryCents | BudgetKind::FixedFeeCents => {
                ((billed_cents.max(0) as f64) / (config.budget_limit as f64)) * 100.0
            }
        }
    };

    let effective_hourly_rate_cents = if logged_hours > 0.0 {
        match config.budget_kind {
            BudgetKind::FixedFeeCents => Some(
                ((config.budget_limit as f64) / logged_hours)
                    .round()
                    .max(0.0) as u64,
            ),
            _ => {
                if billed_cents > 0 {
                    Some(((billed_cents as f64) / logged_hours).round().max(0.0) as u64)
                } else {
                    None
                }
            }
        }
    } else {
        None
    };

    let exceeded_100 = config.budget_limit > 0 && burn_pct >= 100.0;
    let warning_80 = config.budget_limit > 0
        && !exceeded_100
        && burn_pct >= f64::from(config.alert_threshold_pct);

    BudgetBurnStatus {
        project_id: config.project_id,
        budget_kind: config.budget_kind,
        budget_limit: config.budget_limit,
        logged_hours,
        billed_cents,
        cost_cents,
        burn_pct,
        effective_hourly_rate_cents,
        warning_80,
        exceeded_100,
    }
}

/// Locks matching unbilled entries by stamping `invoice_ref` to prevent accidental edits or double-billing.
///
/// Only entries whose ID appears in `entry_ids`, that are billable (`entry.billable == true`),
/// and that do not already have a non-empty `invoiced_ref` are updated. Returns the count locked.
///
/// # Errors
/// Returns [`DomainError::InvalidSchedule`] if `invoice_ref` is empty or whitespace.
pub fn lock_entries_for_invoice(
    entries: &mut [TimeLogEntry],
    entry_ids: &[u64],
    invoice_ref: &str,
) -> Result<usize, DomainError> {
    let trimmed = invoice_ref.trim();
    if trimmed.is_empty() {
        return Err(DomainError::InvalidSchedule(
            "invoice reference cannot be empty".to_owned(),
        ));
    }
    let id_set: BTreeSet<u64> = entry_ids.iter().copied().collect();
    let mut locked_count = 0_usize;
    for entry in entries {
        if id_set.contains(&entry.id) && entry.billable && !entry.is_locked() {
            entry.invoiced_ref = Some(trimmed.to_owned());
            locked_count += 1;
        }
    }
    Ok(locked_count)
}

/// Renders a self-contained, print-ready HTML timesheet / client invoice statement.
///
/// All user-supplied text is HTML-escaped so notes, client names, and project titles cannot
/// inject raw HTML markup.
#[must_use]
pub fn export_timesheet_html(
    title: &str,
    entries: &[TimeLogEntry],
    expenses: &[ExpenseEntry],
    graph: Option<&TaskGraph>,
    currency: CurrencyCode,
    ctx: &BillingContext<'_>,
) -> String {
    let tz_offset_ms = i64::from(ctx.tz_offset_minutes).saturating_mul(MILLIS_PER_MINUTE);
    let mut out = String::with_capacity(4_096);
    let escaped_title = escape_html(title);

    let _ = writeln!(out, "<!DOCTYPE html>");
    let _ = writeln!(out, "<html lang=\"en\">");
    let _ = writeln!(out, "<head>");
    let _ = writeln!(out, "<meta charset=\"utf-8\">");
    let _ = writeln!(out, "<title>{escaped_title}</title>");
    let _ = writeln!(
        out,
        "<style>body{{font-family:system-ui,-apple-system,sans-serif;color:#1e1e1e;margin:32px;line-height:1.45;}}\
         h1{{margin:0 0 8px 0;font-size:22px;}}h2{{margin:24px 0 8px 0;font-size:16px;}}\
         .meta{{color:#555;font-size:13px;margin-bottom:20px;}}\
         table{{width:100%;border-collapse:collapse;font-size:13px;margin-bottom:16px;}}\
         th,td{{border-bottom:1px solid #ddd;padding:8px 6px;text-align:left;vertical-align:top;}}\
         th{{background:#f6f5f2;font-weight:600;}}\
         .num{{text-align:right;font-variant-numeric:tabular-nums;}}\
         .total-row td{{font-weight:700;border-top:2px solid #222;}}\
         .badge{{display:inline-block;padding:1px 6px;border-radius:4px;background:#eceae4;font-size:11px;}}\
         @media print{{body{{margin:12mm;}}}}</style>"
    );
    let _ = writeln!(out, "</head>");
    let _ = writeln!(out, "<body>");
    let _ = writeln!(out, "<h1>{escaped_title}</h1>");

    if let Some(client) = ctx.client {
        let _ = writeln!(out, "<div class=\"meta\">");
        let _ = writeln!(
            out,
            "<strong>Client:</strong> {}",
            escape_html(&client.name)
        );
        if !client.billing_email.trim().is_empty() {
            let _ = writeln!(out, " &middot; {}", escape_html(&client.billing_email));
        }
        if !client.billing_address.trim().is_empty() {
            let _ = writeln!(out, "<br>{}", escape_html(&client.billing_address));
        }
        let _ = writeln!(out, "</div>");
    }

    let _ = writeln!(out, "<h2>Time Entries</h2>");
    let _ = writeln!(
        out,
        "<table><thead><tr><th>Date</th><th>Project / Task</th><th>Notes &amp; Tags</th>\
         <th class=\"num\">Hours</th><th class=\"num\">Rate</th><th class=\"num\">Amount</th>\
         <th>Status</th></tr></thead><tbody>"
    );

    let mut total_secs = 0_u64;
    let mut total_time_cents = 0_i64;

    for entry in entries {
        let day = local_day_from_utc_ms(entry.start_utc_ms, tz_offset_ms);
        let project_label = entry
            .project_id
            .and_then(|pid| graph.and_then(|g| g.project(pid)).map(|p| p.title.as_str()))
            .unwrap_or("Unassigned");
        let task_label = entry
            .task_id
            .and_then(|tid| graph.and_then(|g| g.task(tid)).map(|t| t.title.as_str()));
        let combined_label = match task_label {
            Some(task) => format!("{} — {}", escape_html(project_label), escape_html(task)),
            None => escape_html(project_label),
        };
        let proj_cfg = entry
            .project_id
            .and_then(|pid| ctx.project_billings.iter().find(|p| p.project_id == pid));
        let base_rate = resolve_effective_rate_cents(
            entry,
            None,
            proj_cfg,
            ctx.client,
            ctx.workspace_default_rate_cents,
        );
        let billing = compute_entry_billing(entry, base_rate, ctx.tag_modifiers, ctx.rounding_rule);
        let display_secs = if entry.billable {
            billing.billable_secs
        } else {
            billing.net_secs
        };
        total_secs = total_secs.saturating_add(display_secs);
        total_time_cents = total_time_cents.saturating_add(billing.total_cents);

        let mut detail = escape_html(&entry.notes);
        if !entry.tags.is_empty() {
            if !detail.is_empty() {
                detail.push(' ');
            }
            for tag in &entry.tags {
                let norm = tag.trim().trim_start_matches('#');
                if !norm.is_empty() {
                    let _ = write!(
                        detail,
                        "<span class=\"badge\">#{}</span> ",
                        escape_html(norm)
                    );
                }
            }
        }

        let status = if let Some(ref inv) = entry.invoiced_ref {
            format!("<span class=\"badge\">{}</span>", escape_html(inv))
        } else if entry.billable {
            "Billable".to_owned()
        } else {
            "Non-billable".to_owned()
        };

        let hours = (display_secs as f64) / 3_600.0;
        let rate_fmt = if entry.billable && billing.effective_rate_cents_per_hour > 0 {
            currency.format_minor(i64::from(billing.effective_rate_cents_per_hour))
        } else {
            "—".to_owned()
        };
        let amt_fmt = if entry.billable {
            currency.format_minor(billing.total_cents)
        } else {
            currency.format_minor(0)
        };

        let _ = writeln!(
            out,
            "<tr><td>{day}</td><td>{combined_label}</td><td>{detail}</td>\
             <td class=\"num\">{hours:.2}</td><td class=\"num\">{rate_fmt}</td>\
             <td class=\"num\">{amt_fmt}</td><td>{status}</td></tr>"
        );
    }

    let total_hours = (total_secs as f64) / 3_600.0;
    let _ = writeln!(
        out,
        "<tr class=\"total-row\"><td colspan=\"3\">Time Subtotal</td>\
         <td class=\"num\">{total_hours:.2}</td><td></td>\
         <td class=\"num\">{}</td><td></td></tr>",
        currency.format_minor(total_time_cents)
    );
    let _ = writeln!(out, "</tbody></table>");

    let mut total_expense_cents = 0_i64;
    if !expenses.is_empty() {
        let _ = writeln!(out, "<h2>Expenses</h2>");
        let _ = writeln!(
            out,
            "<table><thead><tr><th>Date</th><th>Category</th><th>Description</th>\
             <th class=\"num\">Amount</th><th>Status</th></tr></thead><tbody>"
        );
        for exp in expenses {
            if exp.billable {
                total_expense_cents = total_expense_cents.saturating_add(exp.amount_cents);
            }
            let status = if let Some(ref inv) = exp.invoiced_ref {
                format!("<span class=\"badge\">{}</span>", escape_html(inv))
            } else if exp.billable {
                "Billable".to_owned()
            } else {
                "Internal".to_owned()
            };
            let _ = writeln!(
                out,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td><td>{status}</td></tr>",
                exp.day,
                escape_html(&exp.category),
                escape_html(&exp.description),
                exp.currency.format_minor(exp.amount_cents),
            );
        }
        let _ = writeln!(
            out,
            "<tr class=\"total-row\"><td colspan=\"3\">Billable Expenses Subtotal</td>\
             <td class=\"num\">{}</td><td></td></tr>",
            currency.format_minor(total_expense_cents)
        );
        let _ = writeln!(out, "</tbody></table>");
    }

    let grand_total = total_time_cents.saturating_add(total_expense_cents);
    let _ = writeln!(
        out,
        "<h2>Grand Total: {}</h2>",
        currency.format_minor(grand_total)
    );
    let _ = writeln!(out, "</body></html>");
    out
}

fn escape_html(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

// ============================================================================
// W4: Opt-In Local Passive Activity Timeline, Rule Engine & Focus Quality
// ============================================================================

/// A single local-only foreground window observation captured by the opt-in watcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityCrumb {
    /// Observation start in UTC milliseconds.
    pub start_utc_ms: i64,
    /// Observation end in UTC milliseconds.
    pub end_utc_ms: i64,
    /// Foreground application executable or bundle name (e.g., `"Code.exe"`).
    pub app_name: String,
    /// Foreground window title.
    pub window_title: String,
    /// `true` when the user was away/idle during this interval (excluded from active time).
    #[serde(default)]
    pub is_afk: bool,
}

impl ActivityCrumb {
    /// Returns duration in milliseconds (saturating to `0`).
    #[must_use]
    pub fn duration_ms(&self) -> u64 {
        if self.end_utc_ms <= self.start_utc_ms {
            0
        } else {
            u64::try_from(self.end_utc_ms.saturating_sub(self.start_utc_ms)).unwrap_or(u64::MAX)
        }
    }

    /// Returns duration in whole seconds (saturating to `0`).
    #[must_use]
    pub fn duration_secs(&self) -> u64 {
        self.duration_ms() / 1_000
    }
}

/// Privacy guardrails for opt-in local-only passive OS activity capture.
///
/// Strictly disabled by default (`enabled: false`), pre-populated with password-manager and
/// private-browsing blocklist terms, and automatically purged after `retention_days`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityPrivacyPolicy {
    /// Master opt-in switch (`false` by default).
    #[serde(default)]
    pub enabled: bool,
    /// Case-insensitive terms matched against `app_name` or `window_title` to drop sensitive windows.
    #[serde(default = "default_activity_blocklist")]
    pub blocklist_terms: Vec<String>,
    /// Days to retain raw [`ActivityCrumb`] records before automatic pruning (default `30`).
    #[serde(default = "default_activity_retention_days")]
    pub retention_days: u16,
    /// When `true`, window titles are redacted to the app name during classification.
    #[serde(default)]
    pub redact_window_titles: bool,
}

impl Default for ActivityPrivacyPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            blocklist_terms: default_activity_blocklist(),
            retention_days: default_activity_retention_days(),
            redact_window_titles: false,
        }
    }
}

impl ActivityPrivacyPolicy {
    /// Returns `true` if `app_name` or `window_title` matches any configured blocklist term.
    #[must_use]
    pub fn is_blocked(&self, app_name: &str, window_title: &str) -> bool {
        let app_lower = app_name.to_ascii_lowercase();
        let title_lower = window_title.to_ascii_lowercase();
        self.blocklist_terms.iter().any(|term| {
            let needle = term.trim().to_ascii_lowercase();
            !needle.is_empty() && (app_lower.contains(&needle) || title_lower.contains(&needle))
        })
    }
}

/// Productivity classification assigned to a passive activity interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ActivityCategoryKind {
    /// Focused, value-producing work.
    Productive,
    /// Communication, coordination, or utility usage.
    #[default]
    Neutral,
    /// Off-task or distracting usage.
    Distracting,
}

impl ActivityCategoryKind {
    /// All activity category kinds.
    pub const ALL: [Self; 3] = [Self::Productive, Self::Neutral, Self::Distracting];

    /// Returns a human-readable display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Productive => "Productive",
            Self::Neutral => "Neutral",
            Self::Distracting => "Distracting",
        }
    }

    /// Returns a directional score weight (`+1`, `0`, or `-1`).
    #[must_use]
    pub const fn productivity_weight(self) -> i8 {
        match self {
            Self::Productive => 1,
            Self::Neutral => 0,
            Self::Distracting => -1,
        }
    }
}

/// Deterministic local rule mapping `(app_name, window_title)` to a category, project, and tags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityRule {
    /// Stable rule identifier.
    pub id: u64,
    /// Human-readable rule name.
    pub name: String,
    /// Optional case-insensitive substring matched against `app_name`.
    #[serde(default)]
    pub app_contains: Option<String>,
    /// Optional case-insensitive substring matched against `window_title`.
    #[serde(default)]
    pub title_contains: Option<String>,
    /// Productivity category assigned to matched crumbs.
    #[serde(default)]
    pub category: ActivityCategoryKind,
    /// Optional project ID assigned to matched crumbs.
    #[serde(default)]
    pub project_id: Option<u64>,
    /// Tags applied when converting matched blocks into [`TimeLogEntry`] records.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Higher priorities evaluate before lower priorities.
    #[serde(default)]
    pub priority: i32,
}

impl ActivityRule {
    /// Returns `true` if this rule matches `crumb`.
    ///
    /// A rule with neither `app_contains` nor `title_contains` never matches.
    #[must_use]
    pub fn matches(&self, crumb: &ActivityCrumb) -> bool {
        let app_pat = self
            .app_contains
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let title_pat = self
            .title_contains
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if app_pat.is_none() && title_pat.is_none() {
            return false;
        }
        if let Some(pat) = app_pat
            && !contains_ascii_case_insensitive(&crumb.app_name, pat)
        {
            return false;
        }
        if let Some(pat) = title_pat
            && !contains_ascii_case_insensitive(&crumb.window_title, pat)
        {
            return false;
        }
        true
    }
}

/// A classified and optionally clustered passive activity interval ready for timeline rendering
/// or one-click conversion into a [`TimeLogEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategorizedActivityBlock {
    /// Block start in UTC milliseconds.
    pub start_utc_ms: i64,
    /// Block end in UTC milliseconds.
    pub end_utc_ms: i64,
    /// Primary application name for this block.
    pub primary_app: String,
    /// Representative window title (redacted if `policy.redact_window_titles` is active).
    pub title: String,
    /// Assigned productivity category.
    pub category: ActivityCategoryKind,
    /// Optional matched project ID.
    #[serde(default)]
    pub project_id: Option<u64>,
    /// Tags carried from matching rules.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Matched rule ID, if any.
    #[serde(default)]
    pub matched_rule_id: Option<u64>,
    /// Count of raw [`ActivityCrumb`] records represented by this block.
    #[serde(default)]
    pub crumb_count: u32,
}

impl CategorizedActivityBlock {
    /// Returns block duration in whole seconds (saturating to `0`).
    #[must_use]
    pub fn duration_secs(&self) -> u64 {
        if self.end_utc_ms <= self.start_utc_ms {
            0
        } else {
            u64::try_from(self.end_utc_ms.saturating_sub(self.start_utc_ms)).unwrap_or(0) / 1_000
        }
    }

    /// Converts this activity block into a draft [`TimeLogEntry`] with [`TimeLogSource::ActivityConvert`].
    #[must_use]
    pub fn to_time_log_entry(&self, entry_id: u64) -> TimeLogEntry {
        let notes = if self.title.is_empty() || self.title == self.primary_app {
            self.primary_app.clone()
        } else {
            format!("{} - {}", self.primary_app, self.title)
        };
        TimeLogEntry {
            id: entry_id,
            task_id: None,
            project_id: self.project_id,
            tags: self.tags.clone(),
            start_utc_ms: self.start_utc_ms,
            end_utc_ms: self.end_utc_ms,
            billable_cents_per_hour: None,
            source: TimeLogSource::ActivityConvert,
            notes,
            billable: false,
            client_id: None,
            invoiced_ref: None,
            breaks: Vec::new(),
        }
    }
}

/// Classifies non-AFK, non-blocked [`ActivityCrumb`] observations using prioritized local [`ActivityRule`]s.
#[must_use]
pub fn classify_activity_crumbs(
    crumbs: &[ActivityCrumb],
    rules: &[ActivityRule],
    policy: &ActivityPrivacyPolicy,
) -> Vec<CategorizedActivityBlock> {
    let mut ordered_rules: Vec<(usize, &ActivityRule)> = rules.iter().enumerate().collect();
    ordered_rules
        .sort_by(|(ia, ra), (ib, rb)| rb.priority.cmp(&ra.priority).then_with(|| ia.cmp(ib)));

    let mut blocks = Vec::with_capacity(crumbs.len());
    for crumb in crumbs {
        if crumb.is_afk || crumb.end_utc_ms <= crumb.start_utc_ms {
            continue;
        }
        if policy.is_blocked(&crumb.app_name, &crumb.window_title) {
            continue;
        }
        let matched = ordered_rules
            .iter()
            .find_map(|(_, rule)| rule.matches(crumb).then_some(*rule));

        let title = if policy.redact_window_titles {
            crumb.app_name.clone()
        } else {
            crumb.window_title.clone()
        };

        let (category, project_id, tags, matched_rule_id) = match matched {
            Some(rule) => (
                rule.category,
                rule.project_id,
                rule.tags.clone(),
                Some(rule.id),
            ),
            None => (ActivityCategoryKind::Neutral, None, Vec::new(), None),
        };

        blocks.push(CategorizedActivityBlock {
            start_utc_ms: crumb.start_utc_ms,
            end_utc_ms: crumb.end_utc_ms,
            primary_app: crumb.app_name.clone(),
            title,
            category,
            project_id,
            tags,
            matched_rule_id,
            crumb_count: 1,
        });
    }

    blocks.sort_by_key(|b| (b.start_utc_ms, b.end_utc_ms));
    blocks
}

/// Clusters adjacent compatible [`CategorizedActivityBlock`] intervals separated by at most `max_gap_secs`.
#[must_use]
pub fn cluster_activity_blocks(
    blocks: &[CategorizedActivityBlock],
    max_gap_secs: u64,
) -> Vec<CategorizedActivityBlock> {
    if blocks.is_empty() {
        return Vec::new();
    }
    let mut sorted = blocks.to_vec();
    sorted.sort_by_key(|b| (b.start_utc_ms, b.end_utc_ms));

    let max_gap_ms = i64::try_from(max_gap_secs)
        .unwrap_or(i64::MAX / MILLIS_PER_SECOND)
        .saturating_mul(MILLIS_PER_SECOND);

    let mut clustered: Vec<CategorizedActivityBlock> = Vec::with_capacity(sorted.len());
    for block in sorted {
        if let Some(last) = clustered.last_mut() {
            let within_gap = block.start_utc_ms <= last.end_utc_ms.saturating_add(max_gap_ms);
            let compatible_group = last.category == block.category
                && last.project_id == block.project_id
                && (last.project_id.is_some()
                    || last.primary_app.eq_ignore_ascii_case(&block.primary_app));
            if within_gap && compatible_group {
                if block.end_utc_ms > last.end_utc_ms {
                    last.end_utc_ms = block.end_utc_ms;
                }
                last.crumb_count = last.crumb_count.saturating_add(block.crumb_count.max(1));
                for tag in block.tags {
                    if !last.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
                        last.tags.push(tag);
                    }
                }
                continue;
            }
        }
        clustered.push(block);
    }

    clustered
}

/// Computes on-device [`FocusQualityMetrics`] combining logged [`TimeLogEntry`] sessions and
/// optional local [`CategorizedActivityBlock`] passive telemetry.
#[must_use]
pub fn compute_focus_quality(
    entries: &[TimeLogEntry],
    activity_blocks: &[CategorizedActivityBlock],
    tz_offset_minutes: i32,
) -> FocusQualityMetrics {
    let tz_offset_ms = i64::from(tz_offset_minutes).saturating_mul(MILLIS_PER_MINUTE);

    let mut entry_total_secs = 0_u64;
    let mut entry_deep_secs = 0_u64;
    let mut entry_count = 0_u64;
    let mut unbroken_warning = false;
    let mut per_day_secs: BTreeMap<NaiveDay, u64> = BTreeMap::new();

    for entry in entries {
        if entry.end_utc_ms <= entry.start_utc_ms {
            continue;
        }
        let net = entry.net_duration_secs();
        if net == 0 {
            continue;
        }
        entry_count = entry_count.saturating_add(1);
        entry_total_secs = entry_total_secs.saturating_add(net);
        if net >= DEEP_WORK_THRESHOLD_SECS {
            entry_deep_secs = entry_deep_secs.saturating_add(net);
        }
        if entry.breaks.is_empty() && net > UNBROKEN_BURNOUT_SECS {
            unbroken_warning = true;
        }
        let day = local_day_from_utc_ms(entry.start_utc_ms, tz_offset_ms);
        *per_day_secs.entry(day).or_insert(0) += net;
    }

    let mut act_total_secs = 0_u64;
    let mut act_productive_secs = 0_u64;
    let mut act_switches = 0_u64;
    let mut prev_block: Option<&CategorizedActivityBlock> = None;

    for block in activity_blocks {
        let dur = block.duration_secs();
        if dur == 0 {
            continue;
        }
        act_total_secs = act_total_secs.saturating_add(dur);
        if block.category == ActivityCategoryKind::Productive {
            act_productive_secs = act_productive_secs.saturating_add(dur);
        }
        if let Some(prev) = prev_block {
            let app_changed = !prev.primary_app.eq_ignore_ascii_case(&block.primary_app);
            let project_changed = prev.project_id != block.project_id;
            if app_changed || project_changed {
                act_switches = act_switches.saturating_add(1);
            }
        }
        prev_block = Some(block);
    }

    if entry_total_secs == 0 && act_total_secs == 0 {
        return FocusQualityMetrics::default();
    }

    let avg_session_minutes = if entry_count > 0 {
        (entry_total_secs as f64 / 60.0) / (entry_count as f64)
    } else {
        let non_empty_blocks = activity_blocks
            .iter()
            .filter(|b| b.duration_secs() > 0)
            .count()
            .max(1);
        (act_total_secs as f64 / 60.0) / (non_empty_blocks as f64)
    };

    let deep_work_ratio = match (entry_total_secs > 0, act_total_secs > 0) {
        (true, true) => {
            let e_ratio = (entry_deep_secs as f64) / (entry_total_secs as f64);
            let a_ratio = (act_productive_secs as f64) / (act_total_secs as f64);
            ((e_ratio + a_ratio) * 0.5).clamp(0.0, 1.0)
        }
        (true, false) => ((entry_deep_secs as f64) / (entry_total_secs as f64)).clamp(0.0, 1.0),
        (false, true) => ((act_productive_secs as f64) / (act_total_secs as f64)).clamp(0.0, 1.0),
        (false, false) => 0.0,
    };

    let switches_per_hour = if act_total_secs > 0 {
        (act_switches as f64) / ((act_total_secs as f64) / 3_600.0)
    } else if entry_count > 1 && entry_total_secs > 0 {
        ((entry_count - 1) as f64) / ((entry_total_secs as f64) / 3_600.0)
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

/// Removes raw [`ActivityCrumb`] records older than `policy.retention_days` or matching the
/// privacy blocklist, returning the number of crumbs pruned.
pub fn prune_expired_crumbs(
    crumbs: &mut Vec<ActivityCrumb>,
    now_utc_ms: i64,
    policy: &ActivityPrivacyPolicy,
) -> usize {
    let before = crumbs.len();
    let retention_ms = i64::from(policy.retention_days).saturating_mul(MILLIS_PER_DAY);
    let cutoff_utc_ms = now_utc_ms.saturating_sub(retention_ms);
    crumbs.retain(|c| {
        c.end_utc_ms >= cutoff_utc_ms && !policy.is_blocked(&c.app_name, &c.window_title)
    });
    before.saturating_sub(crumbs.len())
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

/// Helper returning the last calendar day of `(year, month)` for pay-period / month utilities.
#[must_use]
pub fn month_end_day(year: i32, month: u8) -> Option<NaiveDay> {
    let last = days_in_month(year, month);
    if last == 0 {
        return None;
    }
    Some(NaiveDay {
        year,
        month,
        day: last,
    })
}
