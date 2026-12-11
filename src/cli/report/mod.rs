//! The human-readable result report: the dimension table, the problems, and the cost.

mod problems;

mod summary;

mod table;

pub use summary::report;

/// Left margin shared by every line of the result report.
const INDENT: &str = "  ";
