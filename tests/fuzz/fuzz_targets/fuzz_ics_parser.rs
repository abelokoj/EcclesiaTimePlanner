#![no_main]

use ecclesia_calinterop::{
    generate_ics, ics_event_to_time_block, ics_todo_to_rich_task, parse_deep_link, parse_ics,
};
use libfuzzer_sys::fuzz_target;

/// Bound conversion loop per fuzz input so synthetic calendars with huge component counts stay fast.
const MAX_CONVERTED_COMPONENTS: usize = 64;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };

    // 1. Untrusted RFC 5545 iCalendar (.ics) parsing, generation, and domain conversion.
    if let Ok(calendar) = parse_ics(input) {
        let regenerated = generate_ics(&calendar);
        let _ = parse_ics(&regenerated);

        for (idx, event) in calendar
            .events
            .iter()
            .take(MAX_CONVERTED_COMPONENTS)
            .enumerate()
        {
            let _ = ics_event_to_time_block(event, (idx as u64) + 1, "Imported", "#4A6FA5");
        }
        for (idx, todo) in calendar
            .todos
            .iter()
            .take(MAX_CONVERTED_COMPONENTS)
            .enumerate()
        {
            let _ = ics_todo_to_rich_task(todo, (idx as u64) + 1);
        }
    }

    // 2. Untrusted `ecclesia-time://` and `ecclesia-notes://` deep-link URI validation.
    let _ = parse_deep_link(input);
});
