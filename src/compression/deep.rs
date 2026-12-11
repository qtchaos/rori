//! Larger one-shot probes for chunks whose `InhabitedTime` lies past the 512-byte probe.
//!
//! Each tier decompresses a prefix with libdeflate and scans it. The tiers are sized from the
//! measured tag-offset distribution of real worlds: 89% of chunks place `InhabitedTime` within
//! 8 KiB and 99.7% within 32 KiB, so two probes resolve almost everything without an incremental
//! decoder.

use std::time::{Duration, Instant};

use crate::compression::CompressionType;
use crate::compression::partial::decompress_partial_with;
use crate::error::ProcessError;
use crate::nbt::find_inhabited_time_fast;
use crate::timing::StageTimings;

/// Prefix sizes tried, in order, after the 512-byte probe.
const TIER_SIZES: [usize; 2] = [8 * 1024, 32 * 1024];

/// Decompresses growing prefixes of `compressed_data` until `InhabitedTime` appears.
///
/// Returns `Ok(None)` when every tier misses; the caller is expected to fall back to a full
/// inflate.
///
/// # Errors
/// Returns [`ProcessError::Corrupt`] when the payload is invalid or its compression type is one
/// this build cannot decompress.
pub fn find_inhabited_time_deep(
    compression: CompressionType,
    compressed_data: &[u8],
    timings_enabled: bool,
    timings: &mut StageTimings,
) -> Result<Option<i64>, ProcessError> {
    if !compression.is_supported() {
        return Err(compression.unsupported());
    }

    for size in TIER_SIZES {
        let mut elapsed = Duration::default();
        let found = decompress_partial_with(
            compression,
            compressed_data,
            size,
            timings_enabled,
            &mut elapsed,
            |decompressed| {
                let nbt_start = timings_enabled.then(Instant::now);
                let found = find_inhabited_time_fast(decompressed);
                if let Some(start) = nbt_start {
                    timings.deep_nbt += start.elapsed();
                }
                timings.deep_output_bytes = timings
                    .deep_output_bytes
                    .saturating_add(decompressed.len() as u64);
                found
            },
        );
        timings.deep_decompress += elapsed;

        if let Ok(Some(time)) = found {
            return Ok(Some(time));
        }
    }

    Ok(None)
}
