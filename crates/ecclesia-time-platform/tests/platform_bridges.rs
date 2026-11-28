//! Integration tests verifying Phase 5 cross-platform OS bridges:
//! 3-tier notification privacy redaction, iOS 64-slot rolling horizon diffing,
//! WinRT Alarm Toast XML generation and XML injection escaping, macOS Menu Bar formatting,
//! Linux systemd timer unit generation, Android 16 ProgressStyle segments,
//! ephemeral clipboard hash-guard non-clobbering, and sleep/timezone reconciliation.

use std::time::Duration;

use ecclesia_temporal::{AbsoluteInstant, RunningAnchor};
use ecclesia_time_platform::os::android::{
    ANDROID_API_PROMOTED_LIVE_UPDATES, AndroidManifestCapabilities, AndroidPermissionState,
    AndroidProgressSegment, AndroidRecoveryTrigger, PERM_POST_PROMOTED_NOTIFICATIONS,
    PERM_USE_EXACT_ALARM, PERM_USE_FULL_SCREEN_INTENT, build_alarm_clock_spec,
    build_progress_style_live_update, build_segmented_progress_update, plan_android_recovery,
};
use ecclesia_time_platform::os::ios::{
    IosAlarmBackendKind, IosOsVersion, IosScheduledAlarmDispatch, build_activity_kit_state,
    plan_ios_alerts,
};
use ecclesia_time_platform::os::linux::{
    DesktopUrgency, Login1SleepPhase, PrepareForSleepEvent, build_dbus_notification,
    build_systemd_user_units, handle_prepare_for_sleep,
};
use ecclesia_time_platform::os::macos::{
    MACOS_MAX_CAF_SOUND_SECS, MACOS_PASTEBOARD_CONCEALED_TYPE, MacOsInterruptionLevel,
    MacOsWindowSharingType, build_un_notification_request, format_status_item,
    privacy_contract as macos_privacy_contract,
};
use ecclesia_time_platform::os::windows::{
    CLIPBOARD_EXCLUDE_MONITOR_FORMAT, WDA_EXCLUDEFROMCAPTURE, WINRT_ALARM_AUDIO_SRC,
    WindowsDeliveryStrategy, build_scheduled_toast, escape_xml,
    privacy_contract as windows_privacy_contract,
};
use ecclesia_time_platform::{
    AlertKind, AlertPriority, ClipboardWipeDecision, EphemeralClipboardGuard,
    IOS_UN_NOTIFICATION_SLOT_CAP, KeystoreProvider, LiveCountdownPayload, NotificationPrivacy,
    PlatformTarget, PrivacyScreenState, ReconcileAction, RedactionOutcome, ScheduledAlert,
    SleepWakeReconciler, SystemClockEvent, VaultLockState, capabilities_for, plan_os_horizon,
    redact_alert,
};

fn base_instant() -> AbsoluteInstant {
    // 2026-11-28 08:00:00 UTC
    AbsoluteInstant::from_utc_ms(1_795_852_800_000)
}

fn sample_secret_alert(id: &str, offset_secs: u64, priority: AlertPriority) -> ScheduledAlert {
    ScheduledAlert {
        id: id.to_owned(),
        kind: AlertKind::Alarm,
        fire_at: base_instant().saturating_add(Duration::from_secs(offset_secs)),
        title: "Take confidential medication & meet Dr. Rivera".to_owned(),
        body: Some("Clinic room 4B — bring lab results".to_owned()),
        sound_asset: Some("dawn_chime.wav".to_owned()),
        snooze_minutes: Some(9),
        priority,
    }
}

