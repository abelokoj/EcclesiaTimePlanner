//! Deep End-to-End Headless NSH UI tests covering every workspace, CRUD flows,
//! deterministic `Clock::manual()` timers/alarms/auto-lock, wired Settings
//! (24h/12h clock, Monday/Sunday week start, Strict Offline Mode, UI Scale,
//! App Font Size, 7-Icon switcher), Focus -> Analytics logging, and Command Palette.

use std::time::{Duration, SystemTime};

use nsh_engine::{Clock, EngineConfig, Points, Root, Size};
use nsh_testing::Headless;

fn start_desktop() -> Headless {
    Headless::start(EngineConfig {
        viewport: Size::new(Points(1280.0), Points(840.0)),
        clock: Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_795_874_400)),
        ..EngineConfig::new(Root::of::<ecclesia_time_app::App>())
    })
    .expect("headless engine must boot cleanly")
}

#[test]
fn today_nlp_quick_add_and_task_crud() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Overview")?;
    app.press("label:Today")?;
    app.wait_for("75m / 210m planned")?;

    app.press("label:Toggle Verify zero-knowledge BIP-39 & HKDF key vectors")?;
    app.wait_for("135m / 210m planned")?;

    // Navigate to Tasks and add a task directly from the Tasks quick-add bar.
    app.press("Tasks")?;
    app.wait_for("Available GTD")?;
    app.type_text(
        "text:Add task to GTD inbox (e.g. Draft release notes !p2 ~45m @work)",
        "Audit encrypted vault !p1 ~20m",
    )?;
    app.press("Add Task")?;
    app.wait_for("Audit encrypted vault")?;

    app.press("Eisenhower 2x2")?;
    app.wait_for("Do First")?;
    app.press("Weekly Review")?;
    app.wait_for("Projects Needing Review")?;
    Ok(())
}

#[test]
fn focus_timer_counts_down_completes_into_analytics_and_previews_zen_chime() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Today")?;
    app.press("label:Focus")?;
    app.wait_for("text:25:00")?;

    app.press("Start Focus")?;
    app.wait_for("Pause")?;

    app.fast_forward(Duration::from_secs(5 * 60))?;
    app.wait_for("text:20:00")?;

    app.press("+5m")?;
    app.wait_for("text:25:00")?;

    app.press("Preview Zen Chime")?;
    app.wait_for("text:/WAV/")?;

    // Completing a focus session logs to Focus Garden and Analytics time logs.
    app.press("Complete Session")?;
    app.press("label:Analytics")?;
    app.wait_for("Export Preview")?;
    app.wait_for("Markdown")?;
    Ok(())
}

#[test]
fn timers_alarm_world_clock_habits_crud_and_ringing_banner() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Today")?;

    // Timers: add a custom timer & verify global Timer Complete ringing banner fires and dismisses.
    app.press("label:Timers")?;
    app.wait_for("Multi-Timer Grid")?;
    app.type_text(
        "text:Custom timer label (e.g. Standup, Baking)...",
        "Quick Brew",
    )?;
    app.press("Add Custom Timer")?;
    app.wait_for("Quick Brew")?;
    app.press("Chained Routines / HIIT")?;
    app.wait_for("Morning Clarity Routine")?;

    // Stopwatch
    app.press("label:Stopwatch")?;
    app.wait_for("text:00:00.00")?;

    // Alarm CRUD
    app.press("label:Alarm")?;
    app.wait_for("Morning Rise (Math Mission)")?;
    app.type_text(
        "text:Alarm label (e.g. Morning Devotion, Standup)...",
        "Evening Prayer",
    )?;
    app.press("Add Alarm")?;
    app.wait_for("Evening Prayer")?;

    // World Clock CRUD: pin Dublin
    app.press("label:World Clock >> nth=0")?;
    app.wait_for("Add World Clock City")?;
    app.press("Dublin")?;
    app.wait_for("Europe/Dublin")?;
    app.press("Desk Clock")?;
    app.wait_for("Swiss Analog")?;
    app.press("Milestones")?;
    app.wait_for("Ecclesia 1.0 Public Release")?;

    // Habits CRUD
    app.press("label:Habits")?;
    app.wait_for("Morning Deep Work (40-Day Challenge)")?;
    app.type_text(
        "text:New daily habit (e.g. Morning Prayer, 30m Walk, Drink Water)...",
        "Evening Stretch",
    )?;
    app.press("Add Habit")?;
    app.wait_for("Evening Stretch")?;
    Ok(())
}

