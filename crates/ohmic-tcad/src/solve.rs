//! Static solutions of a device alone, at given voltages of its contacts.

use crate::structure::{Block, ELECTRONS, HOLES, POTENTIAL, Point, Row, Structure, Total};

/// Steps of the potential in volts below which a solution has been reached. The next step
/// would be smaller by many digits, since Newton iteration converges quadratically.
const SETTLED: f64 = 1e-9;
/// The same for a concentration, relative to it and in units of `UNIT`.
const SETTLED_CARRIERS: f64 = 1e-6;
const FEW_CARRIERS: f64 = 1e-13;
/// The longest step of a potential in one iteration, in volts.
const LONGEST_STEP: f64 = 1.0;
/// To what share a concentration may fall in one iteration.
const LARGEST_FALL: f64 = 1e-2;
/// Iterations for the potential at equilibrium, which always get there.
const EQUILIBRIUM_ITERATIONS: u32 = 500;
/// Steps of the voltage on the way from equilibrium to a bias, in volts.
const FIRST_BIAS: f64 = 0.1;
const SMALLEST_BIAS: f64 = 1e-3;
/// How close to a state with too much current the steps end, in volts.
const CLOSE_BIAS: f64 = 5e-3;
/// The growth that finds the largest voltage closely enough, before that falls again.
const GROWTH_AT_PEAK: f64 = 1.1;
/// Factors on the current, where it takes the place of the voltage.
const LARGEST_GROWTH: f64 = 10.0;
const SMALLEST_GROWTH: f64 = 1.05;
const MOST_GROWTHS: u32 = 60;

/// A state of all nodes and the voltage from the first to the last contact.
#[derive(Clone, Debug)]
pub(crate) struct Bias {
    pub(crate) points: Vec<Point>,
    pub(crate) voltage: f64,
}

/// Where the search for a static state ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Newton iterations of one step.
    pub(crate) iterations: u32,
    /// The largest current in A/cm2, and the edge at which it is found.
    pub(crate) current: f64,
    pub(crate) edge: usize,
}

/// `left - matrix * right`.
fn less_product(left: &mut Block, matrix: &Block, right: &Block) {
    for (row, factors) in left.iter_mut().zip(matrix) {
        for (factor, terms) in factors.iter().zip(right) {
            for (value, term) in row.iter_mut().zip(terms) {
                *value -= factor * term;
            }
        }
    }
}

/// Solves `matrix * x = right` for the columns of `right` and for `vector`, in place, by
/// elimination with row exchanges. Returns whether the matrix is regular.
fn solve_block(mut matrix: Block, right: &mut Block, vector: &mut Point) -> bool {
    for column in 0..3 {
        let size = |row: &usize| matrix[*row][column].abs();
        let pivot = (column..3).max_by(|a, b| size(a).total_cmp(&size(b))).unwrap_or(column);
        if size(&pivot) == 0.0 || !matrix[pivot][column].is_finite() {
            return false;
        }
        matrix.swap(column, pivot);
        right.swap(column, pivot);
        vector.swap(column, pivot);
        for row in (0..3).filter(|row| *row != column) {
            let factor = matrix[row][column] / matrix[column][column];
            for at in 0..3 {
                matrix[row][at] -= factor * matrix[column][at];
                right[row][at] -= factor * right[column][at];
            }
            vector[row] -= factor * vector[column];
        }
    }
    for row in 0..3 {
        let pivot = matrix[row][row];
        right[row].iter_mut().for_each(|value| *value /= pivot);
        vector[row] /= pivot;
    }
    true
}

/// Solves the linear equations of `rows` for a right side, which the solution replaces.
/// Returns whether that is possible.
pub(crate) fn solve_rows(rows: &[Row], right: &mut [Point]) -> bool {
    let mut upper: Vec<Block> = Vec::with_capacity(rows.len());
    for (at, row) in rows.iter().enumerate() {
        let [left, mut middle, mut next] = row.slopes;
        if let (Some(above), Some(before)) = (upper.last(), at.checked_sub(1)) {
            less_product(&mut middle, &left, above);
            let known = right[before];
            for (value, factors) in right[at].iter_mut().zip(&left) {
                *value -= factors.iter().zip(&known).map(|(a, b)| a * b).sum::<f64>();
            }
        }
        if !solve_block(middle, &mut next, &mut right[at]) {
            return false;
        }
        upper.push(next);
    }
    for at in (0..rows.len().saturating_sub(1)).rev() {
        let known = right[at + 1];
        for (value, factors) in right[at].iter_mut().zip(&upper[at]) {
            *value -= factors.iter().zip(&known).map(|(a, b)| a * b).sum::<f64>();
        }
    }
    right.iter().flatten().all(|value| value.is_finite())
}

