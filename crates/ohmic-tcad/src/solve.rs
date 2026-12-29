//! Static solutions of a device alone, at given voltages of its contacts.

use crate::structure::{
    BASE, Block, Contacts, ELECTRONS, FIRST, HOLES, LAST, POTENTIAL, Point, Row, Structure, Supply,
    Total,
};

/// Steps of the potential in volts below which a solution has been reached. The next step
/// would be smaller by many digits, since Newton iteration converges quadratically.
pub(crate) const SETTLED: f64 = 1e-9;
/// The same for a concentration, relative to it and in units of `UNIT`.
const SETTLED_CARRIERS: f64 = 1e-6;
const FEW_CARRIERS: f64 = 1e-13;
/// The longest step of a potential in one iteration, in volts, and as a share of the voltage.
const LONGEST_STEP: f64 = 1.0;
const LONGEST_SHARE: f64 = 0.1;
/// To what share a concentration may fall in one iteration.
const LARGEST_FALL: f64 = 1e-2;
/// Iterations for the potential at equilibrium, which always get there.
const EQUILIBRIUM_ITERATIONS: u32 = 500;
/// Steps of the voltage on the way from equilibrium to a bias, in volts.
const FIRST_BIAS: f64 = 0.1;
const SMALLEST_BIAS: f64 = 1e-3;
/// How close to a state with too much current the steps end, in volts.
const CLOSE_BIAS: f64 = 5e-3;
/// The greatest base voltage that is applied before the others, in volts. A greater one drives
/// currents that no circuit allows on the way to its solution.
const MOST_FILLING: f64 = 1.5;
/// The growth that finds the largest voltage closely enough, before that falls again.
const GROWTH_AT_PEAK: f64 = 1.1;
/// Factors on the current, where it takes the place of the voltage.
const LARGEST_GROWTH: f64 = 10.0;
const SMALLEST_GROWTH: f64 = 1.05;
const MOST_GROWTHS: u32 = 60;

/// A static state.
#[derive(Clone, Debug)]
pub(crate) struct Bias {
    pub(crate) points: Vec<Point>,
    /// The voltage of each contact, which `points` have only for the first and the last.
    pub(crate) volts: Contacts,
}

/// How a state changes with a step of the voltages: that step, and the one of every node.
struct Change {
    volts: Contacts,
    points: Vec<Point>,
}

/// What flows at a state: through the edge that a device chose, and into the base.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flow {
    edge: usize,
    pub(crate) total: Total,
    pub(crate) supply: Supply,
}

/// The current through an edge and into the base becomes that into each contact.
pub(crate) fn into_contacts(through: f64, base: f64) -> Contacts {
    [through - base, -through, base]
}

/// The largest number without its sign.
pub(crate) fn largest(values: &[f64]) -> f64 {
    values.iter().fold(0.0, |most: f64, value| most.max(value.abs()))
}

pub(crate) fn longest_step(volts: &[f64]) -> f64 {
    LONGEST_STEP.max(LONGEST_SHARE * largest(volts))
}

/// `from + factor * step`.
fn along(from: Contacts, factor: f64, step: Contacts) -> Contacts {
    std::array::from_fn(|contact| from[contact] + factor * step[contact])
}

