//! Result and statistics types handed back to callers.

use std::path::PathBuf;
use std::time::Duration;

use crate::pipeline::policy::Action;
use crate::stats::{ChunkStats, RegionStats};
use crate::timing::StageTimings;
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

/// Outcome and timings for a single region file.
/// What processing one region found and did.
#[derive(Debug, Clone, Copy)]
pub struct RegionOutcome {
    /// The action taken, or the action a dry run would have taken.
    pub action: Action,
    /// Counts and timings gathered while reading the region.
    pub stats: RegionStats,
}

/// Results from processing a single dimension
#[derive(Debug, Clone)]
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

/// Results from processing a world (potentially multiple dimensions)
#[derive(Debug, Clone)]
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
    pub(crate) regions: usize,
    pub(crate) compacted: usize,
    pub(crate) deleted: usize,
    pub(crate) chunks: ChunkStats,
}

impl Totals {
    pub(crate) const fn record(&mut self, outcome: &RegionOutcome) {
        self.regions += 1;
        match outcome.action {
            Action::Keep => {}
            Action::Compact => self.compacted += 1,
            Action::Delete => self.deleted += 1,
        }
        self.chunks.merge(outcome.stats.chunks);
    }
}

pub fn log_timing_summary(
    prefix: &str,
    extra: &str,
    chunks: ChunkStats,
    timings: StageTimings,
    level: log::Level,
) {
    if !log::log_enabled!(level) {
        return;
    }

    log::log!(
        level,
        "{prefix}: {extra} chunks={} inhabited={} {}",
        chunks.total,
        chunks.inhabited,
        timing_breakdown(timings, chunks.total)
    );
}

pub fn timing_breakdown(timings: StageTimings, chunk_count: u32) -> String {
    let wall = timings.wall_total();
    let chunk_cpu = timings.chunk_cpu_total();
    let decompress = timings.decompress_total();
    let nbt = timings.nbt_total();
    let w = wall.as_secs_f64();
    let c = chunk_cpu.as_secs_f64();
    let pct = |part: Duration| part.as_secs_f64() / w * 100.0;
    let cpct = |part: Duration| part.as_secs_f64() / c * 100.0;
    let cnt_pct = |part: u32| f64::from(part) / f64::from(chunk_count) * 100.0;
    let stream_out_avg = timings.stream_output_bytes
        / u64::from(
            timings
                .stream_hits
                .saturating_add(timings.stream_misses)
                .max(1),
        );

    format!(
        concat!(
            "wall(sum)={wall:.2?}: mmap={mmap:.2?} ({mmap_pct:.1}%), ",
            "header={header:.2?} ({header_pct:.1}%), scan_chunks={scan:.2?} ({scan_pct:.1}%), ",
            "assemble={assemble:.2?} ({assemble_pct:.1}%), fs={fs:.2?} ({fs_pct:.1}%), ",
            "fallback_read={fallback:.2?} ({fallback_pct:.1}%); ",
            "chunk_cpu(sum)={chunk_cpu:.2?}: decompress={decompress:.2?} ({decompress_pct:.1}%) ",
            "[partial={partial_decompress:.2?}, stream={stream_decompress:.2?}, full={full_decompress:.2?}], ",
            "nbt={nbt:.2?} ({nbt_pct:.1}%) [partial={partial_nbt:.2?}, stream={stream_nbt:.2?}, full={full_nbt:.2?}], ",
            "scan_paths: partial={partial_hits} ({partial_hits_pct:.1}%), ",
            "stream={stream_hits} ({stream_hits_pct:.1}%), ",
            "stream_miss={stream_misses} ({stream_misses_pct:.1}%), ",
            "partial_skip={partial_skips} ({partial_skips_pct:.1}%), ",
            "stream_out_avg={stream_out_avg}B, ",
            "full={full_hits}/{full_fallbacks} hits/fallbacks ({full_fallbacks_pct:.1}%), ",
            "failures={scan_failures} ({scan_failures_pct:.1}%)"
        ),
        wall = wall,
        mmap = timings.mmap,
        mmap_pct = pct(timings.mmap),
        header = timings.parse_header,
        header_pct = pct(timings.parse_header),
        scan = timings.scan_chunks,
        scan_pct = pct(timings.scan_chunks),
        assemble = timings.assemble_region,
        assemble_pct = pct(timings.assemble_region),
        fs = timings.filesystem,
        fs_pct = pct(timings.filesystem),
        fallback = timings.fallback_read,
        fallback_pct = pct(timings.fallback_read),
        chunk_cpu = chunk_cpu,
        decompress = decompress,
        partial_decompress = timings.partial_decompress,
        stream_decompress = timings.stream_decompress,
        full_decompress = timings.full_decompress,
        decompress_pct = cpct(decompress),
        nbt = nbt,
        partial_nbt = timings.partial_nbt,
        stream_nbt = timings.stream_nbt,
        full_nbt = timings.full_nbt,
        nbt_pct = cpct(nbt),
        partial_hits = timings.partial_hits,
        partial_hits_pct = cnt_pct(timings.partial_hits),
        stream_hits = timings.stream_hits,
        stream_hits_pct = cnt_pct(timings.stream_hits),
        stream_misses = timings.stream_misses,
        stream_misses_pct = cnt_pct(timings.stream_misses),
        partial_skips = timings.partial_skips,
        partial_skips_pct = cnt_pct(timings.partial_skips),
        stream_out_avg = stream_out_avg,
        full_hits = timings.full_hits,
        full_fallbacks = timings.full_fallbacks,
        full_fallbacks_pct = cnt_pct(timings.full_fallbacks),
        scan_failures = timings.scan_failures,
        scan_failures_pct = cnt_pct(timings.scan_failures),
    )
}
