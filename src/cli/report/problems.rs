//! The problem section of the report: unreadable chunks and failed region files.

use std::collections::HashMap;

use console::style;
use rori::ProcessingResult;

use crate::cli::logging::{error_label, warning_label};
use crate::cli::report::INDENT;
use crate::cli::report::summary::thousands;

/// Up to this many failed regions are listed by file name even without `-v`.
const INLINE_FAILURES: usize = 3;

/// Reports what the run had to skip, grouped by reason.
///
/// A damaged world fails the same way thousands of times, so the default view is a count per
/// reason. `-v` adds the list of region files.
pub fn report_problems(result: &ProcessingResult, verbose: u8) {
    let unreadable = result.unreadable_chunks > 0;
    if unreadable {
        eprintln!(
            "{} {} chunks could not be read and were kept",
            warning_label(),
            thousands(u64::from(result.unreadable_chunks))
        );
    }

    if result.failures.is_empty() {
        if unreadable {
            eprintln!();
        }
        return;
    }

    let attempted = result.total_regions + result.failures.len();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for failure in &result.failures {
        *counts.entry(failure.message.as_str()).or_default() += 1;
    }
    let mut reasons: Vec<(&str, usize)> = counts.into_iter().collect();
    // Most common reason first; ties keep a stable order so two runs print the same report.
    reasons.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(right.0)));

    let failed = result.failures.len();
    let headline = match reasons.as_slice() {
        [(reason, _)] => format!("{failed} of {attempted} regions failed: {reason}"),
        _ => format!("{failed} of {attempted} regions failed"),
    };
    eprintln!("{} {headline}", error_label());
    if reasons.len() > 1 {
        for (reason, count) in &reasons {
            eprintln!("{INDENT}{count} × {reason}");
        }
    }

    if verbose > 0 || result.failures.len() <= INLINE_FAILURES {
        for failure in &result.failures {
            eprintln!("{INDENT}{}: {}", failure.path.display(), failure.message);
        }
    } else {
        eprintln!(
            "{INDENT}{}",
            style("pass -v to list the affected files")
                .dim()
                .for_stderr()
        );
    }
    eprintln!();
}
