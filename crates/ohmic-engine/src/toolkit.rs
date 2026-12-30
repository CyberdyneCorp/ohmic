//! The parts of the engine that analyses in other crates are built from.
//!
//! An analysis outside this crate decides which equations to solve. How devices
//! are evaluated, how an operating point is found and how Newton's method solves
//! one implicit time step stay here, so that every analysis does them alike.
//!
//! None of these functions change the circuit. An analysis that needs other
//! options, such as tighter tolerances, works on a copy of its own.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::{
    AnalysisSpec, Circuit, DeviceBatch, EvalContext, FrequencySweep, NoiseSource, Topology,
};
use ohmic_linalg::{LinalgError, Pattern, Scalar, SparseLu};
use ohmic_results::{Run, TableInfo, Variable};

use crate::eigen::Square;
use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::matrix::MatrixMap;
use crate::newton::{ChargeTerm, Newton, Problem, Start};
use crate::op::Search;
use crate::remarks::Listener;
use crate::{exact, newton, output, solver, tran};

pub use crate::noise::{input_pattern, power_law_area};

/// The frequencies of a sweep such as that of `.noise`, all above zero.
pub fn frequencies(sweep: &FrequencySweep) -> SimResult<Vec<f64>> {
    crate::noise::frequencies(sweep)
}

/// A solution of the circuit at one time.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    /// Every unknown, ground included.
    pub x: Vec<f64>,
    /// The device state that belongs to it, from which limiting goes on.
    pub state: Vec<f64>,
}

impl From<Solution> for Point {
    fn from(solution: Solution) -> Self {
        Self { x: solution.x, state: solution.state }
    }
}

/// Fails for circuits and options that no analysis accepts.
pub fn validate(circuit: &Circuit) -> SimResult<()> {
    crate::validate(circuit)
}

/// Finds the operating point: that at the start of a transient analysis, where
/// sources have the value of their waveform and `.ic` holds, or that of `.op`.
/// Nothing is written to `run.sink`.
pub fn operating_point(circuit: &Circuit, transient: bool, run: &mut Run<'_>) -> SimResult<Point> {
    validate(circuit)?;
    let mut newton = Newton::stoppable(circuit, run.cancel)?;
    let search = Search::new(circuit, transient, run.cancel);
    Ok(search.solve(&mut newton, run.observer)?.into())
}

/// The settings of `.tran`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeRange {
    /// Suggested output interval.
    pub step: f64,
    /// Last time.
    pub stop: f64,
    /// First time that is recorded.
    pub start: f64,
    /// Longest internal step, if given.
    pub max_step: Option<f64>,
    /// Start from initial conditions without an operating point.
    pub uic: bool,
}

/// Runs a transient analysis and returns the solution at its end. The rows go
/// to `run.sink`, as those of `.tran` do.
pub fn transient(circuit: &Circuit, range: &TimeRange, run: &mut Run<'_>) -> SimResult<Point> {
    validate(circuit)?;
    let TimeRange { step, stop, start, max_step, uic } = *range;
    let window = tran::Window::new(step, stop, start, max_step)?;
    Ok(tran::run_to_end(circuit, &window, uic, Listener::deaf(), run)?.into())
}

/// What surrounds the devices in an evaluation besides the unknowns. Sources
/// follow their waveform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surroundings {
    /// Time in seconds.
    pub time: f64,
    /// The time that the signal of a modulated source follows, if it is not `time`, which is
    /// that of its carrier.
    pub slow_time: Option<f64>,
    /// Conductance across every junction.
    pub gmin: f64,
    /// Factor on every independent source, for continuation.
    pub source_scale: f64,
}

impl Surroundings {
    /// Full sources, with the `gmin` of the circuit.
    #[must_use]
    pub const fn new(circuit: &Circuit, time: f64) -> Self {
        Self { time, slow_time: None, gmin: circuit.options.gmin, source_scale: 1.0 }
    }

    /// What the devices see during a transient analysis.
    const fn at<'a>(&self, x: &'a [f64], state: &'a [f64]) -> EvalContext<'a> {
        EvalContext {
            x,
            state,
            accepted: None,
            time: self.time,
            slow_time: self.slow_time,
            transient: true,
            first_iteration: false,
            from_initial_conditions: false,
            small_signal: false,
            at_rest: false,
            gmin: self.gmin,
            source_scale: self.source_scale,
            drives: &[],
        }
    }

