//! The error type returned by NBT parsing.
//!
//! Parsing a chunk never panics: release builds abort on panic, and a single damaged chunk must not
//! end a run. Every failure mode is therefore a variant of this type.

use std::error::Error;
use std::fmt;

/// Failure while parsing NBT data.
#[derive(Debug)]
#[non_exhaustive]
pub enum NbtError {
    /// The payload ended before a value could be read.
    UnexpectedEof,
    /// An array or list length taken from the stream was negative.
    NegativeLength,
    /// A byte count taken from the stream overflowed `usize`.
    SizeOverflow,
    /// The root tag was not a compound.
    NotCompound,
    /// The byte does not name an NBT tag type.
    UnknownTag(u8),
    /// A field that should hold a scalar holds a compound, list, or array.
    UnsupportedValue,
    /// The requested field is absent from the compound.
    FieldNotFound(Vec<u8>),
    /// Tag nesting exceeded the limit the reader accepts.
    DepthExceeded,
}

impl fmt::Display for NbtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of NBT data"),
            Self::NegativeLength => write!(f, "negative array or list length"),
            Self::SizeOverflow => write!(f, "size overflow while skipping NBT data"),
            Self::NotCompound => write!(f, "root tag is not a compound"),
            Self::UnknownTag(byte) => write!(f, "unknown NBT tag type {byte}"),
            Self::UnsupportedValue => write!(f, "field value has an unsupported tag type"),
            Self::FieldNotFound(field) => {
                write!(f, "field not found: {}", String::from_utf8_lossy(field))
            }
            Self::DepthExceeded => write!(f, "NBT nesting is too deep"),
        }
    }
}

impl Error for NbtError {}
