//! One transistor between four nodes, without the engine.

use std::path::PathBuf;

use ohmic_device::{Circuit, EvalContext, NoiseSource, Stamps, UnknownInfo, UnknownKind};

/// Distance between the points of finite differences, in volts.
const STEP: f64 = 2e-5;

/// Whether `value` is `expected` to `relative`, or to `floor` if that is more.
pub(crate) fn assert_near(what: &str, value: f64, expected: f64, relative: f64, floor: f64) {
    let allowed = (relative * expected.abs()).max(floor);
    assert!((value - expected).abs() <= allowed, "{what}: {value:e}, not {expected:e}");
}

/// What a transistor adds at one solution. Matrices are by row and column,
/// ground included.
pub(crate) struct Loads {
    pub(crate) f: Vec<f64>,
    pub(crate) q: Vec<f64>,
    pub(crate) g: Vec<Vec<f64>>,
    pub(crate) c: Vec<Vec<f64>>,
    state: Vec<f64>,
    limited: bool,
}

/// A transistor whose terminals are the first unknowns: drain, gate, source,
/// bulk and what a transistor on an insulator has more. Internal nodes follow.
pub(crate) struct Transistor {
    circuit: Circuit,
    terminals: usize,
    /// Rounding error of the currents in ampere that the finite differences allow.
    pub(crate) rounding: f64,
}

impl Transistor {
    /// Loads `M1 d g s b n <instance>` with `.model n <card>`. An error is the
    /// text of the first message.
    pub(crate) fn load(instance: &str, card: &str) -> Result<Self, String> {
        Self::with(instance, card, "")
    }

    /// The same with more statements, such as `.temp 100`.
    pub(crate) fn with(instance: &str, card: &str, more: &str) -> Result<Self, String> {
        Self::between("d g s b", instance, card, more)
    }

    /// The same between other `nodes`.
    pub(crate) fn between(
        nodes: &str,
        instance: &str,
        card: &str,
        more: &str,
    ) -> Result<Self, String> {
        let text = format!("title\nM1 {nodes} n {instance}\n.model n {card}\n{more}\n");
        let terminals = nodes.split_whitespace().count();
        let loaded = ohmic_circuit::load(PathBuf::from("/nowhere/test.cir"), text, &[]);
        match loaded.deck {
            Some(deck) => Ok(Self { circuit: deck.circuit, terminals, rounding: 0.0 }),
            None => Err(loaded.diagnostics.first().map_or(String::new(), |d| d.message.clone())),
        }
    }

    /// The warnings of the same statements as in [`Self::load`].
    pub(crate) fn warnings(instance: &str, card: &str) -> Vec<String> {
        let text = format!("title\nM1 d g s b n {instance}\n.model n {card}\n");
        let loaded = ohmic_circuit::load(PathBuf::from("/nowhere/test.cir"), text, &[]);
        loaded.diagnostics.into_iter().map(|diagnostic| diagnostic.message).collect()
    }

    /// Number of unknowns, ground included.
    pub(crate) fn size(&self) -> usize {
        self.circuit.topology.unknowns.len()
    }

    /// Evaluates at `x`, starting from the voltages that `state` remembers.
    fn step(&self, x: &[f64], state: Option<&[f64]>) -> Loads {
        self.evaluate(x, state, false)
    }

    fn evaluate(&self, x: &[f64], state: Option<&[f64]>, small_signal: bool) -> Loads {
        let topology = &self.circuit.topology;
        let (size, slots) = (self.size(), topology.entries.len());
        let zeros = vec![0.0; topology.states];
        let before = state.unwrap_or(&zeros);
        let cx = EvalContext {
            x,
            state: before,
            accepted: state,
            time: 0.0,
            slow_time: None,
            transient: false,
            first_iteration: state.is_none(),
            from_initial_conditions: false,
            small_signal,
            at_rest: false,
            gmin: self.circuit.options.gmin,
            source_scale: 1.0,
            drives: &[],
        };
        let (mut f, mut q) = (vec![0.0; size], vec![0.0; size]);
        let (mut g, mut c) = (vec![0.0; slots], vec![0.0; slots]);
        let mut charges = vec![0.0; topology.charges];
        let mut charge_slopes = vec![0.0; topology.charge_slopes.len()];
        let mut next_state = before.to_vec();
        let mut out = Stamps {
            f: &mut f,
            q: &mut q,
            g: &mut g,
            c: &mut c,
            charges: &mut charges,
            charge_slopes: &mut charge_slopes,
            next_state: &mut next_state,
            limited: false,
            details: None,
        };
        self.circuit.batches.iter().for_each(|batch| batch.eval(&cx, &mut out));
        let limited = out.limited;
        let dense = |values: &[f64]| {
            let mut matrix = vec![vec![0.0; size]; size];
            for ((row, column), value) in topology.entries.iter().zip(values) {
                matrix[row.index()][column.index()] += value;
            }
            matrix
        };
        Loads { g: dense(&g), c: dense(&c), f, q, state: next_state, limited }
    }

