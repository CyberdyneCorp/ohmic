//! Times at which a waveform has a corner.

use ohmic_base::{SimError, SimResult};
use ohmic_device::Circuit;

/// Two times closer than this many units of rounding are the same.
const ROUNDING_UNITS: f64 = 100.0;

/// Finds the corners that a transient analysis has to hit.
#[derive(Clone, Copy)]
pub(crate) struct Breakpoints<'a> {
    circuit: &'a Circuit,
    /// The end of the analysis, which counts as a corner.
    stop: f64,
    /// A corner that no device asks for.
    extra: Option<f64>,
    /// Corners closer together than this are one.
    spacing: f64,
}

impl<'a> Breakpoints<'a> {
    /// Collects corners up to `stop`.
    pub(crate) const fn new(
        circuit: &'a Circuit,
        stop: f64,
        extra: Option<f64>,
        spacing: f64,
    ) -> Self {
        Self { circuit, stop, extra, spacing }
    }

    /// How far after `time` another corner has to be.
    pub(crate) fn spacing_at(&self, time: f64) -> f64 {
        self.spacing.max(ROUNDING_UNITS * f64::EPSILON * time.abs())
    }

    /// The first corner that is distinctly after `time`, or `stop`.
    pub(crate) fn after(&self, time: f64) -> SimResult<f64> {
        let distinct = time + self.spacing_at(time);
        let mut next = self.stop;
        if let Some(extra) = self.extra.filter(|&extra| extra > distinct) {
            next = next.min(extra);
        }
        for batch in &self.circuit.batches {
            let mut from = time;
            while let Some(corner) = batch.next_breakpoint(from) {
                // A device that returns the same time for ever would hang us.
                if corner.is_nan() || corner <= from {
                    return Err(SimError::Request(format!(
                        "a device reported a breakpoint at {corner:e} s when asked for one after \
                         {from:e} s"
                    )));
                }
                if corner > distinct {
                    next = next.min(corner);
                    break;
                }
                from = corner;
            }
        }
        // A corner next to the end would leave a step too short to take.
        Ok(if self.stop - next <= self.spacing_at(next) { self.stop } else { next })
    }
}
