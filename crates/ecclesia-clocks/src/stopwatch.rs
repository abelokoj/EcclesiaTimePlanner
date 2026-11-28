//! Drift-free precision stopwatch, lap analyzer, and CSV/JSON exporter.

use std::fmt::Write as _;
use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};
use serde::{Deserialize, Serialize};

use crate::serde_util;

/// A single recorded lap split from a [`Stopwatch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LapRecord {
    /// 1-based lap number.
    pub number: usize,
    /// Optional user-assigned label for this lap.
    pub label: Option<String>,
    /// Elapsed split duration for this lap alone, in milliseconds.
    pub split_ms: u64,
    /// Cumulative stopwatch duration at the moment the lap was recorded, in milliseconds.
    pub total_ms: u64,
    /// UTC timestamp when the lap was captured.
    #[serde(with = "serde_util::instant")]
    pub recorded_at: AbsoluteInstant,
}

impl LapRecord {
    /// Returns this lap's split duration as a [`Duration`].
    #[must_use]
    pub const fn split_duration(&self) -> Duration {
        Duration::from_millis(self.split_ms)
    }

    /// Returns the cumulative total duration at this lap as a [`Duration`].
    #[must_use]
    pub const fn total_duration(&self) -> Duration {
        Duration::from_millis(self.total_ms)
    }
}

/// Summary statistics computed across recorded laps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LapStats {
    /// Zero-based index of the fastest lap in [`Stopwatch::laps`].
    pub fastest_index: usize,
    /// Zero-based index of the slowest lap in [`Stopwatch::laps`].
    pub slowest_index: usize,
    /// Arithmetic mean duration across all recorded laps.
    pub average_lap: Duration,
    /// Duration of the fastest lap.
    pub fastest_lap: Duration,
    /// Duration of the slowest lap.
    pub slowest_lap: Duration,
    /// Total number of laps included in the summary.
    pub lap_count: usize,
}

#[derive(Debug, Serialize)]
struct StopwatchExport<'a> {
    laps: &'a [LapRecord],
    stats: Option<LapStats>,
}

/// Drift-free stopwatch backed by [`RunningAnchor`] with lap splits and analytics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopwatch {
    anchor: RunningAnchor,
    last_lap_total: Duration,
    laps: Vec<LapRecord>,
}

impl Stopwatch {
    /// Creates a new paused [`Stopwatch`] at `00:00.00`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            anchor: RunningAnchor::stopwatch(),
            last_lap_total: Duration::ZERO,
            laps: Vec::new(),
        }
    }

    /// Returns whether the stopwatch is currently running.
    #[must_use]
    pub const fn is_running(&self) -> bool {
        self.anchor.is_running()
    }

    /// Starts or resumes the stopwatch at `now`.
    pub fn start(&mut self, now: AbsoluteInstant) {
        self.anchor.start(now);
    }

    /// Pauses the stopwatch at `now`.
    pub fn pause(&mut self, now: AbsoluteInstant) {
        self.anchor.pause(now);
    }

    /// Toggles between running and paused states at `now`.
    pub fn toggle(&mut self, now: AbsoluteInstant) {
        if self.anchor.is_running() {
            self.anchor.pause(now);
        } else {
            self.anchor.start(now);
        }
    }

    /// Resets elapsed time to zero, pauses the stopwatch, and clears all recorded laps.
    pub fn reset(&mut self) {
        self.anchor.reset();
        self.last_lap_total = Duration::ZERO;
        self.laps.clear();
    }

    /// Returns cumulative elapsed duration at `now`.
    #[must_use]
    pub fn elapsed(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.elapsed(now)
    }

    /// Returns elapsed duration since the previous lap split (or start) at `now`.
    #[must_use]
    pub fn current_lap_elapsed(&self, now: AbsoluteInstant) -> Duration {
        self.anchor.elapsed(now).saturating_sub(self.last_lap_total)
    }

    /// Formats the cumulative elapsed time at `now` as `MM:SS.cc`.
    #[must_use]
    pub fn format_mm_ss_cc(&self, now: AbsoluteInstant) -> String {
        format_mm_ss_cc(self.elapsed(now))
    }

    /// Formats the cumulative elapsed time at `now` as `HH:MM:SS.cc`.
    #[must_use]
    pub fn format_hh_mm_ss_cc(&self, now: AbsoluteInstant) -> String {
        format_hh_mm_ss_cc(self.elapsed(now))
    }

    /// Records a new lap split at `now` with an optional human-readable `label`.
    pub fn record_lap(&mut self, now: AbsoluteInstant, label: Option<String>) -> LapRecord {
        let total = self.anchor.elapsed(now);
        let split = total.saturating_sub(self.last_lap_total);
        self.last_lap_total = total;

        let clean_label = label.and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });

        let record = LapRecord {
            number: self.laps.len() + 1,
            label: clean_label,
            split_ms: u64::try_from(split.as_millis()).unwrap_or(u64::MAX),
            total_ms: u64::try_from(total.as_millis()).unwrap_or(u64::MAX),
            recorded_at: now,
        };
        self.laps.push(record.clone());
        record
    }

    /// Returns all recorded laps in chronological order.
    #[must_use]
    pub fn laps(&self) -> &[LapRecord] {
        &self.laps
    }

    /// Computes fastest, slowest, and average lap statistics, or `None` if no laps exist.
    #[must_use]
    pub fn lap_stats(&self) -> Option<LapStats> {
        let first = self.laps.first()?;
        let mut fastest_index = 0usize;
        let mut slowest_index = 0usize;
        let mut fastest_ms = first.split_ms;
        let mut slowest_ms = first.split_ms;
        let mut sum_ms: u128 = 0;

        for (idx, lap) in self.laps.iter().enumerate() {
            sum_ms += u128::from(lap.split_ms);
            if lap.split_ms < fastest_ms {
                fastest_ms = lap.split_ms;
                fastest_index = idx;
            }
            if lap.split_ms > slowest_ms {
                slowest_ms = lap.split_ms;
                slowest_index = idx;
            }
        }

        let count = self.laps.len();
        let avg_ms = u64::try_from(sum_ms / (count as u128)).unwrap_or(u64::MAX);
        Some(LapStats {
            fastest_index,
            slowest_index,
            average_lap: Duration::from_millis(avg_ms),
            fastest_lap: Duration::from_millis(fastest_ms),
            slowest_lap: Duration::from_millis(slowest_ms),
            lap_count: count,
        })
    }

    /// Exports all recorded laps as an RFC 4180 CSV document.
    #[must_use]
    pub fn to_csv(&self) -> String {
        let mut out = String::from(
            "lap,label,split_ms,total_ms,split_formatted,total_formatted,recorded_at_utc_ms\n",
        );
        for lap in &self.laps {
            let label = lap.label.as_deref().unwrap_or("");
            let escaped_label = escape_csv_field(label);
            let split_fmt = format_mm_ss_cc(lap.split_duration());
            let total_fmt = format_hh_mm_ss_cc(lap.total_duration());
            let _ = writeln!(
                out,
                "{},{},{},{},{},{},{}",
                lap.number,
                escaped_label,
                lap.split_ms,
                lap.total_ms,
                split_fmt,
                total_fmt,
                lap.recorded_at.utc_ms()
            );
        }
        out
    }

    /// Exports all recorded laps and summary statistics as pretty-printed JSON.
    ///
    /// # Errors
    /// Returns [`serde_json::Error`] if serialization fails.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        let payload = StopwatchExport {
            laps: &self.laps,
            stats: self.lap_stats(),
        };
        serde_json::to_string_pretty(&payload)
    }
}

