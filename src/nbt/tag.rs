//! NBT tag identifiers and the scalar values a field search can return.

use crate::nbt::error::NbtError;

/// NBT tag identifiers, as stored in the first byte of every tag.
#[allow(missing_docs)] // The variant names are the type names from the NBT specification.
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

/// Maps every tag byte to its tag type, so parsing does a lookup instead of a match.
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
    /// Returns [`NbtError::UnknownTag`] for bytes outside `0..=12`.
    #[inline]
    pub fn from_u8(value: u8) -> Result<Self, NbtError> {
        TAG_LOOKUP[value as usize].ok_or(NbtError::UnknownTag(value))
    }
}

/// Scalar NBT values that the field search can return.
#[allow(missing_docs)] // The variant names are the type names from the NBT specification.
#[derive(Debug, Clone, PartialEq)]
pub enum NbtValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(String),
}
