//! Full inflate of a chunk payload.

use std::time::{Duration, Instant};

use libdeflater::DecompressionError;

use crate::compression::CompressionType;
use crate::compression::inflate::inflate;
use crate::compression::pool::{DECOMP_BUF, LIBDEFLATER};
use crate::error::ProcessError;

/// Upper bound for one decompressed chunk.
///
/// A chunk record is at most 255 sectors, but deflate can expand its input a thousandfold; the cap
/// keeps a corrupt or hostile payload from exhausting memory.
const MAX_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;

/// Decompresses a whole chunk payload.
///
/// # Errors
/// Returns [`ProcessError::Corrupt`] when the payload is invalid for its compression type, when the
/// type is one this build cannot decompress, or when the output would exceed 64 MiB.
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

/// [`decompress`] that hands the buffer to `on_decompressed` instead of copying it.
///
/// When `timings_enabled` is set, `elapsed` receives the time spent inflating, retries included.
pub fn decompress_with<R>(
    compression: CompressionType,
    compressed_data: &[u8],
    timings_enabled: bool,
    elapsed: &mut Duration,
    mut on_decompressed: impl FnMut(&[u8]) -> R,
) -> Result<R, ProcessError> {
    if !compression.is_supported() {
        return Err(compression.unsupported());
    }

    DECOMP_BUF.with(|buffer| {
        LIBDEFLATER.with(|decompressor| {
            let mut buffer = buffer.borrow_mut();
            let mut decompressor = decompressor.borrow_mut();

            let start = timings_enabled.then(Instant::now);
            let outcome =
                inflate_to_fit(&mut decompressor, compression, compressed_data, &mut buffer);
            if let Some(start) = start {
                *elapsed += start.elapsed();
            }

            outcome.map(|size| on_decompressed(&buffer[..size]))
        })
    })
}

/// Inflates into `buffer`, growing it until the payload fits.
fn inflate_to_fit(
    decompressor: &mut libdeflater::Decompressor,
    compression: CompressionType,
    compressed_data: &[u8],
    buffer: &mut Vec<u8>,
) -> Result<usize, ProcessError> {
    // Chunk payloads typically expand by less than 10x, so start there and grow only on demand.
    let mut len = compressed_data
        .len()
        .saturating_mul(10)
        .clamp(1, MAX_DECOMPRESSED_BYTES);

    loop {
        if buffer.len() < len {
            buffer.resize(len, 0);
        }
        match inflate(
            decompressor,
            compression,
            compressed_data,
            &mut buffer[..len],
        ) {
            Ok(size) => return Ok(size),
            Err(DecompressionError::InsufficientSpace) => {
                len = next_len(len)?;
            }
            Err(error) => return Err(compression.failure(&error)),
        }
    }
}

/// Doubles `len`, up to [`MAX_DECOMPRESSED_BYTES`].
fn next_len(len: usize) -> Result<usize, ProcessError> {
    let next = len.saturating_mul(2).min(MAX_DECOMPRESSED_BYTES);
    if next == len {
        return Err(ProcessError::Corrupt(format!(
            "decompressed chunk exceeds {MAX_DECOMPRESSED_BYTES} bytes"
        )));
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use libdeflater::{CompressionLvl, Compressor};

    use super::*;

    /// Compresses `data` with libdeflate's encoder, which keeps the round-trip tests free of a
    /// second decompression dependency.
    fn compressed(data: &[u8], gzip: bool) -> Vec<u8> {
        let mut compressor = Compressor::new(CompressionLvl::default());
        let bound = if gzip {
            compressor.gzip_compress_bound(data.len())
        } else {
            compressor.zlib_compress_bound(data.len())
        };
        let mut output = vec![0; bound];
        let size = if gzip {
            compressor.gzip_compress(data, &mut output)
        } else {
            compressor.zlib_compress(data, &mut output)
        }
        .expect("compress test payload");
        output.truncate(size);
        output
    }

    #[test]
    fn decompress_round_trips_both_supported_types() {
        let payload = b"\x0a\x00\x00\x04\x00\x0dInhabitedTime\x00\x00\x00\x00\x00\x00\x00\x07\x00";
        for (compression, gzip) in [
            (CompressionType::GZip, true),
            (CompressionType::Zlib, false),
        ] {
            let encoded = compressed(payload, gzip);
            let decoded = decompress(compression, &encoded).expect("round-trip payload");
            assert_eq!(decoded, payload, "{compression:?}");
        }
    }

    #[test]
    fn decompress_rejects_an_unknown_compression_type() {
        let error = decompress(CompressionType::Other(9), &[0; 8])
            .expect_err("an unknown type cannot be decompressed");
        assert!(matches!(error, ProcessError::Corrupt(_)), "{error}");
    }
}
