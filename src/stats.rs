//! Measurements: chunk counts and the per-region statistics built from them.

use crate::timing::StageTimings;

/// Totals for one region, one dimension, or the whole run.
#[derive(Debug, Default, Clone, Copy)]
#[non_exhaustive]
pub struct ChunkStats {
    /// Total number of chunks processed in the region
    pub total: u32,
    /// Number of chunks in the region that meet the inhabited time threshold
    pub inhabited: u32,
}

impl ChunkStats {
    /// Adds another `ChunkStats` into this one.
    pub(crate) const fn merge(&mut self, other: Self) {
        self.total += other.total;
        self.inhabited += other.inhabited;
    }

    /// Share of scanned chunks that meet the threshold, in the range 0.0 to 100.0.
    #[must_use]
    pub fn inhabited_percentage(self) -> f64 {
        if self.total == 0 {
            return 0.0;
        }
        f64::from(self.inhabited) / f64::from(self.total) * 100.0
    }

    /// Number of scanned chunks that do not meet the threshold.
    ///
    /// Saturating, because a region whose chunks could not be read reports zero of both.
    #[must_use]
    pub const fn below_threshold(self) -> u32 {
        self.total.saturating_sub(self.inhabited)
    }
}

/// Counts and timings gathered while reading a single region file.
#[derive(Debug, Default, Clone, Copy)]
#[non_exhaustive]
pub struct RegionStats {
    /// Aggregate chunk statistics
    pub chunks: ChunkStats,
    /// Timing samples for major processing stages
    pub timings: StageTimings,
}