#[test]
fn notification_privacy_redacts_all_sensitive_text_when_locked_or_always_private() {
    let alert = sample_secret_alert("alarm-meds", 600, AlertPriority::Critical);

    // Full mode exposes title/body even while locked.
    let full_locked = redact_alert(&alert, NotificationPrivacy::Full, VaultLockState::Locked);
    assert_eq!(full_locked.redaction, RedactionOutcome::Visible);
    assert_eq!(full_locked.title, alert.title);
    assert_eq!(full_locked.body, alert.body);

    // RedactedWhenLocked + Unlocked preserves user text.
    let unlocked = redact_alert(
        &alert,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Unlocked,
    );
    assert_eq!(unlocked.redaction, RedactionOutcome::Visible);
    assert_eq!(unlocked.title, alert.title);

    // RedactedWhenLocked + Locked MUST NEVER leak title or body fragments.
    let locked = redact_alert(
        &alert,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert_eq!(locked.redaction, RedactionOutcome::Redacted);
    assert_eq!(locked.title, "Ecclesia Alarm");
    assert!(!locked.title.contains("medication"));
    assert!(!locked.title.contains("Rivera"));
    assert!(
        !locked
            .body
            .as_deref()
            .unwrap_or_default()
            .contains("Clinic")
    );

    // AlwaysPrivate MUST NEVER leak even when vault is unlocked.
    let always_private = redact_alert(
        &alert,
        NotificationPrivacy::AlwaysPrivate,
        VaultLockState::Unlocked,
    );
    assert_eq!(always_private.redaction, RedactionOutcome::Redacted);
    assert!(!always_private.title.contains("medication"));
    assert!(
        !always_private
            .body
            .as_deref()
            .unwrap_or_default()
            .contains("Clinic")
    );
}

#[test]
fn ios_64_slot_rolling_horizon_prioritizes_critical_alarms_and_is_idempotent() {
    let now = base_instant();
    let mut upcoming = Vec::new();

    // 70 low-priority reminders firing sooner (within 1..=70 minutes).
    for i in 1..=70u64 {
        upcoming.push(ScheduledAlert {
            id: format!("rem-{i:03}"),
            kind: AlertKind::Reminder,
            fire_at: now.saturating_add(Duration::from_secs(i * 60)),
            title: format!("Private Reminder #{i}"),
            body: Some("Secret note".to_owned()),
            sound_asset: None,
            snooze_minutes: None,
            priority: AlertPriority::Low,
        });
    }

    // 5 critical alarms firing tomorrow — MUST NOT be evicted by the 70 low-priority reminders.
    for i in 1..=5u64 {
        upcoming.push(ScheduledAlert {
            id: format!("alarm-{i:02}"),
            kind: AlertKind::Alarm,
            fire_at: now.saturating_add(Duration::from_secs(86_400 + i * 300)),
            title: format!("Wake Alarm #{i}"),
            body: None,
            sound_asset: Some("sunrise.caf".to_owned()),
            snooze_minutes: Some(9),
            priority: AlertPriority::Critical,
        });
    }

    // Also include 1 already-expired alert that must be ignored.
    upcoming.push(ScheduledAlert {
        id: "expired-01".to_owned(),
        kind: AlertKind::Alarm,
        fire_at: AbsoluteInstant::from_utc_ms(now.utc_ms() - 5_000),
        title: "Expired".to_owned(),
        body: None,
        sound_asset: None,
        snooze_minutes: None,
        priority: AlertPriority::Critical,
    });

    let diff1 = plan_os_horizon(
        &upcoming,
        &[],
        now,
        IOS_UN_NOTIFICATION_SLOT_CAP,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );

    assert_eq!(diff1.to_schedule.len(), IOS_UN_NOTIFICATION_SLOT_CAP);
    assert_eq!(diff1.overflow_count, 75 - IOS_UN_NOTIFICATION_SLOT_CAP);
    assert!(diff1.to_cancel.is_empty());

    // All 5 critical alarms made it into the 64-slot horizon.
    for i in 1..=5 {
        let expected_id = format!("alarm-{i:02}");
        assert!(
            diff1.to_schedule.iter().any(|a| a.id == expected_id),
            "critical alarm {expected_id} must survive 64-slot cap"
        );
    }

    // Output is chronologically sorted and fully redacted.
    assert!(
        diff1
            .to_schedule
            .windows(2)
            .all(|pair| pair[0].fire_at <= pair[1].fire_at)
    );
    assert!(
        diff1
            .to_schedule
            .iter()
            .all(|a| a.redaction == RedactionOutcome::Redacted && !a.title.contains("Private"))
    );

    // Re-planning with the armed set must be strictly idempotent (zero OS churn).
    let armed = diff1.apply(&[]);
    let diff2 = plan_os_horizon(
        &upcoming,
        &armed,
        now,
        IOS_UN_NOTIFICATION_SLOT_CAP,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert!(diff2.is_empty());
    assert_eq!(diff2.retained_ids.len(), IOS_UN_NOTIFICATION_SLOT_CAP);

    // Shifting a single alarm's time cancels and reschedules ONLY that one alarm.
    let mut shifted = upcoming.clone();
    for item in &mut shifted {
        if item.id == "alarm-01" {
            item.fire_at = item.fire_at.saturating_add(Duration::from_secs(600));
        }
    }
    let diff3 = plan_os_horizon(
        &shifted,
        &armed,
        now,
        IOS_UN_NOTIFICATION_SLOT_CAP,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert_eq!(diff3.to_cancel, vec!["alarm-01".to_owned()]);
    assert_eq!(diff3.to_schedule.len(), 1);
    assert_eq!(diff3.to_schedule[0].id, "alarm-01");
    assert_eq!(diff3.retained_ids.len(), IOS_UN_NOTIFICATION_SLOT_CAP - 1);
}

#[test]
fn ios_dual_path_switches_between_alarm_kit_and_un_fallback_plus_activity_kit() {
    let now = base_instant();
    let upcoming: Vec<ScheduledAlert> = (1..=70u64)
        .map(|i| {
            sample_secret_alert(
                &format!("ios-alarm-{i:03}"),
                i * 60,
                AlertPriority::Critical,
            )
        })
        .collect();

    // iOS 26 uses AlarmKit without 64-slot truncation.
    let ios26 = plan_ios_alerts(
        IosOsVersion::new(26, 0),
        &upcoming,
        &[],
        now,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert_eq!(ios26.backend, IosAlarmBackendKind::AlarmKit);
    assert_eq!(ios26.to_schedule.len(), 70);
    assert_eq!(ios26.overflow_count, 0);
    assert!(matches!(
        ios26.to_schedule.first(),
        Some(IosScheduledAlarmDispatch::AlarmKit(payload))
            if payload.stop_intent_identifier == "StopEcclesiaAlarmIntent"
                && payload.secondary_button_behavior == "countdown"
                && !payload.title.contains("medication")
    ));

    // iOS 18 falls back automatically to UNUserNotificationCenter with 64-slot cap.
    let ios18 = plan_ios_alerts(
        IosOsVersion::new(18, 4),
        &upcoming,
        &[],
        now,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert_eq!(
        ios18.backend,
        IosAlarmBackendKind::UserNotificationCenterFallback
    );
    assert_eq!(ios18.to_schedule.len(), IOS_UN_NOTIFICATION_SLOT_CAP);
    assert_eq!(ios18.overflow_count, 6);
    assert!(matches!(
        ios18.to_schedule.first(),
        Some(IosScheduledAlarmDispatch::UserNotification(payload))
            if payload.interruption_level == "timeSensitive"
                && payload.sound_caf_name == "dawn_chime.caf"
    ));

    // ActivityKit Dynamic Island state JSON redacts title when locked.
    let mut anchor = RunningAnchor::countdown(Duration::from_secs(25 * 60));
    anchor.start(now);
    let live = LiveCountdownPayload {
        title: "Board Acquisition Memo".to_owned(),
        mode_label: "Focus".to_owned(),
        anchor,
        accent_hex: "#C85A32".to_owned(),
    };
    let locked_state = build_activity_kit_state(
        &live,
        now.saturating_add(Duration::from_secs(45)),
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert_eq!(locked_state.display_title, "Focus");
    assert!(!locked_state.is_paused);
    assert!(locked_state.target_epoch_seconds.is_some());
    let json = locked_state.to_json().expect("valid JSON");
    assert!(!json.contains("Board Acquisition"));
}

#[test]
fn windows_winrt_toast_xml_escapes_injection_and_applies_5_minute_sleep_rule() {
    let now = base_instant();
    let hostile = ScheduledAlert {
        id: "alarm<bad>&\"1".to_owned(),
        kind: AlertKind::Alarm,
        fire_at: now.saturating_add(Duration::from_secs(180)), // 3 minutes -> within 5m sleep window
        title: r#"Wake <script>&"now"</script> 'urgent'"#.to_owned(),
        body: Some("Line1 <action>fake</action>\u{0007}".to_owned()),
        sound_asset: None,
        snooze_minutes: Some(9),
        priority: AlertPriority::Critical,
    };

    let visible = redact_alert(
        &hostile,
        NotificationPrivacy::Full,
        VaultLockState::Unlocked,
    );
    let toast = build_scheduled_toast(&visible, now);

    assert_eq!(
        toast.delivery_strategy,
        WindowsDeliveryStrategy::NeedsWaitableTimerFallback
    );
    assert!(toast.xml.contains(r#"scenario="alarm""#));
    assert!(toast.xml.contains(WINRT_ALARM_AUDIO_SRC));
    assert!(toast.xml.contains(r#"arguments="snooze""#));
    assert!(toast.xml.contains(r#"arguments="dismiss""#));
    // Untrusted tags and quotes MUST be XML-escaped and control chars stripped.
    assert!(!toast.xml.contains("<script>"));
    assert!(!toast.xml.contains("<action>fake</action>"));
    assert!(
        toast
            .xml
            .contains("Wake &lt;script&gt;&amp;&quot;now&quot;&lt;/script&gt; &apos;urgent&apos;")
    );
    assert!(!toast.xml.contains('\u{0007}'));
    assert_eq!(escape_xml("A&B<C>"), "A&amp;B&lt;C&gt;");

    // Alert 10 minutes out (> 5-minute window) uses ScheduledToastOnly.
    let later = sample_secret_alert("alarm-later", 600, AlertPriority::Critical);
    let later_redacted = redact_alert(
        &later,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    let later_toast = build_scheduled_toast(&later_redacted, now);
    assert_eq!(
        later_toast.delivery_strategy,
        WindowsDeliveryStrategy::ScheduledToastOnly
    );

    // Windows Privacy Screen & clipboard exclusion contract.
    let contract = windows_privacy_contract(PrivacyScreenState::Enabled);
    assert_eq!(contract.display_affinity, WDA_EXCLUDEFROMCAPTURE);
    assert_eq!(
        contract.exclude_monitor_format,
        CLIPBOARD_EXCLUDE_MONITOR_FORMAT
    );
}

#[test]
fn macos_status_item_and_un_notification_request_respect_privacy_and_caf_limits() {
    let now = base_instant();
    let mut anchor = RunningAnchor::countdown(Duration::from_secs(25 * 60));
    anchor.start(now);
    let t1 = now.saturating_add(Duration::from_secs(45)); // 24:15 remaining

    let live = LiveCountdownPayload {
        title: "Deep Work".to_owned(),
        mode_label: "Focus".to_owned(),
        anchor,
        accent_hex: "#2B5B84".to_owned(),
    };

    assert_eq!(
        format_status_item(
            &live,
            t1,
            NotificationPrivacy::RedactedWhenLocked,
            VaultLockState::Unlocked
        ),
        "24:15 · Deep Work"
    );
    assert_eq!(
        format_status_item(
            &live,
            t1,
            NotificationPrivacy::RedactedWhenLocked,
            VaultLockState::Locked
        ),
        "24:15 · Focus"
    );
    assert_eq!(
        format_status_item(
            &live,
            t1,
            NotificationPrivacy::AlwaysPrivate,
            VaultLockState::Unlocked
        ),
        "24:15 · Focus"
    );

    // UNNotificationRequest clamps duration to <= 30 s and normalizes sound extension to .caf.
    let alert = sample_secret_alert("mac-alarm-1", 600, AlertPriority::Critical);
    let redacted = redact_alert(&alert, NotificationPrivacy::Full, VaultLockState::Unlocked);
    let req = build_un_notification_request(&redacted, Some(90));
    assert_eq!(
        req.interruption_level,
        MacOsInterruptionLevel::TimeSensitive
    );
    assert_eq!(req.sound_caf_name, "dawn_chime.caf");
    assert_eq!(req.sound_duration_secs, MACOS_MAX_CAF_SOUND_SECS);

    let privacy = macos_privacy_contract(PrivacyScreenState::Enabled);
    assert_eq!(privacy.window_sharing_type, MacOsWindowSharingType::None);
    assert_eq!(
        privacy.pasteboard_concealed_type,
        MACOS_PASTEBOARD_CONCEALED_TYPE
    );
}

#[test]
fn linux_systemd_user_units_dbus_payload_and_prepare_for_sleep_hook() {
    let now = base_instant();
    let alert = sample_secret_alert(
        "morning/alarm\nExecStart=evil",
        900,
        AlertPriority::Critical,
    );
    let redacted = redact_alert(
        &alert,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );

    let units = build_systemd_user_units(&redacted, "/usr/bin/ecclesia-time-planner")
        .expect("valid systemd units");
    assert!(units.timer_unit_name.ends_with(".timer"));
    assert!(units.service_unit_name.ends_with(".service"));
    assert_eq!(units.on_calendar_utc, "2026-11-28 08:15:00 UTC");
    assert!(
        units
            .timer_unit_content
            .contains("OnCalendar=2026-11-28 08:15:00 UTC")
    );
    assert!(units.timer_unit_content.contains("Persistent=true"));
    assert!(units.service_unit_content.contains("Type=oneshot"));
    // Injection attempt inside alert.id cannot introduce a second ExecStart directive.
    assert_eq!(units.service_unit_content.matches("ExecStart=").count(), 1);
    assert!(!units.timer_unit_content.contains("medication"));

    let dbus = build_dbus_notification(&redacted);
    assert_eq!(dbus.urgency, DesktopUrgency::Critical);
    assert_eq!(dbus.urgency.as_byte(), 2);
    assert_eq!(
        dbus.actions,
        vec![
            ("snooze".to_owned(), "Snooze".to_owned()),
            ("dismiss".to_owned(), "Dismiss".to_owned()),
        ]
    );

    let reconciler = SleepWakeReconciler::with_defaults();
    let going = handle_prepare_for_sleep(
        PrepareForSleepEvent {
            phase: Login1SleepPhase::GoingToSleep,
            elapsed_sleep: Duration::ZERO,
            observed_at: now,
        },
        &reconciler,
    );
    assert!(going.is_empty());

    let resumed = handle_prepare_for_sleep(
        PrepareForSleepEvent {
            phase: Login1SleepPhase::ResumedFromSleep,
            elapsed_sleep: Duration::from_secs(1_800),
            observed_at: now.saturating_add(Duration::from_secs(1_800)),
        },
        &reconciler,
    );
    assert!(resumed.contains(&ReconcileAction::ReconcileRunningAnchors));
    assert!(resumed.contains(&ReconcileAction::ReArmFloatingAlarms));
}

#[test]
fn android_alarm_clock_progress_style_segments_capabilities_and_recovery() {
    let now = base_instant();
    let caps = AndroidManifestCapabilities {
        api_level: ANDROID_API_PROMOTED_LIVE_UPDATES,
        use_exact_alarm: AndroidPermissionState::Granted,
        post_promoted_notifications: AndroidPermissionState::Denied,
        use_full_screen_intent: AndroidPermissionState::Granted,
    };
    assert!(caps.can_schedule_alarm_clock());
    assert!(!caps.can_post_promoted_live_update());
    assert!(caps.can_show_full_screen_alarm());
    assert_eq!(
        caps.missing_permissions(),
        vec![PERM_POST_PROMOTED_NOTIFICATIONS]
    );

    let denied_all = AndroidManifestCapabilities {
        api_level: 36,
        use_exact_alarm: AndroidPermissionState::Denied,
        post_promoted_notifications: AndroidPermissionState::Denied,
        use_full_screen_intent: AndroidPermissionState::Denied,
    };
    assert_eq!(
        denied_all.missing_permissions(),
        vec![
            PERM_USE_EXACT_ALARM,
            PERM_POST_PROMOTED_NOTIFICATIONS,
            PERM_USE_FULL_SCREEN_INTENT
        ]
    );

    let alert = sample_secret_alert("android-wake-1", 600, AlertPriority::Critical);
    let redacted = redact_alert(
        &alert,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    let spec = build_alarm_clock_spec(&redacted);
    assert_eq!(spec.trigger_at_utc_ms, redacted.fire_at.utc_ms());
    assert_eq!(
        spec.extras.get("redacted").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        spec.extras.get("title").map(String::as_str),
        Some("Ecclesia Alarm")
    );

    // Two-segment ProgressStyle live update (halfway through 20m countdown).
    let mut anchor = RunningAnchor::countdown(Duration::from_secs(20 * 60));
    anchor.start(now);
    let mid = now.saturating_add(Duration::from_secs(10 * 60));
    let live = LiveCountdownPayload {
        title: "Tax Filing Review".to_owned(),
        mode_label: "Deep Work".to_owned(),
        anchor,
        accent_hex: "#C85A32".to_owned(),
    };
    let update = build_progress_style_live_update(
        &live,
        mid,
        NotificationPrivacy::RedactedWhenLocked,
        VaultLockState::Locked,
    );
    assert_eq!(update.title, "Deep Work");
    assert!(!update.title.contains("Tax"));
    assert_eq!(update.short_critical_text, "10:00");
    assert_eq!(update.progress, 500);
    assert_eq!(update.max_progress, 1_000);
    assert_eq!(update.segments.len(), 2);
    assert_eq!(update.segments[0].length, 500);
    assert_eq!(update.segments[1].length, 500);

    // Multi-segment ProgressStyle builder produces milestone points between phases.
    let multi = build_segmented_progress_update(
        &live,
        mid,
        NotificationPrivacy::Full,
        VaultLockState::Unlocked,
        vec![
            AndroidProgressSegment {
                label: "Warmup".to_owned(),
                length: 200,
                color_hex: "#6B8E23".to_owned(),
            },
            AndroidProgressSegment {
                label: "Focus".to_owned(),
                length: 600,
                color_hex: "#C85A32".to_owned(),
            },
            AndroidProgressSegment {
                label: "Wrap-up".to_owned(),
                length: 200,
                color_hex: "#2B5B84".to_owned(),
            },
        ],
    )
    .expect("valid segments");
    assert_eq!(multi.max_progress, 1_000);
    assert_eq!(multi.points.len(), 2);
    assert_eq!(multi.points[0].position, 200);
    assert_eq!(multi.points[1].position, 800);

    // Recovery triggers.
    let force_stop = plan_android_recovery(AndroidRecoveryTrigger::ForceStoppedRestart);
    assert!(force_stop.re_register_all_alarm_clocks);
    assert!(force_stop.show_force_stop_banner);

    let tz_change = plan_android_recovery(AndroidRecoveryTrigger::TimezoneChanged);
    assert!(tz_change.re_resolve_floating_locals);
    assert!(!tz_change.show_force_stop_banner);
}

#[test]
fn ephemeral_clipboard_guard_wipes_matching_secret_and_never_clobbers_user_copy() {
    let t0 = base_instant();
    let mut guard = EphemeralClipboardGuard::with_default_ttl();
    let secret = b"abandon ability able about above absent absorb abstract";

    assert_eq!(
        guard.evaluate_wipe(secret, t0),
        ClipboardWipeDecision::NotArmed
    );

    guard.record_copy(secret, t0);
    assert!(guard.is_armed());

    // Debug formatting must never leak the copied secret.
    let debug_str = format!("{guard:?}");
    assert!(!debug_str.contains("abandon"));

    // At 10s elapsed, 20s remain.
    let t_early = t0.saturating_add(Duration::from_secs(10));
    assert_eq!(
        guard.evaluate_wipe(secret, t_early),
        ClipboardWipeDecision::WaitRemaining(Duration::from_secs(20))
    );

    // At 30s elapsed, if the user copied something unrelated, DO NOT clobber it.
    let t_expire = t0.saturating_add(Duration::from_secs(30));
    assert_eq!(
        guard.evaluate_wipe(b"https://example.com/meeting-notes", t_expire),
        ClipboardWipeDecision::SkipUserReplacedContent
    );

    // If clipboard still contains the exact secret at 30s, wipe and consume/disarm.
    assert_eq!(
        guard.evaluate_and_consume(secret, t_expire),
        ClipboardWipeDecision::WipeClipboard
    );
    assert!(!guard.is_armed());
}

#[test]
fn keystore_disclosures_capabilities_and_sleep_timezone_reconciliation() {
    assert!(!KeystoreProvider::AppleSecureEnclave.requires_user_disclosure());
    assert!(!KeystoreProvider::AndroidStrongBox.requires_user_disclosure());
    assert!(!KeystoreProvider::WindowsTpmHello.requires_user_disclosure());
    assert!(KeystoreProvider::WindowsDpapiFallback.requires_user_disclosure());
    assert!(KeystoreProvider::LinuxSecretService.requires_user_disclosure());
    assert!(KeystoreProvider::SoftwareArgon2Only.requires_user_disclosure());

    for target in [
        PlatformTarget::Windows,
        PlatformTarget::MacOs,
        PlatformTarget::Linux,
        PlatformTarget::Android,
        PlatformTarget::Ios,
    ] {
        let caps = capabilities_for(target);
        assert_eq!(caps.target, target);
        assert!(caps.supports_exact_wake_when_closed);
    }

    let reconciler = SleepWakeReconciler::with_defaults();
    let now = base_instant();

    // Unchanged timezone is a clean no-op.
    assert!(
        reconciler
            .reconcile(&SystemClockEvent::TimezoneChanged {
                previous_tz: "America/New_York".to_owned(),
                current_tz: "America/New_York".to_owned(),
                changed_at: now,
            })
            .is_empty()
    );

    // Real timezone flight triggers floating-alarm re-arming.
    let tz_actions = reconciler.reconcile(&SystemClockEvent::TimezoneChanged {
        previous_tz: "America/New_York".to_owned(),
        current_tz: "Asia/Tokyo".to_owned(),
        changed_at: now,
    });
    assert_eq!(
        tz_actions,
        vec![
            ReconcileAction::ReArmFloatingAlarms,
            ReconcileAction::RefreshLiveCountdowns,
        ]
    );

    // Large negative NTP/manual clock jump emits WarnClockSkew.
    let skew_actions = reconciler.reconcile(&SystemClockEvent::SystemClockJumped {
        delta_ms: -300_000,
        observed_at: now,
    });
    assert!(skew_actions.contains(&ReconcileAction::ReconcileRunningAnchors));
    assert!(skew_actions.contains(&ReconcileAction::WarnClockSkew { delta_ms: -300_000 }));

    // Device reboot re-arms all OS alarms.
    let boot_actions = reconciler.reconcile(&SystemClockEvent::DeviceRebooted { booted_at: now });
    assert!(boot_actions.contains(&ReconcileAction::ReArmAllOsAlarms));
    assert!(boot_actions.contains(&ReconcileAction::ReArmFloatingAlarms));
}
