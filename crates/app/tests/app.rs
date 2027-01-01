//! Deep End-to-End Headless NSH v0.9 UI tests for Ecclesia Time Planner v3.
//!
//! Covers every v3 workspace and workflow:
//! - Today default view, 7-day strip, Focus Scene Card, pending tasks, mini habits
//! - Collapsible sidebar (`PanelLeft` and `Ctrl+B`), Search Command Palette (`Ctrl+K`)
//! - Tasks NLP quick-add, status filters, and project filtering
//! - Calendar Week & Month modes
//! - Habits 7-day check grid and live streak increments
//! - Focus Studio mode switcher, deterministic `Clock::manual()` countdown,
//!   immersive mode, and ambient sound selection
//! - Time Log concurrent counters (`Now` + `Same start as first counter`),
//!   Entries list, and 9-column Timesheet matrix
//! - Timers countdowns and centisecond Stopwatch laps
//! - World Clock offline city search, city add/remove, and Day/Night terminator toggle
//! - Reminders 6 types, Next Up Spotlight, Mini Calendar, Add, Complete, and Skip
//! - Reports weekly bar chart, project meters, and CSV export
//! - Settings: all 10 themes, 6 tickmark styles, 21-icon App Icon picker (with
//!   `WorldClockNumbered` default and zero unnumbered `v1_` duplicates),
//!   12h/24h format, alert sound toggle, and Clear/Restore demo workspace.

use std::time::{Duration, SystemTime};

use ecclesia_time_platform::{ALL_APP_ICONS, AppIconId};
use nsh_engine::{Clock, EngineConfig, Points, Root, Size};
use nsh_testing::Headless;

/// Deterministic desktop boot anchored at 2026-12-15 12:00:00 UTC (Tuesday).
fn start_desktop() -> Headless {
    Headless::start(EngineConfig {
        viewport: Size::new(Points(1280.0), Points(840.0)),
        clock: Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_336_000)),
        ..EngineConfig::new(Root::of::<ecclesia_time_app::App>())
    })
    .expect("headless engine must boot cleanly")
}

