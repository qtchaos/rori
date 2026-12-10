//! NBT tag parsing: a cursor that reads big-endian values and skips the rest.
//!
//! Malformed input yields [`NbtError`] rather than a panic, because release builds abort on
//! panic and a bad chunk must not end the run.

use std::io::ErrorKind;

/// Negative array length in the NBT stream.
pub const ERR_NEGATIVE_ARRAY: &str = "Negative array length";

/// Negative list length in the NBT stream.
pub const ERR_NEGATIVE_LIST: &str = "Negative list length";

/// A length calculation overflowed `usize`.
pub const ERR_SIZE_OVERFLOW: &str = "Size overflow";

/// The root tag is not a compound.
pub const ERR_NOT_COMPOUND: &str = "Root tag is not a compound";

/// The tag byte is not a valid NBT tag type.
pub const ERR_UNKNOWN_TAG: &str = "Unknown NBT tag type";

/// The searched field does not exist in the compound.
pub const ERR_NOT_FOUND: &str = "Field not found";

/// The field exists but holds an array, list, or compound instead of a scalar.
pub const ERR_UNSUPPORTED_VALUE: &str = "Field value has an unsupported tag type";

const ERR_UNEXPECTED_EOF: &str = "unexpected EOF while parsing NBT";

#[derive(Debug)]
pub enum NbtError {
    /// The payload ended before a value could be read.
    IoError(std::io::Error),
    /// The stream is structurally invalid.
    InvalidFormat(String),
    /// The requested field is absent from the compound.
    FieldNotFound(Vec<u8>),
}

impl From<std::io::Error> for NbtError {
    #[inline]
    fn from(error: std::io::Error) -> Self {
        Self::IoError(error)
    }
}

impl std::fmt::Display for NbtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IoError(e) => write!(f, "IO error: {e}"),
            Self::InvalidFormat(msg) => write!(f, "Invalid NBT format: {msg}"),
            Self::FieldNotFound(field) => {
                write!(f, "Field not found: {}", String::from_utf8_lossy(field))
            }
        }
    }
}

impl std::error::Error for NbtError {}

/// Helper to generate cold EOF error
#[inline(always)]
#[cold]
fn eof_error() -> NbtError {
    NbtError::IoError(std::io::Error::new(
        ErrorKind::UnexpectedEof,
        ERR_UNEXPECTED_EOF,
    ))
}

/// NBT tag identifiers, as stored in the first byte of every tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NbtTag {
    End = 0,
    Byte = 1,
    Short = 2,
    Int = 3,
    Long = 4,
    Float = 5,
    Double = 6,
    ByteArray = 7,
    String = 8,
    List = 9,
    Compound = 10,
    IntArray = 11,
    LongArray = 12,
}

/// Scalar NBT values that the field search can return.
#[derive(Debug, Clone, PartialEq)]
#[repr(u8)]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
}

const TAG_LOOKUP: [Option<NbtTag>; 256] = {
    let mut table = [None; 256];
    table[0] = Some(NbtTag::End);
    table[1] = Some(NbtTag::Byte);
    table[2] = Some(NbtTag::Short);
    table[3] = Some(NbtTag::Int);
    table[4] = Some(NbtTag::Long);
    table[5] = Some(NbtTag::Float);
    table[6] = Some(NbtTag::Double);
    table[7] = Some(NbtTag::ByteArray);
    table[8] = Some(NbtTag::String);
    table[9] = Some(NbtTag::List);
    table[10] = Some(NbtTag::Compound);
    table[11] = Some(NbtTag::IntArray);
    table[12] = Some(NbtTag::LongArray);
    table
};