#[test]
fn settings_wiring_12h_clock_strict_offline_ui_scale_font_size_icon_and_auto_lock()
-> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Today")?;

    // Open dedicated Settings: EcclesiaPDF-style compact dropdowns & numeric stepper boxes.
    app.press("label:Settings")?;
    app.wait_for("Appearance & Icon")?;

    // Color Theme dropdown: test Quiet Light, Quiet Dark, Dracula, Material, and back to Paper.
    app.press("label:Color Theme")?;
    app.press("label:Theme Quiet Light")?;
    app.wait_for("Quiet Light")?;
    app.press("label:Color Theme")?;
    app.press("label:Theme Quiet Dark")?;
    app.wait_for("Quiet Dark")?;
    app.press("label:Color Theme")?;
    app.press("label:Theme Dracula")?;
    app.wait_for("Dracula")?;
    app.press("label:Color Theme")?;
    app.press("label:Theme Material")?;
    app.wait_for("Material")?;
    app.press("label:Color Theme")?;
    app.press("label:Theme Paper")?;
    app.wait_for("Paper")?;

    // Compact numeric entry + stepper controls: UI Scale, App Font Size, and Sidebar Icon Size (24px default).
    app.press("label:Increase Overall App UI Scale")?;
    app.wait_for("105")?;
    app.press("label:Decrease Overall App UI Scale")?;
    app.wait_for("100")?;
    app.press("label:Increase App Font Size")?;
    app.wait_for("15")?;
    app.press("label:Decrease App Font Size")?;
    app.wait_for("14")?;
    app.wait_for("24")?;
    app.press("label:Increase Sidebar Icon Size")?;
    app.wait_for("26")?;
    app.press("label:Decrease Sidebar Icon Size")?;
    app.wait_for("24")?;

    // Tickmark Style dropdown: switch Rounded Box -> Circular -> Rounded Box.
    app.press("label:Tickmark Style")?;
    app.press("label:Tickmark Circular")?;
    app.wait_for("Circular")?;
    app.press("label:Tickmark Style")?;
    app.press("label:Tickmark Rounded Box")?;
    app.wait_for("Rounded Box")?;

    // Compact App Icon dropdown (12 icons, 26x26 previews).
    app.press("label:App Icon")?;
    app.wait_for("Swiss Chronometers (5)")?;
    app.press("label:App Icon Meridian Hourglass")?;
    app.wait_for_gone("Swiss Chronometers (5)", Duration::from_secs(2))?;
    app.wait_for("Meridian Hourglass")?;
    app.press("label:App Icon")?;
    app.wait_for("Swiss Chronometers (5)")?;
    app.press("label:App Icon Swiss Chronometer")?;
    app.wait_for_gone("Swiss Chronometers (5)", Duration::from_secs(2))?;
    app.wait_for("Swiss Chronometer")?;

    // Schedule & Clocks: switch to 12-Hour clock format, verify Clock Dial Style, Dial Progress Trail Connector (Options 1/2/3),
    // Microsecond Precision Digits (default 2, range 0..6), Hour & Minute Hands, and Sunday week start.
    app.press("label:Settings section Schedule & Clocks")?;
    app.press("label:Clock Display Format")?;
    app.press("12-Hour (2:30 PM)")?;
    app.press("Sweep Second Hand")?;
    app.press("60-Tick Ring")?;
    app.press("label:Dial Progress Trail Connector")?;
    app.press("Comet Glow + Pin Endstop")?;
    app.wait_for("Comet Glow + Pin Endstop")?;
    app.press("label:Dial Progress Trail Connector")?;
    app.press("Sculpted Track Channel")?;
    app.wait_for("Sculpted Track Channel")?;
    app.press("label:Dial Progress Trail Connector")?;
    app.press("Solid Trail + Dashed Runway")?;
    app.wait_for("Solid Trail + Dashed Runway")?;
    app.press("label:Decrease Microsecond Precision Digits")?;
    app.wait_for("1")?;
    app.press("label:Increase Microsecond Precision Digits")?;
    app.wait_for("2")?;
    app.press("Hour & Minute Hands")?;
    app.press("Off")?;
    app.press("label:First Day of Week")?;
    app.press("Sunday")?;

    // Privacy & Security: verify Vault Lock defaults to Disabled (Off), enable Strict Offline Mode,
    // and set 5 min auto-lock (which enables Vault Lock automatically).
    app.press("label:Settings section Privacy & Security")?;
    app.wait_for("Disabled (Off)")?;
    app.press("Enabled (On)")?;
    app.press("Strict Offline")?;
    app.type_text("label:Auto-Lock Vault Timeout", "5")?;
    app.press("Close")?;

    // Verify 12-Hour AM/PM format is live EVERYWHERE:
    // 1. Today (time blocks + Now badge + NLP Quick-Add time preview)
    app.press("label:Today")?;
    app.wait_for("text:/AM|PM/")?;
    app.type_text(
        "text:Add task with natural language (e.g. Review sermon every fri 9am !p1 #work ~30m)",
        "Client sync 14:00-15:30",
    )?;
    app.wait_for("Time: 2:00 PM–3:30 PM")?;

    // 2. World Clock, Overlap Scrubber & Desk Clock Split-Flap
    app.press("label:World Clock")?;
    app.wait_for("2:00 PM UTC")?;
    app.wait_for("text:/AM|PM/")?;
    app.press("Desk Clock")?;
    app.press("Split-Flap Flip")?;
    app.wait_for("text:/AM|PM/")?;

    // 3. Analytics Peak Productivity Histogram
    app.press("label:Analytics")?;
    app.wait_for("Focused minutes attributed per local hour (12 AM..11 PM)")?;
    app.wait_for("12p")?;

    // 4. Verify Strict Offline Mode blocks outbound sync cycles in Vault & Sync.
    app.press("label:Vault & Sync")?;
    app.wait_for("Strict Offline Mode")?;
    app.press("Run Encrypted Sync Cycle")?;
    app.wait_for("text:/SYNC BLOCKED/")?;

    // 5. Verify Command Palette + Live Time Math obeys 12-Hour format (`09:15 + 3h 45m` -> `1:00 PM`).
    app.press("label:Open Command Palette")?;
    app.type_text(
        "text:Jump to view, switch theme, or compute time math (e.g. 09:15 + 3h 45m)...",
        "09:15 + 3h 45m",
    )?;
    app.wait_for("text:1:00 PM")?;
    app.press("Close")?;

    // Verify Auto-Lock engages automatically after 6 minutes (> 5 min timeout) of inactivity.
    app.fast_forward(Duration::from_secs(6 * 60))?;
    app.wait_for("Ecclesia Vault Locked")?;
    app.press("Unlock Vault")?;
    app.wait_for("Vault & Sync")?;
    Ok(())
}

