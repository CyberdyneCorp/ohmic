//! One period of time steps, with everything that depends on its start.
//!
//! Each step from `q0` with the length `h` has two stages. With `d = 1 - 1/sqrt 2`
//! and `e = 2 d`:
//!
//! ```text
//! at t + e h:  q(y) + d h f(y) = q0 - d h f0
//! at t + h:    q(x) + d h f(x) = q0 - k (q0 - q(y)),   k = (1 + sqrt 2) / 2
//! ```
//!
//! This is the trapezoidal rule followed by the second-order backward
//! difference (Bank and others, IEEE Trans. CAD 4, 1985). It is of second order,
//! also for the currents of voltage sources that feed capacitors, and L-stable:
//! `f0` acts on the result through `q(y)` alone, so that no error of an algebraic
//! equation lives on. Where `f0` is not known, the first stage is
//! `q(y) + d h f(y) = q0` at `t + d h`, with `k = 1 + sqrt 2`.
//!
//! Both stages have the matrix `C + d h G`. Its factors, which Newton's method
//! leaves behind, also give the derivatives of the step.

use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::{Circuit, Topology};
use ohmic_engine::toolkit::{Point, Stage, StageSolver, is_recoverable};

use super::bundle::Bundle;
use super::mesh::Mesh;
use crate::rounding;

/// The share of a step on the diagonal of the formula.
pub(crate) const DIAGONAL: f64 = 1.0 - FRAC_1_SQRT_2;

/// A step this many times longer than the one before starts without currents.
const MOST_GROWTH: f64 = 1000.0;

/// Where a period starts.
#[derive(Clone, Debug)]
pub(super) struct Origin {
    /// The charges, by unknown.
    pub(super) charges: Vec<f64>,
    /// The static currents there, if they are known.
    pub(super) currents: Option<Vec<f64>>,
    /// A guess of the solution.
    pub(super) point: Point,
}

/// The waveforms of a period. Node `k` is the start of step `k`.
#[derive(Clone, Debug, Default)]
pub(super) struct Trace {
    /// The period that the steps are shares of.
    pub(super) period: f64,
    /// The solution at the end of every step.
    pub(super) points: Vec<Point>,
    /// The charges at every node, by unknown.
    pub(super) charges: Vec<Vec<f64>>,
    /// The static currents at every node. Those of the first are empty if they
    /// are not known.
    pub(super) currents: Vec<Vec<f64>>,
}

impl Trace {
    /// The end of the period as the start of the next one.
    pub(super) fn end(&self) -> Option<Origin> {
        Some(Origin {
            charges: self.charges.last()?.clone(),
            currents: self.currents.last().cloned(),
            point: self.points.last()?.clone(),
        })
    }

    /// The largest values in the period.
    pub(super) fn sizes(&self) -> Sizes {
        Sizes {
            unknowns: largest(self.points.iter().map(|point| &point.x)),
            charges: largest(self.charges.iter()),
        }
    }
}

/// The largest value of each entry.
fn largest<'a>(rows: impl Iterator<Item = &'a Vec<f64>>) -> Vec<f64> {
    let mut most = Vec::new();
    for row in rows {
        most.resize(row.len(), 0.0);
        for (most, value) in most.iter_mut().zip(row) {
            *most = value.abs().max(*most);
        }
    }
    most
}

/// The largest values in a period, by unknown.
pub(super) struct Sizes {
    pub(super) unknowns: Vec<f64>,
    pub(super) charges: Vec<f64>,
}

/// A small change of the start or of the period, carried along the steps.
#[derive(Clone, Debug)]
pub(super) struct Column {
    /// The relative change of the period, and so of every step.
    pub(super) stretch: f64,
    /// The change of the charges.
    pub(super) charges: Vec<f64>,
    /// The change of the static currents.
    currents: Vec<f64>,
    /// The change of the solution at the end of the last step.
    pub(super) x: Vec<f64>,
}

impl Column {
    pub(super) fn new(charges: Vec<f64>, stretch: f64) -> Self {
        let zero = vec![0.0; charges.len()];
        Self { stretch, charges, currents: zero.clone(), x: zero }
    }

