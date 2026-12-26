//! Small-signal analysis at an operating point.

use num_complex::Complex64;
use ohmic_base::{CancelToken, MatrixSlot, SimResult};
use ohmic_device::{Circuit, FrequencySweep};
use ohmic_linalg::SparseLu;
use ohmic_results::{Observer, Quantity, Run};

use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::frequency;
use crate::newton::{Newton, solver_error};
use crate::op::Search;
use crate::output::{self, RowWriter};
use crate::solver;

/// A circuit linearised about its operating point.
pub(crate) struct Linearised<'a> {
    /// The circuit.
    pub(crate) circuit: &'a Circuit,
    /// The operating point.
    pub(crate) solution: Solution,
    /// The conditions of the operating point.
    pub(crate) conditions: Conditions,
    /// Holds the derivatives at the operating point.
    newton: Newton,
    solver: Box<dyn SparseLu<Complex64>>,
    /// `G + j C`.
    pairs: Vec<Complex64>,
    /// What delays and lines add at the present frequency.
    dispersion: Vec<(MatrixSlot, Complex64)>,
    /// `G + j omega C`.
    values: Vec<Complex64>,
}

impl<'a> Linearised<'a> {
    /// Finds the operating point and the derivatives there for AC analysis.
    pub(crate) fn new(
        circuit: &'a Circuit,
        observer: &mut dyn Observer,
        cancel: &CancelToken,
    ) -> SimResult<Self> {
        Self::find(circuit, true, observer, cancel)
    }

    /// The same with the derivatives of the DC equations, which differ where a
    /// device has separate values for AC.
    pub(crate) fn at_dc(
        circuit: &'a Circuit,
        observer: &mut dyn Observer,
        cancel: &CancelToken,
    ) -> SimResult<Self> {
        Self::find(circuit, false, observer, cancel)
    }

    fn find(
        circuit: &'a Circuit,
        small_signal: bool,
        observer: &mut dyn Observer,
        cancel: &CancelToken,
    ) -> SimResult<Self> {
        let mut newton = Newton::new(circuit)?;
        let search = Search::new(circuit, false, cancel);
        let mut solution = search.solve(&mut newton, observer)?;
        newton.evaluation.settle(circuit, &search.conditions, &mut solution)?;
        let conditions = Conditions { small_signal, ..search.conditions };
        newton.evaluation.run(&circuit.batches, &conditions.at(&solution, false));
        Ok(Self {
            dispersion: Vec::new(),
            circuit,
            solution,
            conditions,
            solver: solver::prepare(newton.map().pattern())?,
            pairs: newton.map().assemble_pairs(&newton.evaluation.g, &newton.evaluation.c),
            values: Vec::with_capacity(newton.map().len()),
            newton,
        })
    }

    /// A device because of which the equations are no polynomials of the
    /// frequency.
    pub(crate) fn dispersive(&self) -> Option<&str> {
        let cx = self.conditions.at(&self.solution, false);
        self.circuit.batches.iter().find_map(|batch| batch.dispersive(&cx))
    }

    /// The equations and their derivatives at the operating point.
    pub(crate) const fn evaluation(&self) -> &Evaluation {
        &self.newton.evaluation
    }

    /// Factors `G + j omega C`, with what delays and lines add to it, and
    /// returns the solver for it.
    pub(crate) fn factor(&mut self, frequency: f64) -> SimResult<&mut dyn SparseLu<Complex64>> {
        let omega = std::f64::consts::TAU * frequency;
        self.values.clear();
        self.values.extend(self.pairs.iter().map(|pair| Complex64::new(pair.re, omega * pair.im)));
        self.dispersion.clear();
        let cx = self.conditions.at(&self.solution, false);
        for batch in &self.circuit.batches {
            batch.dispersion(&cx, omega, &mut self.dispersion);
        }
        for &(slot, value) in &self.dispersion {
            if let Some(position) = self.newton.map().position(slot) {
                self.values[position] += value;
            }
        }
        self.solver
            .factor(&self.values)
            .map_err(|error| solver_error(&self.circuit.topology, error))?;
        Ok(self.solver.as_mut())
    }
}

/// Runs `.ac`.
pub(crate) fn run(circuit: &Circuit, sweep: &FrequencySweep, run: &mut Run<'_>) -> SimResult<()> {
    let frequencies = frequency::points(sweep, true)?;
    let mut linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let mut excitation = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    for batch in &circuit.batches {
        batch.ac_excitation(&mut excitation);
    }

    let scale = output::scale("frequency", Quantity::Frequency);
    run.sink.begin(&output::table(circuit, "ac", true, Some(scale)))?;
    let mut writer = RowWriter::default();
    let mut response = Vec::with_capacity(excitation.len());
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        response.clear();
        response.extend_from_slice(&excitation[1..]);
        linearised.factor(frequency)?.solve(&mut response);
        writer.complex(run, frequency, &response)?;
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
    }
    run.sink.end()
}
