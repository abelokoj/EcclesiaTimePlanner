//! Pure-Rust RFC 5545 iCalendar (`.ics`) parser, generator, domain converter,
//! and SSRF-hardened subscription fetcher.

use std::fmt::Write;
use std::io::Read;

use ecclesia_temporal::{
    AbsoluteInstant, CivilDate, CivilTime, FloatingLocal, RRuleSpec, ZonedDateTime,
    convert_instant, resolve_timezone_alias,
};
use ecclesia_time_core::{NaiveDay, Priority, RichTask, TaskStatus, TimeBlock};
use serde::{Deserialize, Serialize};

use crate::net::{
    MAX_RESPONSE_BYTES, NetError, NetworkPolicy, build_http_agent, validate_outbound_url,
    verify_resolved_ips,
};

/// Milliseconds in one standard 24-hour UTC day.
const MILLIS_PER_DAY: i64 = 86_400_000;

/// RFC 5545 §3.1 maximum line length in octets before folding.
const MAX_OCTETS_PER_LINE: usize = 75;

/// Errors returned while parsing, converting, or fetching RFC 5545 iCalendar data.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IcsError {
    /// Input was missing a valid `BEGIN:VCALENDAR` / `END:VCALENDAR` wrapper.
    #[error("missing VCALENDAR container")]
    MissingCalendar,
    /// A component was missing a mandatory property (such as `DTSTART` on `VEVENT`).
    #[error("component {component} is missing required property {property}")]
    MissingProperty {
        /// Component name (e.g. `"VEVENT"`).
        component: &'static str,
        /// Property name (e.g. `"DTSTART"`).
        property: &'static str,
    },
    /// A date, timestamp, timezone, or recurrence rule failed validation.
    #[error("invalid iCalendar value for {property}: {reason}")]
    InvalidProperty {
        /// Property name.
        property: String,
        /// Human-readable validation failure.
        reason: String,
    },
    /// Converting an iCalendar component to a domain model failed.
    #[error("domain conversion error: {0}")]
    Conversion(String),
    /// Outbound subscription URL failed SSRF or scheme validation.
    #[error("network policy rejected subscription url: {0}")]
    NetworkPolicy(#[from] NetError),
    /// HTTP transport returned an error or non-2xx status while fetching a subscription.
    #[error("http fetch failed: {0}")]
    Http(String),
    /// Remote subscription exceeded [`MAX_RESPONSE_BYTES`].
    #[error("ics subscription response exceeded {limit} bytes")]
    ResponseTooLarge {
        /// Configured byte cap.
        limit: u64,
    },
}

/// Strictly typed RFC 5545 date/time value preserving the distinction between
/// date-only values, floating local wall times, physical UTC instants, and
/// IANA-zoned timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IcsDateTime {
    /// Calendar date only (`VALUE=DATE`, e.g. `20261128`).
    Date(CivilDate),
    /// Floating local date-time without timezone (`20261128T090000`).
    Floating(FloatingLocal),
    /// Physical UTC instant (`20261128T140000Z`).
    Utc(AbsoluteInstant),
    /// Civil date-time anchored to an IANA timezone (`TZID=America/New_York:20261128T090000`).
    Zoned(ZonedDateTime),
}

impl IcsDateTime {
    /// Extracts the civil calendar date component of this value.
    #[must_use]
    pub fn civil_date(&self) -> CivilDate {
        match self {
            Self::Date(date) => *date,
            Self::Floating(local) => local.date(),
            Self::Utc(instant) => utc_instant_to_floating(*instant).date(),
            Self::Zoned(zdt) => zdt.local.date(),
        }
    }

    /// Extracts the wall-clock local date-time (converting `Utc` to UTC wall time and
    /// `Date` to `00:00:00`).
    #[must_use]
    pub fn as_floating_local(&self) -> FloatingLocal {
        match self {
            Self::Date(date) => date.at_time(CivilTime::MIDNIGHT),
            Self::Floating(local) => *local,
            Self::Utc(instant) => utc_instant_to_floating(*instant),
            Self::Zoned(zdt) => zdt.local,
        }
    }
}

/// RFC 5545 `STATUS` values for a `VEVENT`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IcsEventStatus {
    /// `TENTATIVE`
    Tentative,
    /// `CONFIRMED`
    Confirmed,
    /// `CANCELLED`
    Cancelled,
    /// Unrecognized vendor or extension status token.
    Other(String),
}

impl IcsEventStatus {
    fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_uppercase().as_str() {
            "TENTATIVE" => Self::Tentative,
            "CONFIRMED" => Self::Confirmed,
            "CANCELLED" => Self::Cancelled,
            other => Self::Other(other.to_owned()),
        }
    }

    fn as_ics_str(&self) -> &str {
        match self {
            Self::Tentative => "TENTATIVE",
            Self::Confirmed => "CONFIRMED",
            Self::Cancelled => "CANCELLED",
            Self::Other(s) => s.as_str(),
        }
    }
}