impl Structure {
    /// The state without any voltage, or nothing if there is none.
    pub(crate) fn equilibrium(&self) -> Option<Vec<Point>> {
        let mut points: Vec<Point> = (0..self.len()).map(|at| self.neutral(at)).collect();
        for _ in 0..EQUILIBRIUM_ITERATIONS {
            let steps = self.equilibrium_step(&points);
            let largest = steps.iter().fold(0.0, |most: f64, step| most.max(step.abs()));
            if !largest.is_finite() {
                return None;
            }
            for (at, step) in (1..).zip(&steps) {
                // The carriers grow with the exponential, so far steps count logarithmically.
                let volts = self.thermal_voltage;
                let step = step.signum() * volts * (step.abs() / volts).ln_1p();
                points[at] = self.at_equilibrium(at, points[at][POTENTIAL] + step);
            }
            if largest < SETTLED {
                return Some(points);
            }
        }
        None
    }

    /// Newton steps of the inner potentials, with carriers that follow at once.
    fn equilibrium_step(&self, points: &[Point]) -> Vec<f64> {
        let inner = self.len() - 2;
        let (mut upper, mut steps) = (Vec::with_capacity(inner), Vec::with_capacity(inner));
        let (mut factor, mut step) = (0.0, 0.0);
        for at in 1..=inner {
            let (value, [left, middle, right], by_charge) = self.poisson(at, points);
            let left = if at == 1 { 0.0 } else { left };
            let carriers = points[at][ELECTRONS] + points[at][HOLES];
            let pivot = middle - by_charge * carriers / self.thermal_voltage - left * factor;
            factor = right / pivot;
            step = (-value - left * step) / pivot;
            upper.push(factor);
            steps.push(step);
        }
        for at in (0..inner.saturating_sub(1)).rev() {
            steps[at] -= upper[at] * steps[at + 1];
        }
        steps
    }

    /// Newton iteration from a guess, whose contacts have the right values. Returns whether
    /// a solution was found, which then replaces the guess.
    pub(crate) fn settle(&self, points: &mut [Point], limit: u32) -> bool {
        for _ in 0..limit {
            let rows = self.rows(points);
            let mut steps: Vec<Point> =
                rows.iter().map(|row| row.value.map(|value| -value)).collect();
            if !solve_rows(&rows, &mut steps) {
                return false;
            }
            let mut has_arrived = true;
            for (point, step) in points[1..].iter_mut().zip(&steps) {
                has_arrived &= take_step(point, step);
            }
            if has_arrived {
                return true;
            }
        }
        false
    }

    /// What a static state becomes to first order when the potential of the first contact
    /// rises by `step`.
    fn moved(&self, points: &[Point], step: f64) -> Option<Vec<Point>> {
        let rows = self.rows(points);
        let mut steps = vec![[0.0; 3]; rows.len()];
        steps[0] = rows[0].slopes[0].map(|equation| -equation[POTENTIAL] * step);
        if !solve_rows(&rows, &mut steps) {
            return None;
        }
        let mut points = points.to_vec();
        points[0][POTENTIAL] += step;
        for (point, step) in points[1..].iter_mut().zip(&steps) {
            take_step(point, step);
        }
        Some(points)
    }

    /// How all nodes answer to a voltage of 1 V at the first contact: at rest, and the part
    /// that grows with the angular frequency and leads by a quarter of a period.
    pub(crate) fn response(&self, points: &[Point]) -> Option<[Vec<Point>; 2]> {
        let rows = self.rows(points);
        let mut still = vec![[0.0; 3]; rows.len()];
        still[0] = rows[0].slopes[0].map(|equation| -equation[POTENTIAL]);
        let mut is_regular = solve_rows(&rows, &mut still);
        let charge = |(at, step): (usize, &Point)| {
            let unit = self.unit_charge(at);
            [0.0, -unit * step[ELECTRONS], -unit * step[HOLES]]
        };
        let mut moving: Vec<Point> = (1..).zip(&still).map(charge).collect();
        is_regular &= solve_rows(&rows, &mut moving);
        let with_contacts = |first: f64, inner: Vec<Point>| {
            let mut all = vec![[first, 0.0, 0.0]];
            all.extend(inner);
            all.push([0.0; 3]);
            all
        };
        is_regular.then(|| [with_contacts(1.0, still), with_contacts(0.0, moving)])
    }

    /// The static state at a voltage from the first to the last contact, by steps from
    /// equilibrium. If that fails or takes more current than `limits` allow, the last state
    /// before.
    pub(crate) fn bias(&self, equilibrium: &[Point], voltage: f64, limits: Limits) -> Bias {
        let mut reached = Bias { points: equilibrium.to_vec(), voltage: 0.0 };
        let mut step = FIRST_BIAS;
        while reached.voltage != voltage {
            let left = voltage - reached.voltage;
            let next =
                if left.abs() <= step { voltage } else { reached.voltage + step * left.signum() };
            match self.at_voltage(&reached, next, limits.iterations) {
                Some(state) if self.current(&state.points, limits.edge).abs() <= limits.current => {
                    reached = state;
                    step *= 2.0;
                }
                Some(_) if step < CLOSE_BIAS => break,
                None if step < SMALLEST_BIAS => {
                    return self.beyond(reached, voltage, limits);
                }
                _ => step /= 4.0,
            }
        }
        reached
    }

    /// The static state at a voltage from that at one close to it.
    fn at_voltage(&self, from: &Bias, voltage: f64, iterations: u32) -> Option<Bias> {
        let mut points = self.moved(&from.points, voltage - from.voltage)?;
        self.settle(&mut points, iterations).then_some(Bias { points, voltage })
    }