#[test]
fn today_sidebar_search_tasks_calendar_habits_and_reports() -> Result<(), String> {
    let mut app = start_desktop();
    let gone_timeout = Duration::from_secs(2);

    // 1. Default Today view: Schedule, Sunday-to-Saturday Day Vessels strip, Focus Scene Card, pending tasks, mini habits.
    app.wait_for("Schedule")?;
    app.wait_for("SUN")?;
    app.wait_for("SAT")?;
    app.wait_for("Focus timer")?;
    app.wait_for("25:00")?;
    app.wait_for("Illustrated | Mountain Valley")?;
    app.wait_for("Literature review")?;
    app.wait_for("Organize research notes")?;
    app.wait_for("High")?;
    app.wait_for("RRULE")?;
    app.wait_for("text:/2\\/3 subtasks/")?;
    app.wait_for("1/5")?;
    app.wait_for("Read for 20 minutes")?;
    app.wait_for("text:/Until Thesis Defense/")?;
    app.wait_for("text:/workdays/")?;

    // Add a second milestone from Today's Milestone card and confirm it displays.
    app.press("label:Add milestone")?;
    app.wait_for("New milestone")?;
    app.type_text("text:e.g. Thesis Defense", "Paper Submission")?;
    app.press("role:dialog >> Add milestone")?;
    app.wait_for("text:/Until Paper Submission/")?;

    // Step scene manually and verify automatic 5s slideshow loop swaps on Today/Home.
    app.press("label:Next scene")?;
    app.wait_for("Illustrated | Savanna Giraffes")?;
    app.press("label:Scene slideshow loop")?;
    app.wait_for("5s")?;
    app.fast_forward(Duration::from_secs(6))?;
    app.wait_for("Illustrated | Misty Cedar Elk")?;
    app.press("label:Previous scene")?;
    app.wait_for("Illustrated | Savanna Giraffes")?;

    // Toggle a pending task on Today and confirm count badge updates (`1/5` -> `2/5` -> `1/5`).
    app.press("label:Complete Organize research notes")?;
    app.wait_for("2/5")?;
    app.press("label:Reopen Organize research notes")?;
    app.wait_for("1/5")?;

    // Toggle a mini habit on Today.
    app.press("label:Toggle habit Take a walk")?;
    app.press("label:Toggle habit Take a walk")?;

    // 7-day strip week navigation shifts away from Today and returns cleanly.
    app.press("label:Next week")?;
    app.wait_for("Tuesday")?;
    app.press("label:Previous week")?;
    app.wait_for("Today")?;

    // 2. Collapsible sidebar via PanelLeft icon button and Ctrl/Cmd+B.
    app.press("label:Toggle sidebar")?;
    app.wait_for_gone("TIME TOOLS", gone_timeout)?;
    app.press("label:Toggle sidebar")?;
    app.wait_for("TIME TOOLS")?;

    app.press_key("mod+b")?;
    app.wait_for_gone("TIME TOOLS", gone_timeout)?;
    app.press_key("mod+b")?;
    app.wait_for("TIME TOOLS")?;

    // 3. Search Command Palette (Ctrl/Cmd+K): filter and jump directly to Reports.
    app.press_key("mod+k")?;
    app.wait_for("Find a task or command")?;
    app.press_key("escape")?;
    app.wait_for_gone("Find a task or command", gone_timeout)?;

    app.press_key("mod+k")?;
    app.wait_for("Find a task or command")?;
    app.type_text("text:Find a task or command", "Reports")?;
    app.press("role:dialog >> label:Reports")?;
    app.wait_for("Time logged")?;
    app.wait_for("By project")?;
    app.wait_for("Parallel sessions count separately.")?;
    app.press("Export CSV")?;
    app.wait_for("text:/Exported .* weekly entries as CSV to clipboard/")?;

    // 4. Tasks workspace: NLP quick-add, status filters, Date/Time picker + AM/PM dialog, Clear tasks + Undo, and sidebar project filter.
    app.press("label:Tasks")?;
    app.wait_for("Add a task, e.g. Review draft tomorrow at 2pm for 45m")?;
    app.type_text(
        "label:Quick task",
        "Verify v3 milestones tomorrow at 2pm for 45m",
    )?;
    app.press("Add")?;
    app.wait_for("Verify v3 milestones")?;

    // Open New task dialog -> exercise interactive Date Picker + AM/PM toggle + Time Picker.
    app.press("New task")?;
    app.wait_for("Start time")?;
    app.type_text("text:Task name", "Afternoon planning session")?;
    app.press("role:dialog >> label:Open date picker")?;
    app.press("role:dialog >> label:Pick date 2026-12-17")?;
    app.press("role:dialog >> label:Select PM")?;
    app.press("role:dialog >> label:Open time picker")?;
    app.press("role:dialog >> label:Hour 3")?;
    app.press("role:dialog >> label:Minute 15")?;
    app.press("role:dialog >> label:Close time picker")?;
    app.wait_for("text:/Scheduled from 3:15 PM/")?;
    app.press("Add task")?;
    app.wait_for("Afternoon planning session")?;

    // Clear all tasks with confirmation and verify Undo restores them cleanly.
    app.press("Clear tasks")?;
    app.wait_for("Clear all tasks?")?;
    app.press("Clear all tasks")?;
    app.wait_for("All tasks cleared")?;
    app.press("Undo")?;
    app.wait_for("Verify v3 milestones")?;

    app.press("label:Today >> nth=1")?;
    app.wait_for("Organize research notes")?;
    app.wait_for("label:Collapse completed tasks for today")?;
    app.press("label:Unscheduled")?;
    app.wait_for("Organize research notes")?;
    app.press("label:Completed")?;
    app.wait_for("Morning planning")?;
    app.press("label:Open")?;
    app.wait_for("Verify v3 milestones")?;

    // Collapsible sidebar project folders: fold Academic and expand it back.
    app.press("label:Academic folder, expanded")?;
    app.wait_for_gone("label:Research", gone_timeout)?;
    app.press("label:Academic folder, collapsed")?;
    app.wait_for("label:Research")?;

    // Project filter via sidebar + reset via All projects button.
    app.press("label:Research")?;
    app.wait_for("All projects")?;
    app.wait_for("Literature review")?;
    app.press("All projects")?;
    app.wait_for_gone("All projects", gone_timeout)?;

    // Create a new project with an explicit color tone and custom icon from the 48-icon dropdown.
    app.press("label:New project or folder")?;
    app.press("New project")?;
    app.wait_for("Create project")?;
    app.type_text("text:Project name", "Engineering")?;
    app.press("role:dialog >> label:Sky")?;
    app.press("role:dialog >> label:Choose project icon")?;
    app.wait_for("label:Project icon Code")?;
    app.press("label:Project icon Code")?;
    app.press("Create project")?;
    app.wait_for("Project created")?;
    app.wait_for("label:Engineering")?;
    app.press("All projects")?;
    app.wait_for_gone("All projects", gone_timeout)?;

    // 5. Calendar workspace: Week and Month modes + stepping.
    app.press("label:Calendar")?;
    app.wait_for("Week")?;
    app.wait_for("Month")?;
    app.press("label:Month")?;
    app.press("label:Next")?;
    app.press("label:Previous")?;
    app.press("text:Today >> nth=1")?;
    app.press("label:Week")?;

    // 6. Habits workspace: 7-day grid, live streak increment, and counter habit with per-habit color + start/end schedule.
    app.press("label:Habits")?;
    app.wait_for("Streak")?;
    app.wait_for("Take a walk")?;
    app.wait_for("Daily reflection")?;
    // Seeded "Take a walk" is unchecked today (streak 2d); checking today increments to 3d.
    app.wait_for("2d")?;
    app.press("label:Take a walk Tuesday, December 15, 2026")?;
    app.wait_for("3d >> nth=1")?;

    // Create a Counter-based habit with custom hex color and start/end date & time.
    app.press("New habit")?;
    app.wait_for("Habit type")?;
    app.type_text("text:Daily habit", "Drink water")?;
    app.press("role:dialog >> label:Counter")?;
    app.type_text("text:e.g. glasses, pages", "glasses")?;
    app.press("role:dialog >> label:Habit color Clay")?;
    app.press("role:dialog >> label:Habit color Custom")?;
    app.wait_for("label:Custom color hex")?;
    app.type_text("label:Custom color hex", "#00897B")?;
    app.press("label:Done choosing custom color")?;
    app.type_text("role:dialog >> text:YYYY-MM-DD >> nth=0", "2026-12-14")?;
    app.type_text("role:dialog >> text:07:00", "07:30")?;
    app.type_text("role:dialog >> text:YYYY-MM-DD", "2026-12-31")?;
    app.type_text("role:dialog >> text:21:00", "21:00")?;
    app.press("Save habit")?;
    app.wait_for("Drink water")?;
    app.wait_for("text:/Target 8 glasses \\/ day/")?;
    app.press("label:Drink water Tuesday, December 15, 2026")?;
    app.wait_for("1/8")?;
    Ok(())
}