/// RFC 5545 `STATUS` values for a `VTODO`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IcsTodoStatus {
    /// `NEEDS-ACTION`
    NeedsAction,
    /// `IN-PROCESS`
    InProcess,
    /// `COMPLETED`
    Completed,
    /// `CANCELLED`
    Cancelled,
    /// Unrecognized vendor or extension status token.
    Other(String),
}

impl IcsTodoStatus {
    fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_uppercase().as_str() {
            "NEEDS-ACTION" => Self::NeedsAction,
            "IN-PROCESS" => Self::InProcess,
            "COMPLETED" => Self::Completed,
            "CANCELLED" => Self::Cancelled,
            other => Self::Other(other.to_owned()),
        }
    }

    fn as_ics_str(&self) -> &str {
        match self {
            Self::NeedsAction => "NEEDS-ACTION",
            Self::InProcess => "IN-PROCESS",
            Self::Completed => "COMPLETED",
            Self::Cancelled => "CANCELLED",
            Self::Other(s) => s.as_str(),
        }
    }
}

/// Parsed RFC 5545 `VEVENT` component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcsEvent {
    /// Globally unique event identifier (`UID`).
    pub uid: String,
    /// Short event title (`SUMMARY`).
    pub summary: String,
    /// Optional rich text description (`DESCRIPTION`).
    pub description: Option<String>,
    /// Start timestamp or date (`DTSTART`).
    pub dtstart: IcsDateTime,
    /// Optional end timestamp or date (`DTEND`).
    pub dtend: Option<IcsDateTime>,
    /// Optional parsed recurrence rule (`RRULE`).
    pub rrule: Option<RRuleSpec>,
    /// Explicit excluded recurrence dates/times (`EXDATE`).
    pub exdates: Vec<IcsDateTime>,
    /// RFC 5545 priority in `0..=9` (`PRIORITY`).
    pub priority: Option<u8>,
    /// Event lifecycle status (`STATUS`).
    pub status: Option<IcsEventStatus>,
    /// Event category tags (`CATEGORIES`).
    pub categories: Vec<String>,
    /// Optional location label (`LOCATION`).
    pub location: Option<String>,
}

/// Parsed RFC 5545 `VTODO` component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcsTodo {
    /// Globally unique task identifier (`UID`).
    pub uid: String,
    /// Short task title (`SUMMARY`).
    pub summary: String,
    /// Optional notes body (`DESCRIPTION`).
    pub description: Option<String>,
    /// Optional start date/time (`DTSTART`).
    pub dtstart: Option<IcsDateTime>,
    /// Optional due date/time (`DUE`).
    pub due: Option<IcsDateTime>,
    /// Optional parsed recurrence rule (`RRULE`).
    pub rrule: Option<RRuleSpec>,
    /// Explicit excluded recurrence dates/times (`EXDATE`).
    pub exdates: Vec<IcsDateTime>,
    /// RFC 5545 priority in `0..=9` (`PRIORITY`).
    pub priority: Option<u8>,
    /// Task lifecycle status (`STATUS`).
    pub status: Option<IcsTodoStatus>,
    /// Category tags (`CATEGORIES`).
    pub categories: Vec<String>,
}

/// Parsed RFC 5545 `VCALENDAR` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcsCalendar {
    /// Generator product identifier (`PRODID`).
    pub prodid: String,
    /// iCalendar specification version (`VERSION`, normally `"2.0"`).
    pub version: String,
    /// Optional calendar display name (`X-WR-CALNAME`).
    pub name: Option<String>,
    /// Parsed `VEVENT` components in document order.
    pub events: Vec<IcsEvent>,
    /// Parsed `VTODO` components in document order.
    pub todos: Vec<IcsTodo>,
}

impl Default for IcsCalendar {
    fn default() -> Self {
        Self::new()
    }
}

impl IcsCalendar {
    /// Creates an empty RFC 5545 v2.0 calendar authored by Ecclesia Time Planner.
    #[must_use]
    pub fn new() -> Self {
        Self {
            prodid: "-//Ecclesia//Ecclesia Time Planner 0.1//EN".to_owned(),
            version: "2.0".to_owned(),
            name: None,
            events: Vec::new(),
            todos: Vec::new(),
        }
    }
}

