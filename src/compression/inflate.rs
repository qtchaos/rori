//! The libdeflater entry point shared by the partial and full inflate paths.

use libdeflater::{DecompressionError, Decompressor};

use crate::compression::CompressionType;

/// Runs the libdeflater call matching `compression`.
///
/// Callers reject [`CompressionType::Other`] before reaching this function, so that arm cannot be
/// taken.
#[inline]
pub(super) fn inflate(
    decompressor: &mut Decompressor,
    compression: CompressionType,
    compressed_data: &[u8],
    output: &mut [u8],
) -> Result<usize, DecompressionError> {
    match compression {
        CompressionType::Zlib => decompressor.zlib_decompress(compressed_data, output),
        CompressionType::GZip => decompressor.gzip_decompress(compressed_data, output),
        CompressionType::Other(_) => {
            unreachable!("callers reject unsupported compression types before inflating")
        }
    }
}