    /// The same for small signals around a solution.
    const fn around<'a>(&self, point: &'a Point) -> EvalContext<'a> {
        let cx = self.at(point.x.as_slice(), point.state.as_slice());
        EvalContext { small_signal: true, ..cx }
    }
}

/// Fails for a device that is only known by its response to each frequency.
/// `analysis` is the subject of the message.
pub fn forbid_frequency(circuit: &Circuit, analysis: &str) -> SimResult<()> {
    match circuit.batches.iter().find_map(|batch| batch.needs_frequency()) {
        Some(name) => Err(SimError::Request(format!(
            "`{name}` is given by its response to each frequency, with `freq`, `hertz` or an \
             `xfer`, which {analysis} cannot use: the values between and beyond the given ones decide whether \
             the response would come before its cause; write it as `laplace {{input}} = {{function}}`"
        ))),
        None => Ok(()),
    }
}

/// Fails if `spec` asks for noise and the circuit was built without
/// [`Options::with_noise`](ohmic_device::Options::with_noise), so that a device lacks some of it.
pub fn require_noise(circuit: &Circuit, spec: &AnalysisSpec) -> SimResult<()> {
    let lacks = || circuit.batches.iter().find_map(|batch| batch.lacks_noise());
    match spec.has_noise().then(lacks).flatten() {
        Some(name) => Err(SimError::Request(format!(
            "`{name}` was built without the nodes that its noise needs, because the netlist has no \
             analysis of noise: add `.{}` to it",
            spec.name()
        ))),
        None => Ok(()),
    }
}

/// The noise generators at one time, as strong as they are there.
///
/// Fails for a device whose noise follows no power law of the frequency, or whose
/// response to small signals depends on it in another way than `G + j omega C`.
pub fn noise_sources(
    circuit: &Circuit,
    surroundings: &Surroundings,
    point: &Point,
) -> SimResult<Vec<NoiseSource>> {
    noise_of(circuit, surroundings, point, |_| false)
}

/// The same for an analysis by frequency, which adds [`linear_noise`] and takes transmission lines
/// and fixed delays.
pub fn noise_beside_lines(
    circuit: &Circuit,
    surroundings: &Surroundings,
    point: &Point,
) -> SimResult<Vec<NoiseSource>> {
    noise_of(circuit, surroundings, point, |batch| {
        batch.is_linear() || batch.recall().is_some_and(|recall| recall.is_delay())
    })
}

/// The noise generators, where `is_by_frequency` tells which devices may depend on the frequency.
fn noise_of(
    circuit: &Circuit,
    surroundings: &Surroundings,
    point: &Point,
    is_by_frequency: impl Fn(&dyn DeviceBatch) -> bool,
) -> SimResult<Vec<NoiseSource>> {
    let cx = surroundings.around(point);
    let (mut list, mut others) = (Vec::new(), Vec::new());
    for batch in &circuit.batches {
        batch.noise(&cx, &mut list);
        let is_by_frequency = is_by_frequency(batch.as_ref());
        if !(is_by_frequency && batch.is_linear()) {
            batch.noise_at(&cx, 1.0, &mut others);
        }
        if let Some(name) = batch.dispersive(&cx).filter(|_| !is_by_frequency) {
            return Err(SimError::Request(format!(
                "`{name}` delays small signals, which noise around a periodic state does not support"
            )));
        }
    }
    match others.first() {
        Some(source) => Err(SimError::Request(format!(
            "the noise `{}` depends on the frequency in a way that noise around a periodic state \
             does not support",
            source.name
        ))),
        None => Ok(list),
    }
}

/// The noise generators of linear devices, such as transmission lines, whose density depends on
/// the frequency in a way of its own. `white` is the density at `frequency`.
#[must_use]
pub fn linear_noise(circuit: &Circuit, x: &[f64], frequency: f64) -> Vec<NoiseSource> {
    let state = vec![0.0; circuit.topology.states];
    let cx = Surroundings::new(circuit, 0.0).at(x, &state);
    let mut list = Vec::new();
    let linear = circuit.batches.iter().filter(|batch| batch.is_linear());
    linear.for_each(|batch| batch.noise_at(&cx, frequency, &mut list));
    list
}

/// Evaluates devices at one guess after another, with storage of its own. For
/// several threads take one each.
#[derive(Debug)]
pub struct Evaluator(Evaluation);

