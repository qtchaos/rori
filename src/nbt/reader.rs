//! NBT tag parsing: a cursor that reads big-endian values and skips the rest.
//!
//! Malformed input yields [`NbtError`] instead of a panic: release builds abort on panic, and a
//! bad chunk must not end the run. Every length taken from the stream is checked against the
//! remaining bytes before it is used, and nesting is bounded so that a crafted payload cannot
//! overflow the stack.

use crate::nbt::error::NbtError;
use crate::nbt::tag::{NbtTag, NbtValue};

/// Deepest tag nesting a reader accepts.
///
/// No real chunk comes close; the limit exists so that recursion stops with an error instead of a
/// stack overflow.
const MAX_DEPTH: usize = 512;

/// Cursor over a byte slice that reads big-endian NBT values and skips the rest.
///
/// The reader never panics on malformed input: every length taken from the stream is checked
/// against the remaining bytes before it is used.
pub struct NbtReader<'a> {
    data: &'a [u8],
}

impl<'a> NbtReader<'a> {
    /// Wraps a byte slice that starts at the first tag of a root compound.
    #[must_use]
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    /// Returns how many bytes have been consumed, given the original slice.
    #[inline]
    #[must_use]
    pub const fn position(&self, original_data: &'a [u8]) -> usize {
        original_data.len() - self.data.len()
    }

    /// Reads one unsigned byte.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when no byte remains.
    #[inline(always)]
    pub fn read_u8(&mut self) -> Result<u8, NbtError> {
        let (byte, rest) = self.data.split_first().ok_or(NbtError::UnexpectedEof)?;
        self.data = rest;
        Ok(*byte)
    }

    /// Reads one signed byte.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when no byte remains.
    #[inline]
    pub fn read_i8(&mut self) -> Result<i8, NbtError> {
        self.read_u8().map(u8::cast_signed)
    }

    /// Reads a big-endian `u16`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than two bytes remain.
    #[inline(always)]
    pub const fn read_u16_be(&mut self) -> Result<u16, NbtError> {
        let Some((bytes, rest)) = self.data.split_first_chunk::<2>() else {
            return Err(NbtError::UnexpectedEof);
        };
        self.data = rest;
        Ok(u16::from_be_bytes(*bytes))
    }

    /// Reads a big-endian `i16`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than two bytes remain.
    #[inline]
    pub fn read_i16_be(&mut self) -> Result<i16, NbtError> {
        self.read_u16_be().map(u16::cast_signed)
    }

    /// Reads a big-endian `u32`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than four bytes remain.
    #[inline]
    pub const fn read_u32_be(&mut self) -> Result<u32, NbtError> {
        let Some((bytes, rest)) = self.data.split_first_chunk::<4>() else {
            return Err(NbtError::UnexpectedEof);
        };
        self.data = rest;
        Ok(u32::from_be_bytes(*bytes))
    }

    /// Reads a big-endian `i32`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than four bytes remain.
    #[inline]
    pub fn read_i32_be(&mut self) -> Result<i32, NbtError> {
        self.read_u32_be().map(u32::cast_signed)
    }

    /// Reads a big-endian `u64`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than eight bytes remain.
    #[inline(always)]
    pub const fn read_u64_be(&mut self) -> Result<u64, NbtError> {
        let Some((bytes, rest)) = self.data.split_first_chunk::<8>() else {
            return Err(NbtError::UnexpectedEof);
        };
        self.data = rest;
        Ok(u64::from_be_bytes(*bytes))
    }

    /// Reads a big-endian `i64`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than eight bytes remain.
    #[inline(always)]
    pub fn read_i64_be(&mut self) -> Result<i64, NbtError> {
        self.read_u64_be().map(u64::cast_signed)
    }

    /// Reads a big-endian `f32`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than four bytes remain.
    #[inline]
    pub fn read_f32_be(&mut self) -> Result<f32, NbtError> {
        self.read_u32_be().map(f32::from_bits)
    }

    /// Reads a big-endian `f64`.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than eight bytes remain.
    #[inline]
    pub fn read_f64_be(&mut self) -> Result<f64, NbtError> {
        self.read_u64_be().map(f64::from_bits)
    }

    /// Reads a length-prefixed string, decoding it lossily.
    ///
    /// Minecraft stores names as modified UTF-8, so invalid sequences become replacement
    /// characters instead of an error.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when the length or the bytes are truncated.
    #[inline]
    pub fn read_string(&mut self) -> Result<String, NbtError> {
        let length = self.read_u16_be()? as usize;
        let (string, rest) = self
            .data
            .split_at_checked(length)
            .ok_or(NbtError::UnexpectedEof)?;
        self.data = rest;
        Ok(String::from_utf8_lossy(string).into_owned())
    }

    /// Advances past `count` bytes.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when fewer than `count` bytes remain.
    #[inline(always)]
    pub fn skip_bytes(&mut self, count: usize) -> Result<(), NbtError> {
        self.data = self.data.get(count..).ok_or(NbtError::UnexpectedEof)?;
        Ok(())
    }

