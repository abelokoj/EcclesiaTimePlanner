//! Comprehensive Phase 7 integration tests for `ecclesia-calinterop`:
//! RFC 5545 iCalendar round-trips, SSRF protections, CalDAV XML & live local ETag
//! conflict tests, migration importers/exporters, and Ecclesia deep-link security.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use ecclesia_calinterop::caldav::{
    build_calendar_multiget_xml, build_calendar_query_xml, build_propfind_calendars_xml,
    parse_calendar_list_multistatus, parse_calendar_objects_multistatus,
};
use ecclesia_calinterop::{
    CalDavClient, CalDavConfig, CalDavError, DeepLinkAction, DeepLinkError, DeletePrecondition,
    ExportedTimeBlock, IcsCalendar, IcsDateTime, IcsError, IcsEventStatus, IcsTodoStatus,
    ImportFormat, NetError, NetworkPolicy, PutPrecondition, WorkspaceExportBundle, build_deep_link,
    export_bundle_ics, export_bundle_json, fetch_ics_subscription,
    fetch_ics_subscription_with_policy, generate_ics, ics_event_to_time_block,
    ics_todo_to_rich_task, import_bundle_json, import_habit_json, import_taskpaper,
    import_ticktick_csv, import_todoist_csv, parse_deep_link, parse_ics, rich_task_to_ics_todo,
    time_block_to_ics_event, validate_outbound_url,
};
use ecclesia_temporal::{AbsoluteInstant, CivilDate, FloatingLocal, Frequency, ZonedDateTime};
use ecclesia_time_core::{
    HabitEntryKind, HabitKind, HabitSchedule, NaiveDay, Priority, ProjectMode, RichTask,
    TaskStatus, TimeBlock, WEEKDAY_FRI, WEEKDAY_MON, WEEKDAY_WED,
};

#[test]
fn crate_root_preserves_import_format_variants() {
    let formats = [
        ImportFormat::Ics,
        ImportFormat::Todoist,
        ImportFormat::TickTick,
        ImportFormat::HabitJson,
        ImportFormat::TaskPaper,
        ImportFormat::Things,
        ImportFormat::OmniFocus,
    ];
    assert_eq!(formats.len(), 7);
}