#[test]
fn focus_studio_and_time_log_concurrent_counters_and_timesheet() -> Result<(), String> {
    let mut app = start_desktop();
    let gone_timeout = Duration::from_secs(2);
    app.wait_for("Schedule")?;

    // 1. Focus Studio: mode switch, deterministic countdown, ambient sound, immersive toggle.
    app.press("label:Focus")?;
    app.wait_for("25:00")?;

    app.press("label:Short break")?;
    app.wait_for("05:00")?;
    app.press("label:Long break")?;
    app.wait_for("15:00")?;
    app.press("label:Flowtime")?;
    app.wait_for("00:00")?;
    app.wait_for("Adaptive break: 5m")?;
    app.press("label:Focus >> nth=1")?;
    app.wait_for("25:00")?;

    app.press("label:Start focus")?;
    app.wait_for("Pause")?;
    app.fast_forward(Duration::from_secs(5 * 60))?;
    app.wait_for("text:/^(19:5[0-9]|20:00)$/")?;

    // Interactive Sound Mixer dialog (noise layer + binaural brainwave band).
    app.press("label:Ambient sound")?;
    app.wait_for("Brown noise")?;
    app.wait_for("Alpha 10 Hz")?;
    app.press("label:Brown noise")?;
    app.press("label:Beta 16 Hz")?;
    app.press("Done")?;
    app.wait_for("Sound | Brown noise")?;
    app.wait_for("Beta 16 Hz")?;
    app.press("label:Ambient sound")?;
    app.press("label:Off")?;
    app.press("Done")?;
    app.wait_for("Sound | Off")?;

    // Immersive fullscreen toggle hides sidebar; Exit immersive view restores it.
    app.press("label:Immersive view")?;
    app.wait_for_gone("TIME TOOLS", gone_timeout)?;
    app.press("label:Exit immersive view")?;
    app.wait_for("TIME TOOLS")?;

    // Finish and log session opens the "Finish session?" confirmation with task-complete option.
    app.press("label:Finish and log session")?;
    app.wait_for("Finish session?")?;
    app.wait_for("Save and complete task")?;
    app.press("Save time")?;
    app.wait_for("25:00")?;

    // Focus Timer duration dialog: Hours / Minutes / Seconds + multi-hour 2h preset scales dial cleanly.
    app.press("Duration")?;
    app.wait_for("Hours")?;
    app.wait_for("Minutes")?;
    app.wait_for("Seconds")?;
    app.press("2h")?;
    app.wait_for("Total: 2h 00m 00s")?;
    app.press("Apply")?;
    app.wait_for("02:00:00")?;
    app.wait_for("110")?;

    // 2. Time Log: concurrent counters (Now + Same start as first counter), Entries & Timesheet.
    app.press("label:Time log")?;
    app.wait_for("logged this week")?;
    app.wait_for("Start a counter for a task or enter a past session.")?;

    // Start first running counter.
    app.press("Track time")?;
    app.wait_for("What are you working on?")?;
    app.type_text("text:What are you working on?", "Architecture review")?;
    app.press("Start counter")?;
    app.wait_for("Architecture review")?;

    app.fast_forward(Duration::from_secs(2 * 60))?;

    // Start second concurrent counter synced to first counter's start time.
    app.press("Track time")?;
    app.wait_for("Same start as first counter")?;
    app.type_text("text:What are you working on?", "Docs sync")?;
    app.press("label:Same start as first counter")?;
    app.press("Start counter")?;
    app.wait_for("Docs sync")?;
    app.wait_for("Stop all")?;

    // Stop all saves both sessions into weekly Entries.
    app.press("Stop all")?;
    app.wait_for("Start a counter for a task or enter a past session.")?;
    app.wait_for("Architecture review")?;
    app.wait_for("Docs sync")?;

    // Switch between Entries and 9-column Timesheet matrix.
    app.press("label:Timesheet")?;
    app.wait_for("Select a cell to add time. Use Entries to edit an existing log.")?;
    app.wait_for("Total")?;
    app.press("label:Entries")?;
    app.wait_for("Architecture review")?;
    Ok(())
}

