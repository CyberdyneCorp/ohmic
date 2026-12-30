//! A small dense simulator: just enough to exercise the models.

use num_complex::Complex64;
use ohmic_base::SimResult;
use ohmic_device::{
    DeviceBatch, ElementSpec, EvalContext, NoiseSource, Options, Stamps, Topology, UnknownKind,
};
use ohmic_models::build;

use crate::deck::Deck;

/// What the devices add at one solution.
#[derive(Clone, Debug)]
pub(crate) struct Loads {
    pub(crate) f: Vec<f64>,
    pub(crate) q: Vec<f64>,
    /// Dense, by row and column, ground included.
    pub(crate) g: Vec<Vec<f64>>,
    pub(crate) c: Vec<Vec<f64>>,
    pub(crate) state: Vec<f64>,
    pub(crate) limited: bool,
}

/// Where and when to evaluate.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment {
    pub(crate) time: f64,
    pub(crate) transient: bool,
    pub(crate) first_iteration: bool,
    pub(crate) source_scale: f64,
}

/// An operating point.
pub(crate) const STATIC: Moment =
    Moment { time: 0.0, transient: false, first_iteration: false, source_scale: 1.0 };

/// Names of internal unknowns that are no voltages of the circuit.
const DELAYED: [&str; 3] = ["#phase", "_average", "#loss"];

/// A built circuit.
pub(crate) struct Circuit {
    pub(crate) devices: Vec<Box<dyn DeviceBatch>>,
    pub(crate) topology: Topology,
    pub(crate) options: Options,
}

/// A converged operating point.
#[derive(Clone, Debug)]
pub(crate) struct Solution {
    pub(crate) x: Vec<f64>,
    pub(crate) state: Vec<f64>,
}

impl Circuit {
    /// Builds a deck at 27 °C.
    pub(crate) fn new(deck: &str) -> Self {
        Self::at(deck, 27.0)
    }

    /// Builds a deck at a temperature in degrees Celsius.
    pub(crate) fn at(deck: &str, celsius: f64) -> Self {
        let options = Options { temperature: celsius + 273.15, ..Options::default() };
        Self::from_deck(Deck::parse(deck), options).unwrap()
    }

    pub(crate) fn from_deck(deck: Deck, options: Options) -> SimResult<Self> {
        Self::from_elements(&deck.elements, deck.layout, options)
    }

    pub(crate) fn from_elements(
        elements: &[ElementSpec],
        mut layout: ohmic_device::CircuitLayout,
        options: Options,
    ) -> SimResult<Self> {
        let devices = build(elements, &options, &mut layout, &mut Vec::new())?;
        Ok(Self { devices, topology: layout.finish(), options })
    }

    /// Whether every device says that its equations are linear.
    pub(crate) fn is_linear(&self) -> bool {
        self.devices.iter().all(|batch| batch.is_linear())
    }

    pub(crate) fn size(&self) -> usize {
        self.topology.unknowns.len()
    }

    /// The index of a node or branch current by name.
    pub(crate) fn index(&self, name: &str) -> usize {
        let found = self.topology.unknowns.iter().position(|unknown| unknown.name == name);
        found.unwrap_or_else(|| panic!("no unknown `{name}` in {:?}", self.topology.unknowns))
    }

    /// Nodes where the currents must sum to zero: all but branches and the
    /// quantities that follow others with a delay.
    pub(crate) fn conserving(&self) -> Vec<usize> {
        let unknowns = self.topology.unknowns.iter().enumerate();
        unknowns
            .filter(|(at, unknown)| {
                let is_node = *at == 0 || matches!(unknown.kind, UnknownKind::Voltage);
                is_node && !DELAYED.iter().any(|suffix| unknown.name.contains(suffix))
            })
            .map(|(at, _)| at)
            .collect()
    }

