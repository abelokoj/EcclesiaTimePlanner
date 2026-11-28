//! Alarm clock specifications, cross-device dismissal convergence, 6 wake-up
//! dismissal missions, 90-minute sleep cycle advisor, and Due-style nag cascades.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, FloatingLocal};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::date_util::{
    civil_from_days, days_from_civil, instant_from_local_with_offset, is_valid_date,
    utc_date_from_instant, weekday_index_from_days,
};
use crate::serde_util;

/// Default minutes assumed to fall asleep in [`suggest_wake_times`] and [`suggest_bedtimes`].
pub const DEFAULT_FALL_ASLEEP_LATENCY_MINUTES: u16 = 14;

/// Standard length of one human sleep cycle in minutes.
pub const SLEEP_CYCLE_MINUTES: u16 = 90;

/// Total minutes in a standard 24-hour day.
const MINUTES_PER_DAY: i32 = 24 * 60;

/// Validation errors across alarm scheduling, dismissal missions, and nag cascades.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AlarmError {
    /// Time-of-day hour or minute was out of range.
    #[error("invalid time of day {hour:02}:{minute:02}")]
    InvalidTimeOfDay {
        /// Rejected hour.
        hour: u8,
        /// Rejected minute.
        minute: u8,
    },
    /// Memory grid dimensions or lit cell count were invalid.
    #[error("invalid memory grid configuration: grid_size={grid_size}, lit_cells={lit_cells}")]
    InvalidMemoryGrid {
        /// Rejected grid side length (must be in `2..=8`).
        grid_size: u8,
        /// Rejected number of lit cells (must be in `1..=grid_size*grid_size`).
        lit_cells: u8,
    },
    /// Typing affirmation phrase was empty or whitespace-only.
    #[error("typing affirmation phrase must not be empty")]
    EmptyAffirmationPhrase,
    /// Shake mission required zero shakes.
    #[error("shake target must be at least 1")]
    ZeroShakeTarget,
    /// QR/barcode expected token was empty or whitespace-only.
    #[error("qr/barcode expected token must not be empty")]
    EmptyQrToken,
    /// Nag interval was zero.
    #[error("nag interval must be greater than zero")]
    ZeroNagInterval,
    /// Nag maximum count was zero.
    #[error("max_nags must be at least 1")]
    ZeroMaxNags,
}

/// Day of the week for recurring alarms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Weekday {
    /// Monday.
    Mon = 0,
    /// Tuesday.
    Tue = 1,
    /// Wednesday.
    Wed = 2,
    /// Thursday.
    Thu = 3,
    /// Friday.
    Fri = 4,
    /// Saturday.
    Sat = 5,
    /// Sunday.
    Sun = 6,
}

impl Weekday {
    /// Returns the bitmask flag for this weekday (`1 << 0` for Monday .. `1 << 6` for Sunday).
    #[must_use]
    pub const fn bit(self) -> u8 {
        1u8 << (self as u8)
    }

    const fn from_index(index: u8) -> Self {
        match index % 7 {
            0 => Self::Mon,
            1 => Self::Tue,
            2 => Self::Wed,
            3 => Self::Thu,
            4 => Self::Fri,
            5 => Self::Sat,
            _ => Self::Sun,
        }
    }
}

/// Compact 7-bit set of [`Weekday`]s for recurring alarm schedules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[repr(transparent)]
pub struct WeekdaySet(u8);

impl WeekdaySet {
    /// Empty weekday set (one-shot alarm).
    pub const EMPTY: Self = Self(0);
    /// Monday through Friday.
    pub const WEEKDAYS: Self = Self(
        Weekday::Mon.bit()
            | Weekday::Tue.bit()
            | Weekday::Wed.bit()
            | Weekday::Thu.bit()
            | Weekday::Fri.bit(),
    );
    /// Saturday and Sunday.
    pub const WEEKENDS: Self = Self(Weekday::Sat.bit() | Weekday::Sun.bit());
    /// Every day of the week.
    pub const EVERY_DAY: Self = Self(0b0111_1111);

    /// Creates a [`WeekdaySet`] from an iterator of [`Weekday`]s.
    #[must_use]
    pub fn from_weekdays(days: impl IntoIterator<Item = Weekday>) -> Self {
        let mut bits = 0u8;
        for day in days {
            bits |= day.bit();
        }
        Self(bits)
    }

    /// Returns a new set with `day` included.
    #[must_use]
    pub const fn with(self, day: Weekday) -> Self {
        Self(self.0 | day.bit())
    }

    /// Returns a new set with `day` removed.
    #[must_use]
    pub const fn without(self, day: Weekday) -> Self {
        Self(self.0 & !day.bit())
    }

    /// Returns whether `day` is present in this set.
    #[must_use]
    pub const fn contains(self, day: Weekday) -> bool {
        (self.0 & day.bit()) != 0
    }

    /// Returns whether no weekdays are selected.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns the raw 7-bit bitmask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Validated wall-clock time of day (`00:00` through `23:59`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TimeOfDay {
    /// Hour in `0..=23`.
    pub hour: u8,
    /// Minute in `0..=59`.
    pub minute: u8,
}

impl TimeOfDay {
    /// Validates and constructs a [`TimeOfDay`].
    ///
    /// # Errors
    /// Returns [`AlarmError::InvalidTimeOfDay`] if `hour > 23` or `minute > 59`.
    pub const fn try_new(hour: u8, minute: u8) -> Result<Self, AlarmError> {
        if hour > 23 || minute > 59 {
            return Err(AlarmError::InvalidTimeOfDay { hour, minute });
        }
        Ok(Self { hour, minute })
    }