    /// What the transistor adds at `x`, once no voltage is limited any more.
    pub(crate) fn at(&self, x: &[f64]) -> Loads {
        let mut loads = self.step(x, None);
        for _ in 0..1000 {
            loads = self.step(x, Some(&loads.state));
            if !loads.limited {
                return loads;
            }
        }
        panic!("limiting never ends at {x:?}");
    }

    /// The solution with these voltages at drain, gate, source and bulk, and
    /// what the transistor adds there. The currents into the terminals are
    /// `f[1..5]`, their charges `q[1..5]`.
    pub(crate) fn solve(&self, terminals: [f64; 4]) -> (Vec<f64>, Loads) {
        self.settle(&terminals)
    }

    /// The same for any number of terminals.
    pub(crate) fn settle(&self, terminals: &[f64]) -> (Vec<f64>, Loads) {
        assert_eq!(terminals.len(), self.terminals);
        let inside = 1 + self.terminals;
        let mut x = vec![0.0; self.size()];
        x[1..inside].copy_from_slice(terminals);
        // An internal node starts at the terminal it is most likely behind. The contact
        // of the body is the fifth one of a transistor on an insulator.
        for (at, unknown) in self.circuit.topology.unknowns.iter().enumerate().skip(inside) {
            let near =
                ["#drain", "#gate", "#source", "#b"].iter().position(|n| unknown.name.contains(n));
            let near = near.map(|near| if near == 3 { (self.terminals - 1).min(4) } else { near });
            x[at] = near.map_or(0.0, |terminal| terminals[terminal]);
        }
        let mut loads = self.at(&x);
        for _ in 0..100 {
            let change = solve(&loads.g, &loads.f, inside);
            x[inside..].iter_mut().zip(&change).for_each(|(volts, step)| *volts -= step);
            loads = self.at(&x);
            if change.iter().all(|step| step.abs() < 1e-13) {
                return (x, loads);
            }
        }
        panic!("the internal nodes do not converge at {terminals:?}");
    }

    /// Real and imaginary part of the current into every terminal by the
    /// voltage of terminal `driven` (1 to 4), at `omega` radians per second.
    pub(crate) fn admittance(
        &self,
        terminals: [f64; 4],
        driven: usize,
        omega: f64,
    ) -> [[f64; 2]; 4] {
        self.response(&terminals, driven, omega).try_into().unwrap()
    }

    /// The same for any number of terminals.
    pub(crate) fn response(&self, terminals: &[f64], driven: usize, omega: f64) -> Vec<[f64; 2]> {
        let (x, at_rest) = self.settle(terminals);
        let Loads { g, c, .. } = self.evaluate(&x, Some(&at_rest.state), true);
        // Internal unknowns: the real parts, then the imaginary parts.
        let inner = 1 + self.terminals..self.size();
        let row = |row: usize, signs: [f64; 2], first: &[Vec<f64>], second: &[Vec<f64>]| {
            let real = inner.clone().map(|column| signs[0] * first[row][column]);
            real.chain(inner.clone().map(|column| signs[1] * second[row][column])).collect()
        };
        let susceptance: Vec<Vec<f64>> =
            c.iter().map(|row| row.iter().map(|farads| omega * farads).collect()).collect();
        let real = |at| row(at, [1.0, -1.0], &g, &susceptance);
        let imaginary = |at| row(at, [1.0, 1.0], &susceptance, &g);
        let matrix: Vec<Vec<f64>> =
            inner.clone().map(real).chain(inner.clone().map(imaginary)).collect();
        let right: Vec<f64> = inner
            .clone()
            .map(|at| -g[at][driven])
            .chain(inner.clone().map(|at| -susceptance[at][driven]))
            .collect();
        let inside = solve(&matrix, &right, 0);
        let sum = |row: Vec<f64>| row.iter().zip(&inside).map(|(a, b)| a * b).sum::<f64>();
        let of = |at: usize| {
            [g[at][driven] + sum(real(at)), susceptance[at][driven] + sum(imaginary(at))]
        };
        (1..=self.terminals).map(of).collect()
    }