impl NbtTag {
    /// Maps a raw tag byte to its tag type.
    ///
    /// # Errors
    /// Returns [`NbtError::InvalidFormat`] for bytes outside `0..=12`.
    #[inline]
    pub fn from_u8(value: u8) -> Result<Self, NbtError> {
        TAG_LOOKUP[value as usize].ok_or_else(|| NbtError::InvalidFormat(ERR_UNKNOWN_TAG.into()))
    }
}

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

    #[inline(always)]
    pub fn read_u8(&mut self) -> Result<u8, NbtError> {
        let (byte, rest) = self.data.split_first().ok_or_else(eof_error)?;
        self.data = rest;
        Ok(*byte)
    }

    #[inline]
    pub fn read_i8(&mut self) -> Result<i8, NbtError> {
        self.read_u8().map(u8::cast_signed)
    }

    #[inline(always)]
    pub fn read_u16_be(&mut self) -> Result<u16, NbtError> {
        let Some((bytes, rest)) = self.data.split_first_chunk::<2>() else {
            return Err(eof_error());
        };
        self.data = rest;
        Ok(u16::from_be_bytes(*bytes))
    }

    #[inline]
    pub fn read_i16_be(&mut self) -> Result<i16, NbtError> {
        self.read_u16_be().map(u16::cast_signed)
    }

    #[inline]
    pub fn read_u32_be(&mut self) -> Result<u32, NbtError> {
        let Some((bytes, rest)) = self.data.split_first_chunk::<4>() else {
            return Err(eof_error());
        };
        self.data = rest;
        Ok(u32::from_be_bytes(*bytes))
    }

    #[inline]
    pub fn read_i32_be(&mut self) -> Result<i32, NbtError> {
        self.read_u32_be().map(u32::cast_signed)
    }

    #[inline]
    pub fn read_u64_be(&mut self) -> Result<u64, NbtError> {
        let Some((bytes, rest)) = self.data.split_first_chunk::<8>() else {
            return Err(eof_error());
        };
        self.data = rest;
        Ok(u64::from_be_bytes(*bytes))
    }

    #[inline]
    pub fn read_i64_be(&mut self) -> Result<i64, NbtError> {
        self.read_u64_be().map(u64::cast_signed)
    }

    #[inline]
    pub fn read_f32_be(&mut self) -> Result<f32, NbtError> {
        self.read_u32_be().map(f32::from_bits)
    }

    #[inline]
    pub fn read_f64_be(&mut self) -> Result<f64, NbtError> {
        self.read_u64_be().map(f64::from_bits)
    }

    /// Reads a length-prefixed string, decoding it lossily.
    ///
    /// Minecraft stores names as modified UTF-8, so invalid sequences become replacement
    /// characters instead of an error.
    #[inline]
    pub fn read_string(&mut self) -> Result<String, NbtError> {
        let length = self.read_u16_be()? as usize;
        let (string, rest) = self.data.split_at_checked(length).ok_or_else(eof_error)?;
        self.data = rest;
        Ok(String::from_utf8_lossy(string).into_owned())
    }

    #[inline(always)]
    pub fn skip_bytes(&mut self, count: usize) -> Result<(), NbtError> {
        self.data = self.data.get(count..).ok_or_else(eof_error)?;
        Ok(())
    }

    #[inline(always)]
    pub fn skip_string(&mut self) -> Result<(), NbtError> {
        let length = self.read_u16_be()? as usize;
        self.skip_bytes(length)
    }

    fn skip_list_items(&mut self, list_type: NbtTag, count: usize) -> Result<(), NbtError> {
        match list_type {
            NbtTag::Compound => {
                for _ in 0..count {
                    self.skip_compound()?;
                }
            }
            NbtTag::String => {
                for _ in 0..count {
                    self.skip_string()?;
                }
            }
            NbtTag::List => {
                for _ in 0..count {
                    // Recursively skip lists
                    // We must read the header for each inner list
                    let inner_type = NbtTag::from_u8(self.read_u8()?)?;
                    let inner_len: usize = self
                        .read_i32_be()?
                        .try_into()
                        .map_err(|_| NbtError::InvalidFormat(ERR_NEGATIVE_LIST.into()))?;
                    // Recursively call the optimized list skipper
                    self.handle_sized_skip(inner_type, inner_len)?;
                }
            }
            // For fixed-size primitives, the caller (handle_sized_skip) usually
            // handles them via multiplication, but if we fall through here (e.g. List<ByteArray>),
            // we use the generic skipper.
            _ => {
                for _ in 0..count {
                    self.skip_tag_value(list_type)?;
                }
            }
        }
        Ok(())
    }

    /// Unified logic for skipping a sequence of N items of Type T.
    /// Used by both `skip_tag_value` (for Arrays/Lists) and `skip_list_items` (recursion).
    #[inline]
    fn handle_sized_skip(&mut self, tag_type: NbtTag, length: usize) -> Result<(), NbtError> {
        match tag_type {
            // Primitives: O(1) skip using math
            NbtTag::Byte => self.skip_bytes(length),
            NbtTag::Short => self.skip_bytes(
                length
                    .checked_mul(2)
                    .ok_or_else(|| NbtError::InvalidFormat(ERR_SIZE_OVERFLOW.into()))?,
            ),
            NbtTag::Int | NbtTag::Float => self.skip_bytes(
                length
                    .checked_mul(4)
                    .ok_or_else(|| NbtError::InvalidFormat(ERR_SIZE_OVERFLOW.into()))?,
            ),
            NbtTag::Long | NbtTag::Double => self.skip_bytes(
                length
                    .checked_mul(8)
                    .ok_or_else(|| NbtError::InvalidFormat(ERR_SIZE_OVERFLOW.into()))?,
            ),

            // Complex types: O(N) loop
            _ => self.skip_list_items(tag_type, length),
        }
    }

    #[inline]
    pub fn skip_tag_value(&mut self, tag_type: NbtTag) -> Result<(), NbtError> {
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
                    .map_err(|_| NbtError::InvalidFormat(ERR_NEGATIVE_ARRAY.into()))?;
                self.skip_bytes(length)
            }
            NbtTag::IntArray => {
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::InvalidFormat(ERR_NEGATIVE_ARRAY.into()))?;
                self.handle_sized_skip(NbtTag::Int, length)
            }
            NbtTag::LongArray => {
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::InvalidFormat(ERR_NEGATIVE_ARRAY.into()))?;
                self.handle_sized_skip(NbtTag::Long, length)
            }
            NbtTag::List => {
                let list_type = NbtTag::from_u8(self.read_u8()?)?;
                let length: usize = self
                    .read_i32_be()?
                    .try_into()
                    .map_err(|_| NbtError::InvalidFormat(ERR_NEGATIVE_LIST.into()))?;
                self.handle_sized_skip(list_type, length)
            }
            NbtTag::Compound => self.skip_compound(),
            NbtTag::End => Ok(()),
        }
    }

    /// Skips a compound by walking its tags without materializing any values.
    ///
    /// # Errors
    /// Returns [`NbtError`] when the compound is truncated or contains an unknown tag type.
    #[inline]
    pub fn skip_compound(&mut self) -> Result<(), NbtError> {
        loop {
            // Prefetch ahead for better cache performance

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
            // End tag is rare in the middle of compound, common at the end
            if tag_byte == 0 {
                break;
            }
            let tag_type = NbtTag::from_u8(tag_byte)?;

            self.skip_string()?;
            self.skip_tag_value(tag_type)?;
        }
        Ok(())
    }

    /// Searches the current compound for a scalar field.
    ///
    /// Returns the value together with the byte offset of that value in `original_data`.
    ///
    /// # Errors
    /// Returns [`NbtError::FieldNotFound`] when the compound ends without a match, and
    /// [`NbtError::InvalidFormat`] when the matching field holds an array, list, or compound.
    #[inline]
    pub fn search_compound_for_field(
        &mut self,
        field_name: &[u8],
        original_data: &'a [u8],
    ) -> Result<(Option<NbtValue>, usize), NbtError> {
        let field_name_len = field_name.len();

        loop {
            let tag_type = NbtTag::from_u8(self.read_u8()?)?;
            if tag_type == NbtTag::End {
                return Err(NbtError::FieldNotFound(field_name.to_vec()));
            }

            let name_length = self.read_u16_be()? as usize;

            // If lengths don't match, don't bother comparing bytes
            let is_match = if name_length == field_name_len {
                let (name, rest) = self
                    .data
                    .split_at_checked(name_length)
                    .ok_or_else(eof_error)?;
                self.data = rest;
                name == field_name
            } else {
                self.skip_bytes(name_length)?;
                false
            };

            if is_match {
                let position = self.position(original_data); // Position *at start of value*
                let val = match tag_type {
                    NbtTag::Long => NbtValue::Long(self.read_i64_be()?),
                    NbtTag::Int => NbtValue::Int(self.read_i32_be()?),
                    NbtTag::Short => NbtValue::Short(self.read_i16_be()?),
                    NbtTag::Byte => NbtValue::Byte(self.read_i8()?),
                    NbtTag::Double => NbtValue::Double(self.read_f64_be()?),
                    NbtTag::Float => NbtValue::Float(self.read_f32_be()?),
                    NbtTag::String => NbtValue::String(self.read_string()?),
                    // Malformed input
                    NbtTag::End
                    | NbtTag::ByteArray
                    | NbtTag::List
                    | NbtTag::Compound
                    | NbtTag::IntArray
                    | NbtTag::LongArray => {
                        return Err(NbtError::InvalidFormat(ERR_UNSUPPORTED_VALUE.into()));
                    }
                };
                return Ok((Some(val), position));
            }
            self.skip_tag_value(tag_type)?;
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
            matches!(error, NbtError::IoError(_)),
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
            matches!(error, NbtError::InvalidFormat(_)),
            "unexpected error: {error}"
        );
    }
}
