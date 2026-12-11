//! NBT parsing and the `InhabitedTime` lookup built on it.

mod error;

mod reader;

mod tag;

mod time;

pub use error::NbtError;
pub use reader::NbtReader;
pub use tag::{NbtTag, NbtValue};
pub use time::{find_inhabited_time_fast, get_inhabited_time};