#[test]
fn rfc5545_folded_lines_parameters_escaping_and_round_trip() {
    let raw_ics = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "PRODID:-//Test Fixture//Calendar//EN\r\n",
        "X-WR-CALNAME:Ecclesia\\, Primary\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:evt-folded-001@example.org\r\n",
        "SUMMARY:Deep Work\\, Architecture Review\\; Phase 7\r\n",
        "  Continuation Line\r\n",
        "DESCRIPTION:Line 1\\nLine 2 with \\, commas\\; semicolons and \\\\ slash\r\n",
        "\t plus tab-folded suffix\r\n",
        "DTSTART;TZID=\"America/New_York\":20261128T093000\r\n",
        "DTEND;TZID=America/New_York:20261128T110000\r\n",
        "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE,FR;COUNT=10\r\n",
        "EXDATE;TZID=America/New_York:20261202T093000,20261204T093000\r\n",
        "PRIORITY:2\r\n",
        "STATUS:CONFIRMED\r\n",
        "CATEGORIES:Deep Work,Architecture\\, Core\r\n",
        "LOCATION:Study Room A\r\n",
        "BEGIN:VALARM\r\n",
        "ACTION:DISPLAY\r\n",
        "SUMMARY:Alarm should not overwrite VEVENT summary\r\n",
        "DESCRIPTION:Alarm should not overwrite VEVENT description\r\n",
        "TRIGGER:-PT15M\r\n",
        "END:VALARM\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VTODO\r\n",
        "UID:todo-001@example.org\r\n",
        "SUMMARY:Ship Phase 7 CalDAV client\r\n",
        "DESCRIPTION:Verify Nextcloud\\, Radicale\\, and iCloud fixtures.\\nZero panics.\r\n",
        "DTSTART;VALUE=DATE:20261128\r\n",
        "DUE;VALUE=DATE:20261201\r\n",
        "PRIORITY:1\r\n",
        "STATUS:IN-PROCESS\r\n",
        "CATEGORIES:Engineering,Release\r\n",
        "END:VTODO\r\n",
        "END:VCALENDAR\r\n"
    );

    let parsed = parse_ics(raw_ics).expect("valid folded RFC 5545 calendar");
    assert_eq!(parsed.name.as_deref(), Some("Ecclesia, Primary"));
    assert_eq!(parsed.events.len(), 1);
    assert_eq!(parsed.todos.len(), 1);

    let ev = &parsed.events[0];
    assert_eq!(ev.uid, "evt-folded-001@example.org");
    assert_eq!(
        ev.summary,
        "Deep Work, Architecture Review; Phase 7 Continuation Line"
    );
    assert_eq!(
        ev.description.as_deref(),
        Some("Line 1\nLine 2 with , commas; semicolons and \\ slash plus tab-folded suffix")
    );
    assert_eq!(ev.priority, Some(2));
    assert_eq!(ev.status, Some(IcsEventStatus::Confirmed));
    assert_eq!(ev.categories, vec!["Deep Work", "Architecture, Core"]);
    assert_eq!(ev.location.as_deref(), Some("Study Room A"));
    assert_eq!(ev.exdates.len(), 2);

    let rrule = ev.rrule.as_ref().expect("parsed RRULE");
    assert_eq!(rrule.frequency, Frequency::Weekly);
    assert_eq!(rrule.count, Some(10));
    assert_eq!(rrule.exdates.len(), 2);

    match &ev.dtstart {
        IcsDateTime::Zoned(zdt) => {
            assert_eq!(zdt.tz_id, "America/New_York");
            assert_eq!(zdt.local.hour, 9);
            assert_eq!(zdt.local.minute, 30);
        }
        other => panic!("expected zoned DTSTART, got {other:?}"),
    }

    // Regenerate -> ensure lines respect 75-octet fold rule -> re-parse identically!
    let regenerated = generate_ics(&parsed);
    for line in regenerated.split("\r\n") {
        assert!(
            line.len() <= 75,
            "generated ICS line exceeded 75 octets: {line:?}"
        );
    }
    let reparsed = parse_ics(&regenerated).expect("regenerated ICS must parse cleanly");
    assert_eq!(reparsed, parsed);

    // Domain conversion: VEVENT <-> TimeBlock.
    let block = ics_event_to_time_block(ev, 42, "Default", "#3B7A57").expect("valid TimeBlock");
    assert_eq!(block.id, 42);
    assert_eq!(block.start_minute, 9 * 60 + 30);
    assert_eq!(block.end_minute, 11 * 60);
    assert_eq!(block.calendar_set, "Deep Work");

    let back_event = time_block_to_ics_event(
        &block,
        NaiveDay::try_new(2026, 11, 28).unwrap(),
        Some("America/New_York"),
    )
    .expect("TimeBlock -> IcsEvent");
    assert_eq!(back_event.summary, block.title);
    assert_eq!(
        back_event.dtstart,
        IcsDateTime::Zoned(
            ZonedDateTime::try_new(
                FloatingLocal::try_new(2026, 11, 28, 9, 30, 0).unwrap(),
                "America/New_York",
            )
            .unwrap()
        )
    );

    // Domain conversion: VTODO <-> RichTask.
    let todo = &parsed.todos[0];
    let task = ics_todo_to_rich_task(todo, 77);
    assert_eq!(task.id, 77);
    assert_eq!(task.title, "Ship Phase 7 CalDAV client");
    assert_eq!(task.priority, Priority::P1);
    assert_eq!(task.status, TaskStatus::Active);
    assert_eq!(task.do_date, Some((2026, 11, 28)));
    assert_eq!(task.hard_deadline, Some((2026, 12, 1)));
    assert_eq!(task.tags, vec!["Engineering", "Release"]);

    let back_todo = rich_task_to_ics_todo(&task);
    assert_eq!(back_todo.summary, task.title);
    assert_eq!(back_todo.status, Some(IcsTodoStatus::InProcess));
    assert_eq!(back_todo.priority, Some(1));
    assert_eq!(
        back_todo.due,
        Some(IcsDateTime::Date(CivilDate::try_new(2026, 12, 1).unwrap()))
    );
}

