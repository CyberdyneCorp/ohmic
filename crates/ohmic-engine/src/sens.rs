//! Sensitivities: `.sens` at DC and over frequency.
//!
//! The equations `f(x, p) = 0` give `dx/dp = -G^-1 df/dp`, so the output
//! `w·x` has the derivative `-l·df/dp` with the adjoint `l = G^-T w`: one
//! solve serves every parameter.
//!
//! Over frequency the response solves `A y = b` with `A = G + j omega C`, and
//! the derivative of `w·y` is `l·(db/dp - dA/dp y)`. The matrix changes with
//! the parameter itself and with the operating point that the parameter moves.
//! Both changes are found once; each frequency then costs one factorisation
//! and two solves. Only what a line adds to the matrix differs from frequency to
//! frequency in its own way.

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult, Unknown};
use ohmic_device::{
    Circuit, DeviceBatch, EvalContext, FrequencySweep, HOLDER, PROBE, Probe, Tunable,
};
use ohmic_results::{Quantity, Run, TableInfo, Variable};

use crate::ac::Linearised;
use crate::curvature::{Curvature, MatrixChange};
use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::frequency;
use crate::output::{self, RowWriter};
use crate::refined::Refined;
use crate::tf::weights;

/// Relative step of a parameter: near the cube root of the rounding error,
/// which is the best for a central difference.
const PARAMETER_STEP: f64 = 6e-6;
/// Step of a parameter that is zero.
const ZERO_STEP: f64 = 1e-6;
/// Largest change of a voltage when the operating point is moved. The error of
/// an exponential is then of the order of 1e-9.
const VOLTAGE_STEP: f64 = 3e-6;

/// Runs `.sens`.
pub(crate) fn run(
    circuit: &Circuit,
    output: Probe,
    sweep: Option<&FrequencySweep>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    crate::mixed::forbid_kept_values(circuit, "`.sens`")?;
    let weights = weights(&circuit.topology, output)?;
    match sweep {
        None => at_operating_point(circuit, &weights, run),
        Some(sweep) => {
            let frequencies = frequency::points(sweep, true)?;
            over_frequency(circuit, &weights, &frequencies, run)
        }
    }
}

fn at_operating_point(
    circuit: &Circuit,
    weights: &[(usize, f64)],
    run: &mut Run<'_>,
) -> SimResult<()> {
    let mut linearised = Linearised::at_dc(circuit, run.observer, run.cancel)?;
    let mut varied = Vec::new();
    let mut prober = Prober::new(&linearised);
    for (batch, instance, tunable) in tunables(circuit).filter(|(_, _, tunable)| !tunable.reactive)
    {
        run.cancel.check()?;
        if let Some(change) = prober.vary(batch, &instance, &tunable)? {
            varied.push((column(&instance, &tunable), change.f));
        }
    }
    check_any(&varied)?;
    let mut adjoint = unit(circuit, weights);
    linearised.factor(0.0)?.solve_transpose(&mut adjoint[1..]);
    run.sink.begin(&table(circuit, false, None, varied.iter().map(|(column, _)| column)))?;
    let row: Vec<f64> = varied
        .iter()
        .map(|(_, f)| -f.iter().map(|&(row, value)| adjoint[row].re * value).sum::<f64>())
        .collect();
    run.sink.row(&row)?;
    run.sink.end()
}

