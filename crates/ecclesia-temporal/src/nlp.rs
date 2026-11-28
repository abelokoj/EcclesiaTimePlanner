//! Pure-Rust natural language task parser with live byte-span highlight tokens.
//!
//! Extracts due dates, time ranges, recurrence rules, priorities, projects,
//! contexts, duration estimates, and reminders in a single zero-allocation-light
//! pass, returning exact UTF-8 byte spans so the UI can highlight parsed tokens
//! and let users click any token to escape it back into literal title text.

use serde::{Deserialize, Serialize};

use crate::civil::{CivilDate, CivilTime, Weekday};
use crate::rrule::{
    Frequency, MonthlyRule, QuotaPeriod, RRuleSpec, RecurrenceRule, RecurrenceUnit, WeekdayRule,
};
use crate::solar::SolarEvent;

/// Priority tier parsed from `!p1`..`!p4` or `p1`..`p4`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TaskPriority {
    /// Highest urgency (`!p1` / `p1`).
    P1,
    /// High priority (`!p2` / `p2`).
    P2,
    /// Medium priority (`!p3` / `p3`).
    P3,
    /// Low / default priority (`!p4` / `p4`).
    P4,
}

/// Start wall time with an optional end wall time (`9am..11am` or `14:30`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeRange {
    /// Start wall-clock time.
    pub start: CivilTime,
    /// Optional end wall-clock time for bounded blocks.
    pub end: Option<CivilTime>,
}

/// Reminder directive extracted from natural language input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReminderSpec {
    /// Fire a reminder `minutes` before the scheduled start (`remind 1d before`, `remind 30m before`).
    Before {
        /// Lead time in minutes.
        minutes: u32,
    },
    /// Repeat nagging alerts every `interval_minutes` until acknowledged (`nag 5m`).
    Nag {
        /// Repeat cadence in minutes.
        interval_minutes: u32,
    },
}

/// Semantic category of a highlighted NLP token in the user's input string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TokenKind {
    /// Extracted due date expression (e.g., `tomorrow`, `2026-12-01`, `next fri`).
    DueDate,
    /// Extracted wall time or time block (e.g., `9am..11am`, `at 4pm`, `14:30`).
    TimeRange,
    /// Extracted recurrence rule (e.g., `every 2 weeks`, `every! 10 days`).
    Recurrence,
    /// Extracted priority tag (e.g., `!p1`, `p2`).
    Priority,
    /// Extracted `#project` tag.
    Project,
    /// Extracted `@context` tag.
    Context,
    /// Extracted duration estimate (e.g., `~30m`, `~1h 30m`).
    Estimate,
    /// Extracted reminder or nag rule (e.g., `remind 1d before`, `nag 5m`).
    Reminder,
}

/// Half-open UTF-8 byte range `[start, end)` inside the original input string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ByteSpan {
    /// Inclusive start byte offset.
    pub start: usize,
    /// Exclusive end byte offset.
    pub end: usize,
}

impl ByteSpan {
    /// Creates a new [`ByteSpan`].
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Returns whether two half-open byte spans overlap.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// A parsed token with its exact UTF-8 byte span in the original input.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HighlightToken {
    /// Semantic token category for UI chip coloring.
    pub kind: TokenKind,
    /// Inclusive start byte offset in the original input.
    pub start: usize,
    /// Exclusive end byte offset in the original input.
    pub end: usize,
    /// Exact original substring `&input[start..end]`.
    pub raw: String,
}

/// Structured result of parsing a natural language task entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedTaskInput {
    /// Task title with recognized tokens stripped and whitespace normalized.
    pub clean_title: String,
    /// Extracted due date, if any.
    pub due_date: Option<CivilDate>,
    /// Extracted time or time range, if any.
    pub time_range: Option<TimeRange>,
    /// Extracted recurrence rule, if any.
    pub recurrence: Option<RecurrenceRule>,
    /// Extracted task priority, if any.
    pub priority: Option<TaskPriority>,
    /// Extracted `#project` identifier (without `#`), if any.
    pub project: Option<String>,
    /// Extracted `@context` identifiers (without `@`), in input order.
    pub contexts: Vec<String>,
    /// Extracted duration estimate in minutes (`~30m`, `~1h 30m`), if any.
    pub estimate_minutes: Option<u32>,
    /// Extracted reminder and nag specifications, in input order.
    pub reminders: Vec<ReminderSpec>,
    /// Non-overlapping highlight tokens sorted by byte offset.
    pub tokens: Vec<HighlightToken>,
}

/// A whitespace-delimited word with its exact byte range in the original input.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    raw: &'a str,
    lower: &'a str,
    start: usize,
    end: usize,
}

/// Parses a natural language task string relative to `reference_date`.
///
/// Never panics on arbitrary UTF-8 input. Every returned [`HighlightToken`] has valid
/// UTF-8 char boundaries (`&input[tok.start..tok.end] == tok.raw`) and tokens are sorted
/// and non-overlapping.
#[must_use]
pub fn parse_task_input(input: &str, reference_date: CivilDate) -> ParsedTaskInput {
    parse_task_input_with_escaped(input, reference_date, &[])
}

