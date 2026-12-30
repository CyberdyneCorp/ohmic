//! Powers, gains and efficiencies from the amplitudes of a steady state.

use num_complex::Complex64;
use ohmic_base::{PeriodicFailure, SimError, SimResult};
use ohmic_device::{Circuit, PullRequest, UnknownKind};
use ohmic_results::Run;

use crate::balance::newton::State;
use crate::circuit::{PeriodicCircuit, Sample};
use crate::spectrum::{Grid, Product};

/// The smallest share of the power of the waves that is more than rounding.
const LEAST_SHARE: f64 = 1e-12;

/// The current of a voltage source and the voltage across it.
#[derive(Clone, Debug)]
pub(super) struct Branch {
    /// The equation, which is also the unknown of the current, without ground.
    pub(super) row: usize,
    /// The entry of the matrix for the current, and the derivative of the equation.
    pub(super) own: Option<usize>,
    /// The entries for the nodes, with their unknowns and 1 or -1.
    pub(super) nodes: Vec<(usize, usize, f64)>,
}

impl Branch {
    /// Finds the equation `v - z i - E = 0` of the source with this name.
    fn new(circuit: &PeriodicCircuit, sample: &Sample, name: &str) -> SimResult<Self> {
        let unknowns = &circuit.circuit().topology.unknowns;
        let found = unknowns
            .iter()
            .position(|info| info.kind == UnknownKind::Current && info.name == *name)
            .ok_or_else(|| PeriodicFailure::NoSupply { name: name.to_owned() })?;
        let row = found - 1;
        let pattern = circuit.matrix().pattern();
        let (mut own, mut nodes) = (None, Vec::new());
        for column in 0..pattern.size {
            for entry in pattern.column_starts[column]..pattern.column_starts[column + 1] {
                let factor = sample.conductances[entry];
                if pattern.rows[entry] as usize != row {
                    continue;
                }
                if column == row {
                    own = Some(entry);
                } else if factor != 0.0 {
                    nodes.push((entry, column, factor));
                }
            }
        }
        Ok(Self { row, own, nodes })
    }

    /// The amplitudes of the voltage and the current at the product with the number
    /// `k`, where each unknown has `size` components.
    pub(super) fn amplitudes(&self, state: &State, size: usize, k: usize) -> [Complex64; 2] {
        let value = |unknown: usize| {
            let own = &state.components[unknown * size..][..size];
            match k {
                0 => Complex64::new(own[0], 0.0),
                k => Complex64::new(own[2 * k - 1], own[2 * k]),
            }
        };
        let voltage = self.nodes.iter().map(|&(_, node, factor)| factor * value(node)).sum();
        [voltage, value(self.row)]
    }
}

/// A port with its reference impedance.
#[derive(Clone, Debug)]
pub(super) struct PortBranch {
    pub(super) branch: Branch,
    pub(super) impedance: f64,
}

impl PortBranch {
    /// The mean power that flows into the port at the product `k`. What rounding
    /// leaves of it at total reflection is zero, or else it would have a gain.
    fn power(&self, state: &State, size: usize, k: usize) -> f64 {
        let [voltage, current] = self.branch.amplitudes(state, size, k);
        let power = 0.5 * (voltage * current.conj()).re;
        let waves = voltage.norm() + self.impedance * current.norm();
        let least = LEAST_SHARE * waves * waves / self.impedance;
        if power.abs() > least { power } else { 0.0 }
    }
}

/// Everything that is measured.
pub(super) struct Meters {
    pub(super) load: PortBranch,
    pub(super) source: Option<PortBranch>,
    supplies: Vec<Branch>,
    /// The numbers of the tones among the products.
    tones: Vec<usize>,
    /// Those of the products `2 f1 - f2` and `2 f2 - f1`, then of `3 f1 - 2 f2` and
    /// `3 f2 - 2 f1`, where `f1` is the lower tone.
    pairs: Vec<[usize; 2]>,
}

impl Meters {
    pub(super) fn new(
        circuit: &mut PeriodicCircuit,
        grid: &Grid,
        request: &PullRequest,
        run: &Run<'_>,
    ) -> SimResult<Self> {
        let topology = &circuit.circuit().topology;
        let rest = ohmic_engine::toolkit::Point {
            x: vec![0.0; topology.unknowns.len()],
            state: vec![0.0; topology.states],
        };
        let (full, start) = (circuit.full(), circuit.start());
        let mut samples = Vec::new();
        circuit.evaluate(&[[start; 2]], &[rest], &full, &mut samples, run.cancel)?;
        let sample = &samples[0];
        let port = |name: &String| {
            let impedance = impedance(circuit.circuit(), name)?;
            Ok::<_, SimError>(PortBranch { branch: Branch::new(circuit, sample, name)?, impedance })
        };
        let supplies = request.supplies.iter().map(|name| Branch::new(circuit, sample, name));
        Ok(Self {
            load: port(&request.load)?,
            source: request.source.as_ref().map(port).transpose()?,
            supplies: supplies.collect::<SimResult<_>>()?,
            tones: tones(request).iter().filter_map(|&tone| number(grid, tone)).collect(),
            pairs: pairs(grid, request),
        })
    }