#[test]
fn ssrf_url_validation_rejects_metadata_loopback_private_and_file_schemes() {
    let blocked_public = [
        "http://169.254.169.254/latest/meta-data/",
        "https://169.254.169.254/latest/meta-data/",
        "http://127.0.0.1/cal.ics",
        "https://127.0.0.1/cal.ics",
        "https://[::1]/cal.ics",
        "https://[::ffff:169.254.169.254]/cal.ics",
        "https://10.0.0.5/cal.ics",
        "https://172.16.10.2/cal.ics",
        "https://192.168.1.42/cal.ics",
        "https://localhost/cal.ics",
        "https://radicale.local/cal.ics",
        "https://metadata.google.internal/cal.ics",
        "file:///etc/passwd",
        "http://calendar.example.com/public.ics",
        "https://user:secret@calendar.example.com/public.ics",
    ];

    for url in blocked_public {
        assert!(
            validate_outbound_url(url, NetworkPolicy::PublicHttpsOnly).is_err(),
            "PublicHttpsOnly must reject {url}"
        );
        assert!(
            matches!(fetch_ics_subscription(url), Err(IcsError::NetworkPolicy(_))),
            "fetch_ics_subscription must reject {url} before any network I/O"
        );
    }

    // Even AllowLocal must still reject non-HTTP schemes like file://.
    assert!(matches!(
        validate_outbound_url("file:///etc/passwd", NetworkPolicy::AllowLocal),
        Err(NetError::DisallowedScheme { .. })
    ));

    // AllowLocal permits local self-hosted CalDAV/ICS endpoints.
    assert!(
        validate_outbound_url(
            "http://127.0.0.1:5232/user/cal.ics",
            NetworkPolicy::AllowLocal
        )
        .is_ok()
    );

    // Public HTTPS endpoint passes syntactic validation.
    assert!(
        validate_outbound_url(
            "https://calendar.example.com/feeds/church.ics",
            NetworkPolicy::PublicHttpsOnly
        )
        .is_ok()
    );
}