/// Parses a natural language task string while treating `escaped_spans` as literal title text.
///
/// The UI passes byte spans of tokens the user clicked to escape so those substrings
/// remain untouched in `clean_title` and are not re-interpreted as metadata.
#[must_use]
pub fn parse_task_input_with_escaped(
    input: &str,
    reference_date: CivilDate,
    escaped_spans: &[ByteSpan],
) -> ParsedTaskInput {
    // `to_ascii_lowercase` preserves 1-to-1 UTF-8 byte indices for every character.
    let ascii_lower = input.to_ascii_lowercase();
    debug_assert_eq!(input.len(), ascii_lower.len());

    let protected = collect_protected_spans(input, escaped_spans);
    let words = tokenize_words(input, &ascii_lower);
    let mut claimed = vec![false; words.len()];

    let mut result = ParsedTaskInput {
        clean_title: String::new(),
        due_date: None,
        time_range: None,
        recurrence: None,
        priority: None,
        project: None,
        contexts: Vec::new(),
        estimate_minutes: None,
        reminders: Vec::new(),
        tokens: Vec::new(),
    };

    let is_word_available = |idx: usize, claimed: &[bool]| -> bool {
        if idx >= words.len() || claimed[idx] {
            return false;
        }
        let span = ByteSpan::new(words[idx].start, words[idx].end);
        !protected.iter().any(|p| p.overlaps(span))
    };

    // Pass 1: Reminders (`remind <dur> before`, `nag <dur>`).
    let mut i = 0;
    while i < words.len() {
        if !is_word_available(i, &claimed) {
            i += 1;
            continue;
        }
        if let Some((spec, end_idx)) = try_parse_reminder(&words, i, &claimed, &protected) {
            mark_token(
                input,
                &words,
                i,
                end_idx,
                TokenKind::Reminder,
                &mut claimed,
                &mut result.tokens,
            );
            result.reminders.push(spec);
            i = end_idx + 1;
            continue;
        }
        i += 1;
    }

    // Pass 2: Recurrence rules.
    // Prefer explicit recurrence phrases (`every ...`, `every! ...`, `N times per ...`) over
    // single-word adjectives (`daily`, `weekly`, `monthly`) so titles like
    // "Weekly review every fri" keep "Weekly review" as the title.
    let mut i = 0;
    while i < words.len() && result.recurrence.is_none() {
        if !is_word_available(i, &claimed) {
            i += 1;
            continue;
        }
        if let Some((rule, end_idx)) =
            try_parse_explicit_recurrence(&words, i, &claimed, &protected)
        {
            mark_token(
                input,
                &words,
                i,
                end_idx,
                TokenKind::Recurrence,
                &mut claimed,
                &mut result.tokens,
            );
            result.recurrence = Some(rule);
            break;
        }
        i += 1;
    }
    if result.recurrence.is_none() {
        for idx in 0..words.len() {
            if !is_word_available(idx, &claimed) {
                continue;
            }
            if let Some(rule) = try_parse_single_word_recurrence(strip_edge_punct(words[idx].lower))
            {
                mark_token(
                    input,
                    &words,
                    idx,
                    idx,
                    TokenKind::Recurrence,
                    &mut claimed,
                    &mut result.tokens,
                );
                result.recurrence = Some(rule);
                break;
            }
        }
    }

    // Pass 3: Estimates (`~30m`, `~1h 30m`, `~2h`).
    let mut i = 0;
    while i < words.len() && result.estimate_minutes.is_none() {
        if !is_word_available(i, &claimed) {
            i += 1;
            continue;
        }
        if let Some((mins, end_idx)) = try_parse_estimate(&words, i, &claimed, &protected) {
            mark_token(
                input,
                &words,
                i,
                end_idx,
                TokenKind::Estimate,
                &mut claimed,
                &mut result.tokens,
            );
            result.estimate_minutes = Some(mins);
            break;
        }
        i += 1;
    }

    // Pass 4: Priority (`!p1`..`!p4`, `p1`..`p4`), Project (`#work`), Context (`@home`).
    for idx in 0..words.len() {
        if !is_word_available(idx, &claimed) {
            continue;
        }
        let w = words[idx];
        let trimmed_lower = strip_edge_punct(w.lower);
        if result.priority.is_none()
            && let Some(prio) = parse_priority_word(trimmed_lower)
        {
            mark_token(
                input,
                &words,
                idx,
                idx,
                TokenKind::Priority,
                &mut claimed,
                &mut result.tokens,
            );
            result.priority = Some(prio);
            continue;
        }
        if result.project.is_none()
            && let Some(proj) = parse_prefixed_tag(w.raw, '#')
        {
            mark_token(
                input,
                &words,
                idx,
                idx,
                TokenKind::Project,
                &mut claimed,
                &mut result.tokens,
            );
            result.project = Some(proj);
            continue;
        }
        if let Some(ctx) = parse_prefixed_tag(w.raw, '@') {
            mark_token(
                input,
                &words,
                idx,
                idx,
                TokenKind::Context,
                &mut claimed,
                &mut result.tokens,
            );
            result.contexts.push(ctx);
        }
    }

    // Pass 5: Time ranges & single times (`9am..11am`, `from 9am to 11am`, `at 4pm`, `14:30`).
    let mut i = 0;
    while i < words.len() && result.time_range.is_none() {
        if !is_word_available(i, &claimed) {
            i += 1;
            continue;
        }
        if let Some((range, end_idx)) = try_parse_time_range(&words, i, &claimed, &protected) {
            mark_token(
                input,
                &words,
                i,
                end_idx,
                TokenKind::TimeRange,
                &mut claimed,
                &mut result.tokens,
            );
            result.time_range = Some(range);
            break;
        }
        i += 1;
    }

    // Pass 6: Due dates (`today`, `tomorrow`, `next fri`, `in 3 days`, `2026-12-01`, `mar 15`).
    let mut i = 0;
    while i < words.len() && result.due_date.is_none() {
        if !is_word_available(i, &claimed) {
            i += 1;
            continue;
        }
        if let Some((date, end_idx)) =
            try_parse_due_date(&words, i, reference_date, &claimed, &protected)
        {
            mark_token(
                input,
                &words,
                i,
                end_idx,
                TokenKind::DueDate,
                &mut claimed,
                &mut result.tokens,
            );
            result.due_date = Some(date);
            break;
        }
        i += 1;
    }

    result.tokens.sort_by_key(|t| (t.start, t.end));
    result.clean_title = build_clean_title(input, &result.tokens);
    result
}

