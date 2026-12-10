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
    /// Invalid region size
    InvalidRegionSize,
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IoError(e) => write!(f, "IO error: {e}"),
            Self::RegionError(msg) => write!(f, "Region error: {msg}"),
            Self::ChunkError(msg) => write!(f, "Chunk error: {msg}"),
            Self::NoFilesFound => write!(f, "No .mca files found"),
            Self::InvalidRegionSize => write!(f, "Invalid region size"),
        }
    }
}

impl std::error::Error for ProcessError {}

impl From<std::io::Error> for ProcessError {
    fn from(error: std::io::Error) -> Self {
        Self::IoError(error)
    }
}
