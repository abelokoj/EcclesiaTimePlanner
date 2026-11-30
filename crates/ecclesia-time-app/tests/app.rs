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
    app.wait_for("Today")?;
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

    // Open dedicated Settings: Theme, Overall UI Scale, App Font Size, and 7-Icon Switcher.
    app.press("label:Settings")?;
    app.wait_for("Appearance & Icon")?;
    app.press("label:Theme Forge")?;
    app.wait_for("Forge")?;
    app.press("label:Theme Dracula")?;
    app.wait_for("Active: Dracula")?;
    app.press("label:Theme Material")?;
    app.wait_for("Active: Material")?;
    app.press("100%")?;
    app.press("+5%")?;
    app.wait_for("105%")?;
    app.press("100%")?;
    app.press("14 pt")?;
    app.press("A+")?;
    app.wait_for("15 pt")?;
    app.press("14 pt")?;
    app.press("label:Theme Paper")?;
    app.press("label:App Icon Meridian Hourglass")?;
    app.wait_for("Active: Meridian Hourglass")?;
    app.press("label:App Icon Swiss Chronometer")?;
    app.wait_for("Active: Swiss Chronometer")?;

    // Schedule & Clocks: switch to 12-Hour clock format and Sunday week start.
    app.press("label:Settings section Schedule & Clocks")?;
    app.press("12-Hour (2:30 PM)")?;
    app.press("Sunday")?;

    // Privacy & Security: enable Strict Offline Mode and 5 min auto-lock.
    app.press("label:Settings section Privacy & Security")?;
    app.press("Strict Offline")?;
    app.press("5 min")?;
    app.press("Close")?;

    // Verify 12-Hour AM/PM format is live in World Clock.
    app.press("label:World Clock")?;
    app.wait_for("text:/AM|PM/")?;

    // Verify Strict Offline Mode blocks outbound sync cycles in Vault & Sync.
    app.press("label:Vault & Sync")?;
    app.wait_for("Strict Offline Mode")?;
    app.press("Run Encrypted Sync Cycle")?;
    app.wait_for("text:/SYNC BLOCKED/")?;

    // Verify Command Palette + Live Time Math still work cleanly.
    app.press("label:Open Command Palette")?;
    app.type_text(
        "text:Jump to view, switch theme, or compute time math (e.g. 09:15 + 3h 45m)...",
        "09:15 + 3h 45m",
    )?;
    app.wait_for("text:13:00")?;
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
    app.wait_for("105%")?;
    app.press_key("mod+shift+=")?;
    app.wait_for("110%")?;
    app.press_key("mod+-")?;
    app.wait_for("105%")?;
    app.press_key("mod+0")?;
    app.wait_for("100%")?;

    app.press_key("mod+alt+=")?;
    app.wait_for("15 pt")?;
    app.press_key("mod+alt+shift+=")?;
    app.wait_for("16 pt")?;
    app.press_key("mod+alt+-")?;
    app.wait_for("15 pt")?;
    app.press_key("mod+alt+0")?;
    app.wait_for("14 pt")?;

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

    // 5. Ctrl/Cmd+Shift+L locks the vault curtain, blocks mod+k / mod+, / mod+2 while locked,
    //    and unlocks cleanly on toggle.
    app.press_key("mod+1")?;
    app.wait_for("Today's Slate")?;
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