    /// Returns total minutes elapsed since `00:00`.
    #[must_use]
    pub const fn minutes_since_midnight(self) -> u16 {
        (self.hour as u16) * 60 + (self.minute as u16)
    }

    /// Wraps signed minutes into a `(TimeOfDay, day_offset)` pair.
    #[must_use]
    const fn from_signed_minutes(total_minutes: i32) -> (Self, i8) {
        let day_offset = total_minutes.div_euclid(MINUTES_PER_DAY) as i8;
        let in_day = total_minutes.rem_euclid(MINUTES_PER_DAY) as u16;
        let time = Self {
            hour: (in_day / 60) as u8,
            minute: (in_day % 60) as u8,
        };
        (time, day_offset)
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

/// Difficulty level for [`DismissalMission::Math`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MathDifficulty {
    /// Two-operand addition or subtraction (e.g., `24 + 17`).
    Easy,
    /// Mixed multiplication and addition/subtraction (e.g., `12 * 7 + 19`).
    Medium,
    /// Two-term product sums/differences (e.g., `19 * 14 + 13 * 7`).
    Hard,
}

/// Wake-up dismissal mission required to silence a ringing alarm.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DismissalMission {
    /// Single-tap standard dismissal.
    #[default]
    Standard,
    /// Solve a deterministic seeded arithmetic equation.
    Math {
        /// Equation difficulty tier.
        difficulty: MathDifficulty,
    },
    /// Recall and tap every lit cell on a square memory grid.
    MemoryGrid {
        /// Side length of the square grid (`2..=8`).
        grid_size: u8,
        /// Number of cells illuminated in the pattern (`1..=grid_size^2`).
        lit_cells: u8,
    },
    /// Type a configured affirmation or focus phrase.
    TypingAffirmation {
        /// Phrase the user must type to dismiss.
        phrase: String,
    },
    /// Shake the device a target number of times.
    ShakePhone {
        /// Required shake count (`>= 1`).
        target_shakes: u16,
    },
    /// Scan a registered QR code or barcode token (e.g., in another room).
    QrBarcode {
        /// Expected decoded token payload.
        expected_token: String,
    },
}

/// Concrete challenge instance generated deterministically from a [`DismissalMission`] and seed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MissionChallenge {
    /// Standard dismissal requires no puzzle.
    Standard,
    /// Arithmetic prompt and its exact integer answer.
    Math {
        /// Human-readable equation prompt (e.g., `"14 * 8 + 23 = ?"`).
        prompt: String,
        /// Exact expected answer.
        expected_answer: i64,
    },
    /// Square grid dimensions and sorted zero-based cell indices to recall.
    MemoryGrid {
        /// Side length of the square grid.
        grid_size: u8,
        /// Sorted unique cell indices in `0..(grid_size * grid_size)`.
        lit_indices: Vec<u8>,
    },
    /// Affirmation phrase to type.
    TypingAffirmation {
        /// Expected phrase.
        expected_phrase: String,
    },
    /// Required shake count.
    ShakePhone {
        /// Minimum shakes needed to dismiss.
        target_shakes: u16,
    },
    /// Expected QR/barcode token.
    QrBarcode {
        /// Token that must be scanned.
        expected_token: String,
    },
}

/// User response submitted to verify a [`MissionChallenge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MissionResponse {
    /// Confirmation tap for [`MissionChallenge::Standard`].
    Standard,
    /// Submitted numeric answer for [`MissionChallenge::Math`].
    Math {
        /// Answer entered by the user.
        answer: i64,
    },
    /// Zero-based cell indices tapped for [`MissionChallenge::MemoryGrid`].
    MemoryGrid {
        /// Cell indices selected by the user.
        selected_indices: Vec<u8>,
    },
    /// Text typed for [`MissionChallenge::TypingAffirmation`].
    TypingAffirmation {
        /// Submitted text.
        typed: String,
    },
    /// Shake count observed by accelerometer for [`MissionChallenge::ShakePhone`].
    ShakePhone {
        /// Number of shakes detected.
        observed_shakes: u16,
    },
    /// Decoded barcode/QR payload for [`MissionChallenge::QrBarcode`].
    QrBarcode {
        /// Scanned token string.
        scanned_token: String,
    },
}

/// Result of verifying a [`MissionResponse`] against a [`MissionChallenge`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MissionOutcome {
    /// Challenge satisfied; the alarm may be dismissed.
    Dismissed,
    /// Challenge failed; the alarm keeps ringing.
    Rejected {
        /// Concise user-facing explanation of why the submission did not pass.
        reason: String,
    },
}

impl MissionOutcome {
    /// Returns whether the mission succeeded and dismissed the alarm.
    #[must_use]
    pub const fn is_dismissed(&self) -> bool {
        matches!(self, Self::Dismissed)
    }
}

