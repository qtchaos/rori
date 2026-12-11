//! The error type shared by the pipeline.

use std::error::Error;
use std::{fmt, io};

/// Failure while reading, rewriting, or deleting region files.
#[derive(Debug)]
#[non_exhaustive]
pub enum ProcessError {
    /// An I/O operation failed.
    Io(io::Error),
    /// A region file or chunk record could not be interpreted.
    Corrupt(String),
    /// No `.mca` file was found where one was expected.
    NoFilesFound,
    /// A region file is smaller than the 8 KiB header every region starts with.
    InvalidRegionSize {
        /// Size of the file on disk, in bytes.
        size: usize,
        /// Smallest size a region file can have, in bytes.
        minimum: usize,
    },
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::Corrupt(message) => write!(f, "{message}"),
            Self::NoFilesFound => write!(f, "no .mca files found"),
            Self::InvalidRegionSize { size, minimum } => {
                write!(f, "region file is {size} bytes, needs at least {minimum}")
            }
        }
    }
}

impl Error for ProcessError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Corrupt(_) | Self::NoFilesFound | Self::InvalidRegionSize { .. } => None,
        }
    }
}

impl From<io::Error> for ProcessError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
