//! Region file layout: sector constants, chunk metadata, and the inspection model.

use crate::error::ProcessError;
use crate::stats::RegionStats;

/// Minecraft regions are 32x32 chunks
pub const REGION_SIZE: usize = 32;

/// Region file sector size in bytes
pub const SECTOR_SIZE: usize = 4096;

/// Compression types used in Minecraft region files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionType {
    /// `GZip` compression (type 1)
    GZip,
    /// `Zlib` compression (type 2)
    Zlib,
}

impl CompressionType {
    /// Parse compression type from a byte value.
    #[inline(always)]
    pub fn from_byte(byte: u8) -> Result<Self, ProcessError> {
        match byte {
            1 => Ok(Self::GZip),
            2 => Ok(Self::Zlib),
            _ => Err(ProcessError::ChunkError("Unknown compression type".into())),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ChunkMetadata {
    pub(crate) compression: CompressionType,
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) x: usize,
    pub(crate) z: usize,
}

/// One parsed region file: its chunk grid plus aggregate statistics.
///
/// Produced by [`crate::load_region`] for callers that inspect individual chunks. The processing
/// pipeline scans regions directly and never builds this grid.
#[derive(Debug)]
pub struct Region {
    grid: Vec<Option<Chunk>>,
    /// Counts and timings gathered while reading this region
    pub stats: RegionStats,
    /// Compression of the first chunk; each chunk records its own compression on disk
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

    /// Returns the chunk at column `x`, row `z`, or `None` when that slot is empty.
    #[must_use]
    pub fn chunk(&self, x: usize, z: usize) -> Option<&Chunk> {
        self.grid.get(x + z * REGION_SIZE)?.as_ref()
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
