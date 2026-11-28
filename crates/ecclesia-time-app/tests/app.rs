//! End-to-end Headless NSH UI tests covering all 8 workspaces, deterministic
//! `Clock::manual()` focus ticks, NLP quick-add, Command Palette Time Math,
//! encrypted ECSP v1 sync cycle, 6-theme switching, and Vault Lock curtain.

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
fn today_nlp_quick_add_and_task_completion() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Today")?;
    app.wait_for("75m / 210m planned")?;

    app.press("label:Toggle Verify zero-knowledge BIP-39 & HKDF key vectors")?;
    app.wait_for("135m / 210m planned")?;

    app.press("Tasks")?;
    app.wait_for("Available GTD")?;
    app.press("Eisenhower 2x2")?;
    app.wait_for("Do First")?;
    app.press("Weekly Review")?;
    app.wait_for("Projects Needing Review")?;
    Ok(())
}

#[test]
fn focus_timer_counts_down_deterministically_and_previews_zen_chime() -> Result<(), String> {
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
    Ok(())
}

#[test]
fn navigates_timers_clocks_habits_analytics_vault_sync_and_command_palette() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("Today")?;

    // Direct Clock & Time sidebar items (matching Windows Clock: Timers, Alarm, Stopwatch, World Clock)
    app.press("label:Timers")?;
    app.wait_for("Multi-Timer Grid")?;
    app.press("Chained Routines / HIIT")?;
    app.wait_for("Morning Clarity Routine")?;

    app.press("label:Stopwatch")?;
    app.wait_for("text:00:00.00")?;

    app.press("label:Alarm")?;
    app.wait_for("Morning Rise (Math Mission)")?;

    app.press("label:World Clock >> nth=0")?;
    app.wait_for("World Clock")?;
    app.press("Desk Clock")?;
    app.wait_for("Swiss Analog")?;
    app.press("Milestones")?;
    app.wait_for("Ecclesia 1.0 Public Release")?;

    // Habits
    app.press("label:Habits")?;
    app.wait_for("Morning Deep Work (40-Day Challenge)")?;

    // Analytics
    app.press("label:Analytics")?;
    app.wait_for("Markdown")?;

    // Dedicated EcclesiaPDF-style Settings: Theme, Overall UI Scale, App Font Size, and 7-Icon Switcher
    app.press("label:Settings")?;
    app.wait_for("Appearance & Icon")?;
    app.press("label:Theme Forge")?;
    app.wait_for("Forge")?;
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
    app.press("Close")?;

    // Vault & Sync: ECSP v1 encrypted sync and App Lock curtain
    app.press("label:Vault & Sync")?;
    app.press("Run Encrypted Sync Cycle")?;
    app.press("Lock Vault Now")?;
    app.wait_for("Ecclesia Vault Locked")?;
    app.press("Unlock Vault")?;
    app.wait_for("Vault & Sync")?;

    // Command Palette + Live Time Math
    app.press("label:Open Command Palette")?;
    app.type_text(
        "text:Jump to view, switch theme, or compute time math (e.g. 09:15 + 3h 45m)...",
        "09:15 + 3h 45m",
    )?;
    app.wait_for("text:13:00")?;
    Ok(())
}