    /// Goes on from a state where the current rises so steeply that no step of the voltage
    /// is short enough, as at an avalanche breakdown. There the current is given instead.
    /// With more of it the voltage may fall again, so that there is no state at `voltage`.
    fn beyond(&self, from: Bias, voltage: f64, limits: Limits) -> Bias {
        let mut reached = from;
        let mut growth = LARGEST_GROWTH;
        let mut is_falling = false;
        for _ in 0..MOST_GROWTHS {
            if growth < SMALLEST_GROWTH {
                break;
            }
            let current = self.current(&reached.points, limits.edge) * growth;
            if current.abs() > limits.current {
                growth = growth.sqrt();
                continue;
            }
            match self.at_current(&reached, current, limits) {
                Some(state) if state.voltage.abs() < voltage.abs() => {
                    let falls = state.voltage.abs() < reached.voltage.abs();
                    if falls && !is_falling && growth > GROWTH_AT_PEAK {
                        // The voltage has a peak on the way, which may be high enough.
                        growth = growth.sqrt();
                        continue;
                    }
                    is_falling = falls;
                    reached = state;
                    growth = (growth * growth).min(LARGEST_GROWTH);
                }
                Some(state) => {
                    // The state lies between these two. Others with this voltage may have
                    // far more current.
                    let ends = [&reached, &state].map(|end| self.current(&end.points, limits.edge));
                    let is_between = |found: &Bias| {
                        let current = self.current(&found.points, limits.edge);
                        (current - ends[0]) * (current - ends[1]) <= 0.0
                    };
                    let close = [&state, &reached]
                        .into_iter()
                        .filter_map(|from| self.at_voltage(from, voltage, limits.iterations))
                        .find(is_between);
                    if let Some(found) = close {
                        return found;
                    }
                    growth = growth.sqrt();
                }
                None => growth = growth.sqrt(),
            }
        }
        reached
    }

    /// The static state with a current per cm2, by Newton iteration that also finds the
    /// voltage.
    pub(crate) fn at_current(&self, from: &Bias, current: f64, limits: Limits) -> Option<Bias> {
        let Bias { mut points, mut voltage } = from.clone();
        for _ in 0..limits.iterations {
            let rows = self.rows(&points);
            let mut steps: Vec<Point> =
                rows.iter().map(|row| row.value.map(|value| -value)).collect();
            let mut by_voltage = vec![[0.0; 3]; rows.len()];
            by_voltage[0] = rows[0].slopes[0].map(|equation| -equation[POTENTIAL]);
            if !solve_rows(&rows, &mut steps) || !solve_rows(&rows, &mut by_voltage) {
                return None;
            }
            let total = self.total(limits.edge, &points);
            let missing = current - total.current - total.change(limits.edge, 0.0, &steps);
            let rise = missing / total.change(limits.edge, 1.0, &by_voltage);
            if !rise.is_finite() {
                return None;
            }
            let rise = rise.clamp(-LONGEST_STEP, LONGEST_STEP);
            points[0][POTENTIAL] += rise;
            voltage += rise;
            let mut has_arrived = rise.abs() <= SETTLED;
            for ((point, step), slope) in points[1..].iter_mut().zip(&steps).zip(&by_voltage) {
                let step = std::array::from_fn(|unknown| step[unknown] + rise * slope[unknown]);
                has_arrived &= take_step(point, &step);
            }
            if has_arrived {
                return Some(Bias { points, voltage });
            }
        }
        None
    }

    fn current(&self, points: &[Point], edge: usize) -> f64 {
        self.total(edge, points).current
    }
}

impl Total {
    /// How the current through `edge` changes if the potential of the first contact rises
    /// by `first` and the inner nodes move by `steps`.
    fn change(&self, edge: usize, first: f64, steps: &[Point]) -> f64 {
        let step = |node: usize| match node.checked_sub(1) {
            None => [first, 0.0, 0.0],
            Some(inner) => steps.get(inner).copied().unwrap_or_default(),
        };
        let ends = self.current_by.iter().zip([step(edge), step(edge + 1)]);
        ends.flat_map(|(slopes, step)| {
            slopes.iter().zip(step).map(|(a, b)| a * b).collect::<Vec<_>>()
        })
        .sum()
    }
}

/// Adds a step to the unknowns of a node, shortened if it is too long. Returns whether it
/// was so small that a solution has been reached.
fn take_step(point: &mut Point, step: &Point) -> bool {
    let mut is_small = step[POTENTIAL].abs() <= SETTLED;
    point[POTENTIAL] += step[POTENTIAL].clamp(-LONGEST_STEP, LONGEST_STEP);
    for carrier in [ELECTRONS, HOLES] {
        let next = point[carrier] + step[carrier];
        is_small &= step[carrier].abs() <= SETTLED_CARRIERS * next.abs() + FEW_CARRIERS;
        point[carrier] = next.max(LARGEST_FALL * point[carrier]);
    }
    is_small
}

#[cfg(test)]
#[path = "solve_tests.rs"]
mod tests;