/// Where the search for a static state ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Newton iterations of one step.
    pub(crate) iterations: u32,
    /// The largest currents into the contacts in A/cm2.
    pub(crate) currents: Contacts,
    /// The edge at which the current through the device is found.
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
    pub(crate) fn settle(&self, state: &mut Bias, limit: u32) -> bool {
        for _ in 0..limit {
            let rows = self.rows(&state.points, state.volts[BASE]);
            let mut steps = residuals(&rows);
            if !solve_rows(&rows, &mut steps) {
                return false;
            }
            let mut has_arrived = true;
            for (point, step) in state.points[1..].iter_mut().zip(&steps) {
                has_arrived &= take_step(point, step, longest_step(&state.volts));
            }
            if has_arrived {
                return true;
            }
        }
        false
    }

    /// The right side for a change of the voltages alone.
    fn push(&self, rows: &[Row], state: &Bias, step: Contacts) -> Vec<Point> {
        let mut right = vec![[0.0; 3]; rows.len()];
        let ends = [(FIRST, 0, 0), (LAST, rows.len() - 1, 2)];
        for (contact, row, block) in ends {
            for (value, slopes) in right[row].iter_mut().zip(&rows[row].slopes[block]) {
                *value -= slopes[POTENTIAL] * step[contact];
            }
        }
        if step[BASE] != 0.0 {
            let supply = self.supply(&state.points, state.volts[BASE]);
            right[supply.node - 1][supply.carrier] -=
                supply.sign() * supply.by_voltage * step[BASE];
        }
        right
    }

    /// The answer of a static state to a small step of the voltages, at rest.
    fn change(&self, rows: &[Row], state: &Bias, step: Contacts) -> Option<Change> {
        let mut steps = self.push(rows, state, step);
        solve_rows(rows, &mut steps).then(|| Change::new(step, steps))
    }

    /// How all nodes answer to a step of the voltages: at rest, and the part that grows with
    /// the angular frequency and leads by a quarter of a period.
    pub(crate) fn response(&self, state: &Bias, step: Contacts) -> Option<[Vec<Point>; 2]> {
        let rows = self.rows(&state.points, state.volts[BASE]);
        let still = self.change(&rows, state, step)?.points;
        let charge = |(at, step): (usize, &Point)| {
            let unit = self.unit_charge(at);
            [0.0, -unit * step[ELECTRONS], -unit * step[HOLES]]
        };
        let inner = &still[1..still.len() - 1];
        let mut moving: Vec<Point> = (1..).zip(inner).map(charge).collect();
        solve_rows(&rows, &mut moving).then(|| [still, Change::new([0.0; 3], moving).points])
    }

    /// The static state at some voltages, by steps from equilibrium. If that fails or takes
    /// more current than `limits` allow, the last state before.
    pub(crate) fn bias(&self, equilibrium: &[Point], volts: Contacts, limits: Limits) -> Bias {
        let start = Bias { points: equilibrium.to_vec(), volts: [0.0; 3] };
        // A base that the other contacts have emptied may stay empty. So it is filled first.
        let mut first = [0.0; 3];
        first[BASE] = volts[BASE];
        let free = Limits { currents: [f64::INFINITY; 3], ..limits };
        if self.fills_base(volts[BASE])
            && volts[BASE].abs() <= MOST_FILLING
            && let Ok(state) = self.approach(start.clone(), first, free)
            && let Ok(reached) = self.approach(state, volts, free)
            && self.is_within(&reached, limits)
        {
            return reached;
        }
        match self.approach(start, volts, limits) {
            Ok(reached) => reached,
            Err(reached) => self.beyond(reached, volts, limits),
        }
    }

    /// The static state at some voltages, by steps from that at others, or the last one before
    /// too much current flows. It is an error if a step must be so short that the current
    /// takes the place of the voltage.
    pub(crate) fn approach(
        &self,
        start: Bias,
        volts: Contacts,
        limits: Limits,
    ) -> Result<Bias, Bias> {
        let begin = start.volts;
        let mut reached = start;
        let length = largest(&along(volts, -1.0, begin));
        if length == 0.0 {
            return Ok(reached);
        }
        let direction = along(volts, -1.0, begin).map(|part| part / length);
        let (mut way, mut step) = (0.0, FIRST_BIAS);
        while way < length {
            let next = if length - way <= step { length } else { way + step };
            let wanted = if next == length { volts } else { along(begin, next, direction) };
            match self.at_voltages(&reached, wanted, limits.iterations) {
                Some(state) if self.is_within(&state, limits) => {
                    reached = state;
                    way = next;
                    step *= 2.0;
                }
                Some(_) if step < CLOSE_BIAS => break,
                None if step < SMALLEST_BIAS => return Err(reached),
                _ => step /= 4.0,
            }
        }
        Ok(reached)
    }

    /// The static state at some voltages from that at others close to them.
    fn at_voltages(&self, from: &Bias, volts: Contacts, iterations: u32) -> Option<Bias> {
        let rows = self.rows(&from.points, from.volts[BASE]);
        let step = along(volts, -1.0, from.volts);
        let mut state = from.clone();
        for (point, step) in state.points.iter_mut().zip(self.change(&rows, from, step)?.points) {
            take_step(point, &step, longest_step(&volts));
        }
        // The contacts take their steps as a whole.
        let last = state.points.len() - 1;
        state.points[0][POTENTIAL] = from.points[0][POTENTIAL] + step[FIRST];
        state.points[last][POTENTIAL] = from.points[last][POTENTIAL] + step[LAST];
        state.volts = volts;
        self.settle(&mut state, iterations).then_some(state)
    }

    /// Goes on from a state where the current rises so steeply that no step of the voltage
    /// is short enough, as at an avalanche breakdown. There the current is given instead.
    /// With more of it the voltage may fall again, so that there is no state at `volts`.
    fn beyond(&self, from: Bias, volts: Contacts, limits: Limits) -> Bias {
        let mut reached = from;
        let mut growth = LARGEST_GROWTH;
        let mut is_falling = false;
        let through = |state: &Bias| self.flow(state, limits.edge).total.current;
        let way = |state: &Bias| largest(&state.volts);
        for _ in 0..MOST_GROWTHS {
            if growth < SMALLEST_GROWTH {
                break;
            }
            let current = through(&reached) * growth;
            if current.abs() > limits.currents[LAST] {
                growth = growth.sqrt();
                continue;
            }
            match self.at_current(&reached, current, volts, limits) {
                Some(state) if way(&state) < largest(&volts) => {
                    let falls = way(&state) < way(&reached);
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
                    let ends = [through(&reached), through(&state)];
                    let is_between = |found: &Bias| {
                        let current = through(found);
                        (current - ends[0]) * (current - ends[1]) <= 0.0
                    };
                    let close = [&state, &reached]
                        .into_iter()
                        .filter_map(|from| self.at_voltages(from, volts, limits.iterations))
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

    /// The static state with a current per cm2 through the edge of `limits`, by Newton
    /// iteration that also finds how far the voltages change along `direction`.
    pub(crate) fn at_current(
        &self,
        from: &Bias,
        current: f64,
        direction: Contacts,
        limits: Limits,
    ) -> Option<Bias> {
        let direction = direction.map(|part| part / largest(&direction));
        let mut state = from.clone();
        for _ in 0..limits.iterations {
            let rows = self.rows(&state.points, state.volts[BASE]);
            let mut steps = residuals(&rows);
            if !solve_rows(&rows, &mut steps) {
                return None;
            }
            let still = Change::new([0.0; 3], steps);
            let by_way = self.change(&rows, &state, direction)?;
            let flow = self.flow(&state, limits.edge);
            let missing = current - flow.total.current - flow.changes(&still.points);
            let rise = missing / flow.changes(&by_way.points);
            if !rise.is_finite() {
                return None;
            }
            let longest = longest_step(&state.volts);
            let rise = rise.clamp(-longest, longest);
            state.volts = along(state.volts, rise, by_way.volts);
            let mut has_arrived = rise.abs() <= SETTLED;
            for ((point, step), slope) in
                state.points.iter_mut().zip(&still.points).zip(&by_way.points)
            {
                let step = std::array::from_fn(|unknown| step[unknown] + rise * slope[unknown]);
                has_arrived &= take_step(point, &step, longest);
            }
            if has_arrived {
                return Some(state);
            }
        }
        None
    }

    /// The currents into the contacts at a state, without their signs.
    fn magnitudes(&self, state: &Bias, edge: usize) -> Contacts {
        let flow = self.flow(state, edge);
        into_contacts(flow.total.current, flow.supply.current).map(f64::abs)
    }

    /// Whether no contact has more current at a state than `limits` allow.
    pub(crate) fn is_within(&self, state: &Bias, limits: Limits) -> bool {
        let currents = self.magnitudes(state, limits.edge);
        currents.iter().zip(limits.currents).all(|(current, most)| *current <= most)
    }

    /// `limits` that allow at least the currents at a state.
    pub(crate) fn at_least(&self, state: &Bias, limits: Limits) -> Limits {
        let mut currents = self.magnitudes(state, limits.edge);
        for (current, most) in currents.iter_mut().zip(limits.currents) {
            *current = current.max(most);
        }
        Limits { currents, ..limits }
    }

    /// The currents at a state.
    pub(crate) fn flow(&self, state: &Bias, edge: usize) -> Flow {
        let total = self.total(edge, &state.points);
        Flow { edge, total, supply: self.supply(&state.points, state.volts[BASE]) }
    }
}

/// What is missing in the equations.
fn residuals(rows: &[Row]) -> Vec<Point> {
    rows.iter().map(|row| row.value.map(|value| -value)).collect()
}

impl Change {
    /// The step of all nodes from that of the inner ones.
    fn new(volts: Contacts, inner: Vec<Point>) -> Self {
        let mut points = vec![[volts[FIRST], 0.0, 0.0]];
        points.extend(inner);
        points.push([volts[LAST], 0.0, 0.0]);
        Self { volts, points }
    }
}

impl Flow {
    /// How the current through the edge changes if the nodes move by `steps`.
    pub(crate) fn changes(&self, steps: &[Point]) -> f64 {
        let ends = self.total.current_by.iter().zip(&steps[self.edge..]);
        ends.map(|(slopes, step)| dot(slopes, step)).sum()
    }

    /// The same for its displacement charge.
    pub(crate) fn displaces(&self, steps: &[Point]) -> f64 {
        self.total.charge_slope * (steps[self.edge][POTENTIAL] - steps[self.edge + 1][POTENTIAL])
    }

    /// The same for the current into the base, whose voltage changes by `voltage`.
    pub(crate) fn supplies(&self, steps: &[Point], voltage: f64) -> f64 {
        let Supply { node, carrier, by_voltage, by_potential, by_carrier, .. } = self.supply;
        let step = &steps[node];
        by_voltage * voltage + by_potential * step[POTENTIAL] + by_carrier * step[carrier]
    }
}

pub(crate) fn dot(a: &Point, b: &Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Adds a step to the unknowns of a node, shortened if the potential moves more than `longest`. Returns whether it
/// was so small that a solution has been reached.
pub(crate) fn take_step(point: &mut Point, step: &Point, longest: f64) -> bool {
    let mut is_small = step[POTENTIAL].abs() <= SETTLED;
    point[POTENTIAL] += step[POTENTIAL].clamp(-longest, longest);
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

#[cfg(test)]
#[path = "transistor_tests.rs"]
mod transistor_tests;
