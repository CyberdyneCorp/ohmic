//! An oscillator that never starts.
//!
//! The operating point of a ring of equal inverters, or of a latch, can be one that the
//! smallest disturbance would end. Solved without an error there is none, and the
//! circuit rests for as long as an analysis takes. The result is correct, but hardly
//! what was asked for.

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::{Circuit, UnknownKind};

use crate::blocks::{self, Entry};
use crate::evaluate::{Conditions, Evaluation, Solution};

/// Most unknowns of a circuit that is examined. The work grows with the third power.
const MOST_UNKNOWNS: usize = 500;
/// How often a disturbance has to grow by `e` during the analysis: enough to make a
/// signal from the last digit of a voltage.
const GROWTHS: f64 = 40.0;
/// A rate below this share of the largest one may be a rounding error.
const ROUNDING: f64 = 1e-12;

/// Watches whether anything moves.
#[derive(Clone, Debug)]
pub(crate) struct Rest {
    start: Vec<f64>,
    is_still: bool,
}

impl Rest {
    /// The analysis starts at `solution`.
    pub(crate) fn new(solution: &Solution) -> Self {
        Self { start: solution.x.clone(), is_still: true }
    }

    /// Compares the next point with the start.
    pub(crate) fn watch(&mut self, circuit: &Circuit, solution: &Solution) {
        if !self.is_still {
            return;
        }
        let options = &circuit.options;
        let values = solution.x.iter().zip(&self.start);
        self.is_still = values.zip(&circuit.topology.unknowns).all(|((now, start), info)| {
            let least =
                if info.kind == UnknownKind::Current { options.abstol } else { options.vntol };
            (now - start).abs() <= least + options.reltol * start.abs()
        });
    }

    /// Whether nothing has moved for `duration`, although a disturbance would have grown.
    /// Circuits with lines and delays are not examined, and neither are large ones.
    pub(crate) fn is_unstable(
        &self,
        circuit: &Circuit,
        solution: &Solution,
        duration: f64,
        cancel: &CancelToken,
    ) -> SimResult<bool> {
        let topology = &circuit.topology;
        if !self.is_still || topology.unknowns.len() > MOST_UNKNOWNS {
            return Ok(false);
        }
        let conditions = Conditions { small_signal: true, ..Conditions::new(circuit, true) };
        let cx = conditions.at(solution, false);
        if circuit.batches.iter().any(|batch| batch.dispersive(&cx).is_some()) {
            return Ok(false);
        }
        let mut evaluation = Evaluation::new(topology);
        evaluation.run(&circuit.batches, &cx);
        let entries = topology.entries.iter().enumerate();
        let entries: Vec<Entry> = entries
            .filter(|(_, (row, column))| !row.is_ground() && !column.is_ground())
            .map(|(slot, (row, column))| {
                (row.index() - 1, column.index() - 1, evaluation.g[slot], evaluation.c[slot])
            })
            .collect();
        let Ok(rates) = blocks::roots(topology.unknowns.len() - 1, &entries, cancel)? else {
            return Ok(false);
        };
        let least = GROWTHS / duration;
        let largest = rates.iter().map(|rate| rate.norm()).fold(0.0, f64::max);
        Ok(rates.iter().any(|rate| rate.re > least && rate.re > ROUNDING * largest))
    }
}