#[test]
fn caldav_xml_parsers_handle_nextcloud_radicale_and_icloud_fixtures() {
    let nextcloud_propfind = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:s="http://sabredav.org/ns" xmlns:cal="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:oc="http://owncloud.org/ns" xmlns:x1="http://apple.com/ns/ical/">
  <d:response>
    <d:href>/remote.php/dav/calendars/abel/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/></d:resourcetype>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/calendars/abel/personal/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><cal:calendar/></d:resourcetype>
        <d:displayname>Personal &amp; Study</d:displayname>
        <cs:getctag>http://sabre.io/ns/sync/42</cs:getctag>
        <cal:supported-calendar-component-set>
          <cal:comp name="VEVENT"/>
          <cal:comp name="VTODO"/>
        </cal:supported-calendar-component-set>
        <x1:calendar-color>#3B7A57FF</x1:calendar-color>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let nc_cals = parse_calendar_list_multistatus(nextcloud_propfind).expect("Nextcloud PROPFIND");
    assert_eq!(nc_cals.len(), 1);
    assert_eq!(nc_cals[0].href, "/remote.php/dav/calendars/abel/personal/");
    assert_eq!(nc_cals[0].display_name, "Personal & Study");
    assert_eq!(
        nc_cals[0].ctag.as_deref(),
        Some("http://sabre.io/ns/sync/42")
    );
    assert!(nc_cals[0].supports_events);
    assert!(nc_cals[0].supports_todos);
    assert_eq!(nc_cals[0].color.as_deref(), Some("#3B7A57FF"));

    let radicale_report = r#"<?xml version="1.0" encoding="utf-8"?>
<multistatus xmlns="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <response>
    <href>/abel/work/evt-1.ics</href>
    <propstat>
      <prop>
        <getetag>&quot;etag-radicale-99&quot;</getetag>
        <C:calendar-data>BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Radicale//EN
BEGIN:VEVENT
UID:rad-1
SUMMARY:Morning Standup &amp; Planning
DTSTART:20261128T090000Z
DTEND:20261128T093000Z
END:VEVENT
END:VCALENDAR</C:calendar-data>
      </prop>
      <status>HTTP/1.1 200 OK</status>
    </propstat>
  </response>
</multistatus>"#;

    let objects = parse_calendar_objects_multistatus(radicale_report).expect("Radicale REPORT");
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].href, "/abel/work/evt-1.ics");
    assert_eq!(objects[0].etag.as_deref(), Some("\"etag-radicale-99\""));
    let embedded_ics = objects[0].calendar_data.as_deref().expect("calendar-data");
    let parsed_cal = parse_ics(embedded_ics).expect("valid ICS inside CalDAV REPORT");
    assert_eq!(parsed_cal.events[0].summary, "Morning Standup & Planning");

    let icloud_propfind = r#"<?xml version="1.0" encoding="UTF-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:B="http://calendarserver.org/ns/" xmlns:A="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/123456/calendars/home/</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype><D:collection/><A:calendar/></D:resourcetype>
        <D:displayname>Home</D:displayname>
        <B:getctag>FT=-@RU=icloud-ctag-7@S=12</B:getctag>
        <A:supported-calendar-component-set>
          <A:comp name="VEVENT"/>
        </A:supported-calendar-component-set>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#;

    let icloud_cals = parse_calendar_list_multistatus(icloud_propfind).expect("iCloud PROPFIND");
    assert_eq!(icloud_cals.len(), 1);
    assert_eq!(icloud_cals[0].display_name, "Home");
    assert!(icloud_cals[0].supports_events);
    assert!(!icloud_cals[0].supports_todos);

    // Verify request XML builders emit well-formed expected clauses.
    assert!(build_propfind_calendars_xml().contains("cs:getctag"));
    let query_xml = build_calendar_query_xml(
        AbsoluteInstant::from_utc_ms(1_795_824_000_000),
        AbsoluteInstant::from_utc_ms(1_795_910_400_000),
    );
    assert!(query_xml.contains("<c:time-range start=\""));
    let multiget = build_calendar_multiget_xml(&["/cal/a&b.ics"]);
    assert!(multiget.contains("/cal/a&amp;b.ics"));

    // Verify CalDavConfig redacts password in Debug output.
    let cfg = CalDavConfig {
        base_url: "https://caldav.example.com/dav/".to_owned(),
        username: "abel".to_owned(),
        password: "super-secret-app-password".to_owned(),
        network_policy: NetworkPolicy::PublicHttpsOnly,
    };
    let dbg_str = format!("{cfg:?}");
    assert!(!dbg_str.contains("super-secret-app-password"));
    assert!(dbg_str.contains("[REDACTED]"));
}

