//! Chunk decompression: bounded partial inflate, capped streaming inflate, and full inflate.
//!
//! Callers pick the tier; the policy that chooses between them lives in `disk::scan`.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use flate2::{Decompress as StreamDecompressor, FlushDecompress, Status};
use libdeflater::{DecompressionError, Decompressor};

pub use crate::disk::region::CompressionType;
use crate::error::ProcessError;
use crate::nbt::{TimeResult, find_inhabited_time_fast};
use crate::timing::StageTimings;

const STREAM_SCAN_CHUNK_SIZE: usize = 16 * 1024;
// Nearly all modern chunk NBTs put InhabitedTime before this; rare outliers fall back to full inflate.

const STREAM_SCAN_LIMIT: usize = 64 * 1024;
// Covers the tag bytes plus its i64 value when a match crosses a stream block boundary.

const STREAM_SCAN_OVERLAP: usize = 32;
thread_local! {
    /// Thread-local decompression buffer pool (reuse across chunks)
    static DECOMP_BUF: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(1_000_000));

    /// Thread-local libdeflater decompressor (reuse for better performance)
    static LIBDEFLATER: RefCell<Decompressor> = RefCell::new(Decompressor::new());

    /// Thread-local streaming zlib decompressor used to stop once the needed NBT tag appears.
    static STREAM_ZLIB: RefCell<StreamDecompressor> = RefCell::new(StreamDecompressor::new(true));

    /// Thread-local raw-deflate decompressor for GZip streaming (gzip header is skipped manually).
    static STREAM_DEFLATE: RefCell<StreamDecompressor> = RefCell::new(StreamDecompressor::new(false));

    /// Thread-local buffer for streaming scan output + NBT search (reuse across chunks).
    static STREAM_BUF: RefCell<Vec<u8>> = RefCell::new(Vec::with_capacity(STREAM_SCAN_LIMIT + STREAM_SCAN_OVERLAP));
}

/// Decompress chunk data partially using the specified compression type.
/// This is used for early NBT field extraction without full decompression.
///
/// # Arguments
/// * `compression` - The compression type to use
/// * `compressed_data` - The compressed chunk data
/// * `max_output_bytes` - Maximum bytes to decompress
///
/// # Returns
/// The partially decompressed data on success.
#[inline]
pub fn decompress_partial(
    compression: CompressionType,
    compressed_data: &[u8],
    max_output_bytes: usize,
) -> Result<Vec<u8>, ProcessError> {
    let mut elapsed = Duration::default();
    decompress_partial_with(
        compression,
        compressed_data,
        max_output_bytes,
        false,
        &mut elapsed,
        <[u8]>::to_vec,
    )
}

#[inline]
pub(crate) fn decompress_partial_with<R>(
    compression: CompressionType,
    compressed_data: &[u8],
    max_output_bytes: usize,
    timings_enabled: bool,
    elapsed: &mut Duration,
    mut on_decompressed: impl FnMut(&[u8]) -> R,
) -> Result<R, ProcessError> {
    DECOMP_BUF.with(|buf_cell| {
        LIBDEFLATER.with(|decompressor_cell| {
            let mut buf = buf_cell.borrow_mut();
            let mut decompressor = decompressor_cell.borrow_mut();

            buf.resize(max_output_bytes, 0);
            let start = timings_enabled.then(Instant::now);

            let result = match compression {
                CompressionType::Zlib => {
                    match decompressor.zlib_decompress(compressed_data, &mut buf) {
                        Ok(size) => Ok(size.min(max_output_bytes)),
                        Err(DecompressionError::InsufficientSpace) => Ok(max_output_bytes),
                        Err(_) => Err(ProcessError::ChunkError("Zlib decompression failed".into())),
                    }
                }
                CompressionType::GZip => {
                    match decompressor.gzip_decompress(compressed_data, &mut buf) {
                        Ok(size) => Ok(size.min(max_output_bytes)),
                        Err(DecompressionError::InsufficientSpace) => Ok(max_output_bytes),
                        Err(_) => Err(ProcessError::ChunkError("GZip decompression failed".into())),
                    }
                }
            };

            if let Some(start) = start {
                *elapsed += start.elapsed();
            }

            let size = result?;
            Ok(on_decompressed(&buf[..size]))
        })
    })
}

/// Decompress chunk data fully using thread-local buffer
///
/// # Errors
/// Returns `Err(ProcessError::ChunkError)` when decompression fails (e.g. `GZip` or `Zlib` read errors),
/// or `Err(ProcessError::IoError)` when underlying I/O errors occur while reading buffers.
#[inline]
pub fn decompress(
    compression: CompressionType,
    compressed_data: &[u8],
) -> Result<Vec<u8>, ProcessError> {
    let mut elapsed = Duration::default();
    decompress_with(
        compression,
        compressed_data,
        false,
        &mut elapsed,
        <[u8]>::to_vec,
    )
}