impl DismissalMission {
    /// Generates a deterministic [`MissionChallenge`] from `seed`.
    ///
    /// # Errors
    /// Returns [`AlarmError`] if the mission's parameters are invalid.
    pub fn generate_challenge(&self, seed: u64) -> Result<MissionChallenge, AlarmError> {
        match self {
            Self::Standard => Ok(MissionChallenge::Standard),
            Self::Math { difficulty } => Ok(generate_math_challenge(*difficulty, seed)),
            Self::MemoryGrid {
                grid_size,
                lit_cells,
            } => {
                let total_cells = usize::from(*grid_size) * usize::from(*grid_size);
                if !(2..=8).contains(grid_size)
                    || *lit_cells == 0
                    || usize::from(*lit_cells) > total_cells
                {
                    return Err(AlarmError::InvalidMemoryGrid {
                        grid_size: *grid_size,
                        lit_cells: *lit_cells,
                    });
                }
                let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
                let mut pool: Vec<u8> = (0..total_cells as u8).collect();
                let count = usize::from(*lit_cells);
                for i in 0..count {
                    let span = pool.len() - i;
                    let pick = i + (splitmix64(&mut state) as usize % span);
                    pool.swap(i, pick);
                }
                let mut lit_indices = pool[..count].to_vec();
                lit_indices.sort_unstable();
                Ok(MissionChallenge::MemoryGrid {
                    grid_size: *grid_size,
                    lit_indices,
                })
            }
            Self::TypingAffirmation { phrase } => {
                let trimmed = phrase.trim();
                if trimmed.is_empty() {
                    return Err(AlarmError::EmptyAffirmationPhrase);
                }
                Ok(MissionChallenge::TypingAffirmation {
                    expected_phrase: trimmed.to_owned(),
                })
            }
            Self::ShakePhone { target_shakes } => {
                if *target_shakes == 0 {
                    return Err(AlarmError::ZeroShakeTarget);
                }
                Ok(MissionChallenge::ShakePhone {
                    target_shakes: *target_shakes,
                })
            }
            Self::QrBarcode { expected_token } => {
                let trimmed = expected_token.trim();
                if trimmed.is_empty() {
                    return Err(AlarmError::EmptyQrToken);
                }
                Ok(MissionChallenge::QrBarcode {
                    expected_token: trimmed.to_owned(),
                })
            }
        }
    }
}

impl MissionChallenge {
    /// Verifies `response` deterministically against this challenge.
    #[must_use]
    pub fn verify(&self, response: &MissionResponse) -> MissionOutcome {
        match (self, response) {
            (Self::Standard, MissionResponse::Standard) => MissionOutcome::Dismissed,
            (
                Self::Math {
                    expected_answer, ..
                },
                MissionResponse::Math { answer },
            ) => {
                if answer == expected_answer {
                    MissionOutcome::Dismissed
                } else {
                    MissionOutcome::Rejected {
                        reason: "incorrect answer".to_owned(),
                    }
                }
            }
            (
                Self::MemoryGrid { lit_indices, .. },
                MissionResponse::MemoryGrid { selected_indices },
            ) => {
                let mut normalized = selected_indices.clone();
                normalized.sort_unstable();
                normalized.dedup();
                if normalized.len() == selected_indices.len() && normalized == *lit_indices {
                    MissionOutcome::Dismissed
                } else {
                    MissionOutcome::Rejected {
                        reason: "selected grid cells do not match pattern".to_owned(),
                    }
                }
            }
            (
                Self::TypingAffirmation { expected_phrase },
                MissionResponse::TypingAffirmation { typed },
            ) => {
                if normalize_phrase(typed) == normalize_phrase(expected_phrase) {
                    MissionOutcome::Dismissed
                } else {
                    MissionOutcome::Rejected {
                        reason: "typed affirmation does not match".to_owned(),
                    }
                }
            }
            (
                Self::ShakePhone { target_shakes },
                MissionResponse::ShakePhone { observed_shakes },
            ) => {
                if observed_shakes >= target_shakes {
                    MissionOutcome::Dismissed
                } else {
                    MissionOutcome::Rejected {
                        reason: format!(
                            "need at least {target_shakes} shakes, got {observed_shakes}"
                        ),
                    }
                }
            }
            (Self::QrBarcode { expected_token }, MissionResponse::QrBarcode { scanned_token }) => {
                if scanned_token.trim() == expected_token.trim() {
                    MissionOutcome::Dismissed
                } else {
                    MissionOutcome::Rejected {
                        reason: "scanned code does not match registered token".to_owned(),
                    }
                }
            }
            _ => MissionOutcome::Rejected {
                reason: "response type does not match active mission challenge".to_owned(),
            },
        }
    }
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn rand_range(state: &mut u64, low: i64, high_inclusive: i64) -> i64 {
    let span = (high_inclusive - low + 1) as u64;
    low + (splitmix64(state) % span) as i64
}

fn generate_math_challenge(difficulty: MathDifficulty, seed: u64) -> MissionChallenge {
    let mut state = seed ^ 0xA076_1D64_78BD_642F;
    match difficulty {
        MathDifficulty::Easy => {
            let a = rand_range(&mut state, 12, 49);
            let b = rand_range(&mut state, 11, 49);
            if splitmix64(&mut state) & 1 == 0 {
                MissionChallenge::Math {
                    prompt: format!("{a} + {b} = ?"),
                    expected_answer: a + b,
                }
            } else {
                let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
                MissionChallenge::Math {
                    prompt: format!("{hi} - {lo} = ?"),
                    expected_answer: hi - lo,
                }
            }
        }
        MathDifficulty::Medium => {
            let a = rand_range(&mut state, 6, 15);
            let b = rand_range(&mut state, 3, 12);
            let c = rand_range(&mut state, 10, 45);
            if splitmix64(&mut state) & 1 == 0 {
                MissionChallenge::Math {
                    prompt: format!("{a} * {b} + {c} = ?"),
                    expected_answer: a * b + c,
                }
            } else {
                MissionChallenge::Math {
                    prompt: format!("{a} * {b} - {c} = ?"),
                    expected_answer: a * b - c,
                }
            }
        }
        MathDifficulty::Hard => {
            let a = rand_range(&mut state, 12, 29);
            let b = rand_range(&mut state, 6, 19);
            let c = rand_range(&mut state, 11, 25);
            let d = rand_range(&mut state, 3, 9);
            if splitmix64(&mut state) & 1 == 0 {
                MissionChallenge::Math {
                    prompt: format!("({a} * {b}) + ({c} * {d}) = ?"),
                    expected_answer: (a * b) + (c * d),
                }
            } else {
                MissionChallenge::Math {
                    prompt: format!("({a} * {b}) - ({c} * {d}) = ?"),
                    expected_answer: (a * b) - (c * d),
                }
            }
        }
    }
}

fn normalize_phrase(input: &str) -> String {
    input
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Specification for a floating wall-clock alarm with crescendo, snooze, wake check,
/// and wake-up dismissal mission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmSpec {
    /// Unique alarm identifier.
    pub id: u64,
    /// Display label (e.g., `"Morning Prayer"`).
    pub label: String,
    /// Local floating fire time (`HH:MM`).
    pub time_of_day: TimeOfDay,
    /// Repeating weekdays (`WeekdaySet::EMPTY` for a one-shot alarm).
    pub repeat_weekdays: WeekdaySet,
    /// Optional single occurrence date `(year, month, day)` skipped once.
    pub skip_next_date: Option<(i32, u8, u8)>,
    /// Linear audio fade-in duration in seconds (`0` for immediate full volume).
    pub crescendo_secs: u16,
    /// Duration of each snooze interval in minutes.
    pub snooze_minutes: u16,
    /// Maximum number of snoozes permitted per occurrence (`0` disables snooze).
    pub max_snoozes: u8,
    /// Optional post-dismissal wake check delay in minutes.
    pub wake_check_minutes: Option<u16>,
    /// Dismissal mission required to silence this alarm.
    pub mission: DismissalMission,
    /// Whether this alarm is currently enabled.
    pub enabled: bool,
}

impl AlarmSpec {
    /// Enables this alarm.
    pub fn enable(&mut self) {
        self.enabled = true;
    }