/// Parses an RFC 5545 iCalendar (`.ics`) payload into an [`IcsCalendar`].
///
/// Unfolds RFC 5545 continuation lines (`CRLF + space/tab`), parses property
/// parameters (`TZID`, `VALUE`), unescapes text values (`\,`, `\;`, `\n`, `\\`),
/// and extracts `VEVENT` and `VTODO` components while ignoring nested `VALARM`
/// subcomponents.
///
/// # Errors
/// Returns [`IcsError`] if the document lacks a `VCALENDAR` container or contains
/// malformed temporal or recurrence properties.
pub fn parse_ics(input: &str) -> Result<IcsCalendar, IcsError> {
    let lines = unfold_ics_lines(input);
    let mut calendar = IcsCalendar::new();
    let mut saw_calendar = false;
    let mut stack: Vec<String> = Vec::new();
    let mut cur_event: Option<EventBuilder> = None;
    let mut cur_todo: Option<TodoBuilder> = None;
    let mut uid_counter = 0_u64;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(prop) = parse_content_line(&line) else {
            continue;
        };

        if prop.name == "BEGIN" {
            let comp = prop.value.trim().to_ascii_uppercase();
            if comp == "VCALENDAR" {
                saw_calendar = true;
            } else if comp == "VEVENT" && stack.last().map(String::as_str) == Some("VCALENDAR") {
                cur_event = Some(EventBuilder::default());
            } else if comp == "VTODO" && stack.last().map(String::as_str) == Some("VCALENDAR") {
                cur_todo = Some(TodoBuilder::default());
            }
            stack.push(comp);
            continue;
        }

        if prop.name == "END" {
            let comp = prop.value.trim().to_ascii_uppercase();
            if stack.last().map(String::as_str) == Some(comp.as_str()) {
                stack.pop();
            }
            if comp == "VEVENT"
                && let Some(builder) = cur_event.take()
            {
                uid_counter += 1;
                calendar.events.push(builder.finish(uid_counter)?);
            } else if comp == "VTODO"
                && let Some(builder) = cur_todo.take()
            {
                uid_counter += 1;
                calendar.todos.push(builder.finish(uid_counter)?);
            }
            continue;
        }

        match stack.last().map(String::as_str) {
            Some("VCALENDAR") => match prop.name.as_str() {
                "PRODID" => calendar.prodid = unescape_ics_text(&prop.value),
                "VERSION" => calendar.version = prop.value.trim().to_owned(),
                "X-WR-CALNAME" => calendar.name = Some(unescape_ics_text(&prop.value)),
                _ => {}
            },
            Some("VEVENT") => {
                if let Some(ev) = cur_event.as_mut() {
                    apply_event_property(ev, &prop)?;
                }
            }
            Some("VTODO") => {
                if let Some(todo) = cur_todo.as_mut() {
                    apply_todo_property(todo, &prop)?;
                }
            }
            // Nested subcomponents like VALARM or VTIMEZONE/STANDARD/DAYLIGHT are safely ignored.
            _ => {}
        }
    }

    if !saw_calendar {
        return Err(IcsError::MissingCalendar);
    }

    Ok(calendar)
}

/// Serializes an [`IcsCalendar`] into an RFC 5545 compliant `.ics` string with
/// `CRLF` line endings, proper text escaping, and 75-octet line folding.
#[must_use]
pub fn generate_ics(calendar: &IcsCalendar) -> String {
    let mut raw_lines: Vec<String> = Vec::new();
    raw_lines.push("BEGIN:VCALENDAR".to_owned());
    raw_lines.push(format!("VERSION:{}", calendar.version));
    raw_lines.push(format!("PRODID:{}", escape_ics_text(&calendar.prodid)));
    if let Some(name) = &calendar.name {
        raw_lines.push(format!("X-WR-CALNAME:{}", escape_ics_text(name)));
    }

    for event in &calendar.events {
        raw_lines.push("BEGIN:VEVENT".to_owned());
        raw_lines.push(format!("UID:{}", event.uid));
        raw_lines.push(format!("SUMMARY:{}", escape_ics_text(&event.summary)));
        if let Some(desc) = &event.description {
            raw_lines.push(format!("DESCRIPTION:{}", escape_ics_text(desc)));
        }
        raw_lines.push(format_ics_datetime_line("DTSTART", &event.dtstart));
        if let Some(dtend) = &event.dtend {
            raw_lines.push(format_ics_datetime_line("DTEND", dtend));
        }
        if let Some(rrule) = &event.rrule {
            raw_lines.push(format!("RRULE:{}", rrule.to_rfc5545()));
        }
        for exdate in &event.exdates {
            raw_lines.push(format_ics_datetime_line("EXDATE", exdate));
        }
        if let Some(prio) = event.priority {
            raw_lines.push(format!("PRIORITY:{prio}"));
        }
        if let Some(status) = &event.status {
            raw_lines.push(format!("STATUS:{}", status.as_ics_str()));
        }
        if !event.categories.is_empty() {
            let escaped: Vec<String> = event
                .categories
                .iter()
                .map(|c| escape_ics_text(c))
                .collect();
            raw_lines.push(format!("CATEGORIES:{}", escaped.join(",")));
        }
        if let Some(loc) = &event.location {
            raw_lines.push(format!("LOCATION:{}", escape_ics_text(loc)));
        }
        raw_lines.push("END:VEVENT".to_owned());
    }

    for todo in &calendar.todos {
        raw_lines.push("BEGIN:VTODO".to_owned());
        raw_lines.push(format!("UID:{}", todo.uid));
        raw_lines.push(format!("SUMMARY:{}", escape_ics_text(&todo.summary)));
        if let Some(desc) = &todo.description {
            raw_lines.push(format!("DESCRIPTION:{}", escape_ics_text(desc)));
        }
        if let Some(dtstart) = &todo.dtstart {
            raw_lines.push(format_ics_datetime_line("DTSTART", dtstart));
        }
        if let Some(due) = &todo.due {
            raw_lines.push(format_ics_datetime_line("DUE", due));
        }
        if let Some(rrule) = &todo.rrule {
            raw_lines.push(format!("RRULE:{}", rrule.to_rfc5545()));
        }
        for exdate in &todo.exdates {
            raw_lines.push(format_ics_datetime_line("EXDATE", exdate));
        }
        if let Some(prio) = todo.priority {
            raw_lines.push(format!("PRIORITY:{prio}"));
        }
        if let Some(status) = &todo.status {
            raw_lines.push(format!("STATUS:{}", status.as_ics_str()));
        }
        if !todo.categories.is_empty() {
            let escaped: Vec<String> = todo.categories.iter().map(|c| escape_ics_text(c)).collect();
            raw_lines.push(format!("CATEGORIES:{}", escaped.join(",")));
        }
        raw_lines.push("END:VTODO".to_owned());
    }

    raw_lines.push("END:VCALENDAR".to_owned());

    let mut out = String::new();
    for line in raw_lines {
        fold_ics_line(&line, &mut out);
        out.push_str("\r\n");
    }
    out
}