fn over_frequency(
    circuit: &Circuit,
    weights: &[(usize, f64)],
    frequencies: &[f64],
    run: &mut Run<'_>,
) -> SimResult<()> {
    crate::toolkit::forbid_frequency(circuit, "`.sens` over frequency")?;
    let mut at_dc = Linearised::at_dc(circuit, run.observer, run.cancel)?;
    let mut prober = Prober::new(&at_dc);
    let mut dc_solver = at_dc.factor(0.0)?;
    let mut varied = Vec::new();
    for (batch, instance, tunable) in tunables(circuit) {
        run.cancel.check()?;
        if let Some(mut change) = prober.vary(batch, &instance, &tunable)? {
            prober.follow_operating_point(&mut change, &mut dc_solver);
            varied.push((column(&instance, &tunable), change));
        }
    }
    check_any(&varied)?;

    let mut linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let (solution, conditions) = (linearised.solution.clone(), linearised.conditions);
    let cx = conditions.at(&solution, false);
    let mut excitation = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    for batch in &circuit.batches {
        batch.ac_excitation(&mut excitation);
    }
    let scale = output::scale("frequency", Quantity::Frequency);
    run.sink.begin(&table(circuit, true, Some(scale), varied.iter().map(|(column, _)| column)))?;
    let mut writer = RowWriter::default();
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        let mut solver = linearised.factor(frequency)?;
        let mut response = excitation.clone();
        solver.solve(&mut response[1..]);
        let mut adjoint = unit(circuit, weights);
        solver.solve_transpose(&mut adjoint[1..]);
        (response[0], adjoint[0]) = (Complex64::ZERO, Complex64::ZERO);
        let omega = std::f64::consts::TAU * frequency;
        let row: Vec<Complex64> = varied
            .iter()
            .map(|(_, change)| change.of_response(circuit, &cx, omega, &adjoint, &response))
            .collect();
        writer.complex(run, frequency, &row)?;
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
    }
    run.sink.end()
}

/// Every parameter of the circuit with its batch and instance.
fn tunables(circuit: &Circuit) -> impl Iterator<Item = (&dyn DeviceBatch, String, Tunable)> {
    circuit.batches.iter().flat_map(|batch| {
        let tunables = batch.tunables().into_iter();
        tunables
            .filter(|(instance, _)| !instance.ends_with(HOLDER) && !instance.ends_with(PROBE))
            .flat_map(move |(instance, list)| {
                list.into_iter().map(move |tunable| (batch.as_ref(), instance.clone(), tunable))
            })
    })
}

/// The names ngspice uses: `r1`, `r1_tc1` and `d1:is`.
fn column(instance: &str, Tunable { name, principal, .. }: &Tunable) -> String {
    match name.strip_prefix(':') {
        _ if *principal => instance.to_owned(),
        Some(_) => format!("{instance}{name}"),
        None => format!("{instance}_{name}"),
    }
}

fn check_any<T>(varied: &[T]) -> SimResult<()> {
    if varied.is_empty() {
        let message = "no element of this circuit has a parameter for `.sens`";
        return Err(SimError::Request(message.to_owned()));
    }
    Ok(())
}

fn table<'a>(
    circuit: &Circuit,
    complex: bool,
    scale: Option<Variable>,
    columns: impl Iterator<Item = &'a String>,
) -> TableInfo {
    let columns = columns.map(|name| output::scale(name, Quantity::Other));
    TableInfo {
        analysis: "sens",
        title: circuit.title.clone(),
        complex,
        variables: scale.into_iter().chain(columns).collect(),
    }
}

/// The weights of the output as a right-hand side, ground included.
fn unit(circuit: &Circuit, weights: &[(usize, f64)]) -> Vec<Complex64> {
    let mut vector = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    for &(row, weight) in weights {
        vector[row] += weight;
    }
    vector
}

/// How the equations change with one parameter, without the zeros.
#[derive(Default)]
struct Change {
    /// `df/dp` by equation.
    f: Vec<(usize, f64)>,
    /// `dG/dp` and `dC/dp` by matrix slot.
    matrix: Vec<(usize, f64, f64)>,
    /// `db/dp` by equation.
    excitation: Vec<(usize, Complex64)>,
    /// For devices whose equations are no polynomials of the frequency.
    dispersion: Option<Dispersion>,
}

/// A dispersive device at two values of a parameter, and one over their
/// distance.
struct Dispersion {
    sides: [Box<dyn DeviceBatch>; 2],
    scale: f64,
}

