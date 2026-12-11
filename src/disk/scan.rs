//! Scanning a region file for `InhabitedTime`, one bounded inflate per chunk.
//!
//! A chunk is probed in up to three tiers, cheapest first: a 512-byte inflate, a streaming inflate
//! capped at 64 KiB, and a full inflate. A chunk whose value cannot be read is treated as inhabited
//! so that it is never removed on a guess.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use log::trace;
use memmap2::{Mmap, MmapOptions};
use rayon::iter::{IntoParallelRefIterator, ParallelIterator};

use crate::compression::{
    CompressionType, decompress_partial_with, decompress_with, find_inhabited_time_deep,
};
use crate::disk::header::{ChunkMetadata, parse_header};
use crate::disk::region::{Chunk, Region, SECTOR_SIZE};
use crate::error::ProcessError;
use crate::nbt::{find_inhabited_time_fast, get_inhabited_time};
use crate::stats::{ChunkStats, RegionStats};
use crate::timing::StageTimings;

/// Bytes inflated by the first probe of each chunk.
const PARTIAL_PROBE_BYTES: usize = 512;

/// Zlib chunks above this compressed size almost always miss the 512-byte probe (only 13% of them
/// place `InhabitedTime` that early), so they start at the larger tiers instead.
const PARTIAL_COMPRESSED_SIZE_LIMIT: usize = 8 * 1024;

/// The bytes of a region file, mapped when possible.
pub enum RegionStorage {
    /// The file is mapped into memory.
    Mapped(Mmap),
    /// Mapping failed, so the file was read into a buffer.
    Owned(Vec<u8>),
}

impl AsRef<[u8]> for RegionStorage {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Mapped(mmap) => mmap,
            Self::Owned(data) => data,
        }
    }
}

/// A region whose chunks have been classified, together with the bytes they point into.
pub struct ScannedRegion {
    pub stats: RegionStats,
    pub storage: RegionStorage,
    pub chunks: Vec<ScannedChunk>,
}

/// One chunk of a [`ScannedRegion`]: where it is and what its `InhabitedTime` says.
#[derive(Debug, Clone, Copy)]
pub struct ScannedChunk {
    pub metadata: ChunkMetadata,
    pub inhabited_time: i64,
}

/// Per-chunk scan output, merged into the region totals once every chunk is done.
#[derive(Debug)]
struct ChunkScanResult {
    metadata: ChunkMetadata,
    inhabited_time: i64,
    timings: StageTimings,
}

/// Scans a region, mapping it into memory and falling back to an owned read.
///
/// The returned [`ScannedRegion`] borrows its bytes rather than copying payloads, so a caller that
/// only needs `InhabitedTime` never allocates per chunk.
///
/// # Errors
/// Returns [`ProcessError::InvalidRegionSize`] when the file is too small to hold a region header,
/// [`ProcessError::Corrupt`] when a chunk record cannot be followed, and [`ProcessError::Io`] when
/// the file cannot be read at all.
pub fn scan_region(
    region_path: &Path,
    min_inhabited_ticks: u32,
) -> Result<ScannedRegion, ProcessError> {
    match scan_region_mapped(region_path, min_inhabited_ticks) {
        Ok(scanned) => Ok(scanned),
        // These describe the file's contents, which a second read cannot repair.
        Err(error @ (ProcessError::InvalidRegionSize { .. } | ProcessError::Corrupt(_))) => {
            Err(error)
        }
        Err(mmap_error) => {
            // Mapping can fail for reasons unrelated to the contents (permissions, address-space
            // limits, unusual filesystems), so retry once with a plain read.
            trace!(
                "Cannot map {} ({mmap_error}), reading it instead",
                region_path.display()
            );
            scan_region_owned(region_path, min_inhabited_ticks)
        }
    }
}

