//! Small-signal analysis at an operating point.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};
use ohmic_device::{Circuit, FrequencySweep};
use ohmic_linalg::{ExtendedComplex, LinalgError, SparseLu};
use ohmic_results::{Observer, Quantity, Run};

use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::exact::{Derivatives, ExactSolver, lacks_digits};
use crate::frequency;
use crate::newton::{Newton, solver_error};
use crate::op::Search;
use crate::output::{self, RowWriter};
use crate::solver;

/// How much of a voltage the last digit of the matrix entries may decide before
/// the matrix is factored with more digits. Nothing corrects the solution here.
const LARGEST_LOSS: f64 = 1e-5;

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
    /// Takes over a matrix that the solver refuses, once there has been one.
    exact: Option<ExactSolver<Complex64, ExtendedComplex>>,
    /// Whether the present factors are there.
    is_exact: bool,
    /// The angular frequency of the last check whether the matrix needs more
    /// digits, and its answer.
    checked: Option<(f64, bool)>,
    /// `G + j C`.
    pairs: Vec<Complex64>,
    /// Entries that act later: position, value of `G` and delay.
    delayed: Vec<(usize, f64, f64)>,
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
        let mut slopes = Vec::new();
        for batch in &circuit.batches {
            batch.delayed_slopes(&conditions.at(&solution, false), &mut slopes);
        }
        let delayed = slopes.iter().filter_map(|slope| {
            Some((newton.map().position(slope.slot)?, slope.gain, slope.delay))
        });
        Ok(Self {
            delayed: delayed.collect(),
            circuit,
            solution,
            conditions,
            solver: solver::prepare(newton.map().pattern())?,
            exact: None,
            is_exact: false,
            checked: None,
            pairs: newton.map().assemble_pairs(&newton.evaluation.g, &newton.evaluation.c),
            values: Vec::with_capacity(newton.map().len()),
            newton,
        })
    }

    /// Whether some derivative acts later, so that the equations are no
    /// polynomials of the frequency.
    pub(crate) fn has_delays(&self) -> bool {
        self.delayed.iter().any(|&(_, gain, delay)| gain != 0.0 && delay != 0.0)
    }

    /// The equations and their derivatives at the operating point.
    pub(crate) const fn evaluation(&self) -> &Evaluation {
        &self.newton.evaluation
    }

    /// Factors `G + j omega C`, with the delays in `G`, and returns the solver
    /// for it.
    pub(crate) fn factor(&mut self, frequency: f64) -> SimResult<&mut dyn SparseLu<Complex64>> {
        let omega = std::f64::consts::TAU * frequency;
        self.values.clear();
        self.values.extend(self.pairs.iter().map(|pair| Complex64::new(pair.re, omega * pair.im)));
        for (position, change) in delays(&self.delayed, omega) {
            self.values[position] += change;
        }
        let mut result = self.solver.factor(&self.values);
        if result.is_ok() && self.needs_digits(omega) {
            result = Err(LinalgError::Singular { column: 0 });
        }
        self.is_exact = false;
        if let Err(LinalgError::Singular { .. }) = result
            && let Some(second) = self.factor_exactly(omega)
        {
            (result, self.is_exact) = (second, true);
        }
        result.map_err(|error| solver_error(&self.circuit.topology, error))?;
        match &mut self.exact {
            Some(exact) if self.is_exact => Ok(exact),
            _ => Ok(self.solver.as_mut()),
        }
    }

    /// Whether the usual digits are too few for `G`, but not twice as many.
    pub(crate) fn needs_digits_at_rest(&mut self) -> bool {
        self.factor(0.0).is_ok() && self.is_exact
    }

    /// Whether the matrix that has just been factored needs more digits. The
    /// answer changes slowly with the frequency and is not sought every time.
    fn needs_digits(&mut self, omega: f64) -> bool {
        if let Some((near, answer)) = self.checked
            && (near == omega || near < 2.0 * omega && omega < 2.0 * near)
        {
            return answer;
        }
        let answer =
            lacks_digits(self.solver.as_mut(), self.newton.map(), &self.values, LARGEST_LOSS)
                && self.prepare_exact();
        self.checked = Some((omega, answer));
        answer
    }

    /// Returns whether there is a solver with more digits for this circuit.
    fn prepare_exact(&mut self) -> bool {
        if self.exact.is_none() {
            self.exact = ExactSolver::new(&self.circuit.topology, self.newton.map());
        }
        self.exact.is_some()
    }

    /// Factors the same matrix with more digits. Returns nothing for a circuit
    /// where that is of no use.
    fn factor_exactly(&mut self, omega: f64) -> Option<Result<(), LinalgError>> {
        if !self.prepare_exact() {
            return None;
        }
        let map = self.newton.map();
        let cx = self.conditions.at(&self.solution, false);
        let derivatives = Derivatives { circuit: self.circuit, map, cx };
        let join = |g, c| ExtendedComplex { re: g, im: c * omega.into() };
        let mut entries = derivatives.entries(join, &mut Vec::new());
        for (position, change) in delays(&self.delayed, omega) {
            entries.add(position, change.into());
        }
        Some(self.exact.as_mut()?.factor_entries(map.pattern().size, &entries))
    }
}

/// What the delays change in `G`: positions and differences.
fn delays(
    delayed: &[(usize, f64, f64)],
    omega: f64,
) -> impl Iterator<Item = (usize, Complex64)> + '_ {
    // `G` has each entry without its delay.
    let change = move |gain, delay| (Complex64::cis(-omega * delay) - 1.0) * gain;
    delayed.iter().map(move |&(position, gain, delay)| (position, change(gain, delay)))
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