impl Default for Stopwatch {
    fn default() -> Self {
        Self::new()
    }
}

/// Formats `duration` with centisecond precision as `MM:SS.cc`.
#[must_use]
pub fn format_mm_ss_cc(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    let minutes = total_secs / 60;
    let seconds = total_secs % 60;
    let centis = duration.subsec_millis() / 10;
    format!("{minutes:02}:{seconds:02}.{centis:02}")
}

/// Formats `duration` with centisecond precision as `HH:MM:SS.cc`.
#[must_use]
pub fn format_hh_mm_ss_cc(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    let hours = total_secs / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    let seconds = total_secs % 60;
    let centis = duration.subsec_millis() / 10;
    format!("{hours:02}:{minutes:02}:{seconds:02}.{centis:02}")
}

fn escape_csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        let doubled = value.replace('"', "\"\"");
        format!("\"{doubled}\"")
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwatch_formats_centiseconds_and_analyzes_laps() {
        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        let mut sw = Stopwatch::new();
        assert_eq!(sw.lap_stats(), None);
        assert_eq!(sw.format_mm_ss_cc(t0), "00:00.00");
        assert_eq!(sw.format_hh_mm_ss_cc(t0), "00:00:00.00");

        sw.start(t0);

        // Lap 1: 42.35s
        let t1 = t0.saturating_add(Duration::from_millis(42_350));
        let lap1 = sw.record_lap(t1, Some("Lap 1, warm".into()));
        assert_eq!(lap1.number, 1);
        assert_eq!(lap1.split_ms, 42_350);
        assert_eq!(sw.format_mm_ss_cc(t1), "00:42.35");

        // Lap 2: 38.10s (fastest)
        let t2 = t1.saturating_add(Duration::from_millis(38_100));
        let lap2 = sw.record_lap(t2, Some("Sprint".into()));
        assert_eq!(lap2.split_ms, 38_100);

        // Lap 3: 51.55s (slowest)
        let t3 = t2.saturating_add(Duration::from_millis(51_550));
        let lap3 = sw.record_lap(t3, None);
        assert_eq!(lap3.split_ms, 51_550);

        let stats = sw.lap_stats().unwrap();
        assert_eq!(stats.fastest_index, 1);
        assert_eq!(stats.slowest_index, 2);
        assert_eq!(stats.fastest_lap, Duration::from_millis(38_100));
        assert_eq!(stats.slowest_lap, Duration::from_millis(51_550));
        // (42350 + 38100 + 51550) / 3 = 132000 / 3 = 44000ms
        assert_eq!(stats.average_lap, Duration::from_millis(44_000));
        assert_eq!(stats.lap_count, 3);

        // Verify CSV escapes comma in Lap 1 label and includes all rows.
        let csv = sw.to_csv();
        assert!(csv.contains("\"Lap 1, warm\""));
        assert!(csv.contains("00:38.10"));
        assert_eq!(csv.lines().count(), 4);

        // Verify JSON is valid and contains stats.
        let json = sw.to_json().unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["laps"].as_array().unwrap().len(), 3);
        assert_eq!(parsed["stats"]["fastest_index"], 1);
        assert_eq!(parsed["stats"]["slowest_index"], 2);
    }

    #[test]
    fn stopwatch_formats_hours_cleanly() {
        let dur = Duration::from_millis(3_723_490); // 1h 02m 03.49s
        assert_eq!(format_mm_ss_cc(dur), "62:03.49");
        assert_eq!(format_hh_mm_ss_cc(dur), "01:02:03.49");
    }
}