#[test]
fn timers_countdown_stopwatch_laps_and_world_clock_offline_atlas() -> Result<(), String> {
    let mut app = start_desktop();
    let gone_timeout = Duration::from_secs(2);
    app.wait_for("Schedule")?;

    // 1. Timers: Countdown progression and Reset.
    app.press("label:Timers")?;
    app.wait_for("Tea break")?;
    app.wait_for("05:00")?;
    app.wait_for("Reading")?;
    app.wait_for("20:00")?;

    app.press("label:Start >> nth=0")?;
    app.fast_forward(Duration::from_secs(60))?;
    app.wait_for("text:/^(03:5[0-9]|04:00)$/")?;
    app.press("label:Pause >> nth=0")?;
    app.press("label:Reset timer >> nth=0")?;
    app.wait_for("05:00")?;

    // 2. Stopwatch: Start, record multiple laps, pause, reset.
    app.press("label:Stopwatch")?;
    app.wait_for("00:00:00.00")?;
    app.press("label:Start")?;
    app.fast_forward(Duration::from_secs(3))?;
    app.press("label:Record lap")?;
    app.wait_for("Lap 1")?;
    app.fast_forward(Duration::from_secs(2))?;
    app.press("label:Record lap")?;
    app.wait_for("Lap 2")?;
    app.press("label:Pause")?;
    app.press("label:Reset stopwatch")?;
    app.wait_for("00:00:00.00")?;

    // 3. World Clock: offline city search, live seconds digital readout, add/remove city, Day/Night shading toggle.
    app.press("label:World clock")?;
    app.wait_for("New York")?;
    app.wait_for("London")?;
    app.wait_for("Lagos")?;
    app.wait_for("Tokyo")?;
    app.wait_for("text:/\\d{1,2}:\\d{2}:\\d{2}\\s*(AM|PM)/")?;
    app.wait_for("Day and night")?;

    // Toggle Day and Night solar terminator shading off and back on.
    app.press("label:Toggle day and night shading")?;
    app.press("label:Toggle day and night shading")?;

    // Offline city search: empty / whitespace input must NOT show the browse list;
    // results appear only while typing a real query and disappear immediately once a city is selected.
    app.wait_for_gone("Shanghai", gone_timeout)?;
    app.type_text("label:Search and add a city", "   ")?;
    app.wait_for_gone("Shanghai", gone_timeout)?;
    app.type_text("label:Search and add a city", "Dublin, Ireland")?;
    app.wait_for("text:/smaller towns optional/")?;
    app.press("label:Add Dublin, Leinster, Ireland")?;
    app.wait_for("label:Remove Dublin")?;
    app.wait_for_gone("label:Add Dublin, Leinster, Ireland", gone_timeout)?;
    app.wait_for_gone("text:/smaller towns optional/", gone_timeout)?;

    // Adding a second city in the same IANA timezone (Boston alongside New York, both America/New_York)
    // must add it cleanly to the bottom shelf rather than silently rejecting it by timezone.
    app.type_text("label:Search and add a city", "Boston, Massachusetts")?;
    app.press("label:Add Boston, Massachusetts, United States")?;
    app.wait_for("label:Remove Boston")?;
    app.wait_for("label:Remove New York")?;
    app.wait_for_gone(
        "label:Add Boston, Massachusetts, United States",
        gone_timeout,
    )?;
    app.wait_for_gone("text:/smaller towns optional/", gone_timeout)?;

    // Adding a second city in the same IANA timezone (Warri alongside Lagos, both Africa/Lagos)
    // while the clock is actively ticking must NOT lose clicks or reject by timezone.
    app.type_text("label:Search and add a city", "warri")?;
    app.wait_for("label:Add Warri, Delta, Nigeria")?;
    app.fast_forward(Duration::from_millis(500))?;
    app.press("label:Add Warri, Delta, Nigeria")?;
    app.wait_for("label:Remove Warri")?;
    app.wait_for("label:Remove Lagos")?;
    app.wait_for_gone("label:Add Warri, Delta, Nigeria", gone_timeout)?;
    app.wait_for_gone("text:/smaller towns optional/", gone_timeout)?;

    // Remove Warri, Boston, and Dublin cleanly.
    app.press("label:Remove Warri")?;
    app.wait_for_gone("label:Remove Warri", gone_timeout)?;
    app.press("label:Remove Boston")?;
    app.wait_for_gone("label:Remove Boston", gone_timeout)?;
    app.press("label:Remove Dublin")?;
    app.wait_for_gone("label:Remove Dublin", gone_timeout)?;
    Ok(())
}