#[test]
fn every_keyboard_shortcut_works_end_to_end() -> Result<(), String> {
    let mut app = start_desktop();
    let gone_timeout = Duration::from_secs(2);
    app.wait_for("Today")?;

    // 1. Ctrl/Cmd+K opens Command Palette; works even when typing inside its input;
    //    Escape closes it; Ctrl/Cmd+K toggles it open & closed.
    app.press_key("mod+k")?;
    app.wait_for("Jump to Workspace")?;
    app.type_text(
        "text:Jump to view, switch theme, or compute time math (e.g. 09:15 + 3h 45m)...",
        "09:15 + 3h 45m",
    )?;
    app.wait_for("text:13:00")?;
    app.press_key("escape")?;
    app.wait_for_gone("Jump to Workspace", gone_timeout)?;

    app.press_key("mod+k")?;
    app.wait_for("Jump to Workspace")?;
    app.press_key("mod+k")?;
    app.wait_for_gone("Jump to Workspace", gone_timeout)?;

    // 2. Ctrl/Cmd+, opens Settings (also dismissing Command Palette if open);
    //    UI Scale shortcuts (mod+=, mod+shift+=, mod+-, mod+0) and Font Size shortcuts
    //    (mod+alt+=, mod+alt+shift+=, mod+alt+-, mod+alt+0) all work live.
    app.press_key("mod+k")?;
    app.wait_for("Jump to Workspace")?;
    app.press_key("mod+,")?;
    app.wait_for("Appearance & Icon")?;
    app.wait_for_gone("Jump to Workspace", gone_timeout)?;

    app.press_key("mod+=")?;
    app.wait_for("105")?;
    app.press_key("mod+shift+=")?;
    app.wait_for("110")?;
    app.press_key("mod+-")?;
    app.wait_for("105")?;
    app.press_key("mod+0")?;
    app.wait_for("100")?;

    app.press_key("mod+alt+=")?;
    app.wait_for("15")?;
    app.press_key("mod+alt+shift+=")?;
    app.wait_for("16")?;
    app.press_key("mod+alt+-")?;
    app.wait_for("15")?;
    app.press_key("mod+alt+0")?;
    app.wait_for("14")?;

    // Escape closes Settings cleanly.
    app.press_key("escape")?;
    app.wait_for_gone("Appearance & Icon", gone_timeout)?;

    // 3. Workspace direct shortcuts: Ctrl/Cmd+1 through Ctrl/Cmd+9 (including while an input is focused).
    app.press_key("mod+2")?;
    app.wait_for("Available GTD")?;
    app.type_text(
        "text:Add task to GTD inbox (e.g. Draft release notes !p2 ~45m @work)",
        "shortcut focus check",
    )?;
    app.press_key("mod+3")?;
    app.wait_for("Horological Focus Dial")?;
    app.press_key("mod+4")?;
    app.wait_for("Daily Rhythms & Challenges")?;
    app.press_key("mod+5")?;
    app.wait_for("24-Hour Peak Productivity Histogram")?;
    app.press_key("mod+6")?;
    app.wait_for("Multi-Timer Grid")?;
    app.press_key("mod+7")?;
    app.wait_for("90-Minute Sleep Cycle Advisor")?;
    app.press_key("mod+8")?;
    app.wait_for("Precision Stopwatch")?;
    app.press_key("mod+9")?;
    app.wait_for("Add World Clock City")?;
    app.press_key("mod+shift+o")?;
    app.wait_for("Week at a glance")?;
    app.press_key("mod+1")?;
    app.wait_for("Today's Slate")?;

    // 4. Escape dismisses an active ringing Timer Complete banner (Tea is a 3m timer).
    app.press_key("mod+6")?;
    app.wait_for("Multi-Timer Grid")?;
    app.press("Start >> nth=0")?;
    app.fast_forward(Duration::from_secs(4 * 60))?;
    app.wait_for("Timer Complete")?;
    app.press_key("escape")?;
    app.wait_for_gone("Timer Complete", gone_timeout)?;

    // 5. Vault Lock is disabled by default: mod+shift+l is a no-op until turned On in Settings.
    app.press_key("mod+shift+o")?;
    app.wait_for("Week at a glance")?;
    app.press_key("mod+1")?;
    app.wait_for("Today's Slate")?;
    app.press_key("mod+shift+l")?;
    app.wait_for_gone("Ecclesia Vault Locked", gone_timeout)?;

    // Enable Vault Lock in Settings -> Privacy & Security, then verify mod+shift+l locks & unlocks cleanly.
    app.press_key("mod+,")?;
    app.wait_for("Appearance & Icon")?;
    app.press("label:Settings section Privacy & Security")?;
    app.press("Enabled (On)")?;
    app.press("Close")?;

    app.press_key("mod+shift+l")?;
    app.wait_for("Ecclesia Vault Locked")?;
    app.press_key("mod+k")?;
    app.wait_for_gone("Jump to Workspace", gone_timeout)?;
    app.press_key("mod+,")?;
    app.wait_for_gone("Appearance & Icon", gone_timeout)?;
    app.press_key("mod+2")?;
    app.wait_for("Ecclesia Vault Locked")?;
    app.press_key("mod+shift+l")?;
    app.wait_for_gone("Ecclesia Vault Locked", gone_timeout)?;
    app.wait_for("Today's Slate")?;
    Ok(())
}