#[inline]
pub(crate) fn decompress_with<R>(
    compression: CompressionType,
    compressed_data: &[u8],
    timings_enabled: bool,
    elapsed: &mut Duration,
    mut on_decompressed: impl FnMut(&[u8]) -> R,
) -> Result<R, ProcessError> {
    DECOMP_BUF.with(|buf_cell| {
        LIBDEFLATER.with(|decompressor_cell| {
            let mut buf = buf_cell.borrow_mut();
            let mut decompressor = decompressor_cell.borrow_mut();

            // Estimate decompressed size
            let estimated_size = compressed_data.len().saturating_mul(10).max(1);
            buf.resize(estimated_size, 0);
            let start = timings_enabled.then(Instant::now);

            match compression {
                CompressionType::Zlib => loop {
                    match decompressor.zlib_decompress(compressed_data, &mut buf) {
                        Ok(size) => {
                            if let Some(start) = start {
                                *elapsed += start.elapsed();
                            }
                            break Ok(on_decompressed(&buf[..size]));
                        }
                        Err(DecompressionError::InsufficientSpace) => {
                            let new_size = buf.len().saturating_mul(2);
                            if new_size == buf.len() {
                                if let Some(start) = start {
                                    *elapsed += start.elapsed();
                                }
                                break Err(ProcessError::ChunkError(
                                    "Zlib decompression output too large".into(),
                                ));
                            }
                            buf.resize(new_size, 0);
                        }
                        Err(DecompressionError::BadData) => {
                            if let Some(start) = start {
                                *elapsed += start.elapsed();
                            }
                            break Err(ProcessError::ChunkError("Bad data".into()));
                        }
                    }
                },
                CompressionType::GZip => {
                    loop {
                        match decompressor.gzip_decompress(compressed_data, &mut buf) {
                            Ok(size) => {
                                if let Some(start) = start {
                                    *elapsed += start.elapsed();
                                }
                                break Ok(on_decompressed(&buf[..size]));
                            }
                            Err(DecompressionError::InsufficientSpace) => {
                                // Double buffer size and try again
                                let new_size = buf.len().saturating_mul(2);
                                if new_size == buf.len() {
                                    if let Some(start) = start {
                                        *elapsed += start.elapsed();
                                    }
                                    break Err(ProcessError::ChunkError(
                                        "GZip decompression output too large".into(),
                                    ));
                                }
                                buf.resize(new_size, 0);
                            }
                            Err(_) => {
                                if let Some(start) = start {
                                    *elapsed += start.elapsed();
                                }
                                break Err(ProcessError::ChunkError(
                                    "GZip decompression failed".into(),
                                ));
                            }
                        }
                    }
                }
            }
        })
    })
}

pub(crate) fn stream_find_inhabited_time(
    compression: CompressionType,
    compressed_data: &[u8],
    timings_enabled: bool,
    timings: &mut StageTimings,
) -> Result<Option<TimeResult>, ProcessError> {
    match compression {
        CompressionType::Zlib => {
            stream_decompress_inner(compressed_data, 0, true, timings_enabled, timings)
        }
        CompressionType::GZip => {
            let offset = gzip_body_offset(compressed_data)?;
            stream_decompress_inner(compressed_data, offset, false, timings_enabled, timings)
        }
    }
}

fn stream_decompress_inner(
    compressed_data: &[u8],
    input_offset: usize,
    is_zlib: bool,
    timings_enabled: bool,
    timings: &mut StageTimings,
) -> Result<Option<TimeResult>, ProcessError> {
    let stream_cell = if is_zlib {
        &STREAM_ZLIB
    } else {
        &STREAM_DEFLATE
    };

    stream_cell.with(|stream_cell| {
        STREAM_BUF.with(|buf_cell| {
            let mut stream = stream_cell.borrow_mut();
            let mut buf = buf_cell.borrow_mut();

            stream.reset(is_zlib);
            buf.resize(STREAM_SCAN_LIMIT + STREAM_SCAN_OVERLAP, 0);
            let out = &mut buf[..];
            let mut written = 0usize;
            let mut prev_written = 0usize;
            let mut first = true;

            loop {
                let total_out = written;

                if total_out >= STREAM_SCAN_LIMIT {
                    return Ok(None);
                }

                let remaining_limit = STREAM_SCAN_LIMIT - total_out;
                let output_len = remaining_limit.min(STREAM_SCAN_CHUNK_SIZE);
                let current_offset = if first {
                    first = false;
                    input_offset
                } else {
                    // `total_in` counts from the slice already offset by the GZip
                    // header, so add that offset back to index `compressed_data`.
                    input_offset
                        .checked_add(usize::try_from(stream.total_in()).map_err(|_| {
                            ProcessError::ChunkError("stream total_in overflow".into())
                        })?)
                        .ok_or_else(|| ProcessError::ChunkError("stream offset overflow".into()))?
                };

                if current_offset > compressed_data.len() {
                    return Ok(None);
                }

                let before_out = stream.total_out();
                let decompress_start = timings_enabled.then(Instant::now);
                let status = stream
                    .decompress(
                        &compressed_data[current_offset..],
                        &mut out[written..written + output_len],
                        FlushDecompress::None,
                    )
                    .map_err(|_| {
                        ProcessError::ChunkError("Streaming decompression failed".into())
                    })?;
                if let Some(start) = decompress_start {
                    timings.stream_decompress += start.elapsed();
                }

                let produced = usize::try_from(stream.total_out() - before_out)
                    .map_err(|_| ProcessError::ChunkError("stream output overflow".into()))?;
                let produced_bytes = u64::try_from(produced)
                    .map_err(|_| ProcessError::ChunkError("stream byte count overflow".into()))?;
                timings.stream_output_bytes =
                    timings.stream_output_bytes.saturating_add(produced_bytes);
                written += produced;

                if produced > 0 {
                    let nbt_start = timings_enabled.then(Instant::now);
                    // Only scan new bytes + overlap from the previous block,
                    let scan_start = prev_written.saturating_sub(STREAM_SCAN_OVERLAP);
                    let found_time = find_inhabited_time_fast(&out[scan_start..written]);
                    if let Some(start) = nbt_start {
                        timings.stream_nbt += start.elapsed();
                    }
                    prev_written = written;

                    if found_time.is_some() {
                        return Ok(found_time);
                    }
                }

                match status {
                    Status::StreamEnd => return Ok(None),
                    Status::Ok | Status::BufError => {
                        if produced == 0 {
                            return Ok(None);
                        }
                    }
                }
            }
        })
    })
}