#[test]
fn reminders_six_types_spotlight_mini_calendar_add_complete_and_skip() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Schedule")?;

    app.press("label:Reminders")?;
    app.wait_for("Next up")?;
    app.wait_for("Keep the planner open and active to receive alerts.")?;
    app.wait_for("All dates")?;
    app.wait_for("Stretch break")?;
    app.wait_for("Research group meeting")?;
    app.wait_for("Submit chapter draft")?;
    app.wait_for("Maya's birthday")?;
    app.wait_for("Renew library books")?;
    app.wait_for("Wedding anniversary")?;

    // Exercise all 6 reminder type filter chips + All types.
    for (chip, expected) in [
        ("label:Alarm", "Stretch break"),
        ("label:Event", "Research group meeting"),
        ("label:Task", "Submit chapter draft"),
        ("label:Birthday", "Maya's birthday"),
        ("label:Reminder", "Renew library books"),
        ("label:Anniversary", "Wedding anniversary"),
    ] {
        app.press(chip)?;
        app.wait_for(expected)?;
    }
    app.press("label:All types")?;

    // Mini calendar date filter: Today -> All dates.
    app.press("text:Today >> nth=2")?;
    app.wait_for("label:Show all dates")?;
    app.press("label:All dates")?;

    // Add a new birthday via Month dropdown + additional custom Month/Day/Time notification.
    app.press("New reminder")?;
    app.wait_for("Remind me about")?;
    app.press("role:dialog >> label:Birthday")?;
    app.type_text("text:Whose birthday?", "David")?;
    app.press("role:dialog >> label:Month")?;
    app.press("April")?;
    app.wait_for("text:/April/")?;
    app.press("role:dialog >> label:Add notification")?;
    app.wait_for("Custom date & time")?;
    app.press("role:dialog >> label:Notification month")?;
    app.press("March")?;
    app.type_text("role:dialog >> label:Notification day", "25")?;
    app.type_text("role:dialog >> label:Notification time", "2:30 PM")?;
    app.wait_for("text:/Mar 25/")?;
    app.press("Save reminder")?;
    app.wait_for("David's birthday")?;

    // Add a standard reminder, complete it, and confirm it moves to Completed tab.
    app.press("New reminder")?;
    app.wait_for("Remind me about")?;
    app.type_text("text:Remind me about", "Quarterly Planning")?;
    app.press("Save reminder")?;
    app.wait_for("Quarterly Planning")?;

    // Complete the newly added reminder and confirm it moves to Completed tab.
    app.press("label:Complete Quarterly Planning")?;
    app.press("label:Completed")?;
    app.wait_for("Quarterly Planning")?;

    // Return to Upcoming and skip the current occurrence of a repeating reminder.
    app.press("label:Upcoming")?;
    app.press("label:Skip this occurrence of Stretch break")?;
    app.wait_for("Occurrence skipped")?;

    // Clear all reminders with confirmation and verify Undo restores them.
    app.press("Clear reminders")?;
    app.wait_for("Clear all reminders?")?;
    app.press("Clear all reminders")?;
    app.wait_for("All reminders cleared")?;
    app.press("Undo")?;
    app.wait_for("Maya's birthday")?;
    Ok(())
}

