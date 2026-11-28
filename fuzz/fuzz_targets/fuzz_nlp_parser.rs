#![no_main]

use ecclesia_temporal::{
    AbsoluteInstant, ByteSpan, CivilDate, evaluate_time_math, parse_task_input,
    parse_task_input_with_escaped,
};
use libfuzzer_sys::fuzz_target;

/// Fixed UTC reference instant (`2026-11-28T12:00:00Z`) for deterministic time-math fuzzing.
const FUZZ_NOW_UTC_MS: i64 = 1_795_867_200_000;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };

    let Ok(ref_date) = CivilDate::try_new(2026, 11, 28) else {
        return;
    };

    // 1. Natural language task parser must never panic and must maintain strict span invariants.
    let parsed = parse_task_input(input, ref_date);
    let mut prev_end = 0_usize;
    for tok in &parsed.tokens {
        assert!(tok.start <= tok.end && tok.end <= input.len());
        assert!(input.is_char_boundary(tok.start));
        assert!(input.is_char_boundary(tok.end));
        assert!(tok.start >= prev_end);
        assert_eq!(&input[tok.start..tok.end], tok.raw);
        prev_end = tok.end;
    }

    // 2. Escaping a parsed highlight token must also preserve span invariants without panicking.
    if let Some(first) = parsed.tokens.first() {
        let escaped = [ByteSpan::new(first.start, first.end)];
        let reparsed = parse_task_input_with_escaped(input, ref_date, &escaped);
        for tok in &reparsed.tokens {
            assert!(tok.start <= tok.end && tok.end <= input.len());
            assert!(input.is_char_boundary(tok.start));
            assert!(input.is_char_boundary(tok.end));
            assert_eq!(&input[tok.start..tok.end], tok.raw);
        }
    }

    // 3. Command Palette offline time-math evaluator must never panic on untrusted text.
    let _ = evaluate_time_math(input, AbsoluteInstant::from_utc_ms(FUZZ_NOW_UTC_MS), "UTC");
});
