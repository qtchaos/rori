//! Region files on disk: their layout, how they are scanned, and how they are replaced.

mod header;

pub mod region;

pub mod rewrite;

pub mod scan;

pub use scan::load_region;
