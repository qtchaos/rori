//! Locating `InhabitedTime` in chunk NBT, by parsing or by tag scanning.

use memchr::memmem;

use crate::nbt::error::NbtError;
use crate::nbt::reader::NbtReader;
use crate::nbt::tag::{NbtTag, NbtValue};

/// A `Long` tag named `InhabitedTime`: type byte, name length, and name.
const INHABITED_TIME_TAG: &[u8] = b"\x04\x00\x0dInhabitedTime";

/// The field name alone, for the structural parser.
const INHABITED_TIME_FIELD: &[u8] = b"InhabitedTime";

/// Reads the `InhabitedTime` field from chunk NBT data.
///
/// The value is returned as stored, including a negative one; callers decide what an impossible
/// value means.
///
/// # Errors
/// Returns [`NbtError`] when the payload is truncated, is not a compound, or does not hold a `Long`
/// field named `InhabitedTime`.
#[inline]
pub fn get_inhabited_time(chunk_data: &[u8]) -> Result<i64, NbtError> {
    // Prefetch the beginning of the chunk data into cache. A `cfg` check is used instead of
    // `is_x86_feature_detected!`, which allocates a thread-local on first access and causes
    // Valgrind false positives.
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
    let tag_type = NbtTag::from_u8(reader.read_u8()?)?;
    if tag_type != NbtTag::Compound {
        return Err(NbtError::NotCompound);
    }
    reader.skip_string()?;

    match reader.search_compound_for_field(INHABITED_TIME_FIELD, chunk_data)? {
        (NbtValue::Long(time), _) => Ok(time),
        _ => Err(NbtError::UnsupportedValue),
    }
}

/// Scans decompressed chunk NBT for the `InhabitedTime` tag without parsing its structure.
///
/// The whole tag encoding is matched — type byte, name length, and name — so a match is the field
/// itself rather than a coincidence inside another value's bytes. The value is returned as stored,
/// including a negative one.
#[inline]
#[must_use]
pub fn find_inhabited_time_fast(chunk_data: &[u8]) -> Option<i64> {
    let value_start =
        memmem::find(chunk_data, INHABITED_TIME_TAG)?.checked_add(INHABITED_TIME_TAG.len())?;
    let value_end = value_start.checked_add(size_of::<i64>())?;
    let bytes = chunk_data.get(value_start..value_end)?;
    let value: [u8; size_of::<i64>()] = bytes.try_into().ok()?;
    Some(i64::from_be_bytes(value))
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

    #[test]
    fn fast_scan_finds_the_value_after_the_tag() {
        let mut data = vec![10_u8, 0, 0];
        data.extend_from_slice(INHABITED_TIME_TAG);
        data.extend_from_slice(&1234_i64.to_be_bytes());
        assert_eq!(find_inhabited_time_fast(&data), Some(1234));
    }

    #[test]
    fn fast_scan_rejects_a_truncated_value() {
        let mut data = vec![10_u8, 0, 0];
        data.extend_from_slice(INHABITED_TIME_TAG);
        data.extend_from_slice(&[0, 0, 0]);
        assert_eq!(find_inhabited_time_fast(&data), None);
    }
}
