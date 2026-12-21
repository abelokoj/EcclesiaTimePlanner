#![no_main]

use std::collections::BTreeMap;

use ecclesia_temporal::{CivilDate, CivilTime, RRuleSpec, RecurrenceRule, expand_occurrences};
use libfuzzer_sys::fuzz_target;

/// Cap materialized occurrences during fuzzing to prevent test-harness slowdown on huge windows.
const MAX_FUZZ_OCCURRENCES: usize = 64;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };

    let Ok(spec) = RRuleSpec::parse_rfc5545(input) else {
        return;
    };

    // Validated rules must never panic on canonical serialization or bounded expansion.
    let _ = spec.validate();
    let canonical = spec.to_rfc5545();
    let _ = RRuleSpec::parse_rfc5545(&canonical);

    let (Ok(window_start), Ok(window_end), Ok(start_time)) = (
        CivilDate::try_new(2026, 1, 1),
        CivilDate::try_new(2026, 12, 31),
        CivilTime::try_new(9, 0, 0),
    ) else {
        return;
    };

    let dtstart = window_start.at_time(start_time);
    let rule = RecurrenceRule::RRule(spec);
    let overrides = BTreeMap::new();
    let _ = expand_occurrences(
        &rule,
        dtstart,
        window_start,
        window_end,
        &overrides,
        MAX_FUZZ_OCCURRENCES,
    );
});
