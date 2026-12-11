//! The processing pipeline: fan out over region files and apply the decided action.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use indicatif::{ProgressBar, ProgressStyle};
use log::{debug, trace, warn};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};

use crate::disk::rewrite::rewrite_region;
use crate::disk::scan::{ScannedRegion, scan_region};
use crate::error::ProcessError;
use crate::pipeline::policy::{Action, Config, decide};
use crate::pipeline::results::{
    DimensionResult, ProcessingResult, RegionFailure, RegionOutcome, Totals,
};
use crate::progress;
use crate::timing::{StageTimings, log_timing_summary};
use crate::world::{Dimension, Layout};

/// Processes a Minecraft world.
///
/// `path` may be a world directory, a server root, or a single region directory. The dimensions to
/// visit, the optional storage format, and the chunk policy all come from `config`.
///
/// A region directory is processed as the overworld of a single-dimension run, whatever
/// `config.dimensions` says.
///
/// # Errors
/// Returns [`ProcessError::NoFilesFound`] when no requested dimension contains a region file, and
/// [`ProcessError::Io`] when a directory cannot be read.
pub fn process_world(path: &Path, config: &Config) -> Result<ProcessingResult, ProcessError> {
    let layout = Layout::detect(path, config.format);

    if matches!(layout, Layout::RegionDirectory) {
        let result = process_directory(path, config, Dimension::Overworld)?;
        return Ok(ProcessingResult::from_dimensions(vec![result]));
    }

    process_dimensions(path, config, &layout)
}

/// Processes each requested dimension that exists, using the layout to locate it.
fn process_dimensions(
    root: &Path,
    config: &Config,
    layout: &Layout,
) -> Result<ProcessingResult, ProcessError> {
    let mut results = Vec::new();
    let mut last_error = None;

    for &dimension in &config.dimensions {
        let dimension_path = layout.region_dir(root, dimension);

        if !dimension_path.exists() {
            debug!(
                "{} dimension not found at {}, skipping",
                dimension.name(),
                dimension_path.display()
            );
            continue;
        }

        match process_directory(&dimension_path, config, dimension) {
            Ok(result) => results.push(result),
            Err(ProcessError::NoFilesFound) => {
                debug!("No region files found in {} dimension", dimension.name());
            }
            Err(error) => {
                warn!(
                    "could not process the {} dimension: {error}",
                    dimension.name()
                );
                last_error = Some(error);
            }
        }
    }

    if results.is_empty() {
        // Report why the dimensions failed rather than claiming the world is empty.
        return Err(last_error.unwrap_or(ProcessError::NoFilesFound));
    }

    Ok(ProcessingResult::from_dimensions(results))
}

/// Processes all region files in one directory.
fn process_directory(
    path: &Path,
    config: &Config,
    dimension: Dimension,
) -> Result<DimensionResult, ProcessError> {
    let start = Instant::now();
    let region_files = region_files_in(path)?;
    debug!(
        "Found {} region files in {} (took {:.2?})",
        region_files.len(),
        path.display(),
        start.elapsed()
    );

    if region_files.is_empty() {
        return Err(ProcessError::NoFilesFound);
    }

    let bar = config
        .show_progress
        .then(|| region_progress(region_files.len(), dimension));

    // Each region reports its own outcome, and the failures are separated afterwards. That keeps
    // the parallel loop free of shared state and reports failures in a stable order.
    let results: Vec<(&Path, Result<RegionOutcome, ProcessError>)> = region_files
        .par_iter()
        .map(|region_path| {
            let outcome = process_region(region_path, config);
            if let Some(bar) = &bar {
                bar.inc(1);
            }
            (region_path.as_path(), outcome)
        })
        .collect();

    if let Some(bar) = bar {
        bar.finish_and_clear();
        progress::deactivate();
    }

    let mut totals = Totals::default();
    let mut timings = StageTimings::default();
    let mut failures = Vec::new();
    for (region_path, outcome) in results {
        match outcome {
            Ok(outcome) => {
                totals.record(&outcome);
                timings.merge(outcome.stats.timings);
            }
            Err(error) => failures.push(RegionFailure {
                path: region_path.to_path_buf(),
                message: error.to_string(),
            }),
        }
    }

    log_timing_summary(
        &format!("{} timing summary for {}", dimension.name(), path.display()),
        &format!("regions={}", totals.regions),
        totals.chunks,
        timings,
        log::Level::Debug,
    );

    Ok(DimensionResult {
        dimension,
        total_regions: totals.regions,
        compacted_regions: totals.compacted,
        deleted_regions: totals.deleted,
        failures,
        unreadable_chunks: timings.scan_failures,
        total_chunk_stats: totals.chunks,
    })
}

