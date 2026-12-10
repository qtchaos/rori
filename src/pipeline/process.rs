//! The processing pipeline: fan out over region files and apply the decided action.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use indicatif::{ProgressBar, ProgressStyle};
use log::{debug, trace, warn};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};

use crate::disk::rewrite::rewrite_region;
use crate::disk::scan::{ScannedRegion, scan_region};
use crate::error::ProcessError;
use crate::pipeline::policy::{Action, Config, decide};
use crate::pipeline::results::{
    DimensionResult, ProcessingResult, RegionFailure, RegionOutcome, Totals, log_timing_summary,
};
use crate::progress;
use crate::timing::StageTimings;
use crate::world::{Dimension, Layout};

/// Processes a Minecraft world.
///
/// `path` may be a world directory, a server root, or a single region directory. The dimensions to
/// visit, the optional storage format, and the chunk policy all come from `config`.
///
/// # Errors
/// Returns [`ProcessError::NoFilesFound`] when no requested dimension contains a region file, and
/// [`ProcessError::IoError`] when a directory cannot be read.
pub fn process_world(path: &Path, config: &Config) -> Result<ProcessingResult, ProcessError> {
    let layout = Layout::detect(path, config.format);

    if layout == Layout::RegionDirectory {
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

    // A failed region is rare, so failures are gathered through a lock instead of carrying a
    // `Result` for every region: the scan loop stays a `filter_map` over successful outcomes,
    // which the optimizer handles better on the hot path.
    let failures = Mutex::new(Vec::new());
    let outcomes: Vec<RegionOutcome> = region_files
        .par_iter()
        .filter_map(|region_path| {
            let outcome = process_region(region_path, config);
            if let Some(bar) = &bar {
                bar.inc(1);
            }
            match outcome {
                Ok(outcome) => Some(outcome),
                Err(error) => {
                    failures
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(RegionFailure {
                            path: region_path.clone(),
                            message: error.to_string(),
                        });
                    None
                }
            }
        })
        .collect();

    if let Some(bar) = bar {
        bar.finish_and_clear();
        progress::deactivate();
    }

    let mut totals = Totals::default();
    let mut timings = StageTimings::default();
    for outcome in &outcomes {
        totals.record(outcome);
        timings.merge(outcome.stats.timings);
    }
    let failures = failures
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);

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

/// Lists `.mca` files in `path`, ignoring temporaries left by an interrupted rewrite.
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
/// Scanning falls back to an owned read when the file cannot be mapped; the decision and its
/// execution live in `process_scanned_region`.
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
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::disk::region::{REGION_SIZE, SECTOR_SIZE};
    use crate::disk::rewrite::pending_region_path;
    use crate::disk::scan::{ScannedRegion, scan_region, scan_region_owned};
    use crate::pipeline::policy::Policy;

    static NEXT_TEST_DIRECTORY: AtomicUsize = AtomicUsize::new(0);

    const THRESHOLD: u32 = 100;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(test_name: &str) -> Self {
            let id = NEXT_TEST_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("rori-{test_name}-{}-{id}", std::process::id()));
            fs::create_dir(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn copy_fixture(test_name: &str) -> (TestDirectory, PathBuf) {
        let directory = TestDirectory::new(test_name);
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/test_data/region/r.0.0.mca");
        let destination = directory.0.join("r.0.0.mca");
        fs::copy(source, &destination).expect("copy region fixture");
        (directory, destination)
    }

    fn compressed_chunks(scanned: &ScannedRegion) -> BTreeMap<(usize, usize), Vec<u8>> {
        let raw_region = scanned.storage.as_ref();
        scanned
            .chunks
            .iter()
            .filter(|chunk| chunk.inhabited_time > i64::from(THRESHOLD))
            .map(|chunk| {
                let metadata = chunk.metadata;
                (
                    (metadata.x, metadata.z),
                    raw_region[metadata.start..metadata.end].to_vec(),
                )
            })
            .collect()
    }

    fn config() -> Config {
        Config::new()
            .with_policy(Policy::Chunks)
            .with_dry_run(false)
            .with_inhabited_time(THRESHOLD)
            .with_progress(false)
    }

    #[test]
    fn unreadable_region_is_reported_with_its_reason() {
        let directory = TestDirectory::new("unreadable-region");
        let source =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/test_data/region/r.0.0.mca");
        fs::copy(source, directory.0.join("r.0.0.mca")).expect("copy region fixture");
        fs::write(directory.0.join("r.0.1.mca"), [0_u8; 100]).expect("write undersized region");

        let result = process_world(&directory.0, &config()).expect("process region directory");

        assert_eq!(result.total_regions, 1, "the good region still counts");
        assert_eq!(result.failures.len(), 1);
        let failure = &result.failures[0];
        assert_eq!(
            failure.path.file_name().and_then(|name| name.to_str()),
            Some("r.0.1.mca")
        );
        assert!(
            failure.message.contains("100 bytes"),
            "unexpected message: {}",
            failure.message
        );
    }

    #[test]
    fn mixed_rewrite_round_trips_mapped_and_owned_storage() {
        for owned in [false, true] {
            let (_directory, path) = copy_fixture("mixed-rewrite");
            let original = fs::read(&path).expect("read original region");
            let scanned = if owned {
                scan_region_owned(&path, THRESHOLD)
            } else {
                scan_region(&path, THRESHOLD)
            }
            .expect("scan region fixture");

            assert_eq!(scanned.stats.chunks.total, 1024, "owned={owned}");
            assert_eq!(scanned.stats.chunks.inhabited, 21, "owned={owned}");
            let expected = compressed_chunks(&scanned);
            let kept = scanned
                .chunks
                .iter()
                .find(|chunk| chunk.inhabited_time > i64::from(THRESHOLD))
                .expect("fixture keeps at least one chunk")
                .metadata;
            let removed = scanned
                .chunks
                .iter()
                .find(|chunk| chunk.inhabited_time <= i64::from(THRESHOLD))
                .expect("fixture drops at least one chunk")
                .metadata;
            let result = process_scanned_region(&path, scanned, &config()).expect("rewrite region");
            assert_eq!(result.action, Action::Compact, "owned={owned}");
            assert_eq!(result.stats.chunks.total, 1024, "owned={owned}");
            assert_eq!(result.stats.chunks.inhabited, 21, "owned={owned}");
            assert_eq!(
                fs::metadata(&path).expect("rewritten metadata").len() % SECTOR_SIZE as u64,
                0,
                "owned={owned}"
            );
            // The temp file is renamed into place, never left behind.
            assert!(
                !pending_region_path(&path).expect("temp path").exists(),
                "temp file left behind, owned={owned}"
            );

            let reread = scan_region(&path, THRESHOLD).expect("reread region");
            assert_eq!(reread.stats.chunks.total, 21, "owned={owned}");
            assert_eq!(reread.stats.chunks.inhabited, 21, "owned={owned}");
            assert_eq!(compressed_chunks(&reread), expected, "owned={owned}");

            let rewritten = fs::read(&path).expect("read rewritten region");
            let kept_entry = timestamp_entry(kept.x, kept.z);
            assert_eq!(
                &rewritten[kept_entry..kept_entry + 4],
                &original[kept_entry..kept_entry + 4],
                "kept chunk keeps its timestamp, owned={owned}"
            );
            let removed_entry = timestamp_entry(removed.x, removed.z);
            assert_eq!(
                &rewritten[removed_entry..removed_entry + 4],
                [0, 0, 0, 0],
                "removed chunk must not leave a stale timestamp, owned={owned}"
            );
        }
    }

    #[test]
    fn failed_rewrite_leaves_original_region_untouched() {
        let (_directory, path) = copy_fixture("rewrite-failure");
        let original = fs::read(&path).expect("read original region");
        let scanned = scan_region(&path, THRESHOLD).expect("scan fixture");

        // Occupying the temp path with a directory makes the write fail before any
        // replacement happens, standing in for any mid-run write error.
        let temp_path = pending_region_path(&path).expect("temp path");
        assert_eq!(
            temp_path.extension(),
            Some(std::ffi::OsStr::new("rori-tmp")),
            "temp files must not look like region files"
        );
        fs::create_dir(&temp_path).expect("block temp path with a directory");

        let error = process_scanned_region(&path, scanned, &config())
            .expect_err("rewrite must fail when the temp file cannot be created");
        assert!(
            matches!(error, ProcessError::IoError(_)),
            "unexpected error: {error}"
        );

        assert_eq!(
            fs::read(&path).expect("reread original region"),
            original,
            "a failed rewrite must not modify the original"
        );
    }

    /// Offset of a chunk's 4-byte timestamp entry within a region file.
    const fn timestamp_entry(x: usize, z: usize) -> usize {
        SECTOR_SIZE + (x + z * REGION_SIZE) * 4
    }
}