/// Converts an [`IcsEvent`] into an [`ecclesia_time_core::TimeBlock`].
///
/// All-day `VALUE=DATE` events map to `0..1440`. Events lacking `DTEND` receive a
/// 60-minute duration clamped to `1440`.
///
/// # Errors
/// Returns [`IcsError::Conversion`] if the computed minute interval is invalid.
pub fn ics_event_to_time_block(
    event: &IcsEvent,
    block_id: u64,
    default_calendar_set: &str,
    default_color_hex: &str,
) -> Result<TimeBlock, IcsError> {
    let (start_minute, end_minute) = match &event.dtstart {
        IcsDateTime::Date(_) => (0_u16, ecclesia_time_core::MINUTES_PER_DAY),
        other => {
            let start_local = other.as_floating_local();
            let start_min = start_local.time().minutes_since_midnight();
            let end_min = match &event.dtend {
                Some(dtend) => {
                    let end_local = dtend.as_floating_local();
                    if end_local.date() > start_local.date() {
                        ecclesia_time_core::MINUTES_PER_DAY
                    } else {
                        end_local.time().minutes_since_midnight()
                    }
                }
                None => start_min
                    .saturating_add(60)
                    .min(ecclesia_time_core::MINUTES_PER_DAY),
            };
            let clamped_end = if end_min <= start_min {
                start_min
                    .saturating_add(30)
                    .min(ecclesia_time_core::MINUTES_PER_DAY)
            } else {
                end_min
            };
            (start_min, clamped_end)
        }
    };

    let calendar_set = event
        .categories
        .first()
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_calendar_set.to_owned());

    TimeBlock::try_new(
        block_id,
        event.summary.clone(),
        start_minute,
        end_minute,
        calendar_set,
        default_color_hex,
    )
    .map_err(|err| IcsError::Conversion(err.to_string()))
}

/// Converts a [`TimeBlock`] on `date` into an [`IcsEvent`].
///
/// When `tz_id` is `Some`, emits IANA-zoned [`IcsDateTime::Zoned`] timestamps;
/// when `None`, emits [`IcsDateTime::Floating`] wall-clock timestamps.
///
/// # Errors
/// Returns [`IcsError::Conversion`] if `block` has an invalid time range or `tz_id`
/// is not a valid IANA timezone identifier.
pub fn time_block_to_ics_event(
    block: &TimeBlock,
    date: NaiveDay,
    tz_id: Option<&str>,
) -> Result<IcsEvent, IcsError> {
    block
        .validate()
        .map_err(|err| IcsError::Conversion(err.to_string()))?;

    let start_date = CivilDate::try_new(date.year, date.month, date.day)
        .map_err(|err| IcsError::Conversion(err.to_string()))?;
    let start_time = CivilTime::from_minutes_since_midnight(block.start_minute)
        .map_err(|err| IcsError::Conversion(err.to_string()))?;
    let start_local = start_date.at_time(start_time);

    let end_local = if block.end_minute == ecclesia_time_core::MINUTES_PER_DAY {
        start_date.add_days(1).at_time(CivilTime::MIDNIGHT)
    } else {
        let end_time = CivilTime::from_minutes_since_midnight(block.end_minute)
            .map_err(|err| IcsError::Conversion(err.to_string()))?;
        start_date.at_time(end_time)
    };

    let (dtstart, dtend) = match tz_id {
        Some(zone) => {
            let z_start = ZonedDateTime::try_new(start_local, zone)
                .map_err(|err| IcsError::Conversion(err.to_string()))?;
            let z_end = ZonedDateTime::try_new(end_local, zone)
                .map_err(|err| IcsError::Conversion(err.to_string()))?;
            (IcsDateTime::Zoned(z_start), IcsDateTime::Zoned(z_end))
        }
        None => (
            IcsDateTime::Floating(start_local),
            IcsDateTime::Floating(end_local),
        ),
    };

    let categories = if block.calendar_set.trim().is_empty() {
        Vec::new()
    } else {
        vec![block.calendar_set.clone()]
    };

    Ok(IcsEvent {
        uid: format!("ecclesia-block-{}@ecclesia.local", block.id),
        summary: block.title.clone(),
        description: None,
        dtstart,
        dtend: Some(dtend),
        rrule: None,
        exdates: Vec::new(),
        priority: None,
        status: Some(IcsEventStatus::Confirmed),
        categories,
        location: None,
    })
}

