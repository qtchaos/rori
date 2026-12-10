//! Region files on disk: their layout, how they are scanned, and how they are replaced.

pub mod region;

pub mod rewrite;

pub mod scan;

pub use region::{Chunk, CompressionType, Region};
pub use scan::load_region;
