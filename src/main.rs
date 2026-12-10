use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process;
use std::time::{Duration, Instant};

use clap::{Parser, ValueEnum};
use console::{StyledObject, style};
use log::{Level, LevelFilter, debug, error, warn};
use rori::{ChunkStats, Config, Dimension, Policy, ProcessingResult, WorldFormat, process_world};

/// Left margin shared by every line of the result report.
const INDENT: &str = "  ";

/// Up to this many failed regions are listed by file name even without `-v`.
const INLINE_FAILURES: usize = 3;

#[derive(Debug, Clone, ValueEnum)]
enum FormatArg {
    /// Auto-detect world format
    Auto,
    /// Pre-1.26 legacy layout (region/, DIM-1/, DIM1/)
    Legacy,
    /// 1.26+ modern layout (dimensions/minecraft/.../region/)
    Modern,
}

impl FormatArg {
    const fn into_world_format(self) -> Option<WorldFormat> {
        match self {
            Self::Auto => None,
            Self::Legacy => Some(WorldFormat::Legacy),
            Self::Modern => Some(WorldFormat::Modern),
        }
    }
}

#[derive(Debug, Clone, ValueEnum)]
enum DimensionArg {
    /// Process all dimensions (overworld, nether, end)
    All,
    /// Process only the overworld
    Overworld,
    /// Process only the nether (DIM-1)
    Nether,
    /// Process only the end (DIM1)
    End,
}

impl From<DimensionArg> for Vec<Dimension> {
    fn from(arg: DimensionArg) -> Self {
        match arg {
            DimensionArg::All => Dimension::ALL.to_vec(),
            DimensionArg::Overworld => vec![Dimension::Overworld],
            DimensionArg::Nether => vec![Dimension::Nether],
            DimensionArg::End => vec![Dimension::End],
        }
    }
}

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Path to a world directory, a server root, or a single region directory
    path: PathBuf,
    /// Report what would happen without changing any file
    #[arg(long)]
    dry_run: bool,
    /// Include debug output; repeat for traces (-v, -vv)
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
    /// Number of threads to use for parallel processing
    #[arg(short, long, default_value_t = std::thread::available_parallelism().map_or(1, std::num::NonZero::get))]
    threads: usize,
    /// The cumulative number of ticks players have been in a chunk.
    /// Chunks with `InhabitedTime` below or equal to this threshold will be deleted.
    #[arg(short, long, default_value_t = 100)]
    inhabited_time: u32,
    /// Delete whole region files instead of individual chunks
    #[arg(long)]
    delete_regions: bool,
    /// Hide the progress bar
    #[arg(long)]
    no_progress: bool,
    /// Which dimension(s) to process. Only applies if path is a world directory.
    #[arg(short, long, value_enum, default_value = "all")]
    dimension: DimensionArg,
    /// World storage format. 'auto' detects the layout from the directory tree.
    #[arg(long, value_enum, default_value = "auto")]
    format: FormatArg,
}

fn main() {
    let args = Args::parse();

    if !args.path.exists() {
        fail(format!("`{}` does not exist", args.path.display()));
    }
    if !args.path.is_dir() {
        fail(format!("`{}` is not a directory", args.path.display()));
    }

    if let Err(e) = init_logging(args.verbose) {
        fail(format!("cannot start logging: {e}"));
    }

    // Set thread pool size
    rayon::ThreadPoolBuilder::new()
        .num_threads(args.threads)
        .build_global()
        .unwrap_or_else(|e| {
            warn!("could not set the thread pool size: {e}, using the default");
        });

    debug!(
        "Using {} threads w/SIMD {}",
        args.threads,
        is_x86_feature_detected!("sse")
    );

    let config = Config {
        policy: if args.delete_regions {
            Policy::Regions
        } else {
            Policy::Chunks
        },
        dry_run: args.dry_run,
        inhabited_time: args.inhabited_time,
        show_progress: !args.no_progress,
        dimensions: args.dimension.clone().into(),
        format: args.format.clone().into_world_format(),
    };

    // Start timing
    let start = Instant::now();

    let result = match process_world(&args.path, &config) {
        Ok(result) => result,
        Err(e) => {
            error!("{}: {e}", args.path.display());
            process::exit(1);
        }
    };

    report(&result, start.elapsed(), &config, args.verbose);
}

/// Prints the run summary: what was processed, what it cost, and what went wrong.
fn report(result: &ProcessingResult, elapsed: Duration, config: &Config, verbose: u8) {
    println!();
    print!("{}", table(result, config));
    println!();
    report_problems(result, verbose);
    println!("{}", footer(result, elapsed, config.dry_run));
}

/// One row of the result table. Every cell is pre-formatted, so the table only has to align them.
struct Row {
    label: String,
    regions: String,
    chunks: String,
    inhabited: String,
    compacted: String,
    deleted: String,
    failed: String,
}

impl Row {
    fn new(
        label: &str,
        regions: usize,
        compacted: usize,
        deleted: usize,
        failed: usize,
        chunks: ChunkStats,
    ) -> Self {
        Self {
            label: label.to_owned(),
            regions: thousands(regions as u64),
            chunks: thousands(u64::from(chunks.total)),
            inhabited: format!(
                "{} ({:.1}%)",
                thousands(u64::from(chunks.inhabited)),
                chunks.inhabited_percentage()
            ),
            compacted: thousands(compacted as u64),
            deleted: thousands(deleted as u64),
            failed: thousands(failed as u64),
        }
    }

    fn cells(&self, show_failed: bool) -> Vec<String> {
        let mut cells = vec![
            self.label.clone(),
            self.regions.clone(),
            self.chunks.clone(),
            self.inhabited.clone(),
            self.compacted.clone(),
            self.deleted.clone(),
        ];
        if show_failed {
            cells.push(self.failed.clone());
        }
        cells
    }
}

