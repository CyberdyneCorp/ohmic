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
    /// Corners that no device asks for.
    extra: &'a [f64],
    /// Corners closer together than this are one.
    spacing: f64,
    /// Whether the analysis only pauses at `stop`, which is no corner then.
    pauses: bool,
}

impl<'a> Breakpoints<'a> {
    /// Collects corners up to `stop`.
    pub(crate) const fn new(
        circuit: &'a Circuit,
        stop: f64,
        extra: &'a [f64],
        spacing: f64,
    ) -> Self {
        Self { circuit, stop, extra, spacing, pauses: false }
    }

    /// The same corners for an analysis that pauses at `until`.
    pub(crate) const fn pausing_at(self, until: f64) -> Self {
        Self { stop: until, pauses: until < self.stop, ..self }
    }

    /// Whether `time`, which [`after`](Self::after) gave, is more than a pause.
    pub(crate) fn is_corner(&self, time: f64) -> SimResult<bool> {
        let spacing = self.spacing_at(time);
        Ok(!self.pauses || time < self.stop || self.next(time - spacing)? <= time + spacing)
    }

    /// Where an analysis that pauses at `until` comes to: this time, or the end, which a time next
    /// to it counts as.
    pub(crate) fn end(&self, until: Option<f64>) -> SimResult<f64> {
        match until {
            Some(until) if until.is_nan() => {
                let message = "a transient analysis cannot go on until a time that is not a number";
                Err(SimError::Request(message.to_owned()))
            }
            Some(until) if self.stop - until > self.spacing_at(self.stop) => Ok(until),
            _ => Ok(self.stop),
        }
    }

    /// How far after `time` another corner has to be.
    pub(crate) fn spacing_at(&self, time: f64) -> f64 {
        self.spacing.max(ROUNDING_UNITS * f64::EPSILON * time.abs())
    }

    /// The first corner that is distinctly after `time`, or `stop`.
    pub(crate) fn after(&self, time: f64) -> SimResult<f64> {
        let next = self.next(time + self.spacing_at(time))?.min(self.stop);
        // A corner next to the end would leave a step too short to take.
        Ok(if self.stop - next <= self.spacing_at(next) { self.stop } else { next })
    }

    /// The first corner after `distinct`, or infinity.
    fn next(&self, distinct: f64) -> SimResult<f64> {
        let mut next = f64::INFINITY;
        for extra in self.extra.iter().filter(|&&extra| extra > distinct) {
            next = next.min(*extra);
        }
        for batch in &self.circuit.batches {
            // Asking from `distinct` skips corners that count as this one, however
            // many a very short period puts there.
            let Some(corner) = batch.next_breakpoint(distinct) else { continue };
            // A device that returns the same time for ever would hang us.
            if corner.is_nan() || corner <= distinct {
                return Err(SimError::Request(format!(
                    "a device reported a breakpoint at {corner:e} s when asked for one after \
                     {distinct:e} s"
                )));
            }
            next = next.min(corner);
        }
        Ok(next)
    }
}
