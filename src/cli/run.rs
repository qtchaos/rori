//! Wiring: validate the arguments, configure logging and rayon, run, then report.

use std::error::Error;
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;
use log::{debug, warn};
use rori::process_world;

use crate::cli::args::Args;
use crate::cli::logging::{error_label, init_logging};
use crate::cli::report::report;

/// Parses the command line and runs the tool, returning the process exit code.
pub fn run() -> ExitCode {
    let args = Args::parse();
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{} {error}", error_label());
            ExitCode::FAILURE
        }
    }
}

fn execute(args: &Args) -> Result<(), Box<dyn Error>> {
    if !args.path.exists() {
        return Err(format!("`{}` does not exist", args.path.display()).into());
    }
    if !args.path.is_dir() {
        return Err(format!("`{}` is not a directory", args.path.display()).into());
    }

    init_logging(args.verbose)?;

    // A failure here only means another part of the program owns the pool, which is harmless.
    rayon::ThreadPoolBuilder::new()
        .num_threads(args.threads)
        .build_global()
        .unwrap_or_else(|error| {
            warn!("could not set the thread pool size: {error}, using the default");
        });
    debug!("Using {} threads", args.threads);

    let config = args.config();
    let start = Instant::now();
    let result = process_world(&args.path, &config)
        .map_err(|error| format!("{}: {error}", args.path.display()))?;
    report(&result, start.elapsed(), &config, args.verbose);

    Ok(())
}