/// Converts an [`IcsTodo`] into an [`ecclesia_time_core::RichTask`].
#[must_use]
pub fn ics_todo_to_rich_task(todo: &IcsTodo, task_id: u64) -> RichTask {
    let mut task = RichTask::new(task_id, todo.summary.clone());
    if let Some(desc) = &todo.description {
        task.notes_markdown = desc.clone();
    }
    if let Some(dtstart) = &todo.dtstart {
        let d = dtstart.civil_date();
        task.do_date = Some((d.year, d.month, d.day));
    }
    if let Some(due) = &todo.due {
        let d = due.civil_date();
        task.hard_deadline = Some((d.year, d.month, d.day));
    }
    task.priority = match todo.priority {
        Some(1..=2) => Priority::P1,
        Some(3..=4) => Priority::P2,
        Some(5..=6) => Priority::P3,
        _ => Priority::P4,
    };
    task.status = match &todo.status {
        Some(IcsTodoStatus::Completed) => TaskStatus::Completed,
        Some(IcsTodoStatus::Cancelled) => TaskStatus::Dropped,
        Some(IcsTodoStatus::InProcess) => TaskStatus::Active,
        Some(IcsTodoStatus::NeedsAction) | Some(IcsTodoStatus::Other(_)) | None => {
            TaskStatus::Inbox
        }
    };
    task.tags = todo.categories.clone();
    task
}

/// Converts a [`RichTask`] into an [`IcsTodo`].
#[must_use]
pub fn rich_task_to_ics_todo(task: &RichTask) -> IcsTodo {
    let dtstart = task
        .do_date
        .and_then(|(y, m, d)| CivilDate::try_new(y, m, d).ok())
        .map(IcsDateTime::Date);
    let due = task
        .hard_deadline
        .and_then(|(y, m, d)| CivilDate::try_new(y, m, d).ok())
        .map(IcsDateTime::Date);
    let priority = Some(match task.priority {
        Priority::P1 => 1,
        Priority::P2 => 3,
        Priority::P3 => 5,
        Priority::P4 => 9,
    });
    let status = Some(match task.status {
        TaskStatus::Completed => IcsTodoStatus::Completed,
        TaskStatus::Dropped => IcsTodoStatus::Cancelled,
        TaskStatus::Active => IcsTodoStatus::InProcess,
        TaskStatus::Inbox | TaskStatus::WaitingFor(_) | TaskStatus::Someday => {
            IcsTodoStatus::NeedsAction
        }
    });

    IcsTodo {
        uid: format!("ecclesia-task-{}@ecclesia.local", task.id),
        summary: task.title.clone(),
        description: (!task.notes_markdown.is_empty()).then(|| task.notes_markdown.clone()),
        dtstart,
        due,
        rrule: None,
        exdates: Vec::new(),
        priority,
        status,
        categories: task.tags.clone(),
    }
}

/// Fetches and parses a remote RFC 5545 `.ics` subscription feed under the default
/// [`NetworkPolicy::PublicHttpsOnly`] SSRF policy and 10 MiB response cap.
///
/// Rejects `http://`, `file://`, loopback, RFC 1918 private IPs, and cloud metadata
/// endpoints. Use [`fetch_ics_subscription_with_policy`] with
/// [`NetworkPolicy::AllowLocal`] for self-hosted local testing.
///
/// # Errors
/// Returns [`IcsError`] on SSRF policy violations, transport failures, non-2xx HTTP
/// responses, bodies exceeding 10 MiB, or invalid iCalendar content.
pub fn fetch_ics_subscription(url: &str) -> Result<IcsCalendar, IcsError> {
    fetch_ics_subscription_with_policy(url, NetworkPolicy::PublicHttpsOnly)
}

/// Fetches and parses a remote RFC 5545 `.ics` subscription feed using an explicit
/// [`NetworkPolicy`] and enforcing the 10 MiB response byte cap.
///
/// # Errors
/// Returns [`IcsError`] on policy rejection, HTTP failure, oversized payload, or
/// iCalendar syntax errors.
pub fn fetch_ics_subscription_with_policy(
    url: &str,
    policy: NetworkPolicy,
) -> Result<IcsCalendar, IcsError> {
    let validated = validate_outbound_url(url, policy)?;
    verify_resolved_ips(&validated, policy)?;

    let agent = build_http_agent(policy);
    let mut response = agent
        .get(validated.as_str())
        .header("Accept", "text/calendar, text/plain;q=0.5")
        .call()
        .map_err(|err| IcsError::Http(err.to_string()))?;

    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(IcsError::Http(format!("unexpected http status {status}")));
    }

    let body = read_bounded_utf8(response.body_mut(), MAX_RESPONSE_BYTES)?;
    parse_ics(&body)
}