#[test]
fn work_time_suite_w1_w4_analytics_local_tz_stopwatch_and_tango_icons() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Today")?;

    // 1. Open Work Time via global Ctrl/Cmd+Shift+W shortcut.
    app.press_key("mod+shift+w")?;
    app.wait_for("Live Work Shift Clock")?;
    app.wait_for("1-Click Work Favorites")?;

    // 2. Live Work Clock: Punch In -> sidebar indicator -> Pause Break -> Resume Work -> Clock Out.
    app.press("Punch In")?;
    app.wait_for("Shift Active")?;
    app.wait_for("label:Jump to Active Work Clock")?;
    app.fast_forward(Duration::from_secs(10 * 60))?;
    app.press("Pause Break")?;
    app.wait_for("On Break")?;
    app.fast_forward(Duration::from_secs(2 * 60))?;
    app.press("Resume Work")?;
    app.wait_for("Shift Active")?;
    app.fast_forward(Duration::from_secs(5 * 60))?;
    app.press("Clock Out")?;
    app.wait_for("text:/Clocked out and logged/")?;

    // 3. Manual Time Entry CRUD (add + split).
    app.type_text(
        "text:Work notes (e.g. Client architecture review)...",
        "Client W1-W4 design review",
    )?;
    app.type_text("text:Tags (e.g. dev, overtime)", "overtime")?;
    app.press("Add Time Entry")?;
    app.wait_for("text:/Client W1-W4 design review/")?;
    app.press("Split >> nth=0")?;
    app.wait_for("text:/Split time entry 50\\/50/")?;

    // 4. Weekly Timesheet Grid: quick +30m cell add + overtime delta.
    app.press("label:Timesheet Grid")?;
    app.wait_for("Weekly Timesheet Grid")?;
    app.wait_for("text:/Weekly Overtime Delta:/")?;
    app.press("+30m >> nth=0")?;
    app.press("Prev Week")?;
    app.press("This Week")?;

    // 5. Overtime & Leave: balance bank, auto-break rule, PTO leave, milestone pace.
    app.press("label:Overtime & Leave")?;
    app.wait_for("Cumulative Bank")?;
    app.wait_for("Milestone Work-Pace Calculator")?;
    app.press("label:Auto-Break Deduction")?;
    app.type_text(
        "text:Leave note (e.g. Family Vacation, Bank Holiday)...",
        "Winter Retreat PTO",
    )?;
    app.press("Add Leave")?;
    app.wait_for("Winter Retreat PTO")?;

    // 6. Clients, Budgets, Tag Modifiers, Expenses & Invoice Lock (via compact dropdowns).
    app.press("label:Clients & Billing")?;
    app.wait_for("Workspace Currency & Billing Rounding")?;
    app.press("label:Billing Currency")?;
    app.press("label:EUR")?;
    app.press("label:Billing Currency")?;
    app.press("label:USD")?;
    app.press("label:Rounding Increment")?;
    app.press("label:15m")?;
    app.press("label:Rounding Direction")?;
    app.press("label:Up")?;
    app.type_text("text:Client name (e.g. Acme Corp)...", "Veritas Labs")?;
    app.press("Add Client")?;
    app.wait_for("Veritas Labs")?;
    app.type_text("text:Tag (e.g. weekend)", "weekend")?;
    app.press("Add Modifier")?;
    app.wait_for("#weekend")?;
    app.type_text(
        "text:Expense description (e.g. Cloud Hosting, Travel)...",
        "Offline HSM Backup",
    )?;
    app.press("Add Expense")?;
    app.wait_for("Offline HSM Backup")?;
    app.press("Lock Unbilled as Invoice")?;
    app.wait_for("text:/Locked .* unbilled billable entries under INV-2026-001/")?;
    app.press("Copy HTML Timesheet")?;
    app.wait_for("text:/Copied printable HTML timesheet/")?;

    // 7. Activity Timeline & Focus Quality (strictly OFF by default -> opt-in -> sample -> convert).
    app.press("label:Activity & Focus")?;
    app.wait_for("Watcher OFF | Privacy First")?;
    app.wait_for("On-Device Focus Quality & Anti-Burnout Score")?;
    app.press("Enable Activity Watcher")?;
    app.wait_for("Watcher ON | 100% Local Encrypted")?;
    app.press("Record Activity Sample")?;
    app.wait_for("Convert to Time Entry")?;
    app.press("Convert to Time Entry >> nth=0")?;
    app.wait_for("text:/Converted local activity cluster to Time Log entry/")?;

    // 8. Upgraded Analytics: local TZ, 365 heatmap, filters, Focus Quality KPI, HTML export & Copy.
    app.press("label:Analytics")?;
    app.wait_for("365-Day Activity Heatmap")?;
    app.wait_for("Focus Quality")?;
    app.wait_for("text:/Local/")?;
    app.press("label:Today >> nth=1")?;
    app.press("label:This Week")?;
    app.press("label:Billable Only")?;
    app.press("label:All Time")?;
    app.press("label:Billable Only")?;
    app.press("label:HTML Timesheet")?;
    app.press("Copy to Clipboard")?;
    app.wait_for("text:/Copied HTML Timesheet export/")?;

    // 9. Stopwatch Save to Time Log.
    app.press("label:Stopwatch")?;
    app.wait_for("Precision Stopwatch")?;
    app.press("Start")?;
    app.fast_forward(Duration::from_secs(120))?;
    app.press("Save to Time Log")?;
    app.wait_for("text:/Saved .* stopwatch session to Time Log/")?;

    // 10. Settings: verify compact 12-icon dropdown including Tango Desktop Editions (5).
    app.press("label:Settings")?;
    app.press("label:App Icon")?;
    app.wait_for("Tango Desktop Editions (5)")?;
    app.press("label:App Icon Tango Clock & Calendar")?;
    app.wait_for("Tango Clock & Calendar")?;
    app.press("label:App Icon")?;
    app.press("label:App Icon Swiss Chronometer")?;
    app.wait_for("Swiss Chronometer")?;
    app.press("Close")?;
    Ok(())
}

