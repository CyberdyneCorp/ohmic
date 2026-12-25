//! Failures of the GPU path. None of them is hidden by running on the CPU instead.

use std::fmt;

use ohmic_base::SimError;

/// The result of a GPU operation.
pub type GpuResult<T> = Result<T, GpuError>;

/// Why a GPU could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GpuError {
    /// The machine has no hardware GPU that Vulkan or Metal can reach.
    NoGpu {
        /// Names of CPU emulations that were found and refused.
        software: Vec<String>,
    },
    /// No adapter has the requested name.
    NoMatch {
        /// The text that was looked for.
        wanted: String,
        /// Names of the adapters that exist.
        available: Vec<String>,
    },
    /// The adapter lacks something the request needs.
    Unsupported {
        /// The adapter's name.
        adapter: String,
        /// What is missing.
        missing: String,
    },
    /// The adapter does not compute double-float numbers as written.
    NotStrict {
        /// The adapter's name.
        adapter: String,
        /// The first difference found.
        detail: String,
    },
    /// One system of this size exceeds a limit of the device or of the options.
    TooLarge {
        /// Unknowns per system.
        size: usize,
        /// The limit that is exceeded.
        limit: String,
    },
    /// The driver or `wgpu` reported a failure.
    Device {
        /// The adapter's name.
        adapter: String,
        /// The message as reported.
        message: String,
    },
    /// The request itself is malformed.
    Request(String),
    /// The caller asked to stop.
    Cancelled,
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoGpu { software } if software.is_empty() => {
                f.write_str("no GPU found through Vulkan or Metal")
            }
            Self::NoGpu { software } => write!(
                f,
                "no GPU found through Vulkan or Metal; only software emulation: {}",
                software.join(", ")
            ),
            Self::NoMatch { wanted, available } => {
                write!(f, "no GPU is called `{wanted}`; found: {}", available.join(", "))
            }
            Self::Unsupported { adapter, missing } => write!(f, "{adapter} lacks {missing}"),
            Self::NotStrict { adapter, detail } => {
                write!(f, "{adapter} does not keep double-float arithmetic exact: {detail}")
            }
            Self::TooLarge { size, limit } => {
                write!(f, "a system of {size} unknowns is too large for the GPU: {limit}")
            }
            Self::Device { adapter, message } => write!(f, "{adapter}: {message}"),
            Self::Request(message) => f.write_str(message),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for GpuError {}

impl From<GpuError> for SimError {
    fn from(error: GpuError) -> Self {
        match error {
            GpuError::Cancelled => Self::Cancelled,
            other => Self::Request(format!("GPU: {other}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_gpu_names_the_refused_emulation() {
        let none = GpuError::NoGpu { software: vec![] };
        assert_eq!(none.to_string(), "no GPU found through Vulkan or Metal");
        let emulated = GpuError::NoGpu { software: vec!["llvmpipe".into()] };
        assert!(emulated.to_string().ends_with("only software emulation: llvmpipe"));
    }

    #[test]
    fn cancellation_survives_conversion() {
        assert!(matches!(SimError::from(GpuError::Cancelled), SimError::Cancelled));
        let error = SimError::from(GpuError::NoGpu { software: vec![] });
        assert!(error.to_string().starts_with("GPU: no GPU"));
    }
}