    /// Disables this alarm.
    pub fn disable(&mut self) {
        self.enabled = false;
    }

    /// Computes the deterministic cross-device occurrence key for `(date, time_of_day)`.
    #[must_use]
    pub fn occurrence_key(date: (i32, u8, u8), time_of_day: TimeOfDay) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}",
            date.0, date.1, date.2, time_of_day.hour, time_of_day.minute
        )
    }

    /// Computes the next [`FloatingLocal`] fire timestamp strictly after `after`,
    /// honoring `enabled`, `repeat_weekdays`, and `skip_next_date`.
    #[must_use]
    pub fn next_fire_local(&self, after: FloatingLocal) -> Option<FloatingLocal> {
        if !self.enabled {
            return None;
        }
        let base_days = days_from_civil(after.year, after.month, after.day);
        for offset in 0..=14 {
            let day_num = base_days + offset;
            let (year, month, day) = civil_from_days(day_num);
            if !is_valid_date(year, month, day) {
                continue;
            }
            let candidate = FloatingLocal {
                year,
                month,
                day,
                hour: self.time_of_day.hour,
                minute: self.time_of_day.minute,
                second: 0,
            };
            if candidate <= after {
                continue;
            }
            if !self.repeat_weekdays.is_empty() {
                let wd = Weekday::from_index(weekday_index_from_days(day_num));
                if !self.repeat_weekdays.contains(wd) {
                    continue;
                }
            }
            if self.skip_next_date == Some((year, month, day)) {
                continue;
            }
            return Some(candidate);
        }
        None
    }

    /// Returns the next snooze fire instant if `snoozes_used < self.max_snoozes`.
    #[must_use]
    pub fn snooze_until(
        &self,
        triggered_at: AbsoluteInstant,
        snoozes_used: u8,
    ) -> Option<AbsoluteInstant> {
        if snoozes_used >= self.max_snoozes || self.snooze_minutes == 0 {
            return None;
        }
        Some(triggered_at.saturating_add(Duration::from_secs(u64::from(self.snooze_minutes) * 60)))
    }

    /// Returns the post-dismissal wake-check instant, if configured.
    #[must_use]
    pub fn wake_check_at(&self, dismissed_at: AbsoluteInstant) -> Option<AbsoluteInstant> {
        let mins = self.wake_check_minutes?;
        if mins == 0 {
            return None;
        }
        Some(dismissed_at.saturating_add(Duration::from_secs(u64::from(mins) * 60)))
    }

    /// Returns the crescendo volume multiplier in `0.0..=1.0` after `elapsed` ringing time.
    #[must_use]
    pub fn crescendo_volume_at(&self, elapsed: Duration) -> f32 {
        if self.crescendo_secs == 0 {
            return 1.0;
        }
        (elapsed.as_secs_f64() / f64::from(self.crescendo_secs)).clamp(0.0, 1.0) as f32
    }
}

/// Cross-device acknowledgement record proving an alarm occurrence was dismissed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OccurrenceAck {
    /// Identifier of the dismissed [`AlarmSpec`].
    pub alarm_id: u64,
    /// Deterministic occurrence key (e.g., `"2026-11-28T06:30"`).
    pub occurrence_key: String,
    /// UTC timestamp when the occurrence was dismissed.
    #[serde(with = "serde_util::instant")]
    pub dismissed_at: AbsoluteInstant,
    /// Originating device identifier.
    pub device_id: String,
}

