//! Scanning a region file for `InhabitedTime`, one bounded inflate per chunk.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use log::{trace, warn};
use memmap2::{Mmap, MmapOptions};
use rayon::iter::{IntoParallelIterator, IntoParallelRefIterator, ParallelIterator};

use crate::compression::{decompress_partial_with, decompress_with, stream_find_inhabited_time};
use crate::disk::region::{
    Chunk, ChunkMetadata, CompressionType, REGION_SIZE, Region, SECTOR_SIZE,
};
use crate::error::ProcessError;
use crate::nbt::{TimeResult, find_inhabited_time_fast, get_inhabited_time};
use crate::stats::RegionStats;
use crate::timing::StageTimings;

const DECOMPRESS_CHUNK_SIZE: usize = 512;
// Chunks above this size almost always miss the 512-byte probe in the real-world corpus.

const PARTIAL_COMPRESSED_SIZE_LIMIT: usize = 12 * 1024;

pub enum RegionStorage {
    Mapped(Mmap),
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

pub struct ScannedRegion {
    pub(crate) stats: RegionStats,
    pub(crate) storage: RegionStorage,
    pub(crate) chunks: Vec<ScannedChunk>,
}

#[derive(Debug, Clone, Copy)]
pub struct ScannedChunk {
    pub(crate) metadata: ChunkMetadata,
    pub(crate) inhabited_time: i64,
}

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
/// and [`ProcessError::IoError`] when the file cannot be read at all.
pub fn scan_region(
    region_path: &Path,
    min_inhabited_ticks: u32,
) -> Result<ScannedRegion, ProcessError> {
    match scan_region_mapped(region_path, min_inhabited_ticks) {
        Ok(scanned) => Ok(scanned),
        Err(ProcessError::InvalidRegionSize) => Err(ProcessError::InvalidRegionSize),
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
/// Returns [`ProcessError`] when the file cannot be read or its header is too small.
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
    let mmap = unsafe {
        MmapOptions::new()
            .map(&file)
            .map_err(ProcessError::IoError)?
    };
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
        return Err(ProcessError::InvalidRegionSize);
    }

    let mut timings = StageTimings::default();
    let header_start = timings_enabled.then(Instant::now);
    let chunks = parse_header(raw_data);
    if let Some(start) = header_start {
        timings.parse_header += start.elapsed();
    }

    let scan_start = timings_enabled.then(Instant::now);
    let results = scan_chunks(raw_data, &chunks, min_inhabited_ticks, timings_enabled);
    if let Some(start) = scan_start {
        timings.scan_chunks += start.elapsed();
    }

    for result in &results {
        timings.merge(result.timings);
    }

    let assemble_start = timings_enabled.then(Instant::now);
    let mut stats = RegionStats::default();
    stats.chunks.total = u32::try_from(results.len()).unwrap_or(u32::MAX);
    stats.chunks.inhabited = u32::try_from(
        results
            .iter()
            .filter(|result| result.inhabited_time > i64::from(min_inhabited_ticks))
            .count(),
    )
    .unwrap_or(u32::MAX);
    let scanned_chunks: Vec<ScannedChunk> = results
        .into_iter()
        .map(|result| ScannedChunk {
            metadata: result.metadata,
            inhabited_time: result.inhabited_time,
        })
        .collect();
    if let Some(start) = assemble_start {
        timings.assemble_region += start.elapsed();
    }
    stats.timings = timings;

    Ok((stats, scanned_chunks))
}

fn scan_chunks(
    raw_region: &[u8],
    chunks: &[ChunkMetadata],
    min_inhabited_ticks: u32,
    timings_enabled: bool,
) -> Vec<ChunkScanResult> {
    if rayon::current_thread_index().is_some() {
        chunks
            .iter()
            .map(|info| scan_chunk(raw_region, info, min_inhabited_ticks, timings_enabled))
            .collect()
    } else {
        chunks
            .par_iter()
            .map(|info| scan_chunk(raw_region, info, min_inhabited_ticks, timings_enabled))
            .collect()
    }
}

fn scan_chunk(
    raw_region: &[u8],
    meta: &ChunkMetadata,
    min_inhabited_ticks: u32,
    timings_enabled: bool,
) -> ChunkScanResult {
    let (time_res, timings) =
        process_chunk_time(raw_region, meta, DECOMPRESS_CHUNK_SIZE, timings_enabled)
            .unwrap_or_else(|| {
                let timings = StageTimings {
                    scan_failures: 1,
                    ..StageTimings::default()
                };
                warn!(
                    "Error processing chunk {:?}, chunk size: {}",
                    meta,
                    meta.end - meta.start
                );
                (TimeResult::default(), timings)
            });

    // A chunk whose field cannot be read is treated as inhabited so it is never removed on a guess.
    let inhabited_time = time_res
        .time
        .unwrap_or_else(|| i64::from(min_inhabited_ticks).saturating_add(1));

    ChunkScanResult {
        metadata: *meta,
        inhabited_time,
        timings,
    }
}

/// Decompress and parse a single chunk from raw bytes.
fn process_chunk_time(
    raw_region: &[u8],
    meta: &ChunkMetadata,
    max_output_bytes: usize,
    timings_enabled: bool,
) -> Option<(TimeResult, StageTimings)> {
    let mut timings = StageTimings::default();
    let compressed_data = &raw_region[meta.start..meta.end];

    let try_partial = max_output_bytes > 0
        && (!matches!(meta.compression, CompressionType::Zlib)
            || compressed_data.len() <= PARTIAL_COMPRESSED_SIZE_LIMIT);

    if try_partial {
        let mut partial_decompress = Duration::default();
        let stats = decompress_partial_with(
            meta.compression,
            compressed_data,
            max_output_bytes,
            timings_enabled,
            &mut partial_decompress,
            |decompressed| {
                let nbt_start = timings_enabled.then(Instant::now);
                let stats = find_inhabited_time_fast(decompressed)
                    .map_or_else(|| get_inhabited_time(decompressed), Ok);
                if let Some(start) = nbt_start {
                    timings.partial_nbt += start.elapsed();
                }
                stats
            },
        );
        timings.partial_decompress += partial_decompress;

        if let Ok(Ok(stats)) = stats {
            timings.partial_hits += 1;
            return Some((stats, timings));
        }
    } else if max_output_bytes > 0 {
        timings.partial_skips += 1;
    }

    // If get_inhabited_time failed (Err), we fall through

    match stream_find_inhabited_time(
        meta.compression,
        compressed_data,
        timings_enabled,
        &mut timings,
    ) {
        Ok(Some(stats)) => {
            timings.stream_hits += 1;
            return Some((stats, timings));
        }
        Ok(None) | Err(_) => {
            timings.stream_misses += 1;
        }
    }

    timings.full_fallbacks += 1;
    let mut full_decompress = Duration::default();
    let stats = decompress_with(
        meta.compression,
        compressed_data,
        timings_enabled,
        &mut full_decompress,
        |decompressed| {
            let nbt_start = timings_enabled.then(Instant::now);
            let stats = find_inhabited_time_fast(decompressed)
                .map_or_else(|| get_inhabited_time(decompressed), Ok);
            if let Some(start) = nbt_start {
                timings.full_nbt += start.elapsed();
            }
            stats
        },
    )
    .ok()?
    .ok()?;
    timings.full_decompress += full_decompress;
    timings.full_hits += 1;

    Some((stats, timings))
}

/// Helper to parse the 4KB header and extract valid chunk metadata.
fn parse_header(data: &[u8]) -> Vec<ChunkMetadata> {
    // Collect all (x,z) slot indices first so we can switch between
    // serial and parallel iteration without reallocating per slot.
    let slots: Vec<(usize, usize)> = (0..REGION_SIZE)
        .flat_map(|z| (0..REGION_SIZE).map(move |x| (x, z)))
        .collect();

    if rayon::current_thread_index().is_some() {
        slots
            .into_iter()
            .filter_map(|(x, z)| parse_header_slot(data, x, z))
            .collect()
    } else {
        slots
            .into_par_iter()
            .filter_map(|(x, z)| parse_header_slot(data, x, z))
            .collect()
    }
}

#[inline]
fn parse_header_slot(data: &[u8], x: usize, z: usize) -> Option<ChunkMetadata> {
    let offset_idx = (x + z * REGION_SIZE) * 4;
    let raw = u32::from_be_bytes(data.get(offset_idx..offset_idx + 4)?.try_into().ok()?);

    let sector = (raw >> 8) as usize;
    let length_sectors = (raw & 0xff) as usize;

    if sector == 0 || length_sectors == 0 {
        return None;
    }

    let byte_offset = sector * SECTOR_SIZE;
    if byte_offset > data.len().saturating_sub(4) {
        return None;
    }

    let len_bytes = &data[byte_offset..byte_offset + 4];
    let exact_len =
        u32::from_be_bytes([len_bytes[0], len_bytes[1], len_bytes[2], len_bytes[3]]) as usize;

    if exact_len == 0 || byte_offset + 4 + exact_len > data.len() {
        return None;
    }

    let compression = match CompressionType::from_byte(data[byte_offset + 4]) {
        Ok(ct) => ct,
        Err(err) => {
            log::error!("Failed to parse compression type: {err}");
            return None;
        }
    };

    let data_start = byte_offset + 5;
    let data_end = byte_offset + 4 + exact_len;

    if data_end <= data.len() && data_start <= data_end {
        Some(ChunkMetadata {
            x,
            z,
            compression,
            start: data_start,
            end: data_end,
        })
    } else {
        None
    }
}