    /// Advances past a length-prefixed string.
    ///
    /// # Errors
    /// Returns [`NbtError::UnexpectedEof`] when the length or the bytes are truncated.
    #[inline(always)]
    pub fn skip_string(&mut self) -> Result<(), NbtError> {
        let length = self.read_u16_be()? as usize;
        self.skip_bytes(length)
    }

    /// Skips `count` values of `tag_type`, each nested `depth` containers deep.
    ///
    /// Lists are the only value type whose elements can recurse without a length bound, so the
    /// nesting limit is checked here and in [`Self::skip_compound_at`].
    #[inline]
    fn skip_list_items(
        &mut self,
        tag_type: NbtTag,
        count: usize,
        depth: usize,
    ) -> Result<(), NbtError> {
        if depth >= MAX_DEPTH {
            return Err(NbtError::DepthExceeded);
        }

        match tag_type {
            NbtTag::Compound => {
                for _ in 0..count {
                    self.skip_compound_at(depth)?;
                }
            }
            NbtTag::String => {
                for _ in 0..count {
                    self.skip_string()?;
                }
            }
            NbtTag::List => {
                for _ in 0..count {
                    // Each inner list carries its own element type and length header.
                    let inner_type = NbtTag::from_u8(self.read_u8()?)?;
                    let inner_length: usize = self
                        .read_i32_be()?
                        .try_into()
                        .map_err(|_| NbtError::NegativeLength)?;
                    self.handle_sized_skip(inner_type, inner_length, depth + 1)?;
                }
            }
            _ => {
                for _ in 0..count {
                    self.skip_tag_value_at(tag_type, depth)?;
                }
            }
        }
        Ok(())
    }

    /// Skips a sequence of `length` items of `tag_type`.
    ///
    /// Fixed-size primitives are skipped arithmetically; only lists recurse.
    #[inline]
    fn handle_sized_skip(
        &mut self,
        tag_type: NbtTag,
        length: usize,
        depth: usize,
    ) -> Result<(), NbtError> {
        let bytes = |width: usize| length.checked_mul(width).ok_or(NbtError::SizeOverflow);

        match tag_type {
            NbtTag::Byte => self.skip_bytes(length),
            NbtTag::Short => self.skip_bytes(bytes(size_of::<i16>())?),
            NbtTag::Int | NbtTag::Float => self.skip_bytes(bytes(size_of::<i32>())?),
            NbtTag::Long | NbtTag::Double => self.skip_bytes(bytes(size_of::<i64>())?),
            _ => self.skip_list_items(tag_type, length, depth),
        }
    }

    /// Skips one value of `tag_type`.
    ///
    /// # Errors
    /// Returns [`NbtError`] when the value is truncated, nests too deeply, or has an unknown type.
    #[inline]
    pub fn skip_tag_value(&mut self, tag_type: NbtTag) -> Result<(), NbtError> {
        self.skip_tag_value_at(tag_type, 0)
    }