/// Loads a whole region, including each chunk's compressed payload.
///
/// This is the inspection API used by benchmarks and tests. The processing pipeline uses
/// `scan_region`, which never copies payloads.
///
/// # Errors
/// Returns [`ProcessError`] when the file cannot be read, its header is too small, or a chunk
/// record cannot be followed.
pub fn load_region(region_path: &Path, min_inhabited_ticks: u32) -> Result<Region, ProcessError> {
    let scanned = scan_region(region_path, min_inhabited_ticks)?;
    let raw_region = scanned.storage.as_ref();

    let mut region = Region::new();
    region.stats = scanned.stats;
    if let Some(first) = scanned.chunks.first() {
        region.compression = first.metadata.compression;
    }

    for chunk in &scanned.chunks {
        let metadata = chunk.metadata;
        let data = raw_region
            .get(metadata.start..metadata.end)
            .map(<[u8]>::to_vec);
        region.set_chunk(
            metadata.x,
            metadata.z,
            Chunk {
                data,
                inhabited_time: chunk.inhabited_time,
            },
        );
    }

    Ok(region)
}

fn scan_region_mapped(
    region_path: &Path,
    min_inhabited_ticks: u32,
) -> Result<ScannedRegion, ProcessError> {
    let timings_enabled = log::log_enabled!(log::Level::Debug);
    let map_start = timings_enabled.then(Instant::now);
    let file = fs::File::open(region_path)?;

    // SAFETY: the mapping is read-only and stays alive inside the returned `ScannedRegion` for as
    // long as any slice derived from it is used. The rewrite path copies what it needs into a new
    // file before the old one is replaced, so the mapping is never read after replacement.
    let mmap = unsafe { MmapOptions::new().map(&file) }.map_err(ProcessError::Io)?;
    let map_elapsed = map_start.map(|start| start.elapsed());

    let (mut stats, chunks) = scan_region_data(&mmap, min_inhabited_ticks, timings_enabled)?;
    if let Some(elapsed) = map_elapsed {
        stats.timings.mmap = elapsed;
    }

    Ok(ScannedRegion {
        stats,
        storage: RegionStorage::Mapped(mmap),
        chunks,
    })
}

/// Scans a region that was read into an owned buffer instead of mapped.
pub fn scan_region_owned(
    region_path: &Path,
    min_inhabited_ticks: u32,
) -> Result<ScannedRegion, ProcessError> {
    let timings_enabled = log::log_enabled!(log::Level::Debug);
    let read_start = timings_enabled.then(Instant::now);
    let data = fs::read(region_path)?;
    let read_elapsed = read_start.map(|start| start.elapsed());

    let (mut stats, chunks) = scan_region_data(&data, min_inhabited_ticks, timings_enabled)?;
    if let Some(elapsed) = read_elapsed {
        stats.timings.fallback_read = elapsed;
    }

    Ok(ScannedRegion {
        stats,
        storage: RegionStorage::Owned(data),
        chunks,
    })
}

/// Parses the header and scans every chunk that has a payload.
fn scan_region_data(
    raw_data: &[u8],
    min_inhabited_ticks: u32,
    timings_enabled: bool,
) -> Result<(RegionStats, Vec<ScannedChunk>), ProcessError> {
    // A region header is 4 KiB of offsets plus 4 KiB of timestamps.
    if raw_data.len() < 2 * SECTOR_SIZE {
        return Err(ProcessError::InvalidRegionSize {
            size: raw_data.len(),
            minimum: 2 * SECTOR_SIZE,
        });
    }

    let mut timings = StageTimings::default();

    let header_start = timings_enabled.then(Instant::now);
    let chunks = parse_header(raw_data)?;
    if let Some(start) = header_start {
        timings.parse_header += start.elapsed();
    }

    let scan_start = timings_enabled.then(Instant::now);
    let results = scan_chunks(raw_data, &chunks, min_inhabited_ticks, timings_enabled);
    if let Some(start) = scan_start {
        timings.scan_chunks += start.elapsed();
    }
    // `scan_failures` feeds the public unreadable-chunk count, so it is always summed; the
    // per-stage durations are only worth merging when instrumentation is on.
    timings.scan_failures = results
        .iter()
        .map(|result| result.timings.scan_failures)
        .sum();
    if timings_enabled {
        for result in &results {
            timings.merge(result.timings);
        }
    }

    let total = u32::try_from(results.len()).unwrap_or(u32::MAX);
    let inhabited = u32::try_from(
        results
            .iter()
            .filter(|result| result.inhabited_time > i64::from(min_inhabited_ticks))
            .count(),
    )
    .unwrap_or(u32::MAX);
    let scanned_chunks = results
        .into_iter()
        .map(|result| ScannedChunk {
            metadata: result.metadata,
            inhabited_time: result.inhabited_time,
        })
        .collect();

    let stats = RegionStats {
        chunks: ChunkStats { total, inhabited },
        timings,
    };
    Ok((stats, scanned_chunks))
}