/// Convergent replicated log of [`OccurrenceAck`] records across devices.
///
/// Merging two logs is commutative, associative, and idempotent: for any
/// `(alarm_id, occurrence_key)`, the earliest `dismissed_at` wins (with ties broken
/// lexicographically by `device_id`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OccurrenceAckLog {
    entries: BTreeMap<(u64, String), OccurrenceAck>,
}

impl OccurrenceAckLog {
    /// Creates an empty [`OccurrenceAckLog`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Returns the number of acknowledged alarm occurrences tracked.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether no acknowledgements have been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records `ack` using earliest-dismissal convergence semantics.
    ///
    /// Returns `true` if `ack` inserted a new entry or replaced an existing one.
    pub fn record(&mut self, ack: OccurrenceAck) -> bool {
        let key = (ack.alarm_id, ack.occurrence_key.clone());
        match self.entries.get(&key) {
            Some(existing)
                if (existing.dismissed_at, &existing.device_id)
                    <= (ack.dismissed_at, &ack.device_id) =>
            {
                false
            }
            _ => {
                self.entries.insert(key, ack);
                true
            }
        }
    }

    /// Merges every acknowledgement from `other` into `self` idempotently.
    pub fn merge(&mut self, other: &Self) {
        for ack in other.entries.values() {
            self.record(ack.clone());
        }
    }

    /// Returns whether `(alarm_id, occurrence_key)` has already been dismissed on any device.
    #[must_use]
    pub fn is_dismissed(&self, alarm_id: u64, occurrence_key: &str) -> bool {
        self.entries
            .contains_key(&(alarm_id, occurrence_key.to_owned()))
    }

    /// Returns the winning [`OccurrenceAck`] for `(alarm_id, occurrence_key)`, if any.
    #[must_use]
    pub fn get(&self, alarm_id: u64, occurrence_key: &str) -> Option<&OccurrenceAck> {
        self.entries.get(&(alarm_id, occurrence_key.to_owned()))
    }
}

/// Recommended bedtime or wake-up time aligned to 90-minute sleep cycles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SleepSuggestion {
    /// Suggested local wall-clock time.
    pub time: TimeOfDay,
    /// Number of complete 90-minute sleep cycles.
    pub cycles: u8,
    /// Total sleep duration excluding fall-asleep latency.
    pub sleep_duration: Duration,
    /// Day offset relative to the input time (`-1` previous day, `0` same day, `+1` next day).
    pub day_offset: i8,
}

/// Suggests wake-up times for 4, 5, and 6 complete 90-minute sleep cycles starting from
/// `bedtime` plus `fall_asleep_latency_minutes`.
#[must_use]
pub fn suggest_wake_times(
    bedtime: TimeOfDay,
    fall_asleep_latency_minutes: u16,
) -> Vec<SleepSuggestion> {
    suggest_wake_times_for_cycles(bedtime, fall_asleep_latency_minutes, &[4, 5, 6])
}

/// Suggests wake-up times for custom `cycle_counts` starting from `bedtime` plus
/// `fall_asleep_latency_minutes`.
#[must_use]
pub fn suggest_wake_times_for_cycles(
    bedtime: TimeOfDay,
    fall_asleep_latency_minutes: u16,
    cycle_counts: &[u8],
) -> Vec<SleepSuggestion> {
    let base = i32::from(bedtime.minutes_since_midnight()) + i32::from(fall_asleep_latency_minutes);
    cycle_counts
        .iter()
        .copied()
        .map(|cycles| {
            let sleep_mins = i32::from(cycles) * i32::from(SLEEP_CYCLE_MINUTES);
            let (time, day_offset) = TimeOfDay::from_signed_minutes(base + sleep_mins);
            SleepSuggestion {
                time,
                cycles,
                sleep_duration: Duration::from_secs(
                    u64::from(cycles) * u64::from(SLEEP_CYCLE_MINUTES) * 60,
                ),
                day_offset,
            }
        })
        .collect()
}

/// Suggests bedtimes for 6, 5, and 4 complete 90-minute sleep cycles before `wake_time`,
/// accounting for `fall_asleep_latency_minutes`.
#[must_use]
pub fn suggest_bedtimes(
    wake_time: TimeOfDay,
    fall_asleep_latency_minutes: u16,
) -> Vec<SleepSuggestion> {
    suggest_bedtimes_for_cycles(wake_time, fall_asleep_latency_minutes, &[6, 5, 4])
}

/// Suggests bedtimes for custom `cycle_counts` working backward from `wake_time` minus
/// `fall_asleep_latency_minutes`.
#[must_use]
pub fn suggest_bedtimes_for_cycles(
    wake_time: TimeOfDay,
    fall_asleep_latency_minutes: u16,
    cycle_counts: &[u8],
) -> Vec<SleepSuggestion> {
    let base =
        i32::from(wake_time.minutes_since_midnight()) - i32::from(fall_asleep_latency_minutes);
    cycle_counts
        .iter()
        .copied()
        .map(|cycles| {
            let sleep_mins = i32::from(cycles) * i32::from(SLEEP_CYCLE_MINUTES);
            let (time, day_offset) = TimeOfDay::from_signed_minutes(base - sleep_mins);
            SleepSuggestion {
                time,
                cycles,
                sleep_duration: Duration::from_secs(
                    u64::from(cycles) * u64::from(SLEEP_CYCLE_MINUTES) * 60,
                ),
                day_offset,
            }
        })
        .collect()
}