pub(crate) fn read_bounded_utf8(body: &mut ureq::Body, limit: u64) -> Result<String, IcsError> {
    let reader = body.as_reader();
    let mut limited = reader.take(limit.saturating_add(1));
    let mut bytes = Vec::new();
    limited
        .read_to_end(&mut bytes)
        .map_err(|err| IcsError::Http(err.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(IcsError::ResponseTooLarge { limit });
    }
    String::from_utf8(bytes).map_err(|err| IcsError::Http(format!("invalid utf-8 body: {err}")))
}

#[derive(Default)]
struct EventBuilder {
    uid: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    dtstart: Option<IcsDateTime>,
    dtend: Option<IcsDateTime>,
    rrule: Option<RRuleSpec>,
    exdates: Vec<IcsDateTime>,
    priority: Option<u8>,
    status: Option<IcsEventStatus>,
    categories: Vec<String>,
    location: Option<String>,
}

impl EventBuilder {
    fn finish(self, fallback_seq: u64) -> Result<IcsEvent, IcsError> {
        let dtstart = self.dtstart.ok_or(IcsError::MissingProperty {
            component: "VEVENT",
            property: "DTSTART",
        })?;
        let mut rrule = self.rrule;
        if let Some(spec) = rrule.as_mut() {
            for ex in &self.exdates {
                let date = ex.civil_date();
                if !spec.exdates.contains(&date) {
                    spec.exdates.push(date);
                }
            }
        }
        Ok(IcsEvent {
            uid: self
                .uid
                .unwrap_or_else(|| format!("ecclesia-imported-event-{fallback_seq}")),
            summary: self.summary.unwrap_or_default(),
            description: self.description,
            dtstart,
            dtend: self.dtend,
            rrule,
            exdates: self.exdates,
            priority: self.priority,
            status: self.status,
            categories: self.categories,
            location: self.location,
        })
    }
}

#[derive(Default)]
struct TodoBuilder {
    uid: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    dtstart: Option<IcsDateTime>,
    due: Option<IcsDateTime>,
    rrule: Option<RRuleSpec>,
    exdates: Vec<IcsDateTime>,
    priority: Option<u8>,
    status: Option<IcsTodoStatus>,
    categories: Vec<String>,
}

impl TodoBuilder {
    fn finish(self, fallback_seq: u64) -> Result<IcsTodo, IcsError> {
        let mut rrule = self.rrule;
        if let Some(spec) = rrule.as_mut() {
            for ex in &self.exdates {
                let date = ex.civil_date();
                if !spec.exdates.contains(&date) {
                    spec.exdates.push(date);
                }
            }
        }
        Ok(IcsTodo {
            uid: self
                .uid
                .unwrap_or_else(|| format!("ecclesia-imported-todo-{fallback_seq}")),
            summary: self.summary.unwrap_or_default(),
            description: self.description,
            dtstart: self.dtstart,
            due: self.due,
            rrule,
            exdates: self.exdates,
            priority: self.priority,
            status: self.status,
            categories: self.categories,
        })
    }
}

struct ContentLine {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl ContentLine {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

fn apply_event_property(ev: &mut EventBuilder, prop: &ContentLine) -> Result<(), IcsError> {
    match prop.name.as_str() {
        "UID" => ev.uid = Some(prop.value.trim().to_owned()),
        "SUMMARY" => ev.summary = Some(unescape_ics_text(&prop.value)),
        "DESCRIPTION" => ev.description = Some(unescape_ics_text(&prop.value)),
        "DTSTART" => ev.dtstart = Some(parse_ics_datetime(&prop.value, prop, "DTSTART")?),
        "DTEND" => ev.dtend = Some(parse_ics_datetime(&prop.value, prop, "DTEND")?),
        "RRULE" => {
            let spec =
                RRuleSpec::parse_rfc5545(&prop.value).map_err(|err| IcsError::InvalidProperty {
                    property: "RRULE".to_owned(),
                    reason: err.to_string(),
                })?;
            ev.rrule = Some(spec);
        }
        "EXDATE" => {
            for item in prop.value.split(',').filter(|s| !s.trim().is_empty()) {
                ev.exdates.push(parse_ics_datetime(item, prop, "EXDATE")?);
            }
        }
        "PRIORITY" => ev.priority = Some(parse_ics_priority(&prop.value)?),
        "STATUS" => ev.status = Some(IcsEventStatus::parse(&prop.value)),
        "CATEGORIES" => parse_categories_into(&prop.value, &mut ev.categories),
        "LOCATION" => ev.location = Some(unescape_ics_text(&prop.value)),
        _ => {}
    }
    Ok(())
}

fn apply_todo_property(todo: &mut TodoBuilder, prop: &ContentLine) -> Result<(), IcsError> {
    match prop.name.as_str() {
        "UID" => todo.uid = Some(prop.value.trim().to_owned()),
        "SUMMARY" => todo.summary = Some(unescape_ics_text(&prop.value)),
        "DESCRIPTION" => todo.description = Some(unescape_ics_text(&prop.value)),
        "DTSTART" => todo.dtstart = Some(parse_ics_datetime(&prop.value, prop, "DTSTART")?),
        "DUE" => todo.due = Some(parse_ics_datetime(&prop.value, prop, "DUE")?),
        "RRULE" => {
            let spec =
                RRuleSpec::parse_rfc5545(&prop.value).map_err(|err| IcsError::InvalidProperty {
                    property: "RRULE".to_owned(),
                    reason: err.to_string(),
                })?;
            todo.rrule = Some(spec);
        }
        "EXDATE" => {
            for item in prop.value.split(',').filter(|s| !s.trim().is_empty()) {
                todo.exdates.push(parse_ics_datetime(item, prop, "EXDATE")?);
            }
        }
        "PRIORITY" => todo.priority = Some(parse_ics_priority(&prop.value)?),
        "STATUS" => todo.status = Some(IcsTodoStatus::parse(&prop.value)),
        "CATEGORIES" => parse_categories_into(&prop.value, &mut todo.categories),
        _ => {}
    }
    Ok(())
}

fn unfold_ics_lines(input: &str) -> Vec<String> {
    let stripped = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut unfolded: Vec<String> = Vec::new();
    for raw_line in stripped.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(cont) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t'))
            && let Some(prev) = unfolded.last_mut()
        {
            prev.push_str(cont);
            continue;
        }
        unfolded.push(line.to_owned());
    }
    unfolded
}

fn parse_content_line(line: &str) -> Option<ContentLine> {
    // Locate the first unquoted ':'.
    let mut in_quotes = false;
    let mut colon_idx = None;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon_idx = Some(idx);
                break;
            }
            _ => {}
        }
    }
    let idx = colon_idx?;
    let header = &line[..idx];
    let value = line[idx + 1..].to_owned();

    let mut segments = split_unquoted(header, ';');
    let name = segments.next()?.trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }

    let mut params = Vec::new();
    for seg in segments {
        if let Some((k, v)) = seg.split_once('=') {
            let key = k.trim().to_ascii_uppercase();
            let val = v.trim().trim_matches('"').to_owned();
            params.push((key, val));
        }
    }

    Some(ContentLine {
        name,
        params,
        value,
    })
}

