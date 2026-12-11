//! Result and statistics types handed back to callers.

use std::path::PathBuf;

use crate::pipeline::policy::Action;
use crate::stats::{ChunkStats, RegionStats};
use crate::world::Dimension;

/// A region file that could not be processed, and why.
///
/// Failures are reported instead of logged so that a caller can group them, count them, or ignore
/// them. The run continues past a failure and processes the remaining regions.
#[derive(Debug, Clone)]
pub struct RegionFailure {
    /// The region file that failed.
    pub path: PathBuf,
    /// Why it failed, without the path: for example `region file is 0 bytes, needs at least 8192`.
    pub message: String,
}

/// What processing one region found and did.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RegionOutcome {
    /// The action taken, or the action a dry run would have taken.
    pub action: Action,
    /// Counts and timings gathered while reading the region.
    pub stats: RegionStats,
}

/// Results from processing a single dimension.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct DimensionResult {
    /// Dimension these results belong to
    pub dimension: Dimension,
    /// Number of region files read successfully
    pub total_regions: usize,
    /// Regions that were compacted, or would be in a dry run
    pub compacted_regions: usize,
    /// Regions that were deleted, or would be in a dry run
    pub deleted_regions: usize,
    /// Region files that could not be processed, in the order they were found
    pub failures: Vec<RegionFailure>,
    /// Chunks whose `InhabitedTime` could not be read, and that were therefore kept
    pub unreadable_chunks: u32,
    /// Aggregate chunk statistics
    pub total_chunk_stats: ChunkStats,
}

/// Results from processing a world (potentially multiple dimensions).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ProcessingResult {
    /// Per-dimension results, in the order the dimensions were requested
    pub dimensions: Vec<DimensionResult>,
    /// Number of region files read successfully
    pub total_regions: usize,
    /// Regions that were compacted, or would be in a dry run
    pub compacted_regions: usize,
    /// Regions that were deleted, or would be in a dry run
    pub deleted_regions: usize,
    /// Every region file that could not be processed, across all dimensions
    pub failures: Vec<RegionFailure>,
    /// Chunks whose `InhabitedTime` could not be read, and that were therefore kept
    pub unreadable_chunks: u32,
    /// Aggregate chunk statistics
    pub total_chunk_stats: ChunkStats,
}

impl ProcessingResult {
    /// Sums per-dimension results into a world-level result.
    pub(crate) fn from_dimensions(dimensions: Vec<DimensionResult>) -> Self {
        let mut totals = Totals::default();
        let mut failures = Vec::new();
        let mut unreadable_chunks = 0;
        for dimension in &dimensions {
            totals.regions += dimension.total_regions;
            totals.compacted += dimension.compacted_regions;
            totals.deleted += dimension.deleted_regions;
            totals.chunks.merge(dimension.total_chunk_stats);
            failures.extend(dimension.failures.iter().cloned());
            unreadable_chunks += dimension.unreadable_chunks;
        }

        Self {
            dimensions,
            total_regions: totals.regions,
            compacted_regions: totals.compacted,
            deleted_regions: totals.deleted,
            failures,
            unreadable_chunks,
            total_chunk_stats: totals.chunks,
        }
    }
}

/// Accumulates region outcomes, so counting exists in one place instead of per dimension.
#[derive(Debug, Default, Clone, Copy)]
pub struct Totals {
    pub regions: usize,
    pub compacted: usize,
    pub deleted: usize,
    pub chunks: ChunkStats,
}

impl Totals {
    pub const fn record(&mut self, outcome: &RegionOutcome) {
        self.regions += 1;
        match outcome.action {
            Action::Keep => {}
            Action::Compact => self.compacted += 1,
            Action::Delete => self.deleted += 1,
        }
        self.chunks.merge(outcome.stats.chunks);
    }
}