impl Evaluator {
    /// Reserves storage for a circuit.
    #[must_use]
    pub fn new(topology: &Topology) -> Self {
        Self(Evaluation::new(topology))
    }

    /// Forgets the last evaluation. `state` is the device state of the last
    /// iteration at this point.
    pub fn begin(&mut self, state: &[f64]) {
        self.0.begin(state);
    }

    /// Adds the contributions of `batches`. Different batches may see different
    /// times, as the sources of two tones do.
    ///
    /// On the `first_iteration` there is no state yet, and junctions start from
    /// a guess of their own instead of `x`.
    pub fn add(
        &mut self,
        batches: &[Box<dyn DeviceBatch>],
        surroundings: &Surroundings,
        (x, state): (&[f64], &[f64]),
        first_iteration: bool,
    ) {
        let cx = EvalContext { first_iteration, ..surroundings.at(x, state) };
        self.0.add(batches, &cx);
    }

    /// Evaluates a circuit at a solution for small signals around it, where some
    /// devices have values of their own, as in `.ac`.
    pub fn linearise(&mut self, circuit: &Circuit, surroundings: &Surroundings, point: &Point) {
        self.begin(&point.state);
        let cx = surroundings.around(point);
        self.0.add(&circuit.batches, &cx);
    }

    /// Fails with the name of the first equation that is not a number.
    pub fn check_finite(&self, topology: &Topology) -> SimResult<()> {
        self.0.check_finite(topology)
    }

    /// Static currents and branch equations, ground included.
    #[must_use]
    pub fn currents(&self) -> &[f64] {
        &self.0.f
    }

    /// The size of the currents that meet in each equation, which residuals are
    /// judged by.
    #[must_use]
    pub fn flow(&self) -> &[f64] {
        &self.0.flow
    }

    /// Charges and fluxes, ground included.
    #[must_use]
    pub fn charges(&self) -> &[f64] {
        &self.0.q[..self.0.f.len()]
    }

    /// Derivatives of the currents by matrix slot, for [`Matrix::assemble`].
    #[must_use]
    pub fn conductances(&self) -> &[f64] {
        &self.0.g
    }

    /// Derivatives of the charges by matrix slot.
    #[must_use]
    pub fn capacitances(&self) -> &[f64] {
        &self.0.c
    }

    /// Device state for the next iteration.
    #[must_use]
    pub fn next_state(&self) -> &[f64] {
        &self.0.next_state
    }

    /// Whether a device evaluated itself away from the guess. The values are
    /// then a first-order estimate, and no iteration may stop here.
    #[must_use]
    pub const fn is_limited(&self) -> bool {
        self.0.limited
    }
}

/// The matrix pattern of a circuit. Ground has no row or column: unknown `k`
/// is row `k - 1`. The diagonal entry of every node is present.
#[derive(Debug)]
pub struct Matrix(MatrixMap);

impl Matrix {
    /// Builds the pattern of a circuit.
    #[must_use]
    pub fn new(topology: &Topology) -> Self {
        Self(MatrixMap::new(topology))
    }

    /// The pattern for the solver.
    #[must_use]
    pub const fn pattern(&self) -> &Pattern {
        self.0.pattern()
    }

    /// Writes `G + rate C`, given by matrix slot, in the order of the pattern.
    pub fn assemble(&self, g: &[f64], c: &[f64], rate: f64, values: &mut [f64]) {
        self.0.assemble(g, c, rate, values);
    }

    /// What transmission lines add to the matrix at an angular frequency, each
    /// with its place in the order of the pattern.
    #[must_use]
    pub fn dispersion(&self, circuit: &Circuit, x: &[f64], omega: f64) -> Vec<(usize, Complex64)> {
        let state = vec![0.0; circuit.topology.states];
        let cx = Surroundings::new(circuit, 0.0).at(x, &state);
        let mut added = Vec::new();
        circuit.batches.iter().for_each(|batch| batch.dispersion(&cx, omega, &mut added));
        let place = |(slot, value)| Some((self.0.position(slot)?, value));
        added.into_iter().filter_map(place).collect()
    }
}

/// Every eigenvalue of a square matrix stored by row, in no special order.
/// Complex ones come in conjugate pairs.
pub fn eigenvalues(size: usize, cells: &[f64], cancel: &CancelToken) -> SimResult<Vec<Complex64>> {
    let mut matrix = Square::new(size);
    for (at, &cell) in cells.iter().enumerate() {
        matrix.set(at / size, at % size, cell);
    }
    matrix.eigenvalues(cancel)
}

