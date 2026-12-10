//! The error type shared by the pipeline.

/// Failure while reading, rewriting, or deleting region files.
#[derive(Debug)]
pub enum ProcessError {
    /// I/O error occurred during file operations
    IoError(std::io::Error),
    /// Error specific to region file operations
    RegionError(String),
    /// Error specific to chunk operations
    ChunkError(String),
    /// No .mca files found in directory
    NoFilesFound,
    /// A region file is smaller than the 8 KiB header every region starts with.
    InvalidRegionSize {
        /// Size of the file on disk, in bytes.
        size: usize,
        /// Smallest size a region file can have, in bytes.
        minimum: usize,
    },
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IoError(e) => write!(f, "{e}"),
            Self::RegionError(msg) | Self::ChunkError(msg) => write!(f, "{msg}"),
            Self::NoFilesFound => write!(f, "no .mca files found"),
            Self::InvalidRegionSize { size, minimum } => {
                write!(f, "region file is {size} bytes, needs at least {minimum}")
            }
        }
    }
}

impl std::error::Error for ProcessError {}

impl From<std::io::Error> for ProcessError {
    fn from(error: std::io::Error) -> Self {
        Self::IoError(error)
    }
}
