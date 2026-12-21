//! Offline time-math evaluation command (`ecclesia-time math`).

use std::io::Write;

use ecclesia_temporal::math::{TimeMathKind, evaluate_time_math};
use ecclesia_temporal::timezone::resolve_timezone_alias;
use ecclesia_temporal::{AbsoluteInstant, TemporalError};

use crate::cli::MathArgs;
use crate::error::CliError;

/// Executes `ecclesia-time math`.
pub(crate) fn run<W: Write>(
    args: &MathArgs,
    now: AbsoluteInstant,
    out: &mut W,
) -> Result<(), CliError> {
    let trimmed_expr = args.expression.trim();
    if trimmed_expr.is_empty() {
        return Err(CliError::InvalidArgument(
            "math expression must not be empty".to_owned(),
        ));
    }

    let tz = resolve_timezone_alias(&args.tz)
        .ok_or_else(|| TemporalError::UnknownTimezone(args.tz.clone()))?;

    let result = evaluate_time_math(trimmed_expr, now, &tz)
        .ok_or_else(|| CliError::UnrecognizedMathExpression(trimmed_expr.to_owned()))?;

    writeln!(out, "Kind:   {}", format_kind(result.kind))?;
    writeln!(out, "Result: {}", result.display)?;
    writeln!(out, "Detail: {}", result.detail)?;
    Ok(())
}

fn format_kind(kind: TimeMathKind) -> &'static str {
    match kind {
        TimeMathKind::TimeArithmetic => "Time Arithmetic",
        TimeMathKind::TimeDifference => "Time Difference",
        TimeMathKind::TimezoneConversion => "Timezone Conversion",
        TimeMathKind::WorkdayCount => "Workday Count",
        TimeMathKind::CalendarDayCount => "Calendar Day Count",
        TimeMathKind::UnixTimestamp => "Unix Timestamp",
    }
}