#[test]
fn local_self_hosted_ics_and_caldav_etag_conflict_protection() {
    // 1. Spawn a tiny single-request local HTTP server for AllowLocal ICS fetch.
    let ics_listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let ics_addr = ics_listener.local_addr().unwrap();
    let ics_thread = thread::spawn(move || {
        if let Ok((mut stream, _)) = ics_listener.accept() {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut req_bytes = Vec::with_capacity(1024);
            let mut chunk = [0_u8; 512];
            while !req_bytes.windows(4).any(|w| w == b"\r\n\r\n") && req_bytes.len() < 8192 {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req_bytes.extend_from_slice(&chunk[..n]),
                }
            }
            let body = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:local-1\r\nSUMMARY:Local Feed Event\r\nDTSTART:20261128T100000Z\r\nDTEND:20261128T110000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/calendar\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });

    let local_url = format!("http://{ics_addr}/feed.ics");
    let fetched = fetch_ics_subscription_with_policy(&local_url, NetworkPolicy::AllowLocal)
        .expect("AllowLocal should fetch loopback feed");
    assert_eq!(fetched.events.len(), 1);
    assert_eq!(fetched.events[0].summary, "Local Feed Event");
    ics_thread.join().unwrap();

    // 2. Spawn a tiny local mock CalDAV server verifying PUT If-Match -> 412 conflict handling.
    let dav_listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let dav_addr = dav_listener.local_addr().unwrap();
    let dav_thread = thread::spawn(move || {
        if let Ok((mut stream, _)) = dav_listener.accept() {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut req_bytes = Vec::with_capacity(2048);
            let mut chunk = [0_u8; 512];
            while !req_bytes.windows(4).any(|w| w == b"\r\n\r\n") && req_bytes.len() < 8192 {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req_bytes.extend_from_slice(&chunk[..n]),
                }
            }
            // Drain the declared Content-Length body before responding so Windows Winsock
            // does not emit TCP RST on unread receive-buffer bytes when closing the socket.
            if let Some(header_end) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&req_bytes[..header_end]);
                let content_len = headers
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                let total_expected = header_end + 4 + content_len;
                while req_bytes.len() < total_expected {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req_bytes.extend_from_slice(&chunk[..n]),
                    }
                }
            }
            let req_text = String::from_utf8_lossy(&req_bytes).into_owned();
            let has_if_match = req_text
                .to_ascii_lowercase()
                .contains("if-match: \"stale-etag\"");
            let status_line = if has_if_match {
                "HTTP/1.1 412 Precondition Failed"
            } else {
                "HTTP/1.1 204 No Content"
            };
            let resp = format!("{status_line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        }
    });

    let client = CalDavClient::new(CalDavConfig {
        base_url: format!("http://{dav_addr}/dav/"),
        username: "tester".to_owned(),
        password: "pw".to_owned(),
        network_policy: NetworkPolicy::AllowLocal,
    })
    .expect("AllowLocal CalDAV client");

    let put_err = client.put_ics(
        "/dav/evt-1.ics",
        "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n",
        PutPrecondition::IfMatch("\"stale-etag\"".to_owned()),
    );
    assert!(matches!(
        put_err,
        Err(CalDavError::PreconditionFailed { .. })
    ));
    dav_thread.join().unwrap();

    // Also verify DELETE precondition enum constructs cleanly without bools.
    let _ = DeletePrecondition::IfMatch("\"etag-1\"".to_owned());
}

#[test]
fn todoist_csv_importer_handles_quotes_priorities_indents_and_notes() {
    let csv = concat!(
        "TYPE,CONTENT,DESCRIPTION,PRIORITY,INDENT,AUTHOR,RESPONSIBLE,DATE,DATE_LANG,TIMEZONE\r\n",
        "section,Phase 7 Launch,,,,,,,,\r\n",
        "task,\"Ship CalDAV, ICS, and importers @release\",\"Handle \"\"quoted\"\" fields,\nand multi-line descriptions\",1,1,Abel,,2026-11-28,en,UTC\r\n",
        "task,Write integration tests,Cover SSRF & ETag 412,2,2,Abel,,Nov 29 2026,en,UTC\r\n",
        "note,Remember to run cargo clippy -- -D warnings,,,,,,,,\r\n",
        "task,Delegate UI polish,,3,1,Abel,Design Team,2026-12-01,en,UTC\r\n",
        ",,,,,,,,,\r\n"
    );

    let res = import_todoist_csv(csv).expect("valid Todoist CSV");
    assert_eq!(res.sections.len(), 1);
    assert_eq!(res.sections[0].title, "Phase 7 Launch");
    assert_eq!(res.tasks.len(), 3);
    assert_eq!(res.skipped_rows, 1);

    let t1 = &res.tasks[0];
    assert_eq!(t1.title, "Ship CalDAV, ICS, and importers");
    assert_eq!(t1.tags, vec!["release"]);
    assert_eq!(
        t1.notes_markdown,
        "Handle \"quoted\" fields,\nand multi-line descriptions"
    );
    assert_eq!(t1.priority, Priority::P1);
    assert_eq!(t1.parent_id, None);
    assert_eq!(t1.section_id, Some(1));
    assert_eq!(t1.do_date, Some((2026, 11, 28)));

    let t2 = &res.tasks[1];
    assert_eq!(t2.parent_id, Some(t1.id));
    assert_eq!(t2.priority, Priority::P2);
    assert_eq!(t2.do_date, Some((2026, 11, 29)));
    assert!(t2.notes_markdown.contains("Remember to run cargo clippy"));

    let t3 = &res.tasks[2];
    assert_eq!(t3.priority, Priority::P3);
    assert_eq!(t3.status, TaskStatus::WaitingFor("Design Team".to_owned()));
}

