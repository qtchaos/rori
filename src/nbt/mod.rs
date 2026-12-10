//! NBT parsing and the `InhabitedTime` lookup built on it.

mod reader;

mod time;

pub use reader::{
    ERR_NEGATIVE_ARRAY, ERR_NEGATIVE_LIST, ERR_NOT_COMPOUND, ERR_NOT_FOUND, ERR_SIZE_OVERFLOW,
    ERR_UNKNOWN_TAG, ERR_UNSUPPORTED_VALUE, NbtError, NbtReader, NbtTag, NbtValue,
};
pub use time::{TimeResult, find_inhabited_time_fast, get_inhabited_time};
