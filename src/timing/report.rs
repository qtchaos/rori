//! Log formatting for [`StageTimings`](super::StageTimings).

use std::time::Duration;

use crate::stats::ChunkStats;
use crate::timing::StageTimings;

/// Logs one timing summary, doing nothing when `level` is disabled.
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

/// Formats the per-stage breakdown, with percentages guarded against a zero denominator.
fn timing_breakdown(timings: StageTimings, chunk_count: u32) -> String {
    let wall = timings.wall_total();
    let chunk_cpu = timings.chunk_cpu_total();
    let decompress = timings.decompress_total();
    let nbt = timings.nbt_total();
    let deep_output_average = timings.deep_output_bytes
        / u64::from(timings.deep_hits.saturating_add(timings.deep_misses).max(1));

    format!(
        concat!(
            "wall(sum)={wall:.2?}: mmap={mmap:.2?} ({mmap_pct:.1}%), ",
            "header={header:.2?} ({header_pct:.1}%), scan_chunks={scan:.2?} ({scan_pct:.1}%), ",
            "assemble={assemble:.2?} ({assemble_pct:.1}%), fs={fs:.2?} ({fs_pct:.1}%), ",
            "fallback_read={fallback:.2?} ({fallback_pct:.1}%); ",
            "chunk_cpu(sum)={chunk_cpu:.2?}: decompress={decompress:.2?} ({decompress_pct:.1}%) ",
            "[partial={partial_decompress:.2?}, deep={deep_decompress:.2?}, full={full_decompress:.2?}], ",
            "nbt={nbt:.2?} ({nbt_pct:.1}%) [partial={partial_nbt:.2?}, deep={deep_nbt:.2?}, full={full_nbt:.2?}], ",
            "scan_paths: partial={partial_hits} ({partial_hits_pct:.1}%), ",
            "deep={deep_hits} ({deep_hits_pct:.1}%), ",
            "deep_miss={deep_misses} ({deep_misses_pct:.1}%), ",
            "partial_skip={partial_skips} ({partial_skips_pct:.1}%), ",
            "deep_out_avg={deep_output_average}B, ",
            "full={full_hits}/{full_fallbacks} hits/fallbacks ({full_fallbacks_pct:.1}%), ",
            "failures={scan_failures} ({scan_failures_pct:.1}%)"
        ),
        wall = wall,
        mmap = timings.mmap,
        mmap_pct = percent(timings.mmap, wall),
        header = timings.parse_header,
        header_pct = percent(timings.parse_header, wall),
        scan = timings.scan_chunks,
        scan_pct = percent(timings.scan_chunks, wall),
        assemble = timings.assemble_region,
        assemble_pct = percent(timings.assemble_region, wall),
        fs = timings.filesystem,
        fs_pct = percent(timings.filesystem, wall),
        fallback = timings.fallback_read,
        fallback_pct = percent(timings.fallback_read, wall),
        chunk_cpu = chunk_cpu,
        decompress = decompress,
        partial_decompress = timings.partial_decompress,
        deep_decompress = timings.deep_decompress,
        full_decompress = timings.full_decompress,
        decompress_pct = percent(decompress, chunk_cpu),
        nbt = nbt,
        partial_nbt = timings.partial_nbt,
        deep_nbt = timings.deep_nbt,
        full_nbt = timings.full_nbt,
        nbt_pct = percent(nbt, chunk_cpu),
        partial_hits = timings.partial_hits,
        partial_hits_pct = count_percent(timings.partial_hits, chunk_count),
        deep_hits = timings.deep_hits,
        deep_hits_pct = count_percent(timings.deep_hits, chunk_count),
        deep_misses = timings.deep_misses,
        deep_misses_pct = count_percent(timings.deep_misses, chunk_count),
        partial_skips = timings.partial_skips,
        partial_skips_pct = count_percent(timings.partial_skips, chunk_count),
        deep_output_average = deep_output_average,
        full_hits = timings.full_hits,
        full_fallbacks = timings.full_fallbacks,
        full_fallbacks_pct = count_percent(timings.full_fallbacks, chunk_count),
        scan_failures = timings.scan_failures,
        scan_failures_pct = count_percent(timings.scan_failures, chunk_count),
    )
}

/// `part` as a percentage of `total`, or zero when `total` is zero.
fn percent(part: Duration, total: Duration) -> f64 {
    if total.is_zero() {
        return 0.0;
    }
    part.as_secs_f64() / total.as_secs_f64() * 100.0
}

/// `part` as a percentage of `total`, or zero when `total` is zero.
fn count_percent(part: u32, total: u32) -> f64 {
    if total == 0 {
        return 0.0;
    }
    f64::from(part) / f64::from(total) * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_do_not_divide_by_zero() {
        let breakdown = timing_breakdown(StageTimings::default(), 0);
        assert!(!breakdown.contains("NaN"), "{breakdown}");
        assert!(!breakdown.contains("inf"), "{breakdown}");
    }
}