#[test]
fn ticktick_backup_csv_importer_skips_banner_and_imports_checklists_and_hierarchy() {
    let csv = concat!(
        "\"Date: 2026-11-28\"\n",
        "\"Version: 7.0\"\n",
        "\"Status: 0 Normal, 1 Completed, 2 Completed\"\n",
        "Folder Name,List Name,Title,Kind,Tags,Content,Is Check list,Start Date,Due Date,Priority,Status,taskId,parentId\n",
        "Work,Engineering,Release v1.0,TEXT,\"rust, release\",\"[x] Build crate\n[ ] Tag release\",Y,2026-11-28T09:00:00+0000,2026-12-01T17:00:00+0000,5,0,tt-100,\n",
        "Work,Engineering,Audit clippy warnings,TEXT,qa,Check workspace lints,N,,2026-11-30,3,2,tt-101,tt-100\n",
        "Personal,Errands,Old cancelled errand,TEXT,,No longer needed,N,,,1,-1,tt-102,\n"
    );

    let res = import_ticktick_csv(csv).expect("valid TickTick CSV");
    assert_eq!(res.projects.len(), 2);
    assert_eq!(res.projects[0].title, "Work / Engineering");
    assert_eq!(res.tasks.len(), 3);
    assert_eq!(res.skipped_rows, 3);

    let parent = &res.tasks[0];
    assert_eq!(parent.priority, Priority::P1);
    assert_eq!(parent.status, TaskStatus::Active);
    assert_eq!(parent.tags, vec!["rust", "release"]);
    assert_eq!(parent.do_date, Some((2026, 11, 28)));
    assert_eq!(parent.hard_deadline, Some((2026, 12, 1)));
    assert_eq!(parent.checklist.len(), 2);
    assert!(parent.checklist[0].completed);
    assert!(!parent.checklist[1].completed);

    let child = &res.tasks[1];
    assert_eq!(child.parent_id, Some(parent.id));
    assert_eq!(child.priority, Priority::P2);
    assert_eq!(child.status, TaskStatus::Completed);

    let dropped = &res.tasks[2];
    assert_eq!(dropped.priority, Priority::P3);
    assert_eq!(dropped.status, TaskStatus::Dropped);
}