    /// The noise sources with these voltages at drain, gate, source and bulk.
    pub(crate) fn noise(&self, terminals: [f64; 4]) -> Vec<NoiseSource> {
        let mut sources = Vec::new();
        self.at_rest(terminals, |cx| {
            self.circuit.batches.iter().for_each(|batch| batch.noise(cx, &mut sources));
        });
        sources
    }

    /// What `@m1[name]` is with these voltages at drain, gate, source and bulk.
    pub(crate) fn query(&self, terminals: [f64; 4], name: &str) -> Option<f64> {
        let mut value = None;
        self.at_rest(terminals, |cx| {
            value = self.circuit.batches.iter().find_map(|batch| batch.query("m1", name, cx));
        });
        value
    }

    /// Calls `ask` with the solution for these voltages.
    fn at_rest(&self, terminals: [f64; 4], ask: impl FnOnce(&EvalContext<'_>)) {
        let (x, loads) = self.solve(terminals);
        ask(&EvalContext {
            x: &x,
            state: &loads.state,
            accepted: Some(&loads.state),
            time: 0.0,
            slow_time: None,
            transient: false,
            first_iteration: false,
            from_initial_conditions: false,
            small_signal: true,
            at_rest: false,
            gmin: self.circuit.options.gmin,
            source_scale: 1.0,
            drives: &[],
        });
    }

    /// Changes a parameter. Returns whether there is one with this name.
    pub(crate) fn set(&mut self, name: &str, value: f64) -> bool {
        self.circuit.batches.iter_mut().any(|batch| batch.set_parameter("m1", name, value).unwrap())
    }

    /// Whether a parameter can take this value.
    pub(crate) fn can_set(&mut self, name: &str, value: f64) -> bool {
        let batches = &mut self.circuit.batches;
        batches.iter_mut().all(|batch| batch.set_parameter("m1", name, value).is_ok())
    }

    /// Checks at `count` random solutions that the matrices are the
    /// derivatives of the currents and charges, and that both add up to zero.
    pub(crate) fn check(&self, count: usize) {
        self.check_with(count, true);
    }

    /// The same, without the sums unless `are_closed`.
    pub(crate) fn check_with(&self, count: usize, are_closed: bool) {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for _ in 0..count {
            let mut x: Vec<f64> = (0..self.size()).map(|_| random.voltage()).collect();
            x[0] = 0.0;
            let here = self.at(&x);
            if are_closed {
                self.check_sums(&here, &x);
            }
            (1..self.size()).for_each(|column| self.check_column(&here, &x, column));
        }
    }

    fn check_sums(&self, here: &Loads, x: &[f64]) {
        let is_heat = |unknown: &UnknownInfo| ["t", "m1#temp"].contains(&unknown.name.as_str());
        let heated = self.circuit.topology.unknowns.iter().any(is_heat);
        for (what, values) in [("currents", &here.f), ("charges", &here.q)] {
            let nodes = self.circuit.topology.unknowns.iter().zip(values);
            let nodes = nodes.filter(|(unknown, _)| unknown.kind == UnknownKind::Voltage);
            // The node of the temperature exchanges with ground alone.
            let nodes =
                nodes.filter(|(unknown, _)| !heated || !is_heat(unknown) && unknown.name != "0");
            // Delayed charges that are unknowns have equations of their own.
            let is_charge = |name: &str| ["m1#channel", "m1#bulk"].contains(&name);
            let nodes = nodes.filter(|(unknown, _)| !is_charge(&unknown.name));
            let (sum, size) = nodes.fold((0.0, 0.0), |(sum, size): (f64, f64), (_, value)| {
                (sum + value, size + value.abs())
            });
            assert!(sum.abs() <= 1e-12 * size, "the {what} add up to {sum:e} at {x:?}");
        }
    }

    fn check_column(&self, here: &Loads, x: &[f64], column: usize) {
        let points = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|factor| {
            let mut moved = x.to_vec();
            moved[column] += factor * STEP;
            self.step(&moved, Some(&here.state))
        });
        let slope = |v: [f64; 5]| (v[0] - 8.0 * v[1] + 8.0 * v[3] - v[4]) / (12.0 * STEP);
        // Where a derivative has a corner, its second difference bounds the error.
        let bend = |v: [f64; 5]| (v[0] - 2.0 * v[2] + v[4]).abs();
        for row in 1..self.size() {
            let sides: [(&str, Side, Matrix); 2] = [
                ("f", |loads| &loads.f, |loads| &loads.g),
                ("q", |loads| &loads.q, |loads| &loads.c),
            ];
            for ((what, values, matrix), least) in sides.into_iter().zip([1e-24, 1e-28]) {
                let line = &matrix(here)[row];
                let estimate = slope(points.each_ref().map(|loads| values(loads)[row]));
                let corner = bend(points.each_ref().map(|loads| matrix(loads)[row][column]));
                let largest = line.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
                let rounding = if what == "f" { self.rounding } else { 0.0 };
                let noise = (1e-13 * values(here)[row].abs() + rounding) / STEP;
                let allowed = noise + 1e-5 * largest + corner + least;
                assert!(
                    (line[column] - estimate).abs() <= allowed,
                    "d{what}[{row}]/dx[{column}] = {:e}, but differences give {estimate:e} at {x:?}",
                    line[column],
                );
            }
        }
    }
}