impl Dispersion {
    /// `l·(dA/dp y)` for the part of the matrix beside `G + j omega C`.
    fn of_response(
        &self,
        cx: &EvalContext<'_>,
        entries: &[(Unknown, Unknown)],
        omega: f64,
        adjoint: &[Complex64],
        response: &[Complex64],
    ) -> Complex64 {
        let [low, high] = [0, 1].map(|side: usize| {
            let mut added = Vec::new();
            self.sides[side].dispersion(cx, omega, &mut added);
            let products = added.into_iter().map(|(slot, value)| {
                let (row, column) = entries[slot.index()];
                adjoint[row.index()] * value * response[column.index()]
            });
            products.sum::<Complex64>()
        });
        (high - low) * self.scale
    }
}

impl Change {
    /// The derivative of the output at one frequency.
    fn of_response(
        &self,
        circuit: &Circuit,
        cx: &EvalContext<'_>,
        omega: f64,
        adjoint: &[Complex64],
        response: &[Complex64],
    ) -> Complex64 {
        let direct: Complex64 = self.excitation.iter().map(|&(row, b)| adjoint[row] * b).sum();
        let entries = &circuit.topology.entries;
        let through_matrix = self.matrix.iter().map(|&(slot, g, c)| {
            let (row, column) = entries[slot];
            adjoint[row.index()] * Complex64::new(g, omega * c) * response[column.index()]
        });
        let beside = self.dispersion.as_ref().map_or(Complex64::ZERO, |dispersion| {
            dispersion.of_response(cx, entries, omega, adjoint, response)
        });
        direct - through_matrix.sum::<Complex64>() - beside
    }
}

/// Finds changes at a fixed operating point.
struct Prober<'a> {
    circuit: &'a Circuit,
    solution: Solution,
    /// For the equations of the operating point.
    dc: Conditions,
    /// For the matrix of the frequency response.
    ac: Conditions,
    evaluations: [Evaluation; 2],
    excitations: [Vec<Complex64>; 2],
    /// Found when it is first needed.
    curvature: Option<Curvature>,
}

impl<'a> Prober<'a> {
    fn new(at_dc: &Linearised<'a>) -> Self {
        let topology = &at_dc.circuit.topology;
        let excitation = vec![Complex64::ZERO; topology.unknowns.len()];
        Self {
            circuit: at_dc.circuit,
            solution: at_dc.solution.clone(),
            dc: at_dc.conditions,
            ac: Conditions { small_signal: true, ..at_dc.conditions },
            evaluations: [Evaluation::new(topology), Evaluation::new(topology)],
            excitations: [excitation.clone(), excitation],
            curvature: None,
        }
    }

    /// The change with one parameter, or `None` when the device does not let
    /// it vary around its value.
    ///
    /// Only the one device is evaluated, so the contributions of its
    /// neighbours do not hide a small change.
    fn vary(
        &mut self,
        batch: &dyn DeviceBatch,
        instance: &str,
        tunable: &Tunable,
    ) -> SimResult<Option<Change>> {
        let center = tunable.value;
        let step = if center == 0.0 { ZERO_STEP } else { PARAMETER_STEP * center.abs() };
        let at = |value: f64| -> Option<(f64, [Box<dyn DeviceBatch>; 1])> {
            let mut alone = batch.isolate(instance)?;
            let accepted = alone.set_parameter(instance, &tunable.name, value);
            matches!(accepted, Ok(true)).then_some((value, [alone]))
        };
        // At the end of the allowed range one side is enough.
        let low = at(center - step).or_else(|| at(center));
        let high = at(center + step).or_else(|| at(center));
        let (Some((low, below)), Some((high, above))) = (low, high) else { return Ok(None) };
        if low == high {
            return Ok(None);
        }
        let scale = 1.0 / (high - low);
        let mut change = Change::default();
        self.evaluate([&below, &above], self.dc)?;
        change.f = self.differences(|evaluation| &evaluation.f, scale);
        self.evaluate([&below, &above], self.ac)?;
        change.matrix = self.matrix_differences(scale);
        let sides = self.excitations.iter_mut().zip([&below, &above]);
        for (excitation, [batch]) in sides {
            excitation.fill(Complex64::ZERO);
            batch.ac_excitation(excitation);
        }
        let [low, high] = &self.excitations;
        let pairs = low.iter().zip(high).enumerate().skip(1);
        change.excitation = pairs
            .filter(|(_, (low, high))| low != high)
            .map(|(row, (low, high))| (row, (high - low) * scale))
            .collect();
        let cx = self.ac.at(&self.solution, false);
        if below[0].dispersive(&cx).is_some() || above[0].dispersive(&cx).is_some() {
            let ([below], [above]) = (below, above);
            change.dispersion = Some(Dispersion { sides: [below, above], scale });
        }
        Ok(Some(change))
    }

