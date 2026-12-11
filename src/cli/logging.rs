//! Log setup, and the labels shared by the log and the report.

use std::io::Write as _;

use console::{StyledObject, style};
use log::Level;

/// The `error:` prefix of a fatal or per-region problem line.
pub fn error_label() -> StyledObject<&'static str> {
    style("error:").red().bold().for_stderr()
}

/// The `warning:` prefix of a non-fatal problem line.
pub fn warning_label() -> StyledObject<&'static str> {
    style("warning:").yellow().bold().for_stderr()
}

/// Configures the global logger for the requested verbosity.
///
/// # Errors
/// Returns an error when the verbosity is above `-vv` or when a logger is already installed.
pub fn init_logging(verbosity: u8) -> Result<(), Box<dyn std::error::Error>> {
    let level = match verbosity {
        0 => log::LevelFilter::Info,
        1 => log::LevelFilter::Debug,
        2 => log::LevelFilter::Trace,
        _ => return Err("maximum verbosity is -vv".into()),
    };

    env_logger::Builder::new()
        .filter_level(level)
        // Log lines carry their own styling; the progress bar shares stderr with them, so the
        // writer keeps each line above the bar instead of letting the bar overwrite it.
        .write_style(env_logger::WriteStyle::Always)
        .target(env_logger::Target::Pipe(Box::new(rori::log_writer())))
        .format(format_log)
        .try_init()?;

    Ok(())
}

/// Formats one log record: a coloured label for problems, plain text for status lines, and the
/// module path only when the extra detail is what the caller asked for.
fn format_log(
    buffer: &mut env_logger::fmt::Formatter,
    record: &log::Record<'_>,
) -> std::io::Result<()> {
    match record.level() {
        Level::Error => writeln!(
            buffer,
            "{} {}",
            error_label(),
            style(record.args()).bold().for_stderr()
        ),
        Level::Warn => writeln!(buffer, "{} {}", warning_label(), record.args()),
        Level::Info => writeln!(buffer, "{}", record.args()),
        Level::Debug | Level::Trace => {
            let level = match record.level() {
                Level::Debug => "debug",
                _ => "trace",
            };
            let target = record
                .target()
                .strip_prefix("rori::")
                .unwrap_or_else(|| record.target());
            writeln!(
                buffer,
                "{} {}: {}",
                style(level).dim().for_stderr(),
                style(target).dim().for_stderr(),
                record.args()
            )
        }
    }
}
