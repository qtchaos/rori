//! Command-line entry point for `rori`.
//!
//! The `cli` module is compiled into this binary only; the reusable library lives in `lib.rs`.

mod cli;

use std::process::ExitCode;

fn main() -> ExitCode {
    cli::run()
}