fn table(result: &ProcessingResult, config: &Config) -> String {
    let (compacted_label, deleted_label) = if config.dry_run {
        ("Compact", "Delete")
    } else {
        ("Compacted", "Deleted")
    };
    let show_failed = !result.failures.is_empty();
    let with_total = result.dimensions.len() > 1;

    let mut rows: Vec<Row> = result
        .dimensions
        .iter()
        .map(|dimension| {
            Row::new(
                dimension.dimension.name(),
                dimension.total_regions,
                dimension.compacted_regions,
                dimension.deleted_regions,
                dimension.failures.len(),
                dimension.total_chunk_stats,
            )
        })
        .collect();

    if with_total {
        rows.push(Row::new(
            "Total",
            result.total_regions,
            result.compacted_regions,
            result.deleted_regions,
            result.failures.len(),
            result.total_chunk_stats,
        ));
    }

    let mut header = vec![
        "Dimension".to_owned(),
        "Regions".to_owned(),
        "Chunks".to_owned(),
        "Inhabited".to_owned(),
        compacted_label.to_owned(),
        deleted_label.to_owned(),
    ];
    if show_failed {
        header.push("Failed".to_owned());
    }

    let cells: Vec<Vec<String>> = rows.iter().map(|row| row.cells(show_failed)).collect();
    render(&header, &cells, with_total)
}

/// Aligns the header and the rows into a table, and marks the totals row.
fn render(header: &[String], rows: &[Vec<String>], with_total: bool) -> String {
    let mut widths: Vec<usize> = header.iter().map(|cell| cell.chars().count()).collect();
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(cell.chars().count());
        }
    }

    let mut out = String::new();
    let header_line = line(header, &widths);
    let _ = writeln!(out, "{INDENT}{}", style(&header_line).bold());
    for (index, row) in rows.iter().enumerate() {
        let text = line(row, &widths);
        if with_total && index + 1 == rows.len() {
            let _ = writeln!(out, "{INDENT}{}", style("─".repeat(text.len())).dim());
            let _ = writeln!(out, "{INDENT}{}", style(text).bold());
        } else {
            let _ = writeln!(out, "{INDENT}{text}");
        }
    }
    out
}

/// Joins one row's cells, right-aligning everything but the label.
fn line(cells: &[String], widths: &[usize]) -> String {
    let mut out = String::new();
    for (index, cell) in cells.iter().enumerate() {
        let padding = widths[index].saturating_sub(cell.chars().count());
        if index > 0 {
            out.push_str("   ");
            out.push_str(&" ".repeat(padding));
        }
        out.push_str(cell);
        if index == 0 {
            out.push_str(&" ".repeat(padding));
        }
    }
    out
}

/// Reports what the run had to skip, grouped by reason.
///
/// A damaged world fails the same way thousands of times, so the default view is a count per
/// reason. `-v` adds the list of region files; `-vv` adds a line per unreadable chunk.
fn report_problems(result: &ProcessingResult, verbose: u8) {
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
    let mut reasons: Vec<(&str, usize)> = Vec::new();
    for failure in &result.failures {
        match reasons
            .iter_mut()
            .find(|(reason, _)| *reason == failure.message)
        {
            Some((_, count)) => *count += 1,
            None => reasons.push((&failure.message, 1)),
        }
    }
    reasons.sort_by_key(|(_, count)| std::cmp::Reverse(*count));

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
fn thousands(value: u64) -> String {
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

/// Reports a problem the tool cannot continue past, then exits.
fn fail(message: impl std::fmt::Display) -> ! {
    eprintln!("{} {message}", error_label());
    process::exit(1);
}

fn error_label() -> StyledObject<&'static str> {
    style("error:").red().bold().for_stderr()
}

fn warning_label() -> StyledObject<&'static str> {
    style("warning:").yellow().bold().for_stderr()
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
            let level = record.level().as_str().to_lowercase();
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

fn init_logging(verbose: u8) -> Result<(), Box<dyn std::error::Error>> {
    let log_level = match verbose {
        0 => LevelFilter::Info,
        1 => LevelFilter::Debug,
        2 => LevelFilter::Trace,
        _ => fail("maximum verbosity is -vv"),
    };

    env_logger::Builder::new()
        .filter_level(log_level)
        // Log lines carry their own styling; the progress bar shares stderr with them, so the
        // writer keeps each line above the bar instead of letting the bar overwrite it.
        .write_style(env_logger::WriteStyle::Always)
        .target(env_logger::Target::Pipe(Box::new(rori::log_writer())))
        .format(format_log)
        .try_init()?;

    Ok(())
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

    fn table_with_total() -> String {
        // Styling would embed escape codes in the comparisons below.
        console::set_colors_enabled(false);
        let header = [
            "Dimension".to_owned(),
            "Regions".to_owned(),
            "Failed".to_owned(),
        ];
        let rows = vec![
            vec!["Overworld".to_owned(), "222".to_owned(), "3".to_owned()],
            vec!["End".to_owned(), "8".to_owned(), "0".to_owned()],
            vec!["Total".to_owned(), "230".to_owned(), "3".to_owned()],
        ];
        render(&header, &rows, true)
    }

    #[test]
    fn table_right_aligns_numbers_under_their_headers() {
        let rendered = table_with_total();
        let lines: Vec<&str> = rendered.lines().collect();

        assert_eq!(lines[0], "  Dimension   Regions   Failed");
        assert_eq!(lines[1], "  Overworld       222        3");
        assert_eq!(lines[2], "  End               8        0");
        assert!(
            lines[3].starts_with("  ───"),
            "expected a rule: {}",
            lines[3]
        );
        assert_eq!(lines[4], "  Total           230        3");
    }
}
