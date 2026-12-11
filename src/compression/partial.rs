//! Bounded inflate: decompress only the prefix of a chunk that can hold the wanted NBT tags.

use std::time::{Duration, Instant};

use libdeflater::DecompressionError;

use crate::compression::CompressionType;
use crate::compression::inflate::inflate;
use crate::compression::pool::{DECOMP_BUF, LIBDEFLATER};
use crate::error::ProcessError;

/// Decompresses at most `max_output_bytes` of a chunk payload.
///
/// A buffer that fills exactly is not an error: the caller asked for a prefix, not the whole chunk.
///
/// # Errors
/// Returns [`ProcessError::Corrupt`] when the payload is invalid for its compression type, or when
/// the type is one this build cannot decompress.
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

/// [`decompress_partial`] that hands the buffer to `on_decompressed` instead of copying it.
///
/// When `timings_enabled` is set, `elapsed` receives the time spent inflating.
pub fn decompress_partial_with<R>(
    compression: CompressionType,
    compressed_data: &[u8],
    max_output_bytes: usize,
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

            if buffer.len() < max_output_bytes {
                buffer.resize(max_output_bytes, 0);
            }
            let output = &mut buffer[..max_output_bytes];
            let start = timings_enabled.then(Instant::now);
            let size = match inflate(&mut decompressor, compression, compressed_data, output) {
                Ok(size) => size.min(max_output_bytes),
                // A full buffer means the probe got everything it asked for.
                Err(DecompressionError::InsufficientSpace) => max_output_bytes,
                Err(error) => return Err(compression.failure(&error)),
            };
            if let Some(start) = start {
                *elapsed += start.elapsed();
            }

            Ok(on_decompressed(&output[..size]))
        })
    })
}
