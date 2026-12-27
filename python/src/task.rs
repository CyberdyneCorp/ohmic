//! Calculations without the global interpreter lock, which signals and callbacks can stop.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use ohmic_base::CancelToken;
use ohmic_results::Progress;
use ohmic_session::BatchObserver;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;

use crate::errors::InternalError;
use crate::watch::{Stopped, watch};

/// How far a run is.
pub(crate) struct Meter {
    points: usize,
    /// The analyses of each point.
    analyses: usize,
    finished: AtomicUsize,
    /// Of a single point: the analyses that ended, and the bits of the share of the present one.
    ended: AtomicUsize,
    share: AtomicU64,
}

impl Meter {
    pub(crate) const fn new(points: usize, analyses: usize) -> Self {
        Self {
            points,
            analyses,
            finished: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
            share: AtomicU64::new(0),
        }
    }

    /// The part that is done, from 0 to 1. It never falls.
    fn fraction(&self) -> f64 {
        let whole = |done: f64, all: usize| (done / all.max(1) as f64).min(1.0);
        if self.points != 1 {
            return whole(self.finished.load(Ordering::Relaxed) as f64, self.points);
        }
        let share = f64::from_bits(self.share.load(Ordering::Relaxed));
        whole(self.ended.load(Ordering::Relaxed) as f64 + share, self.analyses)
    }
}

impl BatchObserver for Meter {
    fn progress(&self, _point: usize, _analysis: &'static str, progress: &Progress) {
        let Progress::Fraction(share) = progress else { return };
        // Only a single point is followed, and one thread reports it.
        if self.points == 1 {
            let last = f64::from_bits(self.share.swap(share.to_bits(), Ordering::Relaxed));
            if *share < last {
                self.ended.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn finished(&self, done: usize, _total: usize) {
        self.finished.fetch_max(done, Ordering::Relaxed);
    }
}

/// Runs `work` while other Python threads go on. Ctrl+C on the main thread
/// cancels it and becomes the exception that its handler raises.
pub(crate) fn run<T: Send>(
    py: Python<'_>,
    cancel: &CancelToken,
    work: impl FnOnce() -> T + Send,
) -> PyResult<T> {
    detached(py, cancel, work, |py| py.check_signals())
}

/// Like [`run`], and calls `callback` with the fraction that is done. An
/// exception from there stops the work as well.
pub(crate) fn run_watched<T: Send>(
    py: Python<'_>,
    cancel: &CancelToken,
    meter: &Meter,
    callback: Option<&Py<PyAny>>,
    work: impl FnOnce() -> T + Send,
) -> PyResult<T> {
    let Some(callback) = callback else { return run(py, cancel, work) };
    let mut told = 0.0;
    let result = detached(py, cancel, work, |py| {
        py.check_signals()?;
        // The two parts of the fraction are not read at once.
        told = meter.fraction().max(told);
        callback.call1(py, (told,)).map(drop)
    })?;
    callback.call1(py, (1.0,))?;
    Ok(result)
}

fn detached<T: Send>(
    py: Python<'_>,
    cancel: &CancelToken,
    work: impl FnOnce() -> T + Send,
    mut look: impl FnMut(Python<'_>) -> PyResult<()> + Send,
) -> PyResult<T> {
    let outcome = py.detach(|| watch(work, cancel, || Python::attach(&mut look)));
    outcome.map_err(|stopped| match stopped {
        Stopped::Asked(exception) => exception,
        Stopped::Panicked(message) => InternalError::new_err(format!(
            "Ohmic failed with an internal error: {message}. Please report it with the netlist"
        )),
        Stopped::NoThread(message) => {
            PyRuntimeError::new_err(format!("cannot start a thread: {message}"))
        }
    })
}
