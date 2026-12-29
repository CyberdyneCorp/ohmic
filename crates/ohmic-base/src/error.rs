//! Failures while a simulation runs, and cancellation.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::periodic::PeriodicFailure;

/// The result of a simulation step.
pub type SimResult<T> = Result<T, SimError>;

/// Why a simulation stopped. Unknowns are given by name, ready to print.
#[derive(Debug)]
#[non_exhaustive]
pub enum SimError {
    /// The matrix has no unique solution.
    Singular {
        /// The node or branch whose equation is dependent.
        unknown: String,
    },
    /// A device or the solver produced infinity or NaN.
    NonFinite {
        /// The node or branch affected.
        unknown: String,
    },
    /// Newton iteration and every fallback failed.
    NoConvergence {
        /// Iterations spent in the last attempt.
        iterations: u32,
        /// The node or branch furthest from converging.
        worst: String,
    },
    /// The time step shrank below the smallest allowed value.
    TimestepTooSmall {
        /// Simulation time in seconds.
        time: f64,
        /// The node or branch that forced the reduction.
        worst: String,
    },
    /// A device rejected its parameters.
    Device {
        /// The element name as written, with its subcircuit path.
        instance: String,
        /// What is wrong.
        message: String,
    },
    /// The request makes no sense for this circuit.
    Request(String),
    /// There is no periodic steady state, or nothing that builds on one.
    Periodic {
        /// Why, to tell the cases apart.
        failure: PeriodicFailure,
        /// The message for the author of a netlist, which may name statements and their
        /// settings. It is there only if a netlist asked for the analysis and the text
        /// of `failure` does not say it as well.
        advice: Option<String>,
    },
    /// The caller asked to stop.
    Cancelled,
    /// Results could not be written.
    Io(std::io::Error),
}

/// What helps when nothing says how a direct current divides.
const HELP_WITH_LINES: &str = ". If this transmission line is in a ring with inductors, voltage \
                               sources or other lines, put 1 mohm into the ring";

/// Whether an unknown has the name of a current of a transmission line: `t1#i2` or, with
/// several conductors, `p1#i2_3`.
fn is_current_of_line(unknown: &str) -> bool {
    unknown.rsplit_once('#').is_some_and(|(_, label)| {
        ["i1", "i2"].contains(&label.split_once('_').map_or(label, |(end, _)| end))
    })
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Singular { unknown } => {
                write!(f, "the circuit has no unique solution at `{unknown}`")?;
                if is_current_of_line(unknown) { f.write_str(HELP_WITH_LINES) } else { Ok(()) }
            }
            Self::NonFinite { unknown } => write!(f, "the value at `{unknown}` is not finite"),
            Self::NoConvergence { iterations, worst } => {
                write!(f, "no convergence after {iterations} iterations; worst at `{worst}`")
            }
            Self::TimestepTooSmall { time, worst } => {
                write!(f, "time step too small at t = {time:e} s; worst at `{worst}`")
            }
            Self::Device { instance, message } => write!(f, "{instance}: {message}"),
            Self::Request(message) | Self::Periodic { advice: Some(message), .. } => {
                f.write_str(message)
            }
            Self::Periodic { failure, advice: None } => failure.fmt(f),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Io(error) => write!(f, "cannot write results: {error}"),
        }
    }
}

impl std::error::Error for SimError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PeriodicFailure> for SimError {
    fn from(failure: PeriodicFailure) -> Self {
        Self::Periodic { failure, advice: None }
    }
}

impl From<std::io::Error> for SimError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Asks a running simulation to stop. Clones share one flag, so that one of them
/// can be given to another thread:
///
/// ```
/// use ohmic_base::{CancelToken, SimError};
///
/// let token = CancelToken::default();
/// let button = token.clone();
/// std::thread::spawn(move || button.cancel()).join().unwrap();
/// assert!(matches!(token.check(), Err(SimError::Cancelled)));
/// ```
///
/// It cannot be reset: take a new one for the next simulation. A simulation looks
/// at it between steps of its work, so it ends soon but not at once.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Asks every holder of this token to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Fails with [`SimError::Cancelled`] once [`cancel`](Self::cancel) was called.
    pub fn check(&self) -> SimResult<()> {
        if self.0.load(Ordering::Relaxed) { Err(SimError::Cancelled) } else { Ok(()) }
    }
}