fn split_unquoted(input: &str, delim: char) -> std::vec::IntoIter<&str> {
    let mut parts = Vec::new();
    let mut in_quotes = false;
    let mut start = 0;
    for (idx, ch) in input.char_indices() {
        if ch == '"' {
            in_quotes = !in_quotes;
        } else if ch == delim && !in_quotes {
            parts.push(&input[start..idx]);
            start = idx + ch.len_utf8();
        }
    }
    parts.push(&input[start..]);
    parts.into_iter()
}

fn parse_ics_priority(raw: &str) -> Result<u8, IcsError> {
    let val = raw
        .trim()
        .parse::<u8>()
        .map_err(|_| IcsError::InvalidProperty {
            property: "PRIORITY".to_owned(),
            reason: format!("expected 0..=9, got '{raw}'"),
        })?;
    if val > 9 {
        return Err(IcsError::InvalidProperty {
            property: "PRIORITY".to_owned(),
            reason: format!("priority {val} out of RFC 5545 range 0..=9"),
        });
    }
    Ok(val)
}

fn parse_categories_into(raw: &str, out: &mut Vec<String>) {
    let mut current = String::new();
    let mut escaped = false;
    for ch in raw.chars() {
        if escaped {
            match ch {
                'n' | 'N' => current.push('\n'),
                other => current.push(other),
            }
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ',' {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_owned());
            }
            current.clear();
        } else {
            current.push(ch);
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        out.push(trimmed.to_owned());
    }
}

