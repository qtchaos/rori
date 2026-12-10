//! Locating `InhabitedTime` in chunk NBT, by parsing or by tag scanning.

use memchr::memmem;

use crate::nbt::reader::{ERR_NOT_COMPOUND, ERR_NOT_FOUND, NbtError, NbtReader, NbtTag, NbtValue};

const INHABITED_TIME_TAG: &[u8] = b"\x04\x00\x0dInhabitedTime";

/// The `InhabitedTime` lookup result for one chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimeResult {
    /// Ticks players have spent in the chunk, absent when the field is missing or negative.
    pub time: Option<i64>,
}

/// Gets the `InhabitedTime` field from chunk NBT data.
///
/// # Arguments
/// * `chunk_data` - Raw NBT data from a Minecraft chunk
///
#[inline]
pub fn get_inhabited_time(chunk_data: &[u8]) -> Result<TimeResult, NbtError> {
    const INHABITED_TIME: &[u8] = b"InhabitedTime";

    // Prefetch the beginning of the chunk data into cache.
    // Use a compile-time cfg check instead of is_x86_feature_detected!, which
    // allocates a thread-local on first access and causes Valgrind false positives.

    #[cfg(all(target_arch = "x86_64", target_feature = "sse"))]
    if chunk_data.len() >= 64 {
        // SAFETY: the `len() >= 64` guard proves the pointer is inside the allocation, and
        // `_mm_prefetch` only issues a cache hint; it cannot fault or observe memory.
        unsafe {
            std::arch::x86_64::_mm_prefetch(
                chunk_data.as_ptr().cast::<i8>(),
                std::arch::x86_64::_MM_HINT_T0,
            );
        }
    }

    let mut reader = NbtReader::new(chunk_data);

    // Read root compound tag
    let tag_type = NbtTag::from_u8(reader.read_u8()?)?;
    if tag_type != NbtTag::Compound {
        return Err(NbtError::InvalidFormat(ERR_NOT_COMPOUND.into()));
    }

    // Skip root tag name
    reader.skip_string()?;

    // Search through the root compound for InhabitedTime.
    // search_compound_for_field returning Ok already guarantees the field was found,
    // so no further byte_pos check is needed (and byte_pos == 0 would be a valid offset).
    let (time, _byte_pos) = reader.search_compound_for_field(INHABITED_TIME, chunk_data)?;
    if let Some(NbtValue::Long(time)) = time {
        Ok(TimeResult { time: Some(time) })
    } else {
        Err(NbtError::InvalidFormat(ERR_NOT_FOUND.into()))
    }
}

/// Searches decompressed chunk NBT for the `InhabitedTime` field by scanning for its tag bytes.
///
/// This is the fast path: it does not parse the surrounding structure, so it can find a tag that
/// a strict parser would reject in a malformed chunk. Returns `None` when the tag is absent or
/// holds a negative value.
#[inline]
#[must_use]
pub fn find_inhabited_time_fast(chunk_data: &[u8]) -> Option<TimeResult> {
    let value_start = memmem::find(chunk_data, INHABITED_TIME_TAG)? + INHABITED_TIME_TAG.len();
    let value = chunk_data.get(value_start..value_start + 8)?;
    let time = i64::from_be_bytes(value.try_into().ok()?);

    if time >= 0 {
        Some(TimeResult { time: Some(time) })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_inhabited_time_survives_truncated_chunk() {
        for length in 0..64 {
            let mut data = vec![10u8, 0, 0];
            data.push(4);
            data.extend_from_slice(&13u16.to_be_bytes());
            data.extend_from_slice(b"InhabitedTime");
            data.truncate(length.min(data.len()));
            // Must report an error rather than panic or read out of bounds.
            assert!(get_inhabited_time(&data).is_err(), "length={length}");
        }
    }
}
