//! The end-of-run report: what was processed, what it cost, and what went wrong.

use std::time::Duration;

use rori::{Config, ProcessingResult};

use crate::cli::report::problems::report_problems;
use crate::cli::report::table::table;

/// Prints the run summary.
pub fn report(result: &ProcessingResult, elapsed: Duration, config: &Config, verbose: u8) {
    println!();
    print!("{}", table(result, config));
    println!();
    report_problems(result, verbose);
    println!("{}", footer(result, elapsed, config.dry_run));
}

/// The cost of the run, and whether it changed anything.
fn footer(result: &ProcessingResult, elapsed: Duration, dry_run: bool) -> String {
    let micros = u64::try_from(elapsed.as_micros())
        .unwrap_or(u64::MAX)
        .max(1);
    let chunks_per_second = u64::from(result.total_chunk_stats.total)
        .saturating_mul(1_000_000)
        .checked_div(micros)
        .unwrap_or(0);

    let mut line = format!("{elapsed:.1?}, {} chunks/s", thousands(chunks_per_second));
    if dry_run {
        line.push_str(", dry run");
    }
    line
}

/// Formats `value` with `,` between thousands: `89562` becomes `89,562`.
pub(super) fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0_u64), "0");
        assert_eq!(thousands(999_u64), "999");
        assert_eq!(thousands(1_000_u64), "1,000");
        assert_eq!(thousands(89_562_u64), "89,562");
        assert_eq!(thousands(1_234_567_u64), "1,234,567");
    }
}