#[test]
fn taskpaper_things_omnifocus_importer_parses_projects_tasks_tags_and_notes() {
    let outline = "\
Ecclesia Launch: @sequential
\t- Finalize RFC 5545 parser @due(2026-12-05) @defer(2026-11-29) @flagged @estimate(45m) @tags(core, calendar)
\t\tEnsure line unfolding handles both spaces and tabs.
\t\t- Add folded-line round-trip test @done(2026-11-28) @qa
\t- Draft release notes @priority(2) @writing
Reading List:
\t- Finish horology monograph @dropped
";

    let res = import_taskpaper(outline).expect("valid TaskPaper outline");
    assert_eq!(res.projects.len(), 2);
    assert_eq!(res.projects[0].title, "Ecclesia Launch");
    assert_eq!(res.projects[0].mode, ProjectMode::Sequential);
    assert_eq!(res.projects[1].title, "Reading List");
    assert_eq!(res.projects[1].mode, ProjectMode::Parallel);

    assert_eq!(res.tasks.len(), 4);
    let t0 = &res.tasks[0];
    assert_eq!(t0.title, "Finalize RFC 5545 parser");
    assert_eq!(t0.hard_deadline, Some((2026, 12, 5)));
    assert_eq!(t0.defer_until, Some((2026, 11, 29)));
    assert_eq!(t0.priority, Priority::P1);
    assert_eq!(t0.estimate_minutes, Some(45));
    assert_eq!(t0.tags, vec!["core", "calendar"]);
    assert_eq!(
        t0.notes_markdown,
        "Ensure line unfolding handles both spaces and tabs."
    );

    let t1 = &res.tasks[1];
    assert_eq!(t1.parent_id, Some(t0.id));
    assert_eq!(t1.status, TaskStatus::Completed);
    assert_eq!(t1.tags, vec!["qa"]);

    let t2 = &res.tasks[2];
    assert_eq!(t2.priority, Priority::P2);
    assert_eq!(t2.tags, vec!["writing"]);

    let t3 = &res.tasks[3];
    assert_eq!(t3.project_id, Some(res.projects[1].id));
    assert_eq!(t3.status, TaskStatus::Dropped);
}

#[test]
fn streakpaper_habit_json_importer_populates_habits_logs_and_tracker() {
    let json = r##"{
        "habits": [
            {
                "id": "h-read",
                "name": "Deep Reading",
                "type": "count",
                "target": 20,
                "unit": "pages",
                "color": "#2E7D32",
                "kind": "challenge",
                "days": [0, 1, 2, 3, 4, 5, 6],
                "start": "2026-11-01",
                "end": "2026-12-10"
            },
            {
                "id": "h-run",
                "name": "Morning Run",
                "type": "timed",
                "target": 30,
                "unit": "min",
                "color": "#B85C38",
                "kind": "weekdays",
                "days": ["mon", "wed", "fri"],
                "start": "2026-11-02",
                "end": null
            },
            {
                "id": "h-pray",
                "name": "Morning Prayer",
                "type": "check",
                "target": 1,
                "unit": "",
                "color": "#4A6FA5",
                "kind": "daily",
                "days": null,
                "start": "2026-11-01",
                "end": null
            }
        ],
        "log": {
            "h-read": {
                "2026-11-01": 25,
                "2026-11-02": { "value": 20, "note": "Chapter 4" },
                "2026-11-03": "grace"
            },
            "h-run": {
                "2026-11-02": 35,
                "2026-11-04": 30
            },
            "h-pray": {
                "2026-11-01": true,
                "2026-11-02": true
            }
        }
    }"##;

    let res = import_habit_json(json).expect("valid Streakpaper JSON");
    assert_eq!(res.habits.len(), 3);
    assert_eq!(res.entries.len(), 7);

    let read = &res.habits[0];
    assert_eq!(read.title, "Deep Reading");
    assert_eq!(
        read.kind,
        HabitKind::Count {
            target: 20,
            unit: "pages".to_owned()
        }
    );
    assert_eq!(read.schedule, HabitSchedule::Daily);
    assert_eq!(read.total_challenge_days(), Some(40));

    let run = &res.habits[1];
    assert_eq!(run.kind, HabitKind::Timed { target_minutes: 30 });
    assert_eq!(
        run.schedule,
        HabitSchedule::Weekdays(WEEKDAY_MON | WEEKDAY_WED | WEEKDAY_FRI)
    );

    let pray = &res.habits[2];
    assert_eq!(pray.kind, HabitKind::Check);

    let grace_entry = res
        .tracker
        .entry(read.id, NaiveDay::try_new(2026, 11, 3).unwrap())
        .expect("grace day logged");
    assert_eq!(grace_entry.kind, HabitEntryKind::GraceDay);

    let stats = res
        .tracker
        .streak_stats(pray.id, NaiveDay::try_new(2026, 11, 2).unwrap())
        .expect("streak stats");
    assert_eq!(stats.current_streak, 2);
}