/// Quick-reschedule actions for a Due-style [`NagSchedule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NagReschedule {
    /// Snooze nag cascade forward by 10 minutes.
    PlusTenMinutes,
    /// Snooze nag cascade forward by 1 hour.
    PlusOneHour,
    /// Defer nag cascade to tomorrow at `09:00` local time.
    TomorrowNineAm,
    /// Defer nag cascade to an explicit physical instant.
    Custom(#[serde(with = "serde_util::instant")] AbsoluteInstant),
}

/// Due-style persistent repeating reminder schedule.
///
/// Fires at `first_due_at` and repeats every `nag_interval` up to `max_nags` total
/// triggers until acknowledged or rescheduled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NagSchedule {
    #[serde(with = "serde_util::instant")]
    first_due_at: AbsoluteInstant,
    nag_interval: Duration,
    max_nags: u16,
    #[serde(with = "serde_util::opt_instant")]
    acknowledged_at: Option<AbsoluteInstant>,
}

impl NagSchedule {
    /// Creates an active [`NagSchedule`].
    ///
    /// `max_nags` caps the total number of trigger instants produced (including
    /// `first_due_at`).
    ///
    /// # Errors
    /// Returns [`AlarmError::ZeroNagInterval`] or [`AlarmError::ZeroMaxNags`] on invalid inputs.
    pub const fn try_new(
        first_due_at: AbsoluteInstant,
        nag_interval: Duration,
        max_nags: u16,
    ) -> Result<Self, AlarmError> {
        if nag_interval.is_zero() {
            return Err(AlarmError::ZeroNagInterval);
        }
        if max_nags == 0 {
            return Err(AlarmError::ZeroMaxNags);
        }
        Ok(Self {
            first_due_at,
            nag_interval,
            max_nags,
            acknowledged_at: None,
        })
    }

    /// Returns the first scheduled trigger instant.
    #[must_use]
    pub const fn first_due_at(&self) -> AbsoluteInstant {
        self.first_due_at
    }

    /// Returns the repeating interval between consecutive nags.
    #[must_use]
    pub const fn nag_interval(&self) -> Duration {
        self.nag_interval
    }

    /// Returns the maximum number of triggers before the cascade stops automatically.
    #[must_use]
    pub const fn max_nags(&self) -> u16 {
        self.max_nags
    }

    /// Returns whether this nag cascade has been acknowledged.
    #[must_use]
    pub const fn is_acknowledged(&self) -> bool {
        self.acknowledged_at.is_some()
    }

    /// Returns the UTC instant when this schedule was acknowledged, if any.
    #[must_use]
    pub const fn acknowledged_at(&self) -> Option<AbsoluteInstant> {
        self.acknowledged_at
    }

    /// Marks the reminder acknowledged at `at`, silencing all further nags.
    pub fn acknowledge(&mut self, at: AbsoluteInstant) {
        self.acknowledged_at = Some(at);
    }

    /// Returns all scheduled trigger instants (`first_due_at + k * nag_interval` for
    /// `k in 0..max_nags`), or an empty vector once acknowledged.
    #[must_use]
    pub fn trigger_instants(&self) -> Vec<AbsoluteInstant> {
        if self.is_acknowledged() {
            return Vec::new();
        }
        let mut triggers = Vec::with_capacity(usize::from(self.max_nags));
        for step in 0..u32::from(self.max_nags) {
            let offset = self.nag_interval.saturating_mul(step);
            triggers.push(self.first_due_at.saturating_add(offset));
        }
        triggers
    }

    /// Returns the earliest remaining trigger instant at or after `now`, or `None` if
    /// acknowledged or all `max_nags` triggers have already passed.
    #[must_use]
    pub fn next_trigger_at(&self, now: AbsoluteInstant) -> Option<AbsoluteInstant> {
        self.trigger_instants()
            .into_iter()
            .find(|&instant| instant >= now)
    }

    /// Returns how many trigger instants have fired at or before `now` (`0` if acknowledged).
    #[must_use]
    pub fn fired_count_at(&self, now: AbsoluteInstant) -> u16 {
        self.trigger_instants()
            .into_iter()
            .filter(|&instant| instant <= now)
            .count() as u16
    }

