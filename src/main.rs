use std::path::PathBuf;
use std::process;

use clap::{Parser, ValueEnum};
use log::{debug, error, info, warn};
use rori::{Config, Dimension, Policy, ProcessingResult, WorldFormat, process_world};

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
    /// Path to world directory (will auto-detect dimensions) or specific region directory
    path: PathBuf,
    /// Enable dry run mode, which only simulates processing without making changes
    #[arg(long)]
    dry_run: bool,
    /// Enable verbose output (-v, -vv for more verbosity)
    #[arg(short, long, action = clap::ArgAction::Count)]
    verbose: u8,
    /// Number of threads to use for parallel processing
    #[arg(short, long, default_value_t = std::thread::available_parallelism().map_or(1, std::num::NonZero::get))]
    threads: usize,
    /// The cumulative number of ticks players have been in a chunk.
    /// Chunks with `InhabitedTime` below or equal to this threshold will be deleted.
    #[arg(short, long, default_value_t = 100)]
    inhabited_time: u32,
    /// If true, delete region instead of chunks
    #[arg(long)]
    delete_regions: bool,
    /// No progress bar
    #[arg(long)]
    no_progress: bool,
    /// Which dimension(s) to process. Only applies if path is a world directory.
    #[arg(short, long, value_enum, default_value = "all")]
    dimension: DimensionArg,
    /// World storage format. 'auto' detects based on directory layout.
    #[arg(long, value_enum, default_value = "auto")]
    format: FormatArg,
}

fn main() {
    let args = Args::parse();

    // Validate path early
    if !args.path.exists() {
        eprintln!(
            "Error: The specified path '{}' does not exist.",
            args.path.display()
        );
        process::exit(1);
    }

    if !args.path.is_dir() {
        eprintln!(
            "Error: The specified path '{}' is not a directory.",
            args.path.display()
        );
        process::exit(1);
    }

    // Initialize logging
    if let Err(e) = init_logging(args.verbose) {
        eprintln!("Failed to initialize logging: {e}");
        process::exit(1);
    }

    // Set thread pool size
    rayon::ThreadPoolBuilder::new()
        .num_threads(args.threads)
        .build_global()
        .unwrap_or_else(|e| {
            warn!("Failed to set thread pool size: {e}, using default");
        });

    debug!(
        "Using {} threads w/SIMD {}",
        args.threads,
        is_x86_feature_detected!("sse")
    );

    // Start timing
    let start = std::time::Instant::now();

    let config = Config {
        policy: if args.delete_regions {
            Policy::Regions
        } else {
            Policy::Chunks
        },
        dry_run: args.dry_run,
        inhabited_time: args.inhabited_time,
        show_progress: !args.no_progress,
        dimensions: args.dimension.into(),
        format: args.format.into_world_format(),
    };

    let result = match process_world(&args.path, &config) {
        Ok(result) => result,
        Err(e) => {
            error!("Processing failed: {e}");
            process::exit(1);
        }
    };

    let duration = start.elapsed();
    report(&result, duration, config.dry_run);
}

/// Logs per-dimension and world totals.
fn report(result: &ProcessingResult, duration: std::time::Duration, dry_run: bool) {
    let (compacted_label, deleted_label) = if dry_run {
        ("Would compact", "Would delete")
    } else {
        ("Compacted", "Deleted")
    };

    for dimension in &result.dimensions {
        let chunks = dimension.total_chunk_stats;
        info!(
            "{}: {} regions, {} chunks ({} inhabited, {:.1}%)",
            dimension.dimension.name(),
            dimension.total_regions,
            chunks.total,
            chunks.inhabited,
            chunks.inhabited_percentage()
        );

        if dimension.compacted_regions > 0 {
            info!(
                "  {compacted_label} regions: {}",
                dimension.compacted_regions
            );
        }
        if dimension.deleted_regions > 0 {
            info!("  {deleted_label} regions: {}", dimension.deleted_regions);
        }
    }

    info!("===== TOTAL =====");
    info!(
        "Total processed: {} regions, {} chunks",
        result.total_regions, result.total_chunk_stats.total
    );
    info!(
        "Inhabited chunks: {} ({:.1}%)",
        result.total_chunk_stats.inhabited,
        result.total_chunk_stats.inhabited_percentage()
    );

    if result.compacted_regions > 0 {
        info!("{compacted_label} regions: {}", result.compacted_regions);
    }
    if result.deleted_regions > 0 {
        info!("{deleted_label} regions: {}", result.deleted_regions);
    }

    let chunks_per_second = f64::from(result.total_chunk_stats.total) / duration.as_secs_f64();
    info!("Completed in {duration:.2?}, {chunks_per_second:.0} chunks per second");
}

fn init_logging(verbose: u8) -> Result<(), Box<dyn std::error::Error>> {
    let log_level = match verbose {
        0 => log::LevelFilter::Info,
        1 => log::LevelFilter::Debug,
        2 => log::LevelFilter::Trace,
        _ => {
            eprintln!("Error: Maximum verbosity level is 2 (-vv)");
            process::exit(1);
        }
    };

    env_logger::Builder::new()
        .filter_level(log_level)
        .format_timestamp(None)
        .try_init()?;

    Ok(())
}