fn collect_protected_spans(input: &str, escaped_spans: &[ByteSpan]) -> Vec<ByteSpan> {
    let mut spans: Vec<ByteSpan> = escaped_spans
        .iter()
        .copied()
        .filter(|s| s.start < s.end && s.end <= input.len())
        .collect();

    // Protect double-quoted literal spans (`"every day"`).
    let bytes = input.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'"' {
            let start = idx;
            idx += 1;
            while idx < bytes.len() && bytes[idx] != b'"' {
                idx += 1;
            }
            if idx < bytes.len() {
                spans.push(ByteSpan::new(start, idx + 1));
                idx += 1;
            }
        } else {
            idx += 1;
        }
    }
    spans
}

fn tokenize_words<'a>(input: &'a str, ascii_lower: &'a str) -> Vec<Word<'a>> {
    let mut words = Vec::new();
    let mut in_word = false;
    let mut word_start = 0;

    for (idx, ch) in input.char_indices() {
        if ch.is_whitespace() {
            if in_word {
                words.push(Word {
                    raw: &input[word_start..idx],
                    lower: &ascii_lower[word_start..idx],
                    start: word_start,
                    end: idx,
                });
                in_word = false;
            }
        } else if !in_word {
            word_start = idx;
            in_word = true;
        }
    }
    if in_word {
        words.push(Word {
            raw: &input[word_start..],
            lower: &ascii_lower[word_start..],
            start: word_start,
            end: input.len(),
        });
    }
    words
}