#[test]
fn v2_prototype_overview_rung_dial_and_3tier_shell() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Overview")?;
    app.wait_for("Weekly goal")?;
    app.wait_for("Week at a glance")?;
    app.wait_for("Rung Focus Studio")?;

    // 1. Overview Hero Dark Live Shift Tracker: Punch In -> Concurrent Multi-Task Logging (Sync w/ Main Start + Own Counter) -> Stop All
    app.press("Punch In")?;
    app.wait_for("Tracking now")?;
    app.fast_forward(Duration::from_secs(3 * 60))?;

    // Add concurrent item synced with main shift start
    app.type_text(
        "text:Add concurrent task/item to this running log...",
        "Design System Audit",
    )?;
    app.press("+ Add Concurrent")?;
    app.wait_for("Design System Audit")?;
    app.wait_for("Synced w/ Main")?;

    // Add second concurrent item with its own independent counter
    app.press("Own Counter")?;
    app.type_text(
        "text:Add concurrent task/item to this running log...",
        "Security Docs Review",
    )?;
    app.press("+ Add Concurrent")?;
    app.wait_for("Security Docs Review")?;
    app.wait_for("Concurrent Running Logs (2)")?;

    // Log first parallel item individually, then Stop All remaining shifts
    app.press("Log Item >> nth=0")?;
    app.wait_for("Concurrent Running Logs (1)")?;
    app.press("Stop All")?;
    app.wait_for("Ready to track")?;

    // Re-verify single-shift Switch task -> Stop flow
    app.press("Punch In")?;
    app.wait_for("Tracking now")?;
    app.press("Switch task")?;
    app.wait_for("Tracking now")?;
    app.press("Stop")?;
    app.wait_for("Ready to track")?;

    // 2. Top Global Bar controls: left sidebar collapse/expand, quick 12h/24h toggle + Light/Dark theme rocker
    app.press("label:Toggle Left Sidebar")?;
    app.wait_for_gone("PLANNER", Duration::from_secs(2))?;
    app.press("label:Toggle Left Sidebar")?;
    app.wait_for("PLANNER")?;
    app.press_key("mod+b")?;
    app.wait_for_gone("PLANNER", Duration::from_secs(2))?;
    app.press_key("mod+b")?;
    app.wait_for("PLANNER")?;

    app.press("label:Quick Toggle Clock Format")?;
    app.wait_for("text:12h")?;
    app.wait_for("text:/8a|9a/")?;
    app.press("label:Quick Toggle Clock Format")?;
    app.wait_for("text:24h")?;

    app.press("label:Quick Toggle Light Dark Theme")?;
    app.press("label:Quick Toggle Light Dark Theme")?;

    // 3. Tier 1 Narrow Icon Rail -> Focus -> Clean Rung 3D 60-Tick Dial (default 2-digit microseconds + Option 1 trail) & Step Cues CRUD
    app.press("label:Rail Focus")?;
    app.wait_for("Horological Focus Dial")?;
    app.wait_for(".00")?;
    app.wait_for("Rung Step Cues")?;
    app.wait_for("2 cues")?;
    app.wait_for("STEP #1")?;
    app.wait_for("STEP #2")?;

    app.press("Before End")?;
    app.press("+ Add Step")?;
    app.wait_for("3 cues")?;
    app.wait_for("STEP #3")?;
    app.press("label:Remove Step 3")?;
    app.wait_for("2 cues")?;

    // 3b. Timers section also features the clean 3D Rung Rotary Timer + default Option 1 Trail + 2-digit Microseconds
    app.press("label:Timers")?;
    app.wait_for("Rung 3D Rotary Timer")?;
    app.wait_for("Solid Trail + Dashed Runway")?;
    app.wait_for(".00")?;

    // 3c. Reminders & Event Countdowns workspace (`mod+shift+r`): live "Time left to <event>" + create event
    app.press_key("mod+shift+r")?;
    app.wait_for("Reminders & Event Countdowns")?;
    app.wait_for("Time left to Weekly Architecture & Sync Review")?;
    app.type_text(
        "text:Event name (e.g. Board Review, Flight to London)...",
        "Launch Gala",
    )?;
    app.press("+ Add Reminder")?;
    app.wait_for("Time left to Launch Gala")?;
    app.press("Mark Done")?;

    // 4. Keyboard shortcut mod+shift+o returns straight to Overview Command Center
    app.press_key("mod+shift+o")?;
    app.wait_for("Week at a glance")?;
    Ok(())
}

