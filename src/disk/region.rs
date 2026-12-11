//! Region file layout: sector constants and the chunk inspection model.

use crate::compression::CompressionType;
use crate::stats::RegionStats;

/// Minecraft regions are 32x32 chunks
pub const REGION_SIZE: usize = 32;

/// Region file sector size in bytes
pub const SECTOR_SIZE: usize = 4096;

/// One parsed region file: its chunk grid plus aggregate statistics.
///
/// Produced by [`crate::load_region`] for callers that inspect individual chunks. The processing
/// pipeline scans regions directly and never builds this grid.
#[derive(Debug)]
pub struct Region {
    grid: Vec<Option<Chunk>>,
    /// Counts and timings gathered while reading this region
    pub stats: RegionStats,
    /// Compression recorded by the chunk that was read first
    pub compression: CompressionType,
}

impl Region {
    pub(crate) fn new() -> Self {
        Self {
            grid: vec![None; REGION_SIZE * REGION_SIZE],
            stats: RegionStats::default(),
            compression: CompressionType::Zlib,
        }
    }

    pub(crate) fn set_chunk(&mut self, x: usize, z: usize, chunk: Chunk) {
        self.grid[x + z * REGION_SIZE] = Some(chunk);
    }

    /// Returns the chunk at column `x`, row `z`, or `None` when that slot is empty or outside the
    /// 32x32 grid.
    #[must_use]
    pub fn chunk(&self, x: usize, z: usize) -> Option<&Chunk> {
        let index = z.checked_mul(REGION_SIZE)?.checked_add(x)?;
        self.grid.get(index)?.as_ref()
    }

    /// Iterates over every chunk present in the region.
    pub fn chunks(&self) -> impl Iterator<Item = &Chunk> {
        self.grid.iter().flatten()
    }
}

/// One chunk inside a [`Region`].
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Compressed payload; `None` only when the bytes do not cover the recorded chunk range
    pub data: Option<Vec<u8>>,
    /// Ticks players have spent in this chunk, as stored in `InhabitedTime`
    pub inhabited_time: i64,
}
