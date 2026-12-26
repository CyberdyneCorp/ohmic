//! A channel that takes time to fill: `nqsmod` and `acnqsmod`.
//!
//! Derived from `b3temp.c`, `b3ld.c` and `b3acld.c` of BSIM3 3.3.0 of the UC
//! Berkeley BSIM Research Group, and changed; see `NOTICE.md`. The original
//! integrates the missing charge itself. Here it is an unknown of the circuit.

use ohmic_base::Unknown;
use ohmic_device::{EvalContext, Layout, Stamps};
use ohmic_models::kit::{Dual, Flow};

use super::card::Partition;
use super::size::Size;

/// Controls of every flow here: `vgs`, `vds`, `vbs` and one more unknown.
type Controlled = Flow<4>;
type ByAll = Dual<4>;

/// Share of the charge of the oxide per volt below which a channel counts as empty.
const EMPTY: f64 = 1e-5;

/// The nodes of the inner transistor.
#[derive(Clone, Copy)]
pub(super) struct Nodes {
    pub(super) drain: Unknown,
    pub(super) gate: Unknown,
    pub(super) source: Unknown,
    pub(super) bulk: Unknown,
}

/// A channel at one bias. Slopes are by the controls, for all parallel
/// transistors together.
pub(super) struct Filling<'a> {
    pub(super) polarity: f64,
    /// Distance from the bias to the voltages of the solver.
    pub(super) offset: [f64; 3],
    pub(super) size: &'a Size,
    pub(super) multiplier: f64,
    pub(super) partition: Partition,
    pub(super) is_forward: bool,
    /// Current of one transistor from drain to source, and the charge of its
    /// channel on drain and source.
    pub(super) current: Dual<3>,
    pub(super) drain: Dual<3>,
    pub(super) source: Dual<3>,
}

impl Size {
    /// Capacitance of the oxide in farads.
    pub(super) fn oxide_farads(&self) -> f64 {
        self.oxide_capacitance * self.charge_width * self.charge_length
    }

    /// Rate at which diffusion fills the channel, in 1/s.
    fn diffusion_rate(&self) -> f64 {
        16.0 * self.mobility * self.thermal / (self.charge_length * self.charge_length)
    }

    /// Rate at which a channel with this `charge` fills, in 1/s.
    fn filling_rate(&self, charge: Dual<3>) -> Dual<3> {
        let area = self.charge_length * self.charge_length;
        let drift = charge * (self.mobility * self.p.elm / (self.oxide_farads() * area));
        let drift = if drift.value < 0.0 { -drift } else { drift };
        drift + self.diffusion_rate()
    }
}

impl Filling<'_> {
    fn channel(&self) -> Dual<3> {
        self.drain + self.source
    }

    /// Share of the drain in the current that fills the channel.
    fn drain_share(&self) -> Dual<3> {
        let channel = self.channel();
        if channel.value.abs() > EMPTY * self.size.oxide_farads() {
            return self.drain / channel;
        }
        let acting_drain = match self.partition {
            Partition::Forty => 0.4,
            Partition::Even => 0.5,
            Partition::Source | Partition::None => 0.0,
        };
        Dual::constant(if self.is_forward { acting_drain } else { 1.0 - acting_drain })
    }
}

fn with_unknown(quantity: Dual<3>) -> ByAll {
    quantity.lift::<4>([0, 1, 2])
}

fn controls(nodes: Nodes, unknown: Unknown) -> [[Unknown; 2]; 4] {
    let Nodes { drain, gate, source, bulk } = nodes;
    [[gate, source], [drain, source], [bulk, source], [unknown, Unknown::GROUND]]
}

/// `nqsmod=1`: the charge that the channel still lacks is an unknown. It is
/// counted in volts across the oxide, and feeds the channel from both ends.
#[derive(Clone, Debug)]
pub(super) struct MissingCharge {
    unknown: Unknown,
    balance: Controlled,
    from_drain: Controlled,
    from_source: Controlled,
}

impl MissingCharge {
    pub(super) fn new(layout: &mut dyn Layout, name: &str, nodes: Nodes) -> Self {
        let unknown = layout.internal_node(name, "charge");
        let controls = controls(nodes, unknown);
        Self {
            unknown,
            balance: Controlled::storing(layout, [unknown, Unknown::GROUND], &controls),
            from_drain: Controlled::new(layout, [nodes.drain, nodes.gate], &controls),
            from_source: Controlled::new(layout, [nodes.source, nodes.gate], &controls),
        }
    }

