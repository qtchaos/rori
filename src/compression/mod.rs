//! Chunk decompression: a bounded partial inflate, larger one-shot probes, and a full inflate.
//!
//! Callers pick the tier; the policy that chooses between them lives in `disk::scan`. Every tier
//! reuses thread-local buffers, so one chunk costs no allocation once a worker is warm.
//!
//! [`CompressionType`] lives here rather than next to the region file layout: it describes the
//! payload, and the region reader is the code that has to depend on the decompressor.

use crate::error::ProcessError;

mod deep;
mod full;
mod inflate;
mod partial;
mod pool;

pub(crate) use deep::find_inhabited_time_deep;
pub use full::decompress;
pub(crate) use full::decompress_with;
pub use partial::decompress_partial;
pub(crate) use partial::decompress_partial_with;

/// Compression types a region file can record for a chunk payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompressionType {
    /// `GZip` compression (type 1).
    GZip,
    /// `Zlib` compression (type 2).
    Zlib,
    /// A type this build does not know how to decompress.
    ///
    /// The byte is kept so that rewriting a region copies such a chunk verbatim instead of
    /// dropping it.
    Other(u8),
}

impl CompressionType {
    /// Parses the compression byte stored in a chunk record.
    ///
    /// Unknown bytes become [`Self::Other`] instead of an error, because the rewrite path must be
    /// able to copy a chunk it cannot decompress.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Self {
        match byte {
            1 => Self::GZip,
            2 => Self::Zlib,
            other => Self::Other(other),
        }
    }

    /// The byte this type is stored as in a chunk record.
    #[must_use]
    pub const fn to_byte(self) -> u8 {
        match self {
            Self::GZip => 1,
            Self::Zlib => 2,
            Self::Other(byte) => byte,
        }
    }

    /// Whether this build can decompress payloads of this type.
    #[must_use]
    pub const fn is_supported(self) -> bool {
        matches!(self, Self::GZip | Self::Zlib)
    }

    /// The error for a payload this build cannot decompress.
    pub(crate) fn unsupported(self) -> ProcessError {
        ProcessError::Corrupt(format!("unsupported compression type {}", self.to_byte()))
    }

    /// The error for a payload that failed to decompress.
    pub(crate) fn failure(self, error: &libdeflater::DecompressionError) -> ProcessError {
        ProcessError::Corrupt(format!("{self:?} decompression failed: {error}"))
    }
}
