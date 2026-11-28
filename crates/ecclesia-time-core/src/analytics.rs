//! Local-only time tracking, idle-time recovery, productivity analytics, 365-day activity
//! heatmaps, and CSV / JSON / Markdown weekly report exporters.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};

use crate::date::NaiveDay;
use crate::tasks::{DomainError, TaskGraph};

const MILLIS_PER_SECOND: i64 = 1_000;
const MILLIS_PER_HOUR: i64 = 3_600_000;
const SECONDS_PER_HOUR: u64 = 3_600;
const HEATMAP_DAYS: usize = 365;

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
        }
    }
}

/// A recorded focus or work session anchored to physical UTC timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeLogEntry {
    /// Stable entry identifier.
    pub id: u64,
    /// Optional linked task ID.
    pub task_id: Option<u64>,
    /// Optional linked project ID.
    pub project_id: Option<u64>,
    /// Free-form tags attached to this work log.
    pub tags: Vec<String>,
    /// Session start in UTC milliseconds since the Unix epoch.
    pub start_utc_ms: i64,
    /// Session end in UTC milliseconds since the Unix epoch.
    pub end_utc_ms: i64,
    /// Optional local-only hourly billing rate in minor currency units (cents/hour).
    pub billable_cents_per_hour: Option<u32>,
    /// How this entry was captured.
    pub source: TimeLogSource,
}

impl TimeLogEntry {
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

    /// Returns elapsed duration in whole seconds (saturating to `0`).
    #[must_use]
    pub fn duration_secs(&self) -> u64 {
        self.end_instant()
            .saturating_elapsed_since(self.start_instant())
            .as_secs()
    }

    /// Returns elapsed duration in fractional minutes.
    #[must_use]
    pub fn duration_minutes(&self) -> f64 {
        (self.duration_secs() as f64) / 60.0
    }

    /// Returns whole rounded minutes for reporting rollups.
    #[must_use]
    pub fn rounded_minutes(&self) -> u64 {
        self.duration_secs().saturating_add(30) / 60
    }

    /// Computes billable value in cents using integer half-up rounding.
    #[must_use]
    pub fn billable_cents(&self) -> u64 {
        let Some(rate) = self.billable_cents_per_hour else {
            return 0;
        };
        let secs = u128::from(self.duration_secs());
        let rate_u128 = u128::from(rate);
        let cents = (secs.saturating_mul(rate_u128) + u128::from(SECONDS_PER_HOUR / 2))
            / u128::from(SECONDS_PER_HOUR);
        u64::try_from(cents).unwrap_or(u64::MAX)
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
            let updated_entry = if idle_start_utc_ms > entry.start_utc_ms {
                let mut trimmed = entry.clone();
                trimmed.end_utc_ms = idle_start_utc_ms;
                Some(trimmed)
            } else {
                None
            };
            Ok(IdleRecoveryResult {
                updated_entry,
                break_entry: None,
            })
        }
        IdleDisposition::ReassignBreak => {
            let updated_entry = if idle_start_utc_ms > entry.start_utc_ms {
                let mut trimmed = entry.clone();
                trimmed.end_utc_ms = idle_start_utc_ms;
                Some(trimmed)
            } else {
                None
            };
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
    /// UTC calendar day.
    pub day: NaiveDay,
    /// Total focused minutes logged on `day`.
    pub total_minutes: u32,
    /// Number of time-log sessions starting on `day`.
    pub session_count: u32,
}

/// Local-only productivity analytics report generated purely in-memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyticsReport {
    /// Reference UTC day (`as_of`) for daily, weekly, and 365-day windows.
    pub as_of: NaiveDay,
    /// Focused minutes logged on `as_of`.
    pub daily_total_minutes: u64,
    /// Focused minutes logged across the trailing 7 days (`as_of - 6 ..= as_of`).
    pub weekly_total_minutes: u64,
    /// Focused minutes across all supplied entries.
    pub total_logged_minutes: u64,
    /// Estimated vs. actual effort accuracy across matched tasks.
    pub estimate_accuracy: EstimateAccuracy,
    /// 24-hour peak productivity histogram (`hourly_histogram[hour]` = minutes in UTC hour `0..24`).
    pub hourly_histogram: [u32; 24],
    /// Focused minutes grouped by `project_id` (`None` = unassigned).
    pub project_minutes: BTreeMap<Option<u64>, u64>,
    /// Focused minutes grouped by tag.
    pub tag_minutes: BTreeMap<String, u64>,
    /// 365-day chronological activity heatmap ending on `as_of`.
    pub heatmap_365: Vec<ActivityHeatmapDay>,
    /// Total local-only billable sum in cents.
    pub total_billable_cents: u64,
}