/// Skip the `GZip` header and return the byte offset where raw deflate data begins.
/// `GZip` header: 2B magic | 1B method | 1B flags | 4B mtime | 1B extra-flags | 1B OS | [optional fields]
fn gzip_body_offset(data: &[u8]) -> Result<usize, ProcessError> {
    if data.len() < 10 || data[0] != 0x1f || data[1] != 0x8b {
        return Err(ProcessError::ChunkError("Invalid gzip magic".into()));
    }
    let flags = data[3];
    let mut offset = 10usize;
    // Optional: extra field (FEXTRA)
    if flags & 0x04 != 0 {
        if offset + 2 > data.len() {
            return Err(ProcessError::ChunkError(
                "Truncated gzip FEXTRA length".into(),
            ));
        }
        let xlen = u16::from_le_bytes([data[offset], data[offset + 1]]) as usize;
        offset += 2 + xlen;
    }
    // Optional: original filename (FNAME)
    if flags & 0x08 != 0 {
        while offset < data.len() && data[offset] != 0 {
            offset += 1;
        }
        offset += 1; // skip the null terminator
    }
    // Optional: comment (FCOMMENT)
    if flags & 0x10 != 0 {
        while offset < data.len() && data[offset] != 0 {
            offset += 1;
        }
        offset += 1;
    }
    // Optional: header CRC (FHCRC)
    if flags & 0x02 != 0 {
        offset += 2;
    }
    if offset >= data.len() {
        return Err(ProcessError::ChunkError(
            "GZip header extends past data".into(),
        ));
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn gzip_stream_reads_beyond_first_output_block() {
        let nbt = test_nbt(50_000, 123);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&nbt).expect("compress test NBT");
        let compressed = encoder.finish().expect("finish test GZip stream");

        assert_stream_finds(&compressed, &nbt, 123);
    }

    #[test]
    fn gzip_stream_handles_header_with_file_name() {
        let nbt = test_nbt(50_000, 456);
        let mut encoder = flate2::GzBuilder::new()
            .filename("a-fairly-long-original-file-name-for-the-chunk.nbt")
            .write(Vec::new(), flate2::Compression::fast());
        encoder.write_all(&nbt).expect("compress test NBT");
        let compressed = encoder.finish().expect("finish test GZip stream");

        assert_stream_finds(&compressed, &nbt, 456);
    }

    fn assert_stream_finds(compressed: &[u8], expected_nbt: &[u8], expected_time: i64) {
        let mut timings = StageTimings::default();
        let result =
            stream_find_inhabited_time(CompressionType::GZip, compressed, false, &mut timings)
                .expect("stream valid GZip NBT");

        assert_eq!(result.and_then(|stats| stats.time), Some(expected_time));
        assert_eq!(
            timings.stream_output_bytes,
            u64::try_from(expected_nbt.len()).expect("fixture length fits u64"),
            "stream must decompress the whole payload, not stop early"
        );
    }

    /// Builds an NBT compound whose `InhabitedTime` tag sits after a large payload.
    fn test_nbt(padding: usize, inhabited_time: i64) -> Vec<u8> {
        let mut nbt = vec![10, 0, 0, 7, 0, 3, b'p', b'a', b'd'];
        nbt.extend_from_slice(
            &i32::try_from(padding)
                .expect("padding fits i32")
                .to_be_bytes(),
        );
        let mut random = 0x1234_5678_u32;
        for _ in 0..padding {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            nbt.push(random.to_le_bytes()[0]);
        }
        nbt.push(4);
        nbt.extend_from_slice(&13_u16.to_be_bytes());
        nbt.extend_from_slice(b"InhabitedTime");
        nbt.extend_from_slice(&inhabited_time.to_be_bytes());
        nbt.push(0);
        nbt
    }
}
