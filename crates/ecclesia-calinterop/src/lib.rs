//! Privacy-first ICS/CalDAV interoperability and third-party task/habit importers (Phase 7).

/// Supported calendar and migration import formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImportFormat {
    /// Standard RFC 5545 iCalendar (`.ics`).
    Ics,
    /// Todoist CSV/JSON export.
    Todoist,
    /// TickTick backup CSV export.
    TickTick,
    /// Streakpaper / Loop Habit Tracker JSON export.
    HabitJson,
}