    /// The charges, then the currents, in the units of `rows`.
    pub(super) fn to_vector(&self, rows: &[(usize, f64)], share: f64) -> Vec<f64> {
        let charges = rows.iter().map(|&(row, unit)| self.charges[row] / unit);
        let currents = rows.iter().map(|&(row, unit)| share * self.currents[row] / unit);
        charges.chain(currents).collect()
    }

    /// The inverse of [`Self::to_vector`]. The next step finds `x`.
    pub(super) fn from_vector(
        vector: &[f64],
        rows: &[(usize, f64)],
        share: f64,
        unknowns: usize,
    ) -> Self {
        let mut column = Self::new(vec![0.0; unknowns], 0.0);
        let (charges, currents) = vector.split_at(rows.len());
        for ((&(row, unit), charge), current) in rows.iter().zip(charges).zip(currents) {
            column.charges[row] = unit * charge;
            column.currents[row] = unit * current / share;
        }
        column
    }
}

/// The error that the steps themselves make, gathered along a period.
pub(super) struct Drift<'a> {
    /// The waveforms on the same mesh, which the error is estimated from.
    pub(super) along: &'a Trace,
    /// The error so far.
    pub(super) column: Column,
    /// The error that counts as one, by unknown.
    pub(super) allowed: Vec<f64>,
    /// The mean magnitude of the error of every unknown.
    pub(super) mean: Vec<f64>,
    /// What each step adds, in units of `allowed`.
    pub(super) local: Vec<f64>,
    /// What rounding does.
    pub(super) rounding: Rounding,
}

/// The rounding errors of the charges, gathered along a period.
pub(super) struct Rounding {
    /// The sum of the squares for every charge.
    pub(super) squares: Vec<f64>,
    /// The error so far, if each has a random sign.
    pub(super) column: Column,
    /// The mean magnitude of the error of every unknown. A node may be held at
    /// the ends of the period only.
    pub(super) mean: Vec<f64>,
}

impl<'a> Drift<'a> {
    /// Starts with the errors of the steps and of rounding that a period leaves.
    pub(super) fn new(along: &'a Trace, start: [Column; 2], allowed: Vec<f64>) -> Self {
        let zero = vec![0.0; allowed.len()];
        let [column, rounded] = start;
        let rounding = Rounding { squares: zero.clone(), column: rounded, mean: zero.clone() };
        Self { mean: zero, rounding, local: Vec::new(), along, column, allowed }
    }
}

/// What to carry along a period.
#[derive(Default)]
pub(super) struct Cargo<'a> {
    /// The change by each state at the start.
    pub(super) bundle: Bundle,
    /// The equations with a state, each with its unit.
    pub(super) rows: Vec<(usize, f64)>,
    /// The change with the period of an oscillator.
    pub(super) stretched: Option<Column>,
    pub(super) drift: Option<Drift<'a>>,
}

/// The nonzero derivatives of the charges by row and column.
type Capacitances = Vec<(u32, u32, f64)>;

/// Work space for the steps of one circuit.
pub(super) struct Marcher<'a> {
    topology: &'a Topology,
    solver: StageSolver<'a>,
    /// Those of the last stage.
    capacitances: Capacitances,
    /// Whether an equation has ever had a charge.
    pub(super) has_charge: Vec<bool>,
    history: Vec<f64>,
    work: Vec<f64>,
}

/// The time steps of one period.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    pub(crate) begin: f64,
    pub(crate) period: f64,
}

/// One step under way.
struct Leap<'a> {
    /// Length times `DIAGONAL`, and its reciprocal.
    share: f64,
    rate: f64,
    /// The factor `k` of the second stage.
    weight: f64,
    charges: &'a [f64],
    currents: Option<&'a [f64]>,
}

impl<'a> Marcher<'a> {
    pub(super) fn new(circuit: &'a Circuit) -> SimResult<Self> {
        let count = circuit.topology.unknowns.len();
        Ok(Self {
            topology: &circuit.topology,
            solver: StageSolver::new(circuit)?,
            capacitances: Vec::new(),
            has_charge: vec![false; count],
            history: vec![0.0; count],
            work: vec![0.0; count],
        })
    }