impl AnalyticsReport {
    /// Computes an [`AnalyticsReport`] from `entries` and optional `graph` metadata as of `as_of`.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTimeLog`] if any entry has `end_utc_ms < start_utc_ms`.
    pub fn compute(
        entries: &[TimeLogEntry],
        graph: Option<&TaskGraph>,
        as_of: NaiveDay,
    ) -> Result<Self, DomainError> {
        let week_start = as_of.add_days(-6);
        let heatmap_start = as_of.add_days(-((HEATMAP_DAYS as i64) - 1));

        let mut daily_secs = 0_u64;
        let mut weekly_secs = 0_u64;
        let mut total_secs = 0_u64;
        let mut total_billable_cents = 0_u64;
        let mut hourly_secs = [0_u64; 24];
        let mut project_secs: BTreeMap<Option<u64>, u64> = BTreeMap::new();
        let mut tag_secs: BTreeMap<String, u64> = BTreeMap::new();
        let mut task_actual_secs: BTreeMap<u64, u64> = BTreeMap::new();
        let mut heatmap_secs: BTreeMap<NaiveDay, (u64, u32)> = BTreeMap::new();

        for entry in entries {
            entry.validate()?;
            let secs = entry.duration_secs();
            total_secs = total_secs.saturating_add(secs);
            total_billable_cents = total_billable_cents.saturating_add(entry.billable_cents());

            let start_day = NaiveDay::from_utc_instant(entry.start_instant());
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

            // Attribute exact seconds to each UTC hour bucket crossed by the session.
            accumulate_hourly_secs(entry.start_utc_ms, entry.end_utc_ms, &mut hourly_secs);

            let resolved_project = entry.project_id.or_else(|| {
                entry
                    .task_id
                    .and_then(|tid| graph.and_then(|g| g.task(tid)).and_then(|t| t.project_id))
            });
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

        Ok(Self {
            as_of,
            daily_total_minutes: daily_secs.saturating_add(30) / 60,
            weekly_total_minutes: weekly_secs.saturating_add(30) / 60,
            total_logged_minutes: total_secs.saturating_add(30) / 60,
            estimate_accuracy,
            hourly_histogram,
            project_minutes,
            tag_minutes,
            heatmap_365,
            total_billable_cents,
        })
    }

    /// Returns the UTC hour (`0..24`) with the highest focused minutes, or `None` if empty.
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

    /// Renders a clean local-only GitHub-Flavored Markdown weekly analytics report.
    #[must_use]
    pub fn export_weekly_markdown(&self, graph: Option<&TaskGraph>) -> String {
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
            let _ = writeln!(
                out,
                "- **Peak Productivity Hour (UTC):** {:02}:00 ({} min)",
                hour,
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
        "id,task_id,project_id,tags,start_utc_ms,end_utc_ms,duration_minutes,billable_cents,source\n",
    );
    for entry in entries {
        let task_str = entry.task_id.map_or_else(String::new, |v| v.to_string());
        let project_str = entry.project_id.map_or_else(String::new, |v| v.to_string());
        let tags_joined = entry.tags.join(";");
        let tags_escaped = escape_csv_field(&tags_joined);
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{:.2},{},{}",
            entry.id,
            task_str,
            project_str,
            tags_escaped,
            entry.start_utc_ms,
            entry.end_utc_ms,
            entry.duration_minutes(),
            entry.billable_cents(),
            entry.source.as_str(),
        );
    }
    out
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
