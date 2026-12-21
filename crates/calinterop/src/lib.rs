//! Privacy-first RFC 5545 iCalendar, CalDAV two-way sync, third-party migration
//! importers/exporters, and Ecclesia Suite deep-link codecs (Phase 7).

pub mod caldav;
pub mod deeplink;
pub mod ics;
pub mod importers;
pub mod net;

use serde::{Deserialize, Serialize};

pub use caldav::{
    CalDavClient, CalDavConfig, CalDavError, CalDavProvider, CalendarCollection, CalendarObject,
    DeletePrecondition, PutPrecondition,
};
pub use deeplink::{DeepLinkAction, DeepLinkError, build_deep_link, parse_deep_link};
pub use ics::{
    IcsCalendar, IcsDateTime, IcsError, IcsEvent, IcsEventStatus, IcsTodo, IcsTodoStatus,
    fetch_ics_subscription, fetch_ics_subscription_with_policy, generate_ics,
    ics_event_to_time_block, ics_todo_to_rich_task, parse_ics, rich_task_to_ics_todo,
    time_block_to_ics_event,
};
pub use importers::{
    ExportedTimeBlock, HabitImportResult, ImportError, TaskPaperImportResult, TickTickImportResult,
    TodoistImportResult, WorkspaceExportBundle, export_bundle_ics, export_bundle_json,
    import_bundle_json, import_habit_json, import_taskpaper, import_ticktick_csv,
    import_todoist_csv,
};
pub use net::{MAX_RESPONSE_BYTES, NetError, NetworkPolicy, validate_outbound_url};

/// Supported calendar and migration import formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ImportFormat {
    /// Standard RFC 5545 iCalendar (`.ics`).
    Ics,
    /// Todoist CSV export.
    Todoist,
    /// TickTick backup CSV export.
    TickTick,
    /// Streakpaper / Loop Habit Tracker JSON export.
    HabitJson,
    /// Plain-text indented TaskPaper outline.
    TaskPaper,
    /// Things 3 TaskPaper-compatible export.
    Things,
    /// OmniFocus TaskPaper-compatible export.
    OmniFocus,
}