fn span_available(
    words: &[Word<'_>],
    start_idx: usize,
    end_idx: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> bool {
    if end_idx >= words.len() {
        return false;
    }
    for idx in start_idx..=end_idx {
        if claimed[idx] {
            return false;
        }
        let span = ByteSpan::new(words[idx].start, words[idx].end);
        if protected.iter().any(|p| p.overlaps(span)) {
            return false;
        }
    }
    true
}

fn mark_token(
    input: &str,
    words: &[Word<'_>],
    start_idx: usize,
    end_idx: usize,
    kind: TokenKind,
    claimed: &mut [bool],
    tokens: &mut Vec<HighlightToken>,
) {
    for item in claimed.iter_mut().take(end_idx + 1).skip(start_idx) {
        *item = true;
    }
    let start = words[start_idx].start;
    let end = words[end_idx].end;
    tokens.push(HighlightToken {
        kind,
        start,
        end,
        raw: input[start..end].to_owned(),
    });
}

fn build_clean_title(input: &str, sorted_tokens: &[HighlightToken]) -> String {
    let mut stripped = String::with_capacity(input.len());
    let mut cursor = 0;
    for tok in sorted_tokens {
        if tok.start > cursor {
            stripped.push_str(&input[cursor..tok.start]);
            stripped.push(' ');
        }
        cursor = tok.end.max(cursor);
    }
    if cursor < input.len() {
        stripped.push_str(&input[cursor..]);
    }
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_edge_punct(s: &str) -> &str {
    s.trim_end_matches(['.', ',', ';', ':', ')'])
        .trim_start_matches('(')
}

fn parse_priority_word(w: &str) -> Option<TaskPriority> {
    match w {
        "!p1" | "p1" => Some(TaskPriority::P1),
        "!p2" | "p2" => Some(TaskPriority::P2),
        "!p3" | "p3" => Some(TaskPriority::P3),
        "!p4" | "p4" => Some(TaskPriority::P4),
        _ => None,
    }
}

fn parse_prefixed_tag(raw: &str, prefix: char) -> Option<String> {
    let rest = raw.strip_prefix(prefix)?;
    let trimmed = rest.trim_end_matches(['.', ',', ';', ':', ')', '!', '?']);
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.chars().next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/'))
    {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn try_parse_reminder(
    words: &[Word<'_>],
    start: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(ReminderSpec, usize)> {
    let w0 = strip_edge_punct(words[start].lower);
    if w0 == "nag" {
        let (mins, dur_end) = parse_duration_words(words, start + 1, claimed, protected)?;
        if mins > 0 {
            return Some((
                ReminderSpec::Nag {
                    interval_minutes: mins,
                },
                dur_end,
            ));
        }
    }
    if w0 == "remind" || w0 == "reminder" {
        let (mins, dur_end) = parse_duration_words(words, start + 1, claimed, protected)?;
        if mins == 0 {
            return None;
        }
        let end = if span_available(words, dur_end + 1, dur_end + 1, claimed, protected)
            && strip_edge_punct(words[dur_end + 1].lower) == "before"
        {
            dur_end + 1
        } else {
            dur_end
        };
        return Some((ReminderSpec::Before { minutes: mins }, end));
    }
    None
}

fn try_parse_estimate(
    words: &[Word<'_>],
    start: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(u32, usize)> {
    let first = words[start].lower;
    let rest = first.strip_prefix('~')?;
    let mut total = parse_compact_duration_minutes(strip_edge_punct(rest))?;
    let mut end = start;
    // Allow compound `~1h 30m` across two words.
    if span_available(words, start + 1, start + 1, claimed, protected)
        && let Some(extra) =
            parse_compact_duration_minutes(strip_edge_punct(words[start + 1].lower))
    {
        total = total.saturating_add(extra);
        end = start + 1;
    }
    (total > 0).then_some((total, end))
}

fn parse_duration_words(
    words: &[Word<'_>],
    start: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(u32, usize)> {
    if !span_available(words, start, start, claimed, protected) {
        return None;
    }
    let w0 = strip_edge_punct(words[start].lower);
    if let Some(mut mins) = parse_compact_duration_minutes(w0) {
        let mut end = start;
        if span_available(words, start + 1, start + 1, claimed, protected)
            && let Some(extra) =
                parse_compact_duration_minutes(strip_edge_punct(words[start + 1].lower))
        {
            mins = mins.saturating_add(extra);
            end = start + 1;
        }
        return Some((mins, end));
    }
    // Two-word form: `30 minutes`, `2 hours`, `1 day`.
    if span_available(words, start, start + 1, claimed, protected)
        && let Ok(n) = w0.parse::<u32>()
    {
        let unit = strip_edge_punct(words[start + 1].lower);
        let mult = match unit {
            "m" | "min" | "mins" | "minute" | "minutes" => 1,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60,
            "d" | "day" | "days" => 1_440,
            "w" | "wk" | "wks" | "week" | "weeks" => 10_080,
            _ => return None,
        };
        return Some((n.saturating_mul(mult), start + 1));
    }
    None
}

/// Parses compact durations like `30m`, `1h`, `1h30m`, `1.5h`, `2d`, `1w`, `45min`.
pub(crate) fn parse_compact_duration_minutes(token: &str) -> Option<u32> {
    if token.is_empty() {
        return None;
    }
    // Handle decimal hours like `1.5h`.
    if let Some(num_str) = token.strip_suffix('h')
        && num_str.contains('.')
        && let Ok(hours) = num_str.parse::<f64>()
        && hours.is_finite()
        && hours > 0.0
    {
        return Some((hours * 60.0).round() as u32);
    }

    // Handle chained segments like `1h30m` or single segments like `30m`, `45min`, `1d`, `2w`.
    let bytes = token.as_bytes();
    let mut idx = 0;
    let mut total: u32 = 0;
    let mut matched_any = false;

    while idx < bytes.len() {
        let num_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            idx += 1;
        }
        if idx == num_start || idx == bytes.len() {
            return None;
        }
        let val = token[num_start..idx].parse::<u32>().ok()?;
        let unit_start = idx;
        while idx < bytes.len() && bytes[idx].is_ascii_alphabetic() {
            idx += 1;
        }
        let unit = &token[unit_start..idx];
        let mult = match unit {
            "m" | "min" | "mins" => 1,
            "h" | "hr" | "hrs" => 60,
            "d" | "day" | "days" => 1_440,
            "w" | "wk" | "wks" => 10_080,
            _ => return None,
        };
        total = total.saturating_add(val.saturating_mul(mult));
        matched_any = true;
    }
    matched_any.then_some(total)
}

fn try_parse_single_word_recurrence(w0: &str) -> Option<RecurrenceRule> {
    match w0 {
        "daily" => Some(RecurrenceRule::RRule(RRuleSpec::new(Frequency::Daily))),
        "weekly" => Some(RecurrenceRule::RRule(RRuleSpec::new(Frequency::Weekly))),
        "biweekly" | "fortnightly" => {
            let mut spec = RRuleSpec::new(Frequency::Weekly);
            spec.interval = 2;
            Some(RecurrenceRule::RRule(spec))
        }
        "monthly" => Some(RecurrenceRule::RRule(RRuleSpec::new(Frequency::Monthly))),
        "yearly" | "annually" => Some(RecurrenceRule::RRule(RRuleSpec::new(Frequency::Yearly))),
        "weekdays" => {
            let mut spec = RRuleSpec::new(Frequency::Weekly);
            spec.by_weekday = Weekday::BUSINESS_DAYS
                .into_iter()
                .map(WeekdayRule::every)
                .collect();
            Some(RecurrenceRule::RRule(spec))
        }
        _ => None,
    }
}

fn try_parse_explicit_recurrence(
    words: &[Word<'_>],
    start: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(RecurrenceRule, usize)> {
    let w0 = strip_edge_punct(words[start].lower);

    // Compact quota syntax: `3x/week`, `10x/month`.
    if let Some((count_str, period_str)) = w0.split_once("x/")
        && let Ok(count) = count_str.parse::<u8>()
        && count > 0
        && let Some(period) = parse_quota_period(period_str)
    {
        return Some((RecurrenceRule::TimesPerPeriod { count, period }, start));
    }

    // Multi-word quota syntax: `3 times per week`, `10 times a month`.
    if span_available(words, start, start + 3, claimed, protected)
        && let Ok(count) = w0.parse::<u8>()
        && count > 0
    {
        let w1 = strip_edge_punct(words[start + 1].lower);
        let w2 = strip_edge_punct(words[start + 2].lower);
        let w3 = strip_edge_punct(words[start + 3].lower);
        if matches!(w1, "time" | "times")
            && matches!(w2, "per" | "a" | "each")
            && let Some(period) = parse_quota_period(w3)
        {
            return Some((RecurrenceRule::TimesPerPeriod { count, period }, start + 3));
        }
    }

    // After-completion syntax: `every! 10 days`, `every! 2 weeks`, `every! month`.
    if w0 == "every!" {
        if span_available(words, start, start + 2, claimed, protected)
            && let Ok(amount) = strip_edge_punct(words[start + 1].lower).parse::<u16>()
            && amount > 0
            && let Some(unit) = parse_recurrence_unit(strip_edge_punct(words[start + 2].lower))
        {
            return Some((RecurrenceRule::AfterCompletion { amount, unit }, start + 2));
        }
        if span_available(words, start, start + 1, claimed, protected)
            && let Some(unit) = parse_recurrence_unit(strip_edge_punct(words[start + 1].lower))
        {
            return Some((
                RecurrenceRule::AfterCompletion { amount: 1, unit },
                start + 1,
            ));
        }
        return None;
    }

    if w0 != "every" {
        return None;
    }

    // `every last business day` / `every last workday` / `every last weekday`
    if span_available(words, start, start + 3, claimed, protected)
        && strip_edge_punct(words[start + 1].lower) == "last"
        && matches!(
            strip_edge_punct(words[start + 2].lower),
            "business" | "work"
        )
        && strip_edge_punct(words[start + 3].lower) == "day"
    {
        let mut spec = RRuleSpec::new(Frequency::Monthly);
        spec.monthly_rule = MonthlyRule::LastBusinessDay;
        return Some((RecurrenceRule::RRule(spec), start + 3));
    }
    if span_available(words, start, start + 2, claimed, protected)
        && strip_edge_punct(words[start + 1].lower) == "last"
        && matches!(
            strip_edge_punct(words[start + 2].lower),
            "workday" | "businessday"
        )
    {
        let mut spec = RRuleSpec::new(Frequency::Monthly);
        spec.monthly_rule = MonthlyRule::LastBusinessDay;
        return Some((RecurrenceRule::RRule(spec), start + 2));
    }

    // `every 2nd tue`, `every first monday`, `every last friday`.
    if span_available(words, start, start + 2, claimed, protected)
        && let Some(nth) = parse_nth_ordinal(strip_edge_punct(words[start + 1].lower))
        && let Some(wd) = Weekday::parse_name(strip_edge_punct(words[start + 2].lower))
        && let Ok(rule) = WeekdayRule::nth(nth, wd)
    {
        let mut spec = RRuleSpec::new(Frequency::Monthly);
        spec.by_weekday = vec![rule];
        return Some((RecurrenceRule::RRule(spec), start + 2));
    }

    // `every <n> <days|weeks|months|years>`
    if span_available(words, start, start + 2, claimed, protected)
        && let Ok(interval) = strip_edge_punct(words[start + 1].lower).parse::<u16>()
        && interval > 0
        && let Some(freq) = parse_frequency_word(strip_edge_punct(words[start + 2].lower))
    {
        let mut spec = RRuleSpec::new(freq);
        spec.interval = interval;
        return Some((RecurrenceRule::RRule(spec), start + 2));
    }

    // `every other <day|week|month|year|weekday>`
    if span_available(words, start, start + 2, claimed, protected)
        && strip_edge_punct(words[start + 1].lower) == "other"
    {
        let w2 = strip_edge_punct(words[start + 2].lower);
        if let Some(freq) = parse_frequency_word(w2) {
            let mut spec = RRuleSpec::new(freq);
            spec.interval = 2;
            return Some((RecurrenceRule::RRule(spec), start + 2));
        }
        if let Some(wd) = Weekday::parse_name(w2) {
            let mut spec = RRuleSpec::new(Frequency::Weekly);
            spec.interval = 2;
            spec.by_weekday = vec![WeekdayRule::every(wd)];
            return Some((RecurrenceRule::RRule(spec), start + 2));
        }
    }

    if !span_available(words, start, start + 1, claimed, protected) {
        return None;
    }
    let w1 = strip_edge_punct(words[start + 1].lower);

    // `every weekday` / `every weekend`
    if matches!(w1, "weekday" | "weekdays") {
        let mut spec = RRuleSpec::new(Frequency::Weekly);
        spec.by_weekday = Weekday::BUSINESS_DAYS
            .into_iter()
            .map(WeekdayRule::every)
            .collect();
        return Some((RecurrenceRule::RRule(spec), start + 1));
    }
    if matches!(w1, "weekend" | "weekends") {
        let mut spec = RRuleSpec::new(Frequency::Weekly);
        spec.by_weekday = vec![
            WeekdayRule::every(Weekday::Saturday),
            WeekdayRule::every(Weekday::Sunday),
        ];
        return Some((RecurrenceRule::RRule(spec), start + 1));
    }

    // `every sunrise` / `every sunset` / `every dawn` / `every dusk`
    if let Some(event) = parse_solar_event_word(w1) {
        return Some((
            RecurrenceRule::SolarAnchor {
                event,
                offset_minutes: 0,
            },
            start + 1,
        ));
    }

    // `every day` / `every week` / `every month` / `every year`
    if let Some(freq) = parse_frequency_word(w1) {
        return Some((RecurrenceRule::RRule(RRuleSpec::new(freq)), start + 1));
    }

    // `every 15th` / `every 31st`
    if let Some(day) = parse_day_ordinal(w1) {
        let mut spec = RRuleSpec::new(Frequency::Monthly);
        spec.by_month_day = vec![day as i8];
        return Some((RecurrenceRule::RRule(spec), start + 1));
    }

    // `every fri`, `every mon,wed,fri`, `every tue and thu`.
    if let Some((wds, end_idx)) = parse_weekday_list(words, start + 1, claimed, protected) {
        let mut spec = RRuleSpec::new(Frequency::Weekly);
        spec.by_weekday = wds.into_iter().map(WeekdayRule::every).collect();
        return Some((RecurrenceRule::RRule(spec), end_idx));
    }

    None
}

fn parse_weekday_list(
    words: &[Word<'_>],
    start: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(Vec<Weekday>, usize)> {
    let mut found = Vec::new();
    let first = words[start].lower;

    // Comma-separated single token like `mon,wed,fri`.
    if first.contains(',') {
        let mut all_valid = true;
        for part in first.split(',') {
            let p = strip_edge_punct(part);
            if p.is_empty() {
                continue;
            }
            if let Some(wd) = Weekday::parse_name(p) {
                if !found.contains(&wd) {
                    found.push(wd);
                }
            } else {
                all_valid = false;
                break;
            }
        }
        if all_valid && !found.is_empty() {
            return Some((found, start));
        }
        found.clear();
    }

    let wd0 = Weekday::parse_name(strip_edge_punct(first))?;
    found.push(wd0);
    let mut end = start;

    loop {
        let next_idx = end + 1;
        if !span_available(words, next_idx, next_idx, claimed, protected) {
            break;
        }
        let next_w = strip_edge_punct(words[next_idx].lower);
        if matches!(next_w, "and" | "&")
            && span_available(words, next_idx + 1, next_idx + 1, claimed, protected)
            && let Some(wd) = Weekday::parse_name(strip_edge_punct(words[next_idx + 1].lower))
        {
            if !found.contains(&wd) {
                found.push(wd);
            }
            end = next_idx + 1;
            continue;
        }
        if words[end].raw.ends_with(',')
            && let Some(wd) = Weekday::parse_name(next_w)
        {
            if !found.contains(&wd) {
                found.push(wd);
            }
            end = next_idx;
            continue;
        }
        break;
    }

    Some((found, end))
}

fn try_parse_time_range(
    words: &[Word<'_>],
    start: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(TimeRange, usize)> {
    let w0 = strip_edge_punct(words[start].lower);

    // `from 9am to 11am` / `from 14:00 to 15:30`
    if w0 == "from"
        && span_available(words, start, start + 3, claimed, protected)
        && let Some((t1, idx1)) = parse_time_phrase(words, start + 1, claimed, protected)
        && span_available(words, idx1 + 1, idx1 + 2, claimed, protected)
        && matches!(strip_edge_punct(words[idx1 + 1].lower), "to" | "-")
        && let Some((t2, idx2)) = parse_time_phrase(words, idx1 + 2, claimed, protected)
    {
        return Some((
            TimeRange {
                start: t1,
                end: Some(t2),
            },
            idx2,
        ));
    }

    // `at 4pm`, `at 4:30pm`, `at 9am..11am`, `at 14:30`, `at 9 am`.
    if w0 == "at" && span_available(words, start, start + 1, claimed, protected) {
        let next = strip_edge_punct(words[start + 1].lower);
        if let Some((t1, t2)) = parse_inline_time_range(next) {
            return Some((
                TimeRange {
                    start: t1,
                    end: Some(t2),
                },
                start + 1,
            ));
        }
        if let Some((t, end_idx)) = parse_time_phrase(words, start + 1, claimed, protected) {
            return Some((
                TimeRange {
                    start: t,
                    end: None,
                },
                end_idx,
            ));
        }
        return None;
    }

    // Inline range: `9am..11am`, `09:00..11:30`, `9am-11am`, `14:00-15:30`.
    if let Some((t1, t2)) = parse_inline_time_range(w0) {
        return Some((
            TimeRange {
                start: t1,
                end: Some(t2),
            },
            start,
        ));
    }

    // Standalone time (`14:30`, `4pm`, `9:15 am`).
    if let Some((t, end_idx)) = parse_time_phrase(words, start, claimed, protected) {
        // Check for trailing `to <time>` or `- <time>` (`9am to 11am`).
        if span_available(words, end_idx + 1, end_idx + 2, claimed, protected)
            && matches!(strip_edge_punct(words[end_idx + 1].lower), "to" | "-")
            && let Some((t2, idx2)) = parse_time_phrase(words, end_idx + 2, claimed, protected)
        {
            return Some((
                TimeRange {
                    start: t,
                    end: Some(t2),
                },
                idx2,
            ));
        }
        return Some((
            TimeRange {
                start: t,
                end: None,
            },
            end_idx,
        ));
    }

    None
}

fn parse_inline_time_range(token: &str) -> Option<(CivilTime, CivilTime)> {
    let (lhs, rhs) = token.split_once("..").or_else(|| token.split_once('-'))?;
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    let t1 = parse_single_time_token(lhs)?;
    let t2 = parse_single_time_token(rhs)?;
    Some((t1, t2))
}

fn parse_time_phrase(
    words: &[Word<'_>],
    idx: usize,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(CivilTime, usize)> {
    let w0 = strip_edge_punct(words[idx].lower);
    if let Some(t) = parse_single_time_token(w0) {
        return Some((t, idx));
    }
    // Split meridiem form: `4 pm`, `9:15 am`.
    if span_available(words, idx, idx + 1, claimed, protected) {
        let w1 = strip_edge_punct(words[idx + 1].lower);
        if matches!(w1, "am" | "pm") {
            let combined = format!("{w0}{w1}");
            if let Some(t) = parse_single_time_token(&combined) {
                return Some((t, idx + 1));
            }
        }
    }
    None
}

/// Parses a single wall-clock time token (`14:30`, `09:05:00`, `4pm`, `9:30am`, `12am`).
pub(crate) fn parse_single_time_token(token: &str) -> Option<CivilTime> {
    let lower = token.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }

    let (body, meridiem) = if let Some(b) = lower.strip_suffix("am") {
        (b, Some(Meridiem::Am))
    } else if let Some(b) = lower.strip_suffix("pm") {
        (b, Some(Meridiem::Pm))
    } else {
        (lower.as_str(), None)
    };

    if body.contains(':') {
        let parts: Vec<&str> = body.split(':').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let raw_hour = parts[0].parse::<u8>().ok()?;
        let minute = parts[1].parse::<u8>().ok()?;
        let second = if parts.len() == 3 {
            parts[2].parse::<u8>().ok()?
        } else {
            0
        };
        let hour = apply_meridiem(raw_hour, meridiem)?;
        return CivilTime::try_new(hour, minute, second).ok();
    }

    // Bare integer hour is ONLY accepted with explicit `am`/`pm` (so `3` or `2026` is not a time).
    let meridiem = meridiem?;
    let raw_hour = body.parse::<u8>().ok()?;
    let hour = apply_meridiem(raw_hour, Some(meridiem))?;
    CivilTime::try_new(hour, 0, 0).ok()
}

#[derive(Debug, Clone, Copy)]
enum Meridiem {
    Am,
    Pm,
}

fn apply_meridiem(raw_hour: u8, meridiem: Option<Meridiem>) -> Option<u8> {
    match meridiem {
        None => (raw_hour <= 23).then_some(raw_hour),
        Some(Meridiem::Am) => match raw_hour {
            12 => Some(0),
            1..=11 => Some(raw_hour),
            _ => None,
        },
        Some(Meridiem::Pm) => match raw_hour {
            12 => Some(12),
            1..=11 => Some(raw_hour + 12),
            _ => None,
        },
    }
}

fn try_parse_due_date(
    words: &[Word<'_>],
    start: usize,
    reference: CivilDate,
    claimed: &[bool],
    protected: &[ByteSpan],
) -> Option<(CivilDate, usize)> {
    let w0 = strip_edge_punct(words[start].lower);

    // Relative keywords.
    match w0 {
        "today" | "tod" => return Some((reference, start)),
        "tomorrow" | "tom" | "tmrw" => return Some((reference.add_days(1), start)),
        "yesterday" => return Some((reference.add_days(-1), start)),
        "eom" => {
            let last = CivilDate {
                year: reference.year,
                month: reference.month,
                day: crate::days_in_month(reference.year, reference.month),
            };
            return Some((last, start));
        }
        _ => {}
    }

    // `end of month`
    if w0 == "end"
        && span_available(words, start, start + 2, claimed, protected)
        && strip_edge_punct(words[start + 1].lower) == "of"
        && strip_edge_punct(words[start + 2].lower) == "month"
    {
        let last = CivilDate {
            year: reference.year,
            month: reference.month,
            day: crate::days_in_month(reference.year, reference.month),
        };
        return Some((last, start + 2));
    }

    // Compact offset: `+3d`, `+2w`, `+1m`.
    if let Some(rest) = w0.strip_prefix('+')
        && let Some((amount, unit)) = parse_compact_date_offset(rest)
    {
        let date = apply_date_offset(reference, amount, unit);
        return Some((date, start));
    }

    // `in 3 days`, `in 2 weeks`, `in 1 month`.
    if w0 == "in"
        && span_available(words, start, start + 2, claimed, protected)
        && let Ok(amount) = strip_edge_punct(words[start + 1].lower).parse::<u16>()
        && amount > 0
        && let Some(unit) = parse_recurrence_unit(strip_edge_punct(words[start + 2].lower))
    {
        let date = apply_date_offset(reference, amount, unit);
        return Some((date, start + 2));
    }

    // `next week`, `next month`, `next <weekday>`, `this <weekday>`.
    if w0 == "next" && span_available(words, start, start + 1, claimed, protected) {
        let w1 = strip_edge_punct(words[start + 1].lower);
        if w1 == "week" {
            return Some((reference.add_days(7), start + 1));
        }
        if w1 == "month" {
            return Some((reference.add_months_clamped(1), start + 1));
        }
        if let Some(wd) = Weekday::parse_name(w1) {
            let delta = reference.weekday().days_until_next(wd);
            return Some((reference.add_days(i64::from(delta)), start + 1));
        }
    }
    if w0 == "this" && span_available(words, start, start + 1, claimed, protected) {
        let w1 = strip_edge_punct(words[start + 1].lower);
        if let Some(wd) = Weekday::parse_name(w1) {
            let delta = reference.weekday().days_until_inclusive(wd);
            return Some((reference.add_days(i64::from(delta)), start + 1));
        }
    }

    // Explicit ISO date: `YYYY-MM-DD`.
    if w0.len() == 10
        && w0.as_bytes()[4] == b'-'
        && w0.as_bytes()[7] == b'-'
        && let Ok(date) = w0.parse::<CivilDate>()
    {
        return Some((date, start));
    }

    // Month name + day [+ optional year]: `mar 15`, `nov 28`, `dec 1st 2027`.
    if let Some(month) = parse_month_name(w0)
        && span_available(words, start, start + 1, claimed, protected)
        && let Some(day) = parse_day_number_or_ordinal(strip_edge_punct(words[start + 1].lower))
    {
        let mut end = start + 1;
        let year = if span_available(words, start + 2, start + 2, claimed, protected)
            && let Some(y) = parse_four_digit_year(strip_edge_punct(words[start + 2].lower))
        {
            end = start + 2;
            y
        } else {
            infer_upcoming_year(reference, month, day)
        };
        if let Ok(date) = CivilDate::try_new(year, month, day) {
            return Some((date, end));
        }
    }

    // Day + month name [+ optional year]: `15 mar`, `28 november 2026`.
    if let Some(day) = parse_day_number_or_ordinal(w0)
        && span_available(words, start, start + 1, claimed, protected)
        && let Some(month) = parse_month_name(strip_edge_punct(words[start + 1].lower))
    {
        let mut end = start + 1;
        let year = if span_available(words, start + 2, start + 2, claimed, protected)
            && let Some(y) = parse_four_digit_year(strip_edge_punct(words[start + 2].lower))
        {
            end = start + 2;
            y
        } else {
            infer_upcoming_year(reference, month, day)
        };
        if let Ok(date) = CivilDate::try_new(year, month, day) {
            return Some((date, end));
        }
    }

    // Bare weekday: `mon`, `friday`, etc. -> upcoming occurrence strictly after today if same day,
    // otherwise the next occurrence within 1..=6 days.
    if let Some(wd) = Weekday::parse_name(w0) {
        let delta = reference.weekday().days_until_next(wd);
        return Some((reference.add_days(i64::from(delta)), start));
    }

    None
}

fn parse_compact_date_offset(s: &str) -> Option<(u16, RecurrenceUnit)> {
    if s.len() < 2 {
        return None;
    }
    let last = s.as_bytes()[s.len() - 1];
    let unit = match last {
        b'd' => RecurrenceUnit::Days,
        b'w' => RecurrenceUnit::Weeks,
        b'm' => RecurrenceUnit::Months,
        b'y' => RecurrenceUnit::Years,
        _ => return None,
    };
    let amount = s[..s.len() - 1].parse::<u16>().ok()?;
    (amount > 0).then_some((amount, unit))
}

const fn apply_date_offset(base: CivilDate, amount: u16, unit: RecurrenceUnit) -> CivilDate {
    match unit {
        RecurrenceUnit::Days => base.add_days(amount as i64),
        RecurrenceUnit::Weeks => base.add_days((amount as i64) * 7),
        RecurrenceUnit::Months => base.add_months_clamped(amount as i32),
        RecurrenceUnit::Years => base.add_years_clamped(amount as i32),
    }
}

fn parse_quota_period(s: &str) -> Option<QuotaPeriod> {
    match s {
        "wk" | "week" | "weeks" => Some(QuotaPeriod::Week),
        "mo" | "month" | "months" => Some(QuotaPeriod::Month),
        _ => None,
    }
}

fn parse_recurrence_unit(s: &str) -> Option<RecurrenceUnit> {
    match s {
        "d" | "day" | "days" => Some(RecurrenceUnit::Days),
        "w" | "wk" | "wks" | "week" | "weeks" => Some(RecurrenceUnit::Weeks),
        "m" | "mo" | "mos" | "month" | "months" => Some(RecurrenceUnit::Months),
        "y" | "yr" | "yrs" | "year" | "years" => Some(RecurrenceUnit::Years),
        _ => None,
    }
}

fn parse_frequency_word(s: &str) -> Option<Frequency> {
    match s {
        "d" | "day" | "days" => Some(Frequency::Daily),
        "w" | "wk" | "wks" | "week" | "weeks" => Some(Frequency::Weekly),
        "m" | "mo" | "mos" | "month" | "months" => Some(Frequency::Monthly),
        "y" | "yr" | "yrs" | "year" | "years" => Some(Frequency::Yearly),
        _ => None,
    }
}

fn parse_nth_ordinal(s: &str) -> Option<i8> {
    match s {
        "1st" | "first" => Some(1),
        "2nd" | "second" => Some(2),
        "3rd" | "third" => Some(3),
        "4th" | "fourth" => Some(4),
        "5th" | "fifth" => Some(5),
        "last" => Some(-1),
        _ => None,
    }
}

fn parse_day_ordinal(s: &str) -> Option<u8> {
    let digits = s
        .strip_suffix("st")
        .or_else(|| s.strip_suffix("nd"))
        .or_else(|| s.strip_suffix("rd"))
        .or_else(|| s.strip_suffix("th"))?;
    let val = digits.parse::<u8>().ok()?;
    (1..=31).contains(&val).then_some(val)
}

fn parse_day_number_or_ordinal(s: &str) -> Option<u8> {
    if let Some(d) = parse_day_ordinal(s) {
        return Some(d);
    }
    let val = s.parse::<u8>().ok()?;
    (1..=31).contains(&val).then_some(val)
}

fn parse_four_digit_year(s: &str) -> Option<i32> {
    if s.len() != 4 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y = s.parse::<i32>().ok()?;
    (1900..=2999).contains(&y).then_some(y)
}

fn infer_upcoming_year(reference: CivilDate, month: u8, day: u8) -> i32 {
    if let Ok(this_year) = CivilDate::try_new(reference.year, month, day) {
        if this_year >= reference {
            reference.year
        } else {
            reference.year + 1
        }
    } else {
        // E.g. Feb 29 in a non-leap year: pick the next leap year.
        for y in (reference.year..).take(8) {
            if CivilDate::try_new(y, month, day).is_ok() {
                return y;
            }
        }
        reference.year + 1
    }
}

fn parse_month_name(s: &str) -> Option<u8> {
    match s {
        "jan" | "january" => Some(1),
        "feb" | "february" => Some(2),
        "mar" | "march" => Some(3),
        "apr" | "april" => Some(4),
        "may" => Some(5),
        "jun" | "june" => Some(6),
        "jul" | "july" => Some(7),
        "aug" | "august" => Some(8),
        "sep" | "sept" | "september" => Some(9),
        "oct" | "october" => Some(10),
        "nov" | "november" => Some(11),
        "dec" | "december" => Some(12),
        _ => None,
    }
}

fn parse_solar_event_word(s: &str) -> Option<SolarEvent> {
    match s {
        "dawn" => Some(SolarEvent::CivilDawn),
        "sunrise" => Some(SolarEvent::Sunrise),
        "sunset" => Some(SolarEvent::Sunset),
        "dusk" => Some(SolarEvent::CivilDusk),
        _ => None,
    }
}