/// Scans the chunks of one region in parallel.
fn scan_chunks(
    raw_region: &[u8],
    chunks: &[ChunkMetadata],
    min_inhabited_ticks: u32,
    timings_enabled: bool,
) -> Vec<ChunkScanResult> {
    chunks
        .par_iter()
        .map(|info| scan_chunk(raw_region, info, min_inhabited_ticks, timings_enabled))
        .collect()
}

fn scan_chunk(
    raw_region: &[u8],
    meta: &ChunkMetadata,
    min_inhabited_ticks: u32,
    timings_enabled: bool,
) -> ChunkScanResult {
    let mut timings = StageTimings::default();
    let time = process_chunk_time(
        raw_region,
        meta,
        PARTIAL_PROBE_BYTES,
        timings_enabled,
        &mut timings,
    );

    // A chunk whose field cannot be read is treated as inhabited so it is never removed on a guess.
    let inhabited_time = time.filter(|time| *time >= 0).unwrap_or_else(|| {
        timings.scan_failures = 1;
        trace!("could not read chunk ({}, {}), keeping it", meta.x, meta.z);
        i64::from(min_inhabited_ticks).saturating_add(1)
    });

    ChunkScanResult {
        metadata: *meta,
        inhabited_time,
        timings,
    }
}

/// Finds `InhabitedTime` in one chunk, trying each tier until one succeeds.
///
/// Returns `None` when the payload cannot be read or does not hold the field.
fn process_chunk_time(
    raw_region: &[u8],
    meta: &ChunkMetadata,
    max_output_bytes: usize,
    timings_enabled: bool,
    timings: &mut StageTimings,
) -> Option<i64> {
    if !meta.compression.is_supported() {
        // The chunk is kept and copied verbatim by the rewrite path.
        return None;
    }
    let compressed_data = raw_region.get(meta.start..meta.end)?;

    let try_partial = max_output_bytes > 0
        && (!matches!(meta.compression, CompressionType::Zlib)
            || compressed_data.len() <= PARTIAL_COMPRESSED_SIZE_LIMIT);

    if try_partial {
        let mut elapsed = Duration::default();
        let found = decompress_partial_with(
            meta.compression,
            compressed_data,
            max_output_bytes,
            timings_enabled,
            &mut elapsed,
            |decompressed| {
                let nbt_start = timings_enabled.then(Instant::now);
                let found = find_time(decompressed);
                if let Some(start) = nbt_start {
                    timings.partial_nbt += start.elapsed();
                }
                found
            },
        );
        timings.partial_decompress += elapsed;

        if let Ok(Some(time)) = found {
            timings.partial_hits += 1;
            return Some(time);
        }
    } else if max_output_bytes > 0 {
        timings.partial_skips += 1;
    }

    match find_inhabited_time_deep(meta.compression, compressed_data, timings_enabled, timings) {
        Ok(Some(time)) => {
            timings.deep_hits += 1;
            return Some(time);
        }
        Ok(None) | Err(_) => {
            timings.deep_misses += 1;
        }
    }

    timings.full_fallbacks += 1;
    let mut elapsed = Duration::default();
    let found = decompress_with(
        meta.compression,
        compressed_data,
        timings_enabled,
        &mut elapsed,
        |decompressed| {
            let nbt_start = timings_enabled.then(Instant::now);
            let found = find_time(decompressed);
            if let Some(start) = nbt_start {
                timings.full_nbt += start.elapsed();
            }
            found
        },
    );
    timings.full_decompress += elapsed;

    match found {
        Ok(Some(time)) => {
            timings.full_hits += 1;
            Some(time)
        }
        Ok(None) | Err(_) => None,
    }
}

/// Reads `InhabitedTime` from decompressed NBT: tag scan first, structural parse on a miss.
fn find_time(decompressed: &[u8]) -> Option<i64> {
    find_inhabited_time_fast(decompressed).or_else(|| get_inhabited_time(decompressed).ok())
}