fn parse_ics_datetime(
    raw: &str,
    prop: &ContentLine,
    prop_name: &str,
) -> Result<IcsDateTime, IcsError> {
    let trimmed = raw.trim();
    let is_date_param = prop
        .param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"));

    if is_date_param || trimmed.len() == 8 {
        let date = parse_compact_date(trimmed).ok_or_else(|| IcsError::InvalidProperty {
            property: prop_name.to_owned(),
            reason: format!("invalid YYYYMMDD date '{trimmed}'"),
        })?;
        return Ok(IcsDateTime::Date(date));
    }

    let (core, is_utc) = match trimmed
        .strip_suffix('Z')
        .or_else(|| trimmed.strip_suffix('z'))
    {
        Some(rest) => (rest, true),
        None => (trimmed, false),
    };

    let (date_part, time_part) = core
        .split_once('T')
        .or_else(|| core.split_once('t'))
        .ok_or_else(|| IcsError::InvalidProperty {
            property: prop_name.to_owned(),
            reason: format!("expected YYYYMMDDTHHMMSS, got '{trimmed}'"),
        })?;

    let date = parse_compact_date(date_part).ok_or_else(|| IcsError::InvalidProperty {
        property: prop_name.to_owned(),
        reason: format!("invalid date component '{date_part}'"),
    })?;
    let time = parse_compact_time(time_part).ok_or_else(|| IcsError::InvalidProperty {
        property: prop_name.to_owned(),
        reason: format!("invalid time component '{time_part}'"),
    })?;
    let local = date.at_time(time);

    if is_utc {
        return Ok(IcsDateTime::Utc(floating_utc_to_instant(local)));
    }

    if let Some(tzid) = prop.param("TZID") {
        let canonical = resolve_timezone_alias(tzid).unwrap_or_else(|| tzid.to_owned());
        let zdt =
            ZonedDateTime::try_new(local, canonical).map_err(|err| IcsError::InvalidProperty {
                property: prop_name.to_owned(),
                reason: err.to_string(),
            })?;
        return Ok(IcsDateTime::Zoned(zdt));
    }

    Ok(IcsDateTime::Floating(local))
}

fn parse_compact_date(s: &str) -> Option<CivilDate> {
    if s.len() != 8 || !s.is_ascii() {
        return None;
    }
    let year = s[0..4].parse::<i32>().ok()?;
    let month = s[4..6].parse::<u8>().ok()?;
    let day = s[6..8].parse::<u8>().ok()?;
    CivilDate::try_new(year, month, day).ok()
}

fn parse_compact_time(s: &str) -> Option<CivilTime> {
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let hour = s[0..2].parse::<u8>().ok()?;
    let minute = s[2..4].parse::<u8>().ok()?;
    let second = s[4..6].parse::<u8>().ok()?;
    CivilTime::try_new(hour, minute, second).ok()
}

pub(crate) fn floating_utc_to_instant(local: FloatingLocal) -> AbsoluteInstant {
    let day_ms = local.date().to_epoch_days().saturating_mul(MILLIS_PER_DAY);
    let sec_ms = i64::from(local.time().seconds_since_midnight()).saturating_mul(1_000);
    AbsoluteInstant::from_utc_ms(day_ms.saturating_add(sec_ms))
}

pub(crate) fn utc_instant_to_floating(instant: AbsoluteInstant) -> FloatingLocal {
    if let Ok(reading) = convert_instant(instant, "UTC") {
        return reading.local;
    }
    let ms = instant.utc_ms();
    let days = ms.div_euclid(MILLIS_PER_DAY);
    let rem_secs = (ms.rem_euclid(MILLIS_PER_DAY) / 1_000) as u32;
    let date = CivilDate::from_epoch_days(days);
    let hour = (rem_secs / 3_600) as u8;
    let minute = ((rem_secs % 3_600) / 60) as u8;
    let second = (rem_secs % 60) as u8;
    FloatingLocal {
        year: date.year,
        month: date.month,
        day: date.day,
        hour,
        minute,
        second,
    }
}

fn format_ics_datetime_line(prop_name: &str, value: &IcsDateTime) -> String {
    match value {
        IcsDateTime::Date(d) => {
            format!(
                "{prop_name};VALUE=DATE:{:04}{:02}{:02}",
                d.year, d.month, d.day
            )
        }
        IcsDateTime::Floating(l) => format!(
            "{prop_name}:{:04}{:02}{:02}T{:02}{:02}{:02}",
            l.year, l.month, l.day, l.hour, l.minute, l.second
        ),
        IcsDateTime::Utc(inst) => {
            let l = utc_instant_to_floating(*inst);
            format!(
                "{prop_name}:{:04}{:02}{:02}T{:02}{:02}{:02}Z",
                l.year, l.month, l.day, l.hour, l.minute, l.second
            )
        }
        IcsDateTime::Zoned(zdt) => {
            let l = zdt.local;
            format!(
                "{prop_name};TZID={}:{:04}{:02}{:02}T{:02}{:02}{:02}",
                zdt.tz_id, l.year, l.month, l.day, l.hour, l.minute, l.second
            )
        }
    }
}

fn escape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn fold_ics_line(line: &str, out: &mut String) {
    if line.len() <= MAX_OCTETS_PER_LINE {
        out.push_str(line);
        return;
    }

    let mut current_bytes = 0_usize;
    let mut limit = MAX_OCTETS_PER_LINE;
    for ch in line.chars() {
        let ch_len = ch.len_utf8();
        if current_bytes + ch_len > limit && current_bytes > 0 {
            let _ = write!(out, "\r\n ");
            current_bytes = 0;
            // Leading space occupies 1 octet on continuation lines.
            limit = MAX_OCTETS_PER_LINE - 1;
        }
        out.push(ch);
        current_bytes += ch_len;
    }
}