/// Lists `.mca` files in `path`, in path order so that a run is reproducible.
///
/// Temporaries left by an interrupted rewrite have a `.rori-tmp` extension, so they never look
/// like region files.
fn region_files_in(path: &Path) -> Result<Vec<PathBuf>, ProcessError> {
    let mut region_files = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry_path = entry?.path();
        let is_region = entry_path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mca"));
        if is_region {
            region_files.push(entry_path);
        }
    }
    region_files.sort();
    Ok(region_files)
}

/// Builds the bar that tracks one dimension's regions.
///
/// The bar is drawn on stderr and disappears when stderr is not a terminal, so a piped run stays
/// free of escape codes.
fn region_progress(region_count: usize, dimension: Dimension) -> ProgressBar {
    let bar = ProgressBar::new(region_count as u64);
    bar.set_style(
        ProgressStyle::with_template(
            "{prefix:<9} {wide_bar:./dim} {pos:>3}/{len:<3} {percent:>3}% · eta {eta}",
        )
        .unwrap_or_else(|error| {
            warn!("Failed to set progress bar style: {error}, using default");
            ProgressStyle::default_bar()
        }),
    );
    bar.set_prefix(dimension.name());
    bar.enable_steady_tick(Duration::from_millis(100));
    progress::activate(&bar);
    bar
}

/// Processes one region file and reports what was done.
///
/// # Errors
/// Returns [`ProcessError`] when the region cannot be read or the file operation for the chosen
/// [`Action`] fails.
pub fn process_region(region_path: &Path, config: &Config) -> Result<RegionOutcome, ProcessError> {
    trace!("Processing region: {}", region_path.display());
    let scanned = scan_region(region_path, config.inhabited_time)?;
    process_scanned_region(region_path, scanned, config)
}

/// Applies the decided [`Action`] to a region that has already been scanned.
///
/// Split out from [`process_region`] so the mapped and owned scan paths share one executor.
fn process_scanned_region(
    region_path: &Path,
    scanned: ScannedRegion,
    config: &Config,
) -> Result<RegionOutcome, ProcessError> {
    let ScannedRegion {
        stats: scanned_stats,
        storage,
        chunks,
    } = scanned;
    let action = decide(config.policy, scanned_stats.chunks);
    let mut stats = scanned_stats;

    let fs_start = log::log_enabled!(log::Level::Debug).then(Instant::now);
    match action {
        Action::Keep => trace!("Keeping {}", region_path.display()),
        Action::Delete => {
            if config.dry_run {
                trace!("Would delete {}", region_path.display());
            } else {
                fs::remove_file(region_path)?;
                trace!("Deleted {}", region_path.display());
            }
        }
        Action::Compact => {
            let dropped = stats.chunks.below_threshold();
            if config.dry_run {
                trace!("Would drop {dropped} chunks from {}", region_path.display());
            } else {
                rewrite_region(
                    region_path,
                    &chunks,
                    storage.as_ref(),
                    config.inhabited_time,
                )?;
                trace!("Dropped {dropped} chunks from {}", region_path.display());
            }
        }
    }
    drop(storage);
    if let Some(start) = fs_start {
        stats.timings.filesystem += start.elapsed();
    }

    trace!(
        "Region {} -> {action:?}, chunks={:?}",
        region_path.display(),
        stats.chunks
    );
    log_timing_summary(
        &format!("Timing for {}", region_path.display()),
        "",
        stats.chunks,
        stats.timings,
        log::Level::Trace,
    );

    Ok(RegionOutcome { action, stats })
}

#[cfg(test)]
mod tests;