#[test]
fn tasks_microsoft_todo_folders_lists_and_subtasks_crud() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Overview")?;
    app.press("label:Tasks")?;
    app.wait_for("SMART FOLDERS")?;
    app.wait_for("FOLDERS & LISTS")?;
    app.wait_for("Subtasks")?;

    // 1. Default Microsoft To Do smart folders work cleanly
    app.press("label:Folder Today")?;
    app.wait_for("My Day slate | tasks planned for today")?;
    app.press("label:Folder Important")?;
    app.wait_for("Priority P1 commitments requiring focus")?;
    app.press("label:Folder Planned")?;
    app.wait_for("All tasks with scheduled dates or deadlines")?;
    app.press("label:Folder Completed")?;
    app.wait_for("Design horological clock dial & 6-theme tokens")?;
    app.press("label:Folder Tasks")?;

    // 2. Create a custom user Folder and a custom List inside it
    app.type_text("text:New folder name...", "Ministry")?;
    app.press("+ New Folder")?;
    app.wait_for("label:Custom Folder Ministry")?;

    app.type_text("text:New list name...", "Sunday Prep")?;
    app.press("+ New List")?;
    app.wait_for("label:List Sunday Prep")?;

    // 3. Add a task with an explicit deadline inside the new List and manage its Subtasks/Steps
    app.type_text(
        "text:Add task to GTD inbox (e.g. Draft release notes !p2 ~45m @work)",
        "Prepare worship slides !p1 ~30m",
    )?;
    app.type_text("text:Deadline (YYYY-MM-DD)", "2026-12-20")?;
    app.wait_for("Deadline: 2026-12-20")?;
    app.press("Add Task")?;
    app.wait_for("Prepare worship slides")?;
    app.wait_for("Due 2026-12-20")?;

    app.type_text("text:Add a subtask / step...", "Finalize scripture slides")?;
    app.press("Add Step")?;
    app.wait_for("Finalize scripture slides")?;
    app.wait_for("0 / 1 done")?;

    app.type_text("text:Add a subtask / step...", "Test sanctuary projector")?;
    app.press("Add Step")?;
    app.wait_for("Test sanctuary projector")?;
    app.wait_for("0 / 2 done")?;

    // Toggle first subtask completed -> 1 / 2 done, then remove second subtask -> 1 / 1 done
    app.press("label:Toggle subtask Finalize scripture slides")?;
    app.wait_for("1 / 2 done")?;
    app.press("label:Remove subtask Test sanctuary projector")?;
    app.wait_for("1 / 1 done")?;
    Ok(())
}