    /// Derivatives of the charges at the last solution, by matrix slot.
    pub(super) fn capacitances_by_slot(&self) -> &[f64] {
        self.solver.capacitances()
    }

    /// Takes the steps of a period from `origin` on. Where the equations of a
    /// step cannot be solved, the mesh gets shorter ones, and `cargo` loses its
    /// drift.
    pub(super) fn period(
        &mut self,
        span: Span,
        mesh: &mut Mesh,
        origin: &Origin,
        cargo: &mut Cargo<'_>,
        cancel: &CancelToken,
    ) -> SimResult<Trace> {
        let mut trace = Trace {
            period: span.period,
            points: Vec::with_capacity(mesh.len()),
            charges: vec![origin.charges.clone()],
            currents: vec![origin.currents.clone().unwrap_or_default()],
        };
        let mut start = 0.0;
        let mut index = 0;
        while index < mesh.len() {
            let time = span.begin + start * span.period;
            match self.step(span, mesh, start, (&mut trace, origin), cargo, cancel) {
                Ok(()) => {
                    // Not after the last step, as `x` is needed there.
                    if index + 1 < mesh.len() && cargo.bundle.is_due(index + 1) {
                        let share = DIAGONAL * mesh.step(index).width * span.period;
                        cargo.bundle.compress(&cargo.rows, share, cancel)?;
                    }
                    start += mesh.step(index).width;
                    index += 1;
                }
                Err(error) if is_recoverable(&error) => {
                    if !mesh.halve(index) {
                        return Err(too_small(time, error));
                    }
                    // Its waveforms belong to the old mesh.
                    cargo.drift = None;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(trace)
    }

    /// Takes the next step and adds it to the trace, unless it fails.
    fn step(
        &mut self,
        span: Span,
        mesh: &Mesh,
        start: f64,
        (trace, origin): (&mut Trace, &Origin),
        cargo: &mut Cargo<'_>,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        let index = trace.points.len();
        let width = mesh.step(index).width;
        let length = width * span.period;
        // The currents are differences of charges over the step before. If that was
        // far shorter, their rounding errors would grow with the ratio.
        let is_sudden = index > 0 && width > MOST_GROWTH * mesh.step(index - 1).width;
        let currents =
            Some(&trace.currents[index][..]).filter(|known| !known.is_empty() && !is_sudden);
        let share = DIAGONAL * length;
        let leap = Leap {
            share,
            rate: share.recip(),
            weight: if currents.is_some() { 0.5 * (1.0 + SQRT_2) } else { 1.0 + SQRT_2 },
            charges: &trace.charges[index],
            currents,
        };
        let middle = if currents.is_some() { 2.0 * DIAGONAL } else { DIAGONAL };
        let last = trace.points.last().unwrap_or(&origin.point);
        let mut point = last.clone();
        let is_smooth = !mesh.step(index).at_corner && index >= 2;
        if let Some(before) = is_smooth.then(|| &trace.points[index - 2]) {
            let ratio = middle * width / mesh.step(index - 1).width;
            extrapolate(&mut point.x, &last.x, &before.x, ratio);
        }

        let time = |part: f64| span.begin + (start + part * width) * span.period;
        self.set_history(&leap, None);
        self.solve(time(middle), leap.rate, &mut point, cancel)?;
        let inner = self.solver.charges().to_vec();
        // Kept aside until the second stage has a solution, too.
        let first = std::mem::take(&mut self.capacitances);
        let mut halves = self.first_halves(&leap, &inner, &first, cargo);

        if currents.is_some() {
            let inner = point.x.clone();
            extrapolate(&mut point.x, &last.x, &inner, -1.0 / middle);
        }
        self.set_history(&leap, Some(&inner));
        self.solve(time(1.0), leap.rate, &mut point, cancel)?;
        let charges = self.solver.charges().to_vec();
        // `d h f(x)`, from the equation that has just been solved.
        let flow: Vec<f64> = (0..charges.len())
            .map(|row| {
                let start = leap.charges[row];
                start - leap.weight * (start - inner[row]) - charges[row]
            })
            .collect();
        self.second_halves(&leap, &flow, &mut halves, cargo);
        if let Some(drift) = &mut cargo.drift {
            self.add_drift(&leap, mesh, index, drift);
            self.add_rounding(&leap, (index, width), (&point.x, &charges), drift);
        }
        let currents = flow.iter().map(|value| leap.rate * value).collect();
        trace.points.push(point);
        trace.charges.push(charges);
        trace.currents.push(currents);
        Ok(())
    }

    /// The known part of the first stage, or of the second one after `inner`.
    fn set_history(&mut self, leap: &Leap<'_>, inner: Option<&[f64]>) {
        for (row, value) in self.history.iter_mut().enumerate() {
            let start = leap.charges[row];
            let known = match (inner, leap.currents) {
                (Some(inner), _) => start - leap.weight * (start - inner[row]),
                (None, Some(currents)) => start - leap.share * currents[row],
                (None, None) => start,
            };
            *value = -leap.rate * known;
        }
    }

    fn solve(
        &mut self,
        time: f64,
        rate: f64,
        point: &mut Point,
        cancel: &CancelToken,
    ) -> SimResult<()> {
        let stage = Stage { time, rate, history: &self.history };
        self.solver.solve(&stage, point, cancel)?;
        self.capacitances.clear();
        for (&(row, column), &value) in self.topology.entries.iter().zip(self.solver.capacitances())
        {
            if value != 0.0 && !row.is_ground() && !column.is_ground() {
                self.capacitances.push((row.0, column.0, value));
                self.has_charge[row.index()] = true;
            }
        }
        Ok(())
    }

    /// Differentiates the first stage. Returns the change of `q0 - q(y)` for
    /// each column, and leaves the columns as they are.
    fn first_halves(
        &mut self,
        leap: &Leap<'_>,
        inner: &[f64],
        capacitances: &Capacitances,
        cargo: &Cargo<'_>,
    ) -> Vec<Vec<f64>> {
        let drift = cargo.drift.iter().flat_map(|drift| [&drift.column, &drift.rounding.column]);
        let half = |column: &Column| {
            let mut half = column.charges.clone();
            for (row, value) in self.work.iter_mut().enumerate() {
                let mut known = column.charges[row];
                if leap.currents.is_some() {
                    known -= leap.share * column.currents[row];
                }
                known -= column.stretch * (leap.charges[row] - inner[row]);
                *value = leap.rate * known;
            }
            self.solver.solve_linearised(&mut self.work);
            subtract_product(capacitances, &self.work, &mut half);
            half
        };
        cargo.bundle.kept.iter().chain(&cargo.stretched).chain(drift).map(half).collect()
    }

    /// Differentiates the second stage and moves the columns to its end.
    fn second_halves(
        &mut self,
        leap: &Leap<'_>,
        flow: &[f64],
        halves: &mut [Vec<f64>],
        cargo: &mut Cargo<'_>,
    ) {
        let drift = cargo.drift.iter_mut();
        let drift = drift.flat_map(|drift| [&mut drift.column, &mut drift.rounding.column]);
        let columns = cargo.bundle.kept.iter_mut().chain(&mut cargo.stretched).chain(drift);
        for (column, half) in columns.zip(halves) {
            for (row, known) in half.iter_mut().enumerate() {
                *known = column.charges[row] - leap.weight * *known - column.stretch * flow[row];
                column.x[row] = leap.rate * *known;
            }
            self.solver.solve_linearised(&mut column.x);
            column.x[0] = 0.0;
            // What the charge does not take is the current.
            column.charges.clone_from(half);
            subtract_product(&self.capacitances, &column.x, half);
            for (row, rest) in half.iter().enumerate() {
                column.charges[row] -= rest;
                column.currents[row] = leap.rate * rest;
            }
        }
    }

    /// Adds the error of this step. The charge at its end differs from that at
    /// its start by the integral of the current. The step gets this integral
    /// wrong in the third order, and a parabola only in the fourth.
    fn add_drift(&mut self, leap: &Leap<'_>, mesh: &Mesh, index: usize, drift: &mut Drift<'_>) {
        let (nodes, weights) = mesh.quadrature(index);
        let Trace { period, charges, currents, .. } = drift.along;
        let width = mesh.step(index).width;
        let length = width * period;
        let mut defect = vec![0.0; self.work.len()];
        for (row, value) in defect.iter_mut().enumerate().skip(1) {
            let integral: f64 =
                nodes.iter().zip(weights).map(|(&node, weight)| weight * currents[node][row]).sum();
            *value = charges[index + 1][row] - charges[index][row] + length * integral;
        }
        self.add_defect(leap, &defect, &mut drift.column);
        let mut local: f64 = 0.0;
        for row in 1..defect.len() {
            drift.mean[row] += width * drift.column.x[row].abs();
            local = local.max(self.work[row].abs() / drift.allowed[row]);
        }
        drift.local.push(local);
    }

    /// Adds what an error of the charges in this step changes at its end. `work`
    /// then has the change of the solution.
    fn add_defect(&mut self, leap: &Leap<'_>, defect: &[f64], column: &mut Column) {
        self.work.iter_mut().zip(defect).for_each(|(value, defect)| *value = leap.rate * defect);
        self.solver.solve_linearised(&mut self.work);
        self.work[0] = 0.0;
        let mut rest = defect.to_vec();
        subtract_product(&self.capacitances, &self.work, &mut rest);
        for row in 1..rest.len() {
            column.x[row] += self.work[row];
            column.charges[row] += defect[row] - rest[row];
            column.currents[row] += leap.rate * rest[row];
        }
    }

    /// Adds the errors that rounding leaves in the charges after both stages of a
    /// step. They are as good as random.
    fn add_rounding(
        &mut self,
        leap: &Leap<'_>,
        (index, width): (usize, f64),
        (x, charges): (&[f64], &[f64]),
        drift: &mut Drift<'_>,
    ) {
        let conductances = self.solver.conductances();
        // With more digits, the currents have no such errors.
        let share = if self.solver.has_more_digits() { 0.0 } else { leap.share };
        let mut squares = vec![0.0; charges.len()];
        let slots = self.topology.entries.iter().zip(self.solver.capacitances()).zip(conductances);
        let mut add = |row: usize, term: f64| squares[row] += 2.0 * (f64::EPSILON * term).powi(2);
        for ((&(row, column), capacitance), conductance) in slots {
            let place = (row.index(), column.index());
            let entry = capacitance.abs() + share * conductance.abs();
            add(place.0, entry * rounding::factor(self.topology, x, place));
        }
        charges.iter().enumerate().for_each(|(row, &charge)| add(row, charge));
        let Rounding { squares: sums, column, mean } = &mut drift.rounding;
        sums.iter_mut().zip(&squares).for_each(|(sum, square)| *sum += square);
        let defect = |(row, square): (usize, &f64)| {
            rounding::digit(index * squares.len() + row) * square.sqrt()
        };
        let defects: Vec<f64> = squares.iter().enumerate().map(defect).collect();
        self.add_defect(leap, &defects, column);
        // The currents follow from the charges, and get their errors at once.
        let rows = column.currents.iter_mut().zip(&defects).skip(1);
        rows.for_each(|(current, defect)| *current += leap.rate * defect);
        mean.iter_mut().zip(&column.x).for_each(|(sum, x)| *sum += width * x.abs());
    }
}

/// `x = from + ratio (from - before)`.
fn extrapolate(x: &mut [f64], from: &[f64], before: &[f64], ratio: f64) {
    for ((x, from), before) in x.iter_mut().zip(from).zip(before) {
        *x = from + ratio * (from - before);
    }
}

/// `values -= C x`.
fn subtract_product(capacitances: &Capacitances, x: &[f64], values: &mut [f64]) {
    for &(row, column, value) in capacitances {
        values[row as usize] -= value * x[column as usize];
    }
}

fn too_small(time: f64, error: SimError) -> SimError {
    match error {
        SimError::NoConvergence { worst, .. } => SimError::TimestepTooSmall { time, worst },
        other => other,
    }
}

#[cfg(test)]
#[path = "pass_tests.rs"]
mod tests;