    /// Adds the change of the matrix with the operating point.
    fn follow_operating_point(&mut self, change: &mut Change, dc_solver: &mut Refined<'_>) {
        if change.f.is_empty() {
            return;
        }
        let circuit = self.circuit;
        let mut shift = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
        for &(row, value) in &change.f {
            shift[row] = Complex64::from(-value);
        }
        dc_solver.solve(&mut shift[1..]);
        let mut shift: Vec<f64> = shift.iter().map(|shift| shift.re).collect();
        shift[0] = 0.0;
        let Self { solution, ac, evaluations: [evaluation, _], curvature, .. } = self;
        let curvature = curvature.get_or_insert_with(|| Curvature::new(circuit, ac, solution));
        let center = solution.x.clone();
        let moved = curvature.along(circuit, &shift, VOLTAGE_STEP, |step, add| {
            for side in [-1.0, 1.0] {
                for ((x, center), shift) in solution.x.iter_mut().zip(&center).zip(&shift) {
                    *x = (side * step).mul_add(*shift, *center);
                }
                evaluation.run(&circuit.batches, &ac.at(solution, false));
                add(side * 0.5 / step, evaluation);
            }
        });
        solution.x = center;
        if let Some(moved) = moved {
            change.matrix.extend(self.matrix_entries(&moved, 1.0));
        }
    }

    fn evaluate(
        &mut self,
        sides: [&[Box<dyn DeviceBatch>; 1]; 2],
        conditions: Conditions,
    ) -> SimResult<()> {
        for (batches, evaluation) in sides.into_iter().zip(&mut self.evaluations) {
            evaluation.run(batches, &conditions.at(&self.solution, false));
            evaluation.check_finite(&self.circuit.topology)?;
        }
        Ok(())
    }

    fn differences(&self, part: fn(&Evaluation) -> &[f64], scale: f64) -> Vec<(usize, f64)> {
        let [low, high] = &self.evaluations;
        let pairs = part(low).iter().zip(part(high)).enumerate().skip(1);
        pairs
            .filter(|(_, (low, high))| low != high)
            .map(|(index, (low, high))| (index, (high - low) * scale))
            .collect()
    }

    fn matrix_differences(&self, scale: f64) -> Vec<(usize, f64, f64)> {
        let [low, high] = &self.evaluations;
        let mut change = MatrixChange::new(self.circuit.topology.entries.len());
        change.add(1.0, high, low);
        self.matrix_entries(&change, scale)
    }

    /// Slots that belong to ground stay out: they reach no equation.
    fn matrix_entries(&self, change: &MatrixChange, scale: f64) -> Vec<(usize, f64, f64)> {
        let entries = self.circuit.topology.entries.iter().enumerate();
        entries
            .filter(|(_, (row, column))| !row.is_ground() && !column.is_ground())
            .map(|(slot, _)| (slot, change.g[slot], change.c[slot]))
            .filter(|&(_, g, c)| g != 0.0 || c != 0.0)
            .map(|(slot, g, c)| (slot, g * scale, c * scale))
            .collect()
    }
}