#[test]
fn settings_ten_themes_six_tickmarks_app_icons_and_workspace_reset() -> Result<(), String> {
    // Platform contract assertions: WorldClockNumbered is default, 21 icons total, zero v1_ duplicates.
    assert_eq!(AppIconId::default(), AppIconId::WorldClockNumbered);
    assert_eq!(ALL_APP_ICONS.len(), 24);
    assert_eq!(ALL_APP_ICONS[0], AppIconId::WorldClockNumbered);
    assert!(AppIconId::WorldClockNumbered.is_default());
    for icon in ALL_APP_ICONS {
        let slug = icon.slug();
        assert!(
            !slug.contains("v1_") && !slug.contains("v1-"),
            "unexpected unnumbered v1 duplicate slug: {slug}"
        );
    }

    let mut app = start_desktop();
    app.wait_for("Schedule")?;

    app.press("label:Settings")?;
    app.wait_for("Preferences for this workspace")?;
    app.wait_for("Appearance")?;
    app.wait_for("Tickmark style")?;
    app.wait_for("Day vessels (Today week strip)")?;
    app.wait_for("text:/Weekly rotation \\|/")?;
    app.wait_for("Sidebar project folders")?;
    app.wait_for("Incomplete task circles")?;
    app.wait_for("Completed task circles")?;
    app.wait_for("App icon")?;
    app.wait_for("World Clock (Numbered)")?;

    // 1. Cycle through all 10 v3 themes and return to Paper.
    for theme_label in [
        "Snow",
        "Dawn",
        "Ink",
        "Nord",
        "Forge",
        "Dracula",
        "Material",
        "Quiet Light",
        "Quiet Dark",
        "Paper",
    ] {
        app.press(&format!("label:Theme {theme_label}"))?;
    }

    // 2. Cycle through all 6 tickmark styles and return to Original.
    for style_label in ["Classic", "Curved", "Brush", "Sweep", "Chisel", "Original"] {
        app.press(&format!("label:Tickmark style {style_label}"))?;
    }

    // 2b. Adjust Tickmark size (presets + custom entry), Habit box style, and Habit box shape.
    app.press("label:Tickmark size 29px")?;
    app.type_text("label:Custom tickmark size px", "20")?;
    app.press("label:Tickmark size 25px")?;
    for box_label in ["Theme Fill", "Soft Color", "Clean Outline"] {
        app.press(&format!("label:Habit box style {box_label}"))?;
    }
    for shape_label in ["Circle", "Square", "Rounded square"] {
        app.press(&format!("label:Habit box shape {shape_label}"))?;
    }

    // 3. Switch World Clock date display styles (Options 1-3), then switch bundled App Icons
    //    (including all 4 live-date Day Planner variants) and restore default.
    app.wait_for("label:Active app icon World Clock (Numbered)")?;
    app.wait_for("World Clock date display")?;
    for style_label in ["Obsidian & Gold", "Porcelain Ivory", "Crimson & Ivory"] {
        app.press(&format!("label:World Clock date style {style_label}"))?;
        app.wait_for(&format!("Date display: {style_label}"))?;
    }
    for dp_label in [
        "Day Planner (Numbered)",
        "Day Planner (Satin Squircle)",
        "Day Planner (Floating 3D)",
        "Day Planner (Horological)",
    ] {
        app.press(&format!("label:App icon {dp_label}"))?;
        app.wait_for(&format!("Selected {dp_label}"))?;
        app.wait_for(&format!("label:Active app icon {dp_label}"))?;
    }
    app.press("label:App icon World Clock (Numbered)")?;
    app.wait_for("Selected World Clock (Numbered)")?;
    app.wait_for("label:Active app icon World Clock (Numbered)")?;
    app.wait_for("World Clock date display")?;
    app.wait_for("Home & focus scenes")?;
    app.press("label:Scene category Wildlife")?;
    app.press("label:Focus scene Chobe Elephants")?;
    app.press("label:Scene loop interval 10s")?;
    app.type_text("label:Custom scene loop seconds", "45")?;
    app.press("label:Scene loop category Wildlife")?;
    app.type_text("label:Custom default focus minutes", "35")?;
    app.type_text("label:Custom weekly goal hours", "42")?;
    app.wait_for("Extended world cities atlas")?;

    // 4. Toggle 24-hour / 12-hour clock format and Alert sound.
    app.press("label:24 hour")?;
    app.press("label:12 hour")?;
    app.wait_for("On")?;
    app.press("On")?;
    app.wait_for("text:Off >> nth=1")?;
    app.press("text:Off >> nth=1")?;
    app.wait_for("On")?;

    // 4b. Verify Focus dial style, 3 trail connectors, Hour & minute hands, and Microsecond digits.
    app.wait_for("Focus dial & counters")?;
    app.wait_for("25:00.00")?;
    app.press("label:Sweep Second Hand")?;
    app.press("label:60-Tick Ring")?;
    app.press("label:Dial trail Comet Glow")?;
    app.press("label:Dial trail Sculpted Channel")?;
    app.press("label:Dial trail Solid Trail")?;
    app.press("label:Shown")?;
    app.press("label:Hidden")?;
    app.press("label:Microsecond digits 6")?;
    app.wait_for("25:00.000000")?;
    app.press("label:Microsecond digits 0")?;
    app.wait_for("25:00")?;
    app.press("label:Microsecond digits 2")?;
    app.wait_for("25:00.00")?;

    // 4c. Software updates section: off by default, opt-in toggle, manual Check for updates button.
    app.wait_for("Software updates")?;
    app.wait_for("Source: abelokoj/EcclesiaTimePlanner")?;
    app.press("label:Notify")?;
    app.press("Check for updates")?;
    app.wait_for(&format!(
        "You are up to date (v{}).",
        env!("CARGO_PKG_VERSION")
    ))?;

    // 5. Clear sample data and Restore demo workspace cleanly.
    app.press("Clear sample data")?;
    app.wait_for("Replace this workspace?")?;
    app.press("Continue")?;
    app.wait_for("Sample data cleared")?;

    app.press("Restore demo")?;
    app.wait_for("Replace this workspace?")?;
    app.press("Continue")?;
    app.wait_for("Demo data restored")?;

    // Verify Today demo data is back.
    app.press("label:Today")?;
    app.wait_for("Literature review")?;
    Ok(())
}