/// Selects `f` or `q`, and `g` or `c`.
type Side = fn(&Loads) -> &Vec<f64>;
type Matrix = fn(&Loads) -> &Vec<Vec<f64>>;

/// Solves the equations and unknowns from `first` on, by elimination with pivots.
fn solve(matrix: &[Vec<f64>], right: &[f64], first: usize) -> Vec<f64> {
    let rows = matrix.iter().zip(right).skip(first);
    let mut rows: Vec<Vec<f64>> =
        rows.map(|(row, value)| row[first..].iter().chain([value]).copied().collect()).collect();
    let size = rows.len();
    for column in 0..size {
        let pivot = (column..size)
            .max_by(|&a, &b| rows[a][column].abs().total_cmp(&rows[b][column].abs()))
            .unwrap();
        rows.swap(column, pivot);
        let chosen = rows[column].clone();
        for (_, row) in rows.iter_mut().enumerate().filter(|(at, _)| *at != column) {
            let factor = row[column] / chosen[column];
            row.iter_mut().zip(&chosen).for_each(|(value, above)| *value -= factor * above);
        }
    }
    (0..size).map(|at| rows[at][size] / rows[at][at]).collect()
}

/// A generator of voltages: xorshift, so that every run has the same ones.
struct Random(u64);

impl Random {
    /// Mostly within 1.5 V, sometimes within 5 V.
    fn voltage(&mut self) -> f64 {
        let mut next = || {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        };
        let range = if next() < 0.8 { 1.5 } else { 5.0 };
        range * (2.0 * next() - 1.0)
    }
}

/// The checks themselves, on a model that is known to pass them.
#[test]
fn level_1_passes_the_checks() {
    let options = ".options moscharge=conserving";
    let nmos = "nmos vto=0.6 kp=50u gamma=0.5 lambda=0.03 tox=20n cj=0.2m cgso=0.2n rd=30 rs=20";
    let size = "w=20u l=2u ad=40p as=30p";
    let transistor = Transistor::with(size, nmos, options).unwrap();
    assert_eq!(transistor.size(), 7);
    transistor.check(200);
    // At vds = 0 nothing flows, and with 1 V on the drain the resistors lie in series.
    let (_, rest) = transistor.solve([0.0, 2.0, 0.0, 0.0]);
    assert!(rest.f[1].abs() < 1e-15);
    let (x, loads) = transistor.solve([1.0, 2.0, 0.0, 0.0]);
    let current = loads.f[1];
    assert!(current > 1e-5 && (loads.f[3] + current).abs() < 1e-8 * current);
    assert!(((1.0 - x[5]) - 30.0 * current).abs() < 1e-9);
}