    /// Reschedules this nag cascade relative to `from` using a local `utc_offset_minutes`
    /// (used for [`NagReschedule::TomorrowNineAm`]) and reactivates it.
    pub fn reschedule(
        &mut self,
        from: AbsoluteInstant,
        option: NagReschedule,
        utc_offset_minutes: i32,
    ) {
        let next_due = match option {
            NagReschedule::PlusTenMinutes => from.saturating_add(Duration::from_secs(10 * 60)),
            NagReschedule::PlusOneHour => from.saturating_add(Duration::from_secs(60 * 60)),
            NagReschedule::TomorrowNineAm => {
                let (year, month, day) = utc_date_from_instant(from, utc_offset_minutes);
                let tomorrow_days = days_from_civil(year, month, day) + 1;
                let (ty, tm, td) = civil_from_days(tomorrow_days);
                let local = FloatingLocal {
                    year: ty,
                    month: tm,
                    day: td,
                    hour: 9,
                    minute: 0,
                    second: 0,
                };
                instant_from_local_with_offset(local, utc_offset_minutes)
            }
            NagReschedule::Custom(instant) => instant,
        };
        self.first_due_at = next_due;
        self.acknowledged_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alarm_next_fire_respects_weekdays_skip_next_snooze_crescendo_and_wake_check() {
        let alarm = AlarmSpec {
            id: 1,
            label: "Morning Bell".into(),
            time_of_day: TimeOfDay::try_new(6, 30).unwrap(),
            repeat_weekdays: WeekdaySet::WEEKDAYS,
            // 2026-11-30 is Monday; skip it once!
            skip_next_date: Some((2026, 11, 30)),
            crescendo_secs: 60,
            snooze_minutes: 9,
            max_snoozes: 2,
            wake_check_minutes: Some(5),
            mission: DismissalMission::Math {
                difficulty: MathDifficulty::Easy,
            },
            enabled: true,
        };

        // Saturday 2026-11-28 08:00 -> Monday 11-30 is skipped -> Tuesday 2026-12-01 06:30.
        let sat = FloatingLocal::try_new(2026, 11, 28, 8, 0, 0).unwrap();
        let next = alarm.next_fire_local(sat).unwrap();
        assert_eq!(next, FloatingLocal::try_new(2026, 12, 1, 6, 30, 0).unwrap());

        assert_eq!(
            AlarmSpec::occurrence_key((2026, 12, 1), alarm.time_of_day),
            "2026-12-01T06:30"
        );

        let t0 = AbsoluteInstant::from_utc_ms(1_700_000_000_000);
        assert!((alarm.crescendo_volume_at(Duration::from_secs(30)) - 0.5).abs() < 1e-6);
        assert!((alarm.crescendo_volume_at(Duration::from_secs(90)) - 1.0).abs() < 1e-6);

        assert_eq!(
            alarm.snooze_until(t0, 0),
            Some(t0.saturating_add(Duration::from_secs(9 * 60)))
        );
        assert_eq!(alarm.snooze_until(t0, 2), None);
        assert_eq!(
            alarm.wake_check_at(t0),
            Some(t0.saturating_add(Duration::from_secs(5 * 60)))
        );
    }

    #[test]
    fn occurrence_ack_log_converges_across_devices() {
        let mut phone = OccurrenceAckLog::new();
        let mut desktop = OccurrenceAckLog::new();

        let ack_phone = OccurrenceAck {
            alarm_id: 7,
            occurrence_key: "2026-11-28T07:00".into(),
            dismissed_at: AbsoluteInstant::from_utc_ms(1_700_000_010_000),
            device_id: "phone-a".into(),
        };
        let ack_desktop = OccurrenceAck {
            alarm_id: 7,
            occurrence_key: "2026-11-28T07:00".into(),
            dismissed_at: AbsoluteInstant::from_utc_ms(1_700_000_005_000),
            device_id: "desktop-b".into(),
        };

        assert!(phone.record(ack_phone.clone()));
        assert!(desktop.record(ack_desktop.clone()));

        phone.merge(&desktop);
        desktop.merge(&phone);

        // Both devices converge to the earliest dismissal (desktop-b).
        assert_eq!(phone, desktop);
        assert!(phone.is_dismissed(7, "2026-11-28T07:00"));
        assert_eq!(
            phone.get(7, "2026-11-28T07:00").unwrap().device_id,
            "desktop-b"
        );
    }

    #[test]
    fn all_six_dismissal_missions_generate_and_verify_deterministically() {
        // 1. Standard
        let c_std = DismissalMission::Standard.generate_challenge(1).unwrap();
        assert!(c_std.verify(&MissionResponse::Standard).is_dismissed());
        assert!(
            !c_std
                .verify(&MissionResponse::Math { answer: 0 })
                .is_dismissed()
        );

        // 2. Math (Easy / Medium / Hard)
        for difficulty in [
            MathDifficulty::Easy,
            MathDifficulty::Medium,
            MathDifficulty::Hard,
        ] {
            let mission = DismissalMission::Math { difficulty };
            let c1 = mission.generate_challenge(42).unwrap();
            let c2 = mission.generate_challenge(42).unwrap();
            assert_eq!(c1, c2, "math generation must be deterministic");
            let MissionChallenge::Math {
                expected_answer, ..
            } = &c1
            else {
                panic!("expected math challenge");
            };
            assert!(
                c1.verify(&MissionResponse::Math {
                    answer: *expected_answer
                })
                .is_dismissed()
            );
            assert!(
                !c1.verify(&MissionResponse::Math {
                    answer: expected_answer + 1
                })
                .is_dismissed()
            );
        }

        // 3. MemoryGrid
        let grid_mission = DismissalMission::MemoryGrid {
            grid_size: 4,
            lit_cells: 5,
        };
        let c_grid = grid_mission.generate_challenge(99).unwrap();
        let MissionChallenge::MemoryGrid { lit_indices, .. } = &c_grid else {
            panic!("expected memory grid challenge");
        };
        assert_eq!(lit_indices.len(), 5);
        // Any tap order containing exact lit indices passes.
        let reversed: Vec<u8> = lit_indices.iter().copied().rev().collect();
        assert!(
            c_grid
                .verify(&MissionResponse::MemoryGrid {
                    selected_indices: reversed
                })
                .is_dismissed()
        );
        // Duplicate or missing cells fail.
        assert!(
            !c_grid
                .verify(&MissionResponse::MemoryGrid {
                    selected_indices: vec![lit_indices[0]]
                })
                .is_dismissed()
        );

        // 4. TypingAffirmation
        let typing = DismissalMission::TypingAffirmation {
            phrase: "I begin today with calm clarity".into(),
        };
        let c_type = typing.generate_challenge(1).unwrap();
        assert!(
            c_type
                .verify(&MissionResponse::TypingAffirmation {
                    typed: "  i BEGIN today   with calm clarity ".into()
                })
                .is_dismissed()
        );
        assert!(
            !c_type
                .verify(&MissionResponse::TypingAffirmation {
                    typed: "five more minutes".into()
                })
                .is_dismissed()
        );

        // 5. ShakePhone
        let shake = DismissalMission::ShakePhone { target_shakes: 20 };
        let c_shake = shake.generate_challenge(1).unwrap();
        assert!(
            !c_shake
                .verify(&MissionResponse::ShakePhone {
                    observed_shakes: 19
                })
                .is_dismissed()
        );
        assert!(
            c_shake
                .verify(&MissionResponse::ShakePhone {
                    observed_shakes: 20
                })
                .is_dismissed()
        );

        // 6. QrBarcode
        let qr = DismissalMission::QrBarcode {
            expected_token: "KITCHEN-COFFEE-QR-01".into(),
        };
        let c_qr = qr.generate_challenge(1).unwrap();
        assert!(
            c_qr.verify(&MissionResponse::QrBarcode {
                scanned_token: " KITCHEN-COFFEE-QR-01 ".into()
            })
            .is_dismissed()
        );
        assert!(
            !c_qr
                .verify(&MissionResponse::QrBarcode {
                    scanned_token: "kitchen-coffee-qr-01".into()
                })
                .is_dismissed()
        );
    }

    #[test]
    fn sleep_cycle_advisor_calculates_wake_times_and_bedtimes() {
        // Bedtime 22:30 + 14m latency = 22:44 asleep.
        // 4 cycles (+6h00m) -> 04:44 (+1 day)
        // 5 cycles (+7h30m) -> 06:14 (+1 day)
        // 6 cycles (+9h00m) -> 07:44 (+1 day)
        let bedtime = TimeOfDay::try_new(22, 30).unwrap();
        let wakes = suggest_wake_times(bedtime, DEFAULT_FALL_ASLEEP_LATENCY_MINUTES);
        assert_eq!(wakes.len(), 3);
        assert_eq!(wakes[0].time, TimeOfDay::try_new(4, 44).unwrap());
        assert_eq!(wakes[0].day_offset, 1);
        assert_eq!(wakes[1].time, TimeOfDay::try_new(6, 14).unwrap());
        assert_eq!(wakes[2].time, TimeOfDay::try_new(7, 44).unwrap());
        assert_eq!(wakes[2].sleep_duration, Duration::from_secs(9 * 3600));

        // Wake time 07:00 - 14m latency = 06:46.
        // 6 cycles (-9h00m) -> 21:46 (-1 day)
        // 5 cycles (-7h30m) -> 23:16 (-1 day)
        // 4 cycles (-6h00m) -> 00:46 (0 day)
        let wake = TimeOfDay::try_new(7, 0).unwrap();
        let beds = suggest_bedtimes(wake, DEFAULT_FALL_ASLEEP_LATENCY_MINUTES);
        assert_eq!(beds.len(), 3);
        assert_eq!(beds[0].time, TimeOfDay::try_new(21, 46).unwrap());
        assert_eq!(beds[0].day_offset, -1);
        assert_eq!(beds[1].time, TimeOfDay::try_new(23, 16).unwrap());
        assert_eq!(beds[1].day_offset, -1);
        assert_eq!(beds[2].time, TimeOfDay::try_new(0, 46).unwrap());
        assert_eq!(beds[2].day_offset, 0);
    }

    #[test]
    fn nag_cascade_computes_triggers_reschedules_and_acknowledges() {
        // 2026-11-28 20:00:00 UTC
        let base_days = days_from_civil(2026, 11, 28);
        let t0 = AbsoluteInstant::from_utc_ms(base_days * 86_400_000 + 20 * 3_600_000);
        let mut nag = NagSchedule::try_new(t0, Duration::from_secs(5 * 60), 4).unwrap();

        let triggers = nag.trigger_instants();
        assert_eq!(triggers.len(), 4);
        assert_eq!(triggers[0], t0);
        assert_eq!(triggers[3], t0.saturating_add(Duration::from_secs(15 * 60)));

        let t_mid = t0.saturating_add(Duration::from_secs(6 * 60));
        assert_eq!(nag.fired_count_at(t_mid), 2);
        assert_eq!(
            nag.next_trigger_at(t_mid),
            Some(t0.saturating_add(Duration::from_secs(10 * 60)))
        );

        // Reschedule +10m and +1h.
        nag.reschedule(t_mid, NagReschedule::PlusTenMinutes, 0);
        assert_eq!(
            nag.first_due_at(),
            t_mid.saturating_add(Duration::from_secs(10 * 60))
        );

        nag.reschedule(t_mid, NagReschedule::PlusOneHour, 0);
        assert_eq!(
            nag.first_due_at(),
            t_mid.saturating_add(Duration::from_secs(60 * 60))
        );

        // Reschedule Tomorrow 9am in UTC-5 (-300 min): 2026-11-28 15:00 local -> 2026-11-29 09:00 local = 14:00 UTC.
        nag.reschedule(t0, NagReschedule::TomorrowNineAm, -300);
        let expected_local = FloatingLocal::try_new(2026, 11, 29, 9, 0, 0).unwrap();
        assert_eq!(
            nag.first_due_at(),
            instant_from_local_with_offset(expected_local, -300)
        );

        // Acknowledge silences remaining triggers.
        nag.acknowledge(t0);
        assert!(nag.is_acknowledged());
        assert!(nag.trigger_instants().is_empty());
        assert_eq!(nag.next_trigger_at(t0), None);
    }
}