#[test]
fn about_page_kubai_icon_styles_and_update_dialogs() -> Result<(), String> {
    let mut app = start_desktop();
    let gone_timeout = Duration::from_secs(2);
    app.wait_for("Schedule")?;

    // 1. Settings: verify Kubai Layered is default and switching to Duotone / Line / Classic Line works live.
    app.press("label:Settings")?;
    app.wait_for("Icon style")?;
    app.wait_for("Kubai Layered")?;
    app.press("label:Icon style Kubai Duotone")?;
    app.press("label:Icon style Kubai Line")?;
    app.press("label:Icon style Classic Line")?;
    app.press("label:Icon style Kubai Layered")?;

    // 2. About page: verify Argus-inspired Hero, Diagnostics, Link cards, What's new, and Check for updates.
    app.press("label:About")?;
    app.wait_for("Ecclesia Time Planner")?;
    app.wait_for("Build & Diagnostics")?;
    app.wait_for("Source Repository")?;
    app.wait_for("Built With")?;

    // Open What's new dialog and close it cleanly.
    app.press("What's new")?;
    app.wait_for("Day Vessels V2 with Weekly Auto-Rotation (v0.3.0)")?;
    app.wait_for("Kubai Icons as Default")?;
    app.press("Done")?;
    app.wait_for_gone("Kubai Icons as Default", gone_timeout)?;

    // Check for updates from About reports up-to-date cleanly in ephemeral tests.
    app.press("Check for updates")?;
    app.wait_for(&format!(
        "You are running the latest version (v{}).",
        env!("CARGO_PKG_VERSION")
    ))?;
    Ok(())
}