    /// Nothing is missing at rest, so that only the unknown itself is left.
    pub(super) fn rest(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        polarity: f64,
        size: &Size,
        multiplier: f64,
    ) {
        let siemens = multiplier * size.oxide_farads() * size.diffusion_rate();
        let volts = polarity * cx.at(self.unknown);
        let leak = Dual { value: siemens * volts, slope: [0.0, 0.0, 0.0, siemens] };
        self.balance.current(out, polarity, leak);
    }

    pub(super) fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, filling: &Filling<'_>) {
        let Filling { polarity, size, multiplier, .. } = *filling;
        let volts = polarity * cx.at(self.unknown);
        let missing =
            Dual { value: volts, slope: [0.0, 0.0, 0.0, 1.0] } * (multiplier * size.oxide_farads());
        let channel = filling.channel();
        let current = with_unknown(size.filling_rate(channel)) * missing;
        let share = with_unknown(filling.drain_share());
        let [vgs, vds, vbs] = filling.offset;
        let at_solver = |flow: ByAll| flow.linearised(&[vgs, vds, vbs, 0.0]);
        self.balance.current(out, polarity, at_solver(current));
        let stored = missing - with_unknown(channel) * multiplier;
        self.balance.charge(out, polarity, at_solver(stored));
        self.from_drain.current(out, polarity, at_solver(current * share));
        self.from_source.current(out, polarity, at_solver(current * (1.0 - share)));
    }
}

/// `acnqsmod=1`: in small-signal analyses the currents of drain and source
/// follow the gate only up to the rate at which the channel fills. Each has an
/// unknown for what is lost: `y (1 + s/rate) = -(s/rate) current`.
#[derive(Clone, Debug)]
pub(super) struct Filter {
    /// Of the current of the channel, and of the charge on drain and source.
    lost: [Unknown; 3],
    balances: [Controlled; 3],
    /// From drain to source, drain to gate, and source to gate.
    corrections: [Controlled; 3],
}

impl Filter {
    pub(super) fn new(layout: &mut dyn Layout, name: &str, nodes: Nodes) -> Self {
        let lost =
            ["lag", "drainlag", "sourcelag"].map(|suffix| layout.internal_node(name, suffix));
        let ends =
            [[nodes.drain, nodes.source], [nodes.drain, nodes.gate], [nodes.source, nodes.gate]];
        Self {
            lost,
            balances: lost.map(|unknown| {
                Controlled::new(layout, [unknown, Unknown::GROUND], &controls(nodes, unknown))
            }),
            corrections: std::array::from_fn(|index| {
                Controlled::new(layout, ends[index], &controls(nodes, lost[index]))
            }),
        }
    }

    /// Nothing is lost outside small-signal analyses.
    pub(super) fn rest(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        polarity: f64,
        size: &Size,
        multiplier: f64,
    ) {
        let siemens = multiplier * size.oxide_farads() * size.diffusion_rate();
        for (unknown, balance) in self.lost.iter().zip(&self.balances) {
            let volts = polarity * cx.at(*unknown);
            let leak = Dual { value: siemens * volts, slope: [0.0, 0.0, 0.0, siemens] };
            balance.current(out, polarity, leak);
        }
    }

    /// Adds what a small-signal analysis sees. The rate counts as constant.
    pub(super) fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, filling: &Filling<'_>) {
        let Filling { polarity, size, multiplier, .. } = *filling;
        let rate = size.filling_rate(filling.channel()).value;
        let farads = multiplier * size.oxide_farads();
        let [vgs, vds, vbs] = filling.offset;
        let followed = [filling.current * (1.0 / rate), filling.drain, filling.source];
        for index in 0..3 {
            let volts = polarity * cx.at(self.lost[index]);
            let lost = Dual { value: volts, slope: [0.0, 0.0, 0.0, 1.0] } * farads;
            self.balances[index].current(out, polarity, lost * rate);
            if index == 0 {
                self.corrections[index].current(out, polarity, lost * rate);
            } else {
                self.corrections[index].charge(out, polarity, lost);
            }
            let stored = lost + with_unknown(followed[index] * multiplier);
            let stored = stored.linearised(&[vgs, vds, vbs, 0.0]);
            self.balances[index].charge(out, polarity, stored);
        }
    }
}