#[test]
fn lossless_json_and_ics_bundle_exporters_round_trip() {
    let mut bundle = WorkspaceExportBundle::new();
    bundle.exported_at_utc_ms = Some(1_795_824_000_000);

    let mut task = RichTask::new(10, "Prepare Sunday liturgy");
    task.priority = Priority::P1;
    task.hard_deadline = Some((2026, 11, 29));
    task.tags = vec!["ministry".to_owned()];
    bundle.task_graph.add_task(task).unwrap();

    let block = TimeBlock::try_new(20, "Deep Study", 540, 630, "Study", "#3B7A57").unwrap();
    bundle.time_blocks.push(ExportedTimeBlock {
        date: NaiveDay::try_new(2026, 11, 28).unwrap(),
        tz_id: Some("America/New_York".to_owned()),
        block,
    });

    let json = export_bundle_json(&bundle).expect("export bundle JSON");
    let restored = import_bundle_json(&json).expect("import bundle JSON");
    assert_eq!(restored, bundle);

    let ics = export_bundle_ics(&bundle, "Ecclesia Export").expect("export bundle ICS");
    let cal: IcsCalendar = parse_ics(&ics).expect("exported ICS must re-parse cleanly");
    assert_eq!(cal.name.as_deref(), Some("Ecclesia Export"));
    assert_eq!(cal.events.len(), 1);
    assert_eq!(cal.todos.len(), 1);
    assert_eq!(cal.events[0].summary, "Deep Study");
    assert_eq!(cal.todos[0].summary, "Prepare Sunday liturgy");
}

#[test]
fn deeplink_codec_round_trips_valid_actions_and_rejects_security_threats() {
    let actions = [
        DeepLinkAction::OpenTask { task_id: 42 },
        DeepLinkAction::OpenDay {
            date: NaiveDay::try_new(2026, 11, 28).unwrap(),
        },
        DeepLinkAction::StartFocus {
            task_id: Some(42),
            duration_minutes: Some(25),
        },
        DeepLinkAction::StartFocus {
            task_id: None,
            duration_minutes: None,
        },
        DeepLinkAction::OpenHabit { habit_id: 7 },
        DeepLinkAction::OpenNote {
            note_id: "sermon-2026-11-28".to_owned(),
            heading: Some("Part 1: Intro".to_owned()),
        },
    ];

    for action in &actions {
        let uri = build_deep_link(action).expect("valid deep link");
        let reparsed = parse_deep_link(&uri).expect("round-trip parse");
        assert_eq!(&reparsed, action, "round-trip mismatch for {uri}");
    }

    // Security rejections per THREAT_MODEL.md:
    let forbidden_uris = [
        "ecclesia-time://recovery?phrase=abandon+ability+able",
        "ecclesia-time://restore?mnemonic=test",
        "ecclesia-time://switch-account?account=attacker",
        "ecclesia-time://oauth?token=eyJhbGciOiJIUzI1NiJ9",
        "ecclesia-time://delete/42",
        "ecclesia-time://wipe",
        "ecclesia-time://reset",
        "ecclesia-time://task/42?delete=true",
        "ecclesia-time://task/42?recovery_phrase=word",
        "ecclesia-notes://note/valid-id#abandon%20ability%20able%20about%20above%20absent%20absorb%20abstract%20absurd%20abuse%20access%20accident",
        "ecclesia-time://user:pass@task/42",
    ];

    for bad in forbidden_uris {
        let err = parse_deep_link(bad).expect_err(&format!("must reject dangerous uri: {bad}"));
        assert!(
            matches!(
                err,
                DeepLinkError::ForbiddenSecurityAction(_) | DeepLinkError::ForbiddenParameter(_)
            ),
            "expected security rejection for {bad}, got {err:?}"
        );
    }

    // Scheme & path-traversal rejections.
    assert!(matches!(
        parse_deep_link("https://example.com/task/1"),
        Err(DeepLinkError::UnsupportedScheme(_))
    ));
    assert!(matches!(
        parse_deep_link("ecclesia-notes://note/a..b"),
        Err(DeepLinkError::InvalidArgument { .. })
    ));
}