/// Prepares the linear solver that the engine uses.
pub fn solver<T: Scalar>(pattern: &Pattern) -> SimResult<Box<dyn SparseLu<T>>> {
    solver::prepare(pattern)
}

/// Turns an error of a solver for [`Matrix::pattern`] into one that names the
/// unknown.
#[must_use]
pub fn solver_error(topology: &Topology, error: LinalgError) -> SimError {
    newton::solver_error(topology, error)
}

/// Whether the last digit of the entries `values` decides more of a voltage than
/// the share `limit`. `solver` has to hold their factors.
pub fn lacks_digits<T: Scalar>(
    solver: &mut dyn SparseLu<T>,
    matrix: &Matrix,
    values: &[T],
    limit: f64,
) -> bool {
    exact::lacks_digits(solver, &matrix.0, values, limit)
}

/// Whether another method or a smaller step may still succeed after `error`.
#[must_use]
pub const fn is_recoverable(error: &SimError) -> bool {
    newton::is_recoverable(error)
}

/// One stage of an implicit integration formula: find `x` with
/// `f(x, time) + rate * q(x) + history = 0`.
#[derive(Clone, Copy, Debug)]
pub struct Stage<'a> {
    /// The time at which the devices are evaluated.
    pub time: f64,
    /// Factor on the charge, in 1/s.
    pub rate: f64,
    /// The part that is known from earlier points, by unknown.
    pub history: &'a [f64],
}

/// Solves the stages of an integration formula by Newton's method.
pub struct StageSolver<'a> {
    circuit: &'a Circuit,
    newton: Newton,
}

impl<'a> StageSolver<'a> {
    /// Prepares for the stages of one circuit.
    pub fn new(circuit: &'a Circuit) -> SimResult<Self> {
        validate(circuit)?;
        Ok(Self { circuit, newton: Newton::new(circuit)? })
    }

    /// Solves a stage within the tolerances of the circuit, starting from
    /// `point`, which becomes the solution. After an error it is unchanged.
    pub fn solve(
        &mut self,
        stage: &Stage<'_>,
        point: &mut Point,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        let circuit = self.circuit;
        let conditions = Conditions { time: stage.time, ..Conditions::new(circuit, true) };
        let guess = Solution {
            x: point.x.clone(),
            state: point.state.clone(),
            drives: vec![0.0; circuit.topology.drives],
        };
        let problem = Problem {
            charge: Some(ChargeTerm {
                rate: stage.rate,
                share: 1.0,
                history: stage.history,
                accepted: &point.state,
            }),
            ..Problem::at_rest(conditions, &[])
        };
        let limit = circuit.options.itl4;
        let solved =
            self.newton.solve(circuit, &problem, Start::Moved(guess), limit, cancel)?.solution;
        *point = solved.into();
        Ok(())
    }

    /// The charges that belong to the last solution, ground included.
    #[must_use]
    pub fn charges(&self) -> &[f64] {
        &self.newton.evaluation.q[..self.circuit.topology.unknowns.len()]
    }

    /// Derivatives of the charges at the last solution, by matrix slot.
    #[must_use]
    pub fn capacitances(&self) -> &[f64] {
        &self.newton.evaluation.c
    }

    /// Derivatives of the currents at the last solution, by matrix slot.
    #[must_use]
    pub fn conductances(&self) -> &[f64] {
        &self.newton.evaluation.g
    }

    /// Whether the last solution needed twice the usual digits. Its currents
    /// then have them, but not the charges.
    #[must_use]
    pub const fn has_more_digits(&self) -> bool {
        self.newton.is_exact
    }

    /// Solves `(G + rate C) x = values` in place with the factors of the last
    /// stage, which has to have a solution. This tells how that solution moves
    /// with the history, at the cost of a substitution. The entry of ground,
    /// the first, is left alone.
    pub fn solve_linearised(&mut self, values: &mut [f64]) {
        self.newton.solve_linearised(values);
    }
}

/// Describes a table with every unknown of the circuit, as `v(name)` or
/// `i(name)`, after the `leading` columns.
#[must_use]
pub fn unknown_table(
    circuit: &Circuit,
    analysis: &'static str,
    complex: bool,
    leading: impl IntoIterator<Item = Variable>,
) -> TableInfo {
    output::table(circuit, analysis, complex, leading)
}
