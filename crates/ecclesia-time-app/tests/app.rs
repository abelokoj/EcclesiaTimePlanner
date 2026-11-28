//! Headless NSH UI tests verifying theme switching, drift-free focus timer ticks
//! under `Clock::manual()`, and Today's Slate task completion.

use std::time::{Duration, SystemTime};

use nsh_engine::{Clock, EngineConfig, Points, Root, Size};
use nsh_testing::Headless;

fn start_desktop() -> Headless {
    Headless::start(EngineConfig {
        viewport: Size::new(Points(1200.0), Points(800.0)),
        clock: Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        ..EngineConfig::new(Root::of::<ecclesia_time_app::App>())
    })
    .expect("headless engine must boot cleanly")
}

#[test]
fn switches_between_the_six_editorial_themes() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("text:Theme: Paper")?;

    app.press("label:Theme Forge")?;
    app.wait_for("text:Theme: Forge")?;

    app.press("label:Theme Nord")?;
    app.wait_for("text:Theme: Nord")?;

    app.press("label:Theme Ink")?;
    app.wait_for("text:Theme: Ink")?;
    Ok(())
}

#[test]
fn focus_timer_counts_down_deterministically_under_manual_clock() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("text:25:00")?;

    app.press("Start Focus")?;
    app.wait_for("Pause")?;

    app.fast_forward(Duration::from_secs(5 * 60))?;
    app.wait_for("text:20:00")?;

    app.press("+5m")?;
    app.wait_for("text:25:00")?;

    app.press("Pause")?;
    app.wait_for("Start Focus")?;

    app.press("Reset")?;
    app.wait_for("text:25:00")?;
    Ok(())
}

#[test]
fn toggles_task_completion_and_updates_planned_minutes() -> Result<(), String> {
    let mut app = start_desktop();
    app.wait_for("75m / 210m planned")?;

    app.press("label:Toggle Verify zero-knowledge BIP-39 & HKDF key vectors")?;
    app.wait_for("135m / 210m planned")?;

    app.press("label:Toggle Verify zero-knowledge BIP-39 & HKDF key vectors")?;
    app.wait_for("75m / 210m planned")?;
    Ok(())
}
