//! Exit codes and the errors that lead to them.

use ohmic_base::SimError;

/// Everything worked.
pub(crate) const SUCCESS: u8 = 0;
/// An analysis failed, or results could not be written.
pub(crate) const SIMULATION: u8 = 1;
/// The command line or the netlist is wrong.
pub(crate) const INVALID: u8 = 2;
/// A limit of a specification is missed or not shown to hold, or a rating of a device.
pub(crate) const MISSED: u8 = 3;
/// Stopped by the user, as shells report it: 128 plus the number of SIGINT.
pub(crate) const INTERRUPTED: u8 = 130;

/// A reason to stop, with its exit code.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) code: u8,
    /// What to tell the user, unless it was said already.
    pub(crate) message: Option<String>,
}

impl Failure {
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self { code: INVALID, message: Some(message.into()) }
    }

    /// A failure that has already been reported.
    pub(crate) const fn reported(code: u8) -> Self {
        Self { code, message: None }
    }
}

impl From<SimError> for Failure {
    fn from(error: SimError) -> Self {
        let code = match &error {
            // The reader of a pipe, such as `head`, has seen enough.
            SimError::Io(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {
                return Self::reported(SUCCESS);
            }
            SimError::Cancelled => INTERRUPTED,
            SimError::Request(_) | SimError::Periodic { .. } => INVALID,
            _ => SIMULATION,
        };
        Self { code, message: Some(error.to_string()) }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        SimError::Io(error).into()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use super::*;

    #[test]
    fn errors_map_to_the_documented_codes() {
        let code = |error: SimError| Failure::from(error).code;
        assert_eq!(code(SimError::Cancelled), 130);
        assert_eq!(code(SimError::Request(String::new())), 2);
        assert_eq!(code(ohmic_base::PeriodicFailure::NoSource.into()), 2);
        assert_eq!(code(SimError::Singular { unknown: String::new() }), 1);
        assert_eq!(code(Error::from(ErrorKind::StorageFull).into()), 1);
        assert_eq!(Failure::from(Error::from(ErrorKind::BrokenPipe)), Failure::reported(0));
    }
}
