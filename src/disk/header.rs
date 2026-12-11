//! Region header parsing: the 4 KiB offset table that points at chunk records.

use crate::compression::CompressionType;
use crate::disk::region::{REGION_SIZE, SECTOR_SIZE};
use crate::error::ProcessError;

/// Where one chunk record lives inside a region file.
#[derive(Debug, Clone, Copy)]
pub struct ChunkMetadata {
    /// Compression recorded in the record's first byte.
    pub compression: CompressionType,
    /// First payload byte, past the length field and the compression byte.
    pub start: usize,
    /// One past the last payload byte.
    pub end: usize,
    /// Chunk column inside the region, `0..REGION_SIZE`.
    pub x: usize,
    /// Chunk row inside the region, `0..REGION_SIZE`.
    pub z: usize,
}

/// Parses the offset table into the chunks it points at.
///
/// Empty slots are skipped. A slot that points outside the file is an error: dropping the chunk
/// instead would silently delete it when the region is compacted.
///
/// # Errors
/// Returns [`ProcessError::Corrupt`] when a non-empty slot does not describe a record that fits in
/// `data`.
pub fn parse_header(data: &[u8]) -> Result<Vec<ChunkMetadata>, ProcessError> {
    // The table is only 1024 entries and every region parses it once; splitting it into rayon
    // jobs costs more than the work. Collecting straight into the result also avoids an
    // intermediate vector of `Option`s.
    let mut chunks = Vec::with_capacity(REGION_SIZE * REGION_SIZE);
    for index in 0..REGION_SIZE * REGION_SIZE {
        if let Some(metadata) = parse_slot(data, index % REGION_SIZE, index / REGION_SIZE)? {
            chunks.push(metadata);
        }
    }
    Ok(chunks)
}

/// Parses one offset table entry.
///
/// Returns `Ok(None)` for an empty slot and [`ProcessError::Corrupt`] for an entry that does not
/// fit in `data`.
#[inline]
fn parse_slot(data: &[u8], x: usize, z: usize) -> Result<Option<ChunkMetadata>, ProcessError> {
    let entry = (x + z * REGION_SIZE) * 4;
    let location = read_u32_be(data, entry)
        .ok_or_else(|| corrupt(x, z, "offset table entry is outside the header"))?;

    let sector = (location >> 8) as usize;
    let sector_count = (location & 0xff) as usize;
    if sector == 0 || sector_count == 0 {
        return Ok(None);
    }

    let record_start = sector
        .checked_mul(SECTOR_SIZE)
        .ok_or_else(|| corrupt(x, z, "record offset overflows"))?;
    let record_length = read_u32_be(data, record_start)
        .ok_or_else(|| corrupt(x, z, "record length is outside the region file"))?
        as usize;
    if record_length == 0 {
        return Ok(None);
    }
    let compression = data
        .get(record_start + 4)
        .map(|byte| CompressionType::from_byte(*byte))
        .ok_or_else(|| corrupt(x, z, "record has no compression byte"))?;

    // The length counts the compression byte and the payload, but not itself.
    let payload_start = record_start + 5;
    let payload_end = record_start
        .checked_add(4)
        .and_then(|end| end.checked_add(record_length))
        .ok_or_else(|| corrupt(x, z, "record length overflows"))?;
    if payload_end > data.len() {
        return Err(corrupt(
            x,
            z,
            "record extends past the end of the region file",
        ));
    }

    Ok(Some(ChunkMetadata {
        compression,
        start: payload_start,
        end: payload_end,
        x,
        z,
    }))
}

/// Reads a big-endian `u32` at `offset`, or `None` when four bytes are not available.
#[inline]
fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(size_of::<u32>())?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// The error for an offset table entry that cannot be followed.
fn corrupt(x: usize, z: usize, reason: &str) -> ProcessError {
    ProcessError::Corrupt(format!("chunk ({x}, {z}) {reason}"))
}