    /// Reads the results of a steady state.
    pub(super) fn read(&self, state: &State, size: usize) -> Figures {
        let supplied = self.supplies.iter().map(|supply| {
            let [voltage, current] = supply.amplitudes(state, size, 0);
            // A supply that gives power has a negative current in SPICE.
            (-current.re, -voltage.re * current.re)
        });
        let (currents, powers): (Vec<f64>, Vec<f64>) = supplied.unzip();
        let sum = |port: &PortBranch| -> f64 {
            self.tones.iter().map(|&tone| port.power(state, size, tone)).sum()
        };
        // An open end takes no power, but rounding may leave some of either sign.
        let output = |k: usize| self.load.power(state, size, k).max(0.0);
        let tones = match self.tones[..] {
            [first, second] => Some([first, second].map(output)),
            _ => None,
        };
        let pairs = self.pairs.iter().map(|pair| pair.map(output)).collect();
        Figures {
            output: sum(&self.load),
            input: self.source.as_ref().map(|source| -sum(source)),
            intermodulation: tones.map(|tones| Intermodulation { tones, products: pairs }),
            supply: (!powers.is_empty()).then(|| powers.iter().sum()),
            currents,
        }
    }
}

/// The tones, the lower one first.
fn tones(request: &PullRequest) -> Vec<Product> {
    match request.second {
        None => vec![[1, 0]],
        Some(second) if second.frequency < request.frequency => vec![[0, 1], [1, 0]],
        Some(_) => vec![[1, 0], [0, 1]],
    }
}

/// The number of a product, which may be there with the other sign.
fn number(grid: &Grid, product: Product) -> Option<usize> {
    let negative = product.map(|factor| -factor);
    grid.products().iter().position(|&own| own == product || own == negative)
}

/// The numbers of the products of the third and the fifth order next to the tones, as
/// far as they are kept.
fn pairs(grid: &Grid, request: &PullRequest) -> Vec<[usize; 2]> {
    let [low, high] = tones(request)[..] else { return Vec::new() };
    let pair = |order: i32| {
        let inner = (order - 1) / 2;
        let outer = |near: Product, far: Product| {
            number(grid, [0, 1].map(|tone| (inner + 1) * near[tone] - inner * far[tone]))
        };
        Some([outer(low, high)?, outer(high, low)?])
    };
    [3, 5].into_iter().map_while(pair).collect()
}

fn impedance(circuit: &Circuit, name: &str) -> SimResult<f64> {
    let ports = circuit.batches.iter().flat_map(|batch| batch.ports());
    let found = ports.into_iter().find(|port| port.name == name);
    let missing = || PeriodicFailure::NoPort { name: name.to_owned() }.into();
    found.map(|port| port.impedance).ok_or_else(missing)
}

/// What a steady state gives, in watts and amperes.
#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    /// The mean power into the load at the fundamental, or at both tones together.
    pub output: f64,
    /// The mean power that the source gives to the circuit there.
    pub input: Option<f64>,
    /// What two tones make next to them.
    pub intermodulation: Option<Intermodulation>,
    /// The power that the supplies give at zero frequency.
    pub supply: Option<f64>,
    /// The direct current out of the positive end of each supply.
    pub currents: Vec<f64>,
}

/// The powers into the load at two tones and at the products next to them, in watts.
#[derive(Clone, Debug, PartialEq)]
pub struct Intermodulation {
    /// At the lower and at the higher tone.
    pub tones: [f64; 2],
    /// Below and above the tones, first for the third order, `2 f1 - f2` and
    /// `2 f2 - f1`, then for the fifth, if it was asked for.
    pub products: Vec<[f64; 2]>,
}

impl Intermodulation {
    /// The mean power of the tones over that of the stronger product, by the number of
    /// the order in `products`.
    #[must_use]
    pub fn suppression(&self, order: usize) -> Option<f64> {
        let [below, above] = *self.products.get(order)?;
        let mean = 0.5 * (self.tones[0] + self.tones[1]);
        (mean > 0.0).then(|| mean / below.max(above))
    }

    /// The power of each tone at which the third order would be as large as the tones,
    /// if it went on to grow by 3 dB for each dB.
    #[must_use]
    pub fn intercept(&self) -> Option<f64> {
        let mean = 0.5 * (self.tones[0] + self.tones[1]);
        self.suppression(0).map(|ratio| mean * ratio.sqrt())
    }
}

/// What has an optimum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// The output power.
    Output,
    /// The output power over the power into the circuit.
    PowerGain,
    /// The output power over that of the supplies.
    Efficiency,
    /// The power added to the input, over that of the supplies.
    AddedEfficiency,
    /// The power of two tones over that of the stronger product of the third order.
    ThirdOrder,
    /// The same for the fifth order.
    FifthOrder,
}

impl Goal {
    /// Every one, in the order of the results.
    pub const ALL: [Self; 6] = [
        Self::Output,
        Self::PowerGain,
        Self::Efficiency,
        Self::AddedEfficiency,
        Self::ThirdOrder,
        Self::FifthOrder,
    ];
}

impl Figures {
    /// A gain or an efficiency as a ratio, or the output power in watts. There is
    /// none without a source or supplies, or if these take power.
    #[must_use]
    pub fn value(&self, goal: Goal) -> Option<f64> {
        let over = |power: f64, base: Option<f64>| {
            base.filter(|&base| base > 0.0).map(|base| power / base)
        };
        match goal {
            Goal::Output => Some(self.output),
            // An open end takes no power, but rounding may leave some of either sign.
            Goal::PowerGain => over(self.output.max(0.0), self.input),
            Goal::Efficiency => over(self.output, self.supply),
            Goal::AddedEfficiency => over(self.output - self.input?, self.supply),
            Goal::ThirdOrder => self.intermodulation.as_ref()?.suppression(0),
            Goal::FifthOrder => self.intermodulation.as_ref()?.suppression(1),
        }
    }
}