    pub(crate) fn context<'a>(
        &self,
        x: &'a [f64],
        state: &'a [f64],
        moment: Moment,
    ) -> EvalContext<'a> {
        EvalContext {
            x,
            state,
            time: moment.time,
            slow_time: None,
            transient: moment.transient,
            first_iteration: moment.first_iteration,
            accepted: None,
            from_initial_conditions: false,
            at_rest: false,
            small_signal: false,
            gmin: self.options.gmin,
            source_scale: moment.source_scale,
            drives: &[],
        }
    }

    pub(crate) fn load(&self, x: &[f64], state: &[f64], moment: Moment) -> Loads {
        self.evaluate(&self.context(x, state, moment))
    }

    /// Evaluates every device once.
    pub(crate) fn evaluate(&self, cx: &EvalContext<'_>) -> Loads {
        let (size, entries) = (self.size(), self.topology.entries.len());
        let (mut f, mut q) = (vec![0.0; size], vec![0.0; size]);
        let (mut g, mut c) = (vec![0.0; entries], vec![0.0; entries]);
        let mut next_state = vec![0.0; self.topology.states];
        let mut charges = vec![0.0; self.topology.charges];
        let mut charge_slopes = vec![0.0; self.topology.charge_slopes.len()];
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
        for batch in &self.devices {
            batch.eval(cx, &mut out);
        }
        let limited = out.limited;
        let dense = |values: &[f64]| {
            let mut matrix = vec![vec![0.0; size]; size];
            // Slot 0 collects what falls on ground.
            for (value, (row, column)) in values.iter().zip(&self.topology.entries).skip(1) {
                matrix[row.index()][column.index()] += value;
            }
            matrix
        };
        Loads { g: dense(&g), c: dense(&c), f, q, state: next_state, limited }
    }

    /// Finds the operating point by Newton iteration, ramping the sources if needed.
    pub(crate) fn solve(&self) -> Solution {
        self.try_solve(STATIC).expect("the circuit has no operating point")
    }

    pub(crate) fn try_solve(&self, moment: Moment) -> Option<Solution> {
        let start = vec![0.0; self.size()];
        let first = Moment { first_iteration: true, ..moment };
        if let Some(solution) = self.newton(start.clone(), first) {
            return Some(solution);
        }
        let mut x = start;
        for step in 1..=50 {
            let source_scale = moment.source_scale * f64::from(step) / 50.0;
            x = self.newton(x, Moment { source_scale, first_iteration: step == 1, ..moment })?.x;
        }
        self.newton(x, moment)
    }

    /// Newton iteration from `x`, which also is the first limiting reference
    /// unless `moment` asks for starting guesses.
    pub(crate) fn newton(&self, mut x: Vec<f64>, mut moment: Moment) -> Option<Solution> {
        let mut state = vec![0.0; self.topology.states];
        if !moment.first_iteration {
            state = self.settle(&x, moment)?;
        }
        let mut quiet = 0;
        for _ in 0..500 {
            let loads = self.load(&x, &state, moment);
            moment.first_iteration = false;
            let rhs: Vec<Complex64> = loads.f.iter().map(|f| Complex64::from(-f)).collect();
            let step = solve(&complex(&loads.g, &loads.c, 0.0), &rhs)?;
            let small =
                x.iter().zip(&step).all(|(x, step)| step.re.abs() <= 1e-10 * x.abs() + 1e-13);
            for (x, step) in x.iter_mut().zip(&step) {
                *x += step.re;
            }
            state = loads.state;
            quiet = if small && !loads.limited { quiet + 1 } else { 0 };
            if quiet == 3 {
                return Some(Solution { x, state });
            }
        }
        None
    }

    /// Evaluates at a fixed `x` until no device limits, and returns the state.
    pub(crate) fn settle(&self, x: &[f64], moment: Moment) -> Option<Vec<f64>> {
        let first = Moment { first_iteration: true, ..moment };
        let mut state = self.load(x, &vec![0.0; self.topology.states], first).state;
        for _ in 0..2000 {
            let loads = self.load(x, &state, moment);
            state = loads.state;
            if !loads.limited {
                return Some(state);
            }
        }
        None
    }

    /// The solution of a small-signal analysis at `frequency`, driven by `rhs`.
    fn small_signal(&self, at: &Solution, frequency: f64, rhs: &[Complex64]) -> Vec<Complex64> {
        let loads = self.load(&at.x, &at.state, STATIC);
        let omega = std::f64::consts::TAU * frequency;
        let mut matrix = complex(&loads.g, &loads.c, omega);
        let mut added = Vec::new();
        let cx = self.context(&at.x, &at.state, STATIC);
        self.devices.iter().for_each(|batch| batch.dispersion(&cx, omega, &mut added));
        for (slot, value) in added {
            let (row, column) = self.topology.entries[slot.index()];
            matrix[row.index()][column.index()] += value;
        }
        solve(&matrix, rhs).expect("singular small-signal matrix")
    }

    pub(crate) fn ac(&self, at: &Solution, frequency: f64) -> Vec<Complex64> {
        let mut rhs = vec![Complex64::default(); self.size()];
        for batch in &self.devices {
            batch.ac_excitation(&mut rhs);
        }
        self.small_signal(at, frequency, &rhs)
    }

    pub(crate) fn noise_sources(&self, at: &Solution) -> Vec<NoiseSource> {
        let mut sources = Vec::new();
        let cx = self.context(&at.x, &at.state, STATIC);
        for batch in &self.devices {
            batch.noise(&cx, &mut sources);
        }
        sources
    }

    /// Noise voltage density at a node, in V/sqrt(Hz).
    pub(crate) fn noise(&self, at: &Solution, frequency: f64, output: usize) -> f64 {
        let mut power = 0.0;
        for source in self.noise_sources(at) {
            let mut rhs = vec![Complex64::default(); self.size()];
            rhs[source.from.index()] -= 1.0;
            rhs[source.to.index()] += 1.0;
            let gain = self.small_signal(at, frequency, &rhs)[output].norm_sqr();
            power += gain * (source.white + source.flicker / frequency.powf(source.exponent));
        }
        power.sqrt()
    }

    pub(crate) fn query(&self, at: &Solution, instance: &str, name: &str) -> Option<f64> {
        let cx = self.context(&at.x, &at.state, STATIC);
        self.devices.iter().find_map(|batch| batch.query(instance, name, &cx))
    }

    pub(crate) fn set(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool> {
        for batch in &mut self.devices {
            if batch.set_parameter(instance, name, value)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

fn complex(g: &[Vec<f64>], c: &[Vec<f64>], omega: f64) -> Vec<Vec<Complex64>> {
    let row = |(g, c): (&Vec<f64>, &Vec<f64>)| {
        g.iter().zip(c).map(|(g, c)| Complex64::new(*g, omega * c)).collect()
    };
    g.iter().zip(c).map(row).collect()
}

/// Gaussian elimination with scaled partial pivoting. Row and column 0 are ground.
fn solve(matrix: &[Vec<Complex64>], rhs: &[Complex64]) -> Option<Vec<Complex64>> {
    let size = rhs.len();
    let mut a: Vec<Vec<Complex64>> = matrix.to_vec();
    let mut b = rhs.to_vec();
    for row in 1..size {
        let largest = a[row][1..].iter().map(|v| v.norm()).fold(0.0, f64::max);
        a[row].iter_mut().for_each(|value| *value /= largest);
        b[row] /= largest;
    }
    for pivot in 1..size {
        let best =
            (pivot..size).max_by(|&i, &j| a[i][pivot].norm().total_cmp(&a[j][pivot].norm()))?;
        a.swap(pivot, best);
        b.swap(pivot, best);
        let top = a[pivot].clone();
        if !top[pivot].is_finite() || top[pivot].norm() == 0.0 {
            return None;
        }
        for row in pivot + 1..size {
            let factor = a[row][pivot] / top[pivot];
            for column in pivot..size {
                a[row][column] -= factor * top[column];
            }
            let shift = factor * b[pivot];
            b[row] -= shift;
        }
    }
    let mut x = vec![Complex64::default(); size];
    for row in (1..size).rev() {
        let known: Complex64 = (row + 1..size).map(|column| a[row][column] * x[column]).sum();
        x[row] = (b[row] - known) / a[row][row];
    }
    x.iter().all(|value| value.is_finite()).then_some(x)
}
