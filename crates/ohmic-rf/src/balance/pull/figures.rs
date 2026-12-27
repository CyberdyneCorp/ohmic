//! Powers, gains and efficiencies from the amplitudes of a steady state.

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, PullRequest, UnknownKind};
use ohmic_results::Run;

use crate::balance::newton::State;
use crate::circuit::{PeriodicCircuit, Sample};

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
            .ok_or_else(|| {
                SimError::Request(format!("`.loadpull`: there is no voltage source `{name}`"))
            })?;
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

    /// The amplitudes of the voltage and the current at the harmonic `k`, where
    /// each unknown has `size` components.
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
    /// The mean power that flows into the port at the fundamental. What rounding
    /// leaves of it at total reflection is zero, or else it would have a gain.
    fn power(&self, state: &State, size: usize) -> f64 {
        let [voltage, current] = self.branch.amplitudes(state, size, 1);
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
}

impl Meters {
    pub(super) fn new(
        circuit: &mut PeriodicCircuit,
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
        Figures {
            output: self.load.power(state, size),
            input: self.source.as_ref().map(|source| -source.power(state, size)),
            supply: (!powers.is_empty()).then(|| powers.iter().sum()),
            currents,
        }
    }
}

fn impedance(circuit: &Circuit, name: &str) -> SimResult<f64> {
    let ports = circuit.batches.iter().flat_map(|batch| batch.ports());
    let found = ports.into_iter().find(|port| port.name == name);
    found.map(|port| port.impedance).ok_or_else(|| {
        SimError::Request(format!("`.loadpull`: `{name}` is not a voltage source with `portnum`"))
    })
}

/// What a steady state gives, in watts and amperes.
#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    /// The mean power into the load at the fundamental.
    pub output: f64,
    /// The mean power that the source gives to the circuit at the fundamental.
    pub input: Option<f64>,
    /// The power that the supplies give at zero frequency.
    pub supply: Option<f64>,
    /// The direct current out of the positive end of each supply.
    pub currents: Vec<f64>,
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
}

impl Goal {
    /// Every one, in the order of the results.
    pub const ALL: [Self; 4] =
        [Self::Output, Self::PowerGain, Self::Efficiency, Self::AddedEfficiency];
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
        }
    }
}
