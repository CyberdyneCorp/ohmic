//! Why a raw file could not be read.

use std::fmt;

/// Why a raw file could not be read.
#[derive(Debug)]
#[non_exhaustive]
pub enum RawError {
    /// The file could not be read at all.
    Io(std::io::Error),
    /// The content is not a raw file, is damaged, or uses a feature that is
    /// not supported.
    Format {
        /// How many bytes were read when the problem was found.
        offset: u64,
        /// What is wrong.
        message: String,
    },
}

impl fmt::Display for RawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read the raw file: {error}"),
            Self::Format { offset, message } => {
                write!(f, "bad raw file near byte {offset}: {message}")
            }
        }
    }
}

impl std::error::Error for RawError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Format { .. } => None,
        }
    }
}

impl From<std::io::Error> for RawError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