    /// [`Self::skip_tag_value`] for a value nested `depth` containers deep.
    #[inline]
    fn skip_tag_value_at(&mut self, tag_type: NbtTag, depth: usize) -> Result<(), NbtError> {
        match tag_type {
            NbtTag::Byte => self.skip_bytes(1),
            NbtTag::Short => self.skip_bytes(2),
            NbtTag::Int | NbtTag::Float => self.skip_bytes(4),
            NbtTag::Long | NbtTag::Double => self.skip_bytes(8),
            NbtTag::String => self.skip_string(),
            NbtTag::ByteArray => {
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::NegativeLength)?;
                self.skip_bytes(length)
            }
            NbtTag::IntArray => {
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::NegativeLength)?;
                self.handle_sized_skip(NbtTag::Int, length, depth + 1)
            }
            NbtTag::LongArray => {
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::NegativeLength)?;
                self.handle_sized_skip(NbtTag::Long, length, depth + 1)
            }
            NbtTag::List => {
                let list_type = NbtTag::from_u8(self.read_u8()?)?;
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::NegativeLength)?;
                self.handle_sized_skip(list_type, length, depth + 1)
            }
            NbtTag::Compound => self.skip_compound_at(depth),
            NbtTag::End => Ok(()),
        }
    }

    /// Skips a compound by walking its tags without materializing any values.
    ///
    /// # Errors
    /// Returns [`NbtError`] when the compound is truncated, nests too deeply, or contains an
    /// unknown tag type.
    #[inline]
    pub fn skip_compound(&mut self) -> Result<(), NbtError> {
        self.skip_compound_at(0)
    }

    /// [`Self::skip_compound`] for a compound nested `depth` containers deep.
    #[inline]
    fn skip_compound_at(&mut self, depth: usize) -> Result<(), NbtError> {
        if depth >= MAX_DEPTH {
            return Err(NbtError::DepthExceeded);
        }

        loop {
            // Prefetch ahead for better cache performance.
            #[cfg(target_arch = "x86_64")]
            if self.data.len() >= 128 {
                // SAFETY: the `len() >= 128` guard above proves that `ptr + 64` is within the
                // same allocation, and `_mm_prefetch` is a hint that never faults or reads.
                unsafe {
                    std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(
                        self.data.as_ptr().add(64).cast::<i8>(),
                    );
                }
            }

            let tag_byte = self.read_u8()?;
            // The End tag is rare in the middle of a compound and common at its end.
            if tag_byte == 0 {
                return Ok(());
            }
            let tag_type = NbtTag::from_u8(tag_byte)?;

            self.skip_string()?;
            self.skip_tag_value_at(tag_type, depth + 1)?;
        }
    }

    /// Searches the current compound for a scalar field.
    ///
    /// Returns the value together with the byte offset at which it starts in `original_data`.
    ///
    /// # Errors
    /// Returns [`NbtError::FieldNotFound`] when the compound ends without a match, and
    /// [`NbtError::UnsupportedValue`] when the matching field holds an array, list, or compound.
    #[inline]
    pub fn search_compound_for_field(
        &mut self,
        field_name: &[u8],
        original_data: &'a [u8],
    ) -> Result<(NbtValue, usize), NbtError> {
        let field_name_len = field_name.len();

        loop {
            let tag_type = NbtTag::from_u8(self.read_u8()?)?;
            if tag_type == NbtTag::End {
                return Err(NbtError::FieldNotFound(field_name.to_vec()));
            }

            let name_length = self.read_u16_be()? as usize;

            // Skip the name without comparing when the lengths already differ.
            let is_match = if name_length == field_name_len {
                let (name, rest) = self
                    .data
                    .split_at_checked(name_length)
                    .ok_or(NbtError::UnexpectedEof)?;
                self.data = rest;
                name == field_name
            } else {
                self.skip_bytes(name_length)?;
                false
            };

            if is_match {
                let position = self.position(original_data);
                let value = match tag_type {
                    NbtTag::Long => NbtValue::Long(self.read_i64_be()?),
                    NbtTag::Int => NbtValue::Int(self.read_i32_be()?),
                    NbtTag::Short => NbtValue::Short(self.read_i16_be()?),
                    NbtTag::Byte => NbtValue::Byte(self.read_i8()?),
                    NbtTag::Double => NbtValue::Double(self.read_f64_be()?),
                    NbtTag::Float => NbtValue::Float(self.read_f32_be()?),
                    NbtTag::String => NbtValue::String(self.read_string()?),
                    NbtTag::End
                    | NbtTag::ByteArray
                    | NbtTag::List
                    | NbtTag::Compound
                    | NbtTag::IntArray
                    | NbtTag::LongArray => {
                        return Err(NbtError::UnsupportedValue);
                    }
                };
                return Ok((value, position));
            }

            self.skip_tag_value_at(tag_type, 1)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_string_rejects_length_beyond_buffer() {
        // The length prefix claims five bytes while only two remain.
        let mut reader = NbtReader::new(&[0, 5, b'a', b'b']);
        let error = reader
            .read_string()
            .expect_err("a truncated string must be rejected");
        assert!(
            matches!(error, NbtError::UnexpectedEof),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn read_string_consumes_exactly_its_bytes() {
        let mut reader = NbtReader::new(&[0, 3, b'a', b'b', b'c', 9]);
        assert_eq!(reader.read_string().expect("valid string"), "abc");
        assert_eq!(reader.read_u8().expect("trailing byte"), 9);
    }

    #[test]
    fn search_reports_unsupported_value_instead_of_panicking() {
        let mut data = vec![10u8, 0, 0]; // root compound with an empty name
        data.push(9); // tag type List
        data.extend_from_slice(&13u16.to_be_bytes());
        data.extend_from_slice(b"InhabitedTime");
        data.extend_from_slice(&[0, 0, 0, 0]); // empty list
        data.push(0); // end of compound

        let mut reader = NbtReader::new(&data);
        assert_eq!(reader.read_u8().expect("root tag"), 10);
        reader.skip_string().expect("root name");
        let error = reader
            .search_compound_for_field(b"InhabitedTime", &data)
            .expect_err("a list value must be reported, not panic");
        assert!(
            matches!(error, NbtError::UnsupportedValue),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn deeply_nested_lists_stop_at_the_depth_limit() {
        // A root compound holding one list whose element is again a list, all the way down.
        let mut data = vec![10_u8, 0, 0];
        data.extend_from_slice(&[9, 0, 0]); // List tag, empty name
        data.push(9); // element type: List
        data.extend_from_slice(&1_i32.to_be_bytes()); // one element
        for _ in 0..MAX_DEPTH {
            data.push(9); // element type: List
            data.extend_from_slice(&1_i32.to_be_bytes()); // one element
        }
        data.push(1); // innermost list holds bytes
        data.extend_from_slice(&0_i32.to_be_bytes()); // none of them
        data.push(0); // end of the root compound

        let mut reader = NbtReader::new(&data);
        assert_eq!(reader.read_u8().expect("root tag"), 10);
        reader.skip_string().expect("root name");

        let error = reader
            .skip_compound()
            .expect_err("nesting past the limit must be reported, not overflow the stack");
        assert!(
            matches!(error, NbtError::DepthExceeded),
            "unexpected error: {error}"
        );
    }
}
