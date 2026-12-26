//! What comes before shooting: the first guess of the state and the period.

use ohmic_base::SimResult;
use ohmic_device::{Circuit, PeriodicRequest, Probe};
use ohmic_engine::toolkit::{Point, TimeRange, operating_point, transient};
use ohmic_results::{ResultSink, Run, TableInfo};

use crate::circuit::{PeriodicCircuit, Start};
use crate::progress::Stage;

/// Share of the progress that settling takes.
pub(super) const SHARE: f64 = 0.5;
/// Periods at the end of settling in which the oscillation is watched.
const WATCHED: f64 = 20.0;
/// Of these, the last ones that tell how large it is.
const MEASURED: f64 = 3.0;
/// Suggested time steps per period.
const STEPS: f64 = 32.0;
/// A wave has passed its middle when it is this share of its swing beyond.
const HYSTERESIS: f64 = 0.1;
/// Most crossings of the middle in one period.
const MOST_CROSSINGS: usize = 8;

/// The circuit after settling.
pub(super) struct Settled {
    pub(super) point: Point,
    /// The time that the period begins at.
    pub(super) begin: f64,
    /// Whether the circuit oscillates by itself.
    pub(super) autonomous: bool,
    /// The period, which is a guess for an oscillator.
    pub(super) period: f64,
    /// How far the observed quantity of an oscillator moves.
    pub(super) swing: f64,
}

/// Runs the settling transient, or finds an operating point if there is no
/// time to settle, and looks at the sources from then on.
pub(super) fn settle(
    circuit: &Circuit,
    request: &PeriodicRequest,
    run: &mut Run<'_>,
) -> SimResult<Settled> {
    let period = request.frequency.recip();
    let least = if request.uic { 1.0 } else { 0.0 };
    let periods = (request.settle * request.frequency - 1e-9).ceil().max(least);
    let mut watch = Watch::new(request.observed);
    let mut observer = Stage::new(&mut *run.observer, 0.0, SHARE);
    let mut run = Run { sink: &mut watch, observer: &mut observer, cancel: run.cancel };
    let (point, start) = if periods > 0.0 {
        let stop = periods * period;
        let range = TimeRange {
            step: period / STEPS,
            stop,
            start: (stop - WATCHED * period).max(0.0),
            max_step: None,
            uic: request.uic,
        };
        (transient(circuit, &range, &mut run)?, Start::At(stop))
    } else {
        (operating_point(circuit, true, &mut run)?, Start::WhenPeriodic)
    };
    let sorted = PeriodicCircuit::new(circuit.clone(), &point, &[period], start)?;
    if let Some(warning) = sorted.warning() {
        run.observer.warning(&warning);
    }
    let mut settled = Settled {
        point,
        begin: sorted.start(),
        autonomous: sorted.is_autonomous(),
        period,
        swing: 0.0,
    };
    if settled.autonomous {
        let from = settled.begin - MEASURED * period;
        (settled.swing, settled.period) = watch.measure(from, period);
    }
    Ok(settled)
}

/// The value of a probe.
pub(super) fn probed(probe: Probe, x: &[f64]) -> f64 {
    match probe {
        Probe::Voltage([plus, minus]) => x[plus.index()] - x[minus.index()],
        Probe::Current(branch) => x[branch.index()],
    }
}

/// Keeps the observed quantity of a transient analysis.
pub(super) struct Watch {
    observed: Probe,
    wave: Vec<(f64, f64)>,
}

impl ResultSink for Watch {
    fn begin(&mut self, _info: &TableInfo) -> SimResult<()> {
        self.wave.clear();
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        // Time stands where the solution has ground.
        let value = |index: usize| if index == 0 { 0.0 } else { row[index] };
        let value = match self.observed {
            Probe::Voltage([plus, minus]) => value(plus.index()) - value(minus.index()),
            Probe::Current(branch) => value(branch.index()),
        };
        self.wave.push((row[0], value));
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        Ok(())
    }
}

impl Watch {
    pub(super) const fn new(observed: Probe) -> Self {
        Self { observed, wave: Vec::new() }
    }

    /// Adds a point of the solution.
    pub(super) fn add(&mut self, time: f64, x: &[f64]) {
        self.wave.push((time, probed(self.observed, x)));
    }

    /// The swing after `from`, and the period that is nearest to `guess`.
    pub(super) fn measure(&self, from: f64, guess: f64) -> (f64, f64) {
        let tail = || self.wave.iter().filter(|(time, _)| *time >= from).map(|(_, value)| *value);
        let least = tail().fold(f64::INFINITY, f64::min);
        let most = tail().fold(f64::NEG_INFINITY, f64::max);
        let swing = (most - least).max(0.0);
        let rises = self.rises(0.5 * (least + most), HYSTERESIS * swing);
        let Some((last, earlier)) = rises.split_last() else { return (swing, guess) };
        // A wave with several humps passes its middle more than once in a period.
        let periods = earlier.iter().rev().take(MOST_CROSSINGS).map(|time| last - time);
        let distance = |period: &f64| (period / guess).ln().abs();
        let nearest = periods.min_by(|a, b| distance(a).total_cmp(&distance(b)));
        (swing, nearest.unwrap_or(guess))
    }

    /// Times at which the wave rises through `middle`, coming from below
    /// `middle - margin`.
    fn rises(&self, middle: f64, margin: f64) -> Vec<f64> {
        let mut armed = false;
        let mut times = Vec::new();
        for pair in self.wave.windows(2) {
            let [(before, low), (after, high)] = [pair[0], pair[1]];
            armed |= low < middle - margin;
            if armed && low < middle && high >= middle {
                times.push(before + (middle - low) / (high - low) * (after - before));
                armed = false;
            }
        }
        times
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use ohmic_base::Unknown;

    use super::*;

    fn watch(wave: impl Fn(f64) -> f64) -> Watch {
        let mut watch = Watch::new(Probe::Voltage([Unknown(1), Unknown::GROUND]));
        for k in 0..2000 {
            let time = f64::from(k) * 0.01;
            watch.row(&[time, wave(time)]).unwrap();
        }
        watch
    }

    #[test]
    fn the_period_is_that_near_the_guess() {
        let sine = watch(|t| (TAU * t).sin());
        for guess in [0.6, 1.0, 1.3] {
            let (swing, period) = sine.measure(17.0, guess);
            assert!((swing - 2.0).abs() < 1e-2 && (period - 1.0).abs() < 1e-3, "{swing} {period}");
        }
        // Two unequal humps in every period.
        let humps = watch(|t| (TAU * t).sin() + 0.3 * (TAU * 0.5 * t).sin());
        assert!((humps.measure(14.0, 1.8).1 - 2.0).abs() < 1e-3);
    }

    #[test]
    fn a_constant_does_not_move() {
        assert_eq!(watch(|_| 3.0).measure(17.0, 0.7), (0.0, 0.7));
        assert_eq!(Watch::new(Probe::Current(Unknown(1))).measure(0.0, 0.7), (0.0, 0.7));
    }
}
