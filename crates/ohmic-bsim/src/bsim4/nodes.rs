//! The equations and matrix entries that a transistor adds to.

use ohmic_base::Unknown;
use ohmic_device::{ChargeSlot, EvalContext, Layout, Sink};
use ohmic_models::kit::{Bias, Conductance, Controls, Dual, Flow, Star};

use super::card::Card;
use super::geometry::Diffusion;
use super::instance::Instance;

/// Which internal nodes a transistor has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    /// Whether source and drain have a resistance in series.
    pub(super) series: [bool; 2],
    /// Whether these resistances depend on the bias.
    pub(super) outer: bool,
    /// `rgatemod`.
    pub(super) gate: i32,
    /// Whether there is a network of resistances in the bulk.
    pub(super) body: bool,
    /// `trnqsmod` and `acnqsmod`.
    pub(super) late: [bool; 2],
    /// Whether source and drain lack the resistance through which `tnoimod=1` makes noise.
    pub(super) lacks_noise: bool,
}

impl Shape {
    /// The nodes of a transistor. This includes those in `kept` that the resistances of drain and
    /// source would not need, if there is a law of noise that uses them.
    pub(super) fn of(
        card: &Card,
        instance: &Instance,
        diffusions: &[Diffusion; 2],
        kept: [bool; 2],
    ) -> Self {
        let (own, choices) = (&instance.switches, &card.choices);
        let outer = choices.outer_resistance;
        // This noise acts through a resistance even where there is none. Without noise a
        // milliohm beside the leakage of a junction would only cost digits and time.
        let needs_noise = choices.thermal == 1;
        let series =
            [0, 1].map(|end| outer || diffusions[end].resistance > 0.0 || needs_noise && kept[end]);
        Self {
            series,
            outer,
            lacks_noise: needs_noise && series != [true; 2],
            gate: own.gate.unwrap_or(choices.gate),
            body: own.body.unwrap_or(choices.body) != 0,
            late: [
                own.transient_nqs.unwrap_or(choices.transient_nqs) != 0,
                own.small_signal_nqs.unwrap_or(choices.small_signal_nqs) != 0,
            ],
        }
    }
}

/// A resistance between a terminal and the channel.
#[derive(Clone, Debug)]
pub(super) enum Outer {
    Wire,
    /// One that does not depend on the bias.
    Fixed(Conductance),
    /// Controlled by the voltage over it, and those of gate and bulk above its
    /// inner end.
    Biased(Flow<3>, [Unknown; 2]),
}

impl Outer {
    /// The two ends, unless they are the same.
    pub(super) fn ends(&self) -> Option<[Unknown; 2]> {
        match self {
            Self::Wire => None,
            Self::Fixed(conductance) => Some(conductance.ends()),
            Self::Biased(_, ends) => Some(*ends),
        }
    }
}

/// The electrode of the gate.
#[derive(Clone, Debug)]
pub(super) enum GateNodes {
    /// `rgatemod=0`.
    Wire,
    /// `rgatemod=1`: a resistance.
    Fixed(Conductance),
    /// `rgatemod=2`: one that depends on the channel. The controls are the
    /// voltage over it and those of the channel.
    Biased(Flow<4>, [Unknown; 2]),
    /// `rgatemod=3`: both, and a node between them that has the overlaps with
    /// source, drain and bulk.
    Middle { fixed: Conductance, biased: Flow<4>, ends: [Unknown; 2], overlaps: Box<[Flow<1>; 3]> },
}

/// The bulk below source and drain, apart from that below the channel.
#[derive(Clone, Debug)]
pub(super) struct BodyNodes {
    /// In the order of the conductances of the law.
    pub(super) resistances: [Conductance; 5],
    /// Voltage of the source junction, and of the drain junction.
    pub(super) controls: [Controls<1>; 2],
    pub(super) junctions: [Flow<1>; 2],
}

/// The channel charge that lags behind the voltages: `trnqsmod=1`.
///
/// The unknown is the missing charge by the capacitance of the channel, in volts.
#[derive(Clone, Debug)]
pub(super) struct LateCharge {
    pub(super) unknown: Unknown,
    /// The equation of the unknown, controlled by itself and the channel.
    pub(super) equation: Flow<4>,
    /// Currents from source and drain to the gate, controlled in the same way.
    pub(super) ends: [Flow<4>; 2],
}

/// One quantity of the channel that lags behind in AC analysis: `acnqsmod=1`.
#[derive(Clone, Debug)]
pub(super) struct LateSignal {
    pub(super) unknown: Unknown,
    pub(super) equation: Flow<4>,
    /// Where the quantity itself flows.
    pub(super) flow: Flow<1>,
}

/// All of them.
#[derive(Clone, Debug)]
pub(super) struct Nodes {
    /// `vgs`, `vds` and `vbs` of the channel.
    pub(super) controls: Controls<3>,
    /// The source of the channel in the centre, with gate, drain and bulk.
    pub(super) star: Star<3>,
    /// Source, gate, drain and bulk of the channel.
    pub(super) source: Unknown,
    pub(super) points: [Unknown; 3],
    /// At source and drain.
    pub(super) outer: [Outer; 2],
    pub(super) gate: GateNodes,
    pub(super) body: Option<Box<BodyNodes>>,
    pub(super) late_charge: Option<Box<LateCharge>>,
    /// Current, charge of the drain and charge of the source.
    pub(super) late_signals: Option<Box<[LateSignal; 3]>>,
    /// Charges of gate, bulk and drain, then of both junctions.
    pub(super) stored: [ChargeSlot; 5],
}

impl Nodes {
    /// Reserves everything for the terminals drain, gate, source and bulk.
    pub(super) fn new(
        layout: &mut dyn Layout,
        name: &str,
        [drain, gate, source, bulk]: [Unknown; 4],
        shape: Shape,
        polarity: f64,
    ) -> Self {
        let inner = |layout: &mut dyn Layout, wanted: bool, suffix, outer| {
            if wanted { layout.node_behind(name, suffix, outer) } else { outer }
        };
        let inner_drain = inner(layout, shape.series[1], "drain", drain);
        let inner_source = inner(layout, shape.series[0], "source", source);
        let inner_gate = inner(layout, shape.gate != 0, "gate", gate);
        let middle = inner(layout, shape.gate == 3, "gate_mid", gate);
        let inner_bulk = inner(layout, shape.body, "body", bulk);
        let points = [inner_gate, inner_drain, inner_bulk];
        let pairs = points.map(|point| [point, inner_source]);
        let outer = |layout: &mut dyn Layout, has, ends: [Unknown; 2]| {
            if shape.outer {
                let inner = ends[1];
                let controls = [ends, [inner_gate, inner], [inner_bulk, inner]];
                return Outer::Biased(Flow::new(layout, ends, &controls), ends);
            }
            if has { Outer::Fixed(Conductance::new(layout, ends)) } else { Outer::Wire }
        };
        let outer = [
            outer(layout, shape.series[0], [source, inner_source]),
            outer(layout, shape.series[1], [drain, inner_drain]),
        ];
        let gate_nodes = GateNodes::new(layout, shape.gate, [gate, middle], points, &pairs);
        let body = shape.body.then(|| {
            Box::new(BodyNodes::new(
                layout,
                name,
                bulk,
                [inner_source, inner_drain],
                inner_bulk,
                polarity,
            ))
        });
        let late_charge =
            shape.late[0].then(|| Box::new(LateCharge::new(layout, name, inner_source, &pairs)));
        let late_signals = shape.late[1].then(|| {
            let (gate, drain) = (inner_gate, inner_drain);
            Box::new([
                LateSignal::new(layout, name, "late_current", [drain, inner_source], &pairs),
                LateSignal::new(layout, name, "late_drain", [drain, gate], &pairs),
                LateSignal::new(layout, name, "late_source", [inner_source, gate], &pairs),
            ])
        });
        Self {
            controls: Controls::new(layout, pairs, polarity),
            star: Star::new(layout, inner_source, points),
            source: inner_source,
            points,
            outer,
            gate: gate_nodes,
            body,
            late_charge,
            late_signals,
            stored: std::array::from_fn(|_| layout.charge(&pairs)),
        }
    }
}

impl GateNodes {
    /// `outer` has the terminal, and the node that carries the overlaps.
    fn new(
        layout: &mut dyn Layout,
        law: i32,
        [terminal, middle]: [Unknown; 2],
        points: [Unknown; 3],
        pairs: &[[Unknown; 2]; 3],
    ) -> Self {
        let [gate, drain, bulk] = points;
        let source = pairs[0][1];
        let biased = |layout: &mut dyn Layout, ends: [Unknown; 2]| {
            Flow::new(layout, ends, &[ends, pairs[0], pairs[1], pairs[2]])
        };
        match law {
            0 => Self::Wire,
            1 => Self::Fixed(Conductance::new(layout, [terminal, gate])),
            2 => Self::Biased(biased(layout, [terminal, gate]), [terminal, gate]),
            _ => Self::Middle {
                fixed: Conductance::new(layout, [terminal, middle]),
                biased: biased(layout, [middle, gate]),
                ends: [middle, gate],
                overlaps: Box::new(
                    [source, drain, bulk]
                        .map(|node| Flow::storing(layout, [middle, node], &[[middle, node]])),
                ),
            },
        }
    }
}

impl BodyNodes {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        terminal: Unknown,
        [source, drain]: [Unknown; 2],
        middle: Unknown,
        polarity: f64,
    ) -> Self {
        let below_source = layout.node_behind(name, "body_source", terminal);
        let below_drain = layout.node_behind(name, "body_drain", terminal);
        let ends = [[below_source, source], [below_drain, drain]];
        let resistances = [
            [middle, terminal],
            [middle, below_source],
            [middle, below_drain],
            [terminal, below_source],
            [terminal, below_drain],
        ];
        Self {
            resistances: resistances.map(|ends| Conductance::new(layout, ends)),
            controls: ends.map(|ends| Controls::new(layout, [ends], polarity)),
            junctions: ends.map(|ends| Flow::storing(layout, ends, &[ends])),
        }
    }

    /// Where the junctions are evaluated. `initial` are their voltages when a
    /// transient starts from initial conditions.
    pub(super) fn bias(
        &self,
        cx: &EvalContext<'_>,
        out: &mut impl Sink,
        initial: [f64; 2],
        limit: impl Fn(f64, f64) -> f64,
    ) -> [Bias<1>; 2] {
        std::array::from_fn(|end| {
            let given = |_| [initial[end]];
            self.controls[end].bias(cx, out, [0.0], given, |[new], [old]| [limit(new, old)])
        })
    }
}

impl LateCharge {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        source: Unknown,
        pairs: &[[Unknown; 2]; 3],
    ) -> Self {
        let unknown = layout.internal_node(name, "late_charge");
        let [gate, drain, _] = pairs.map(|[point, _]| point);
        let controls = [[unknown, Unknown::GROUND], pairs[0], pairs[1], pairs[2]];
        Self {
            unknown,
            equation: Flow::storing(layout, [unknown, Unknown::GROUND], &controls),
            ends: [source, drain].map(|end| Flow::new(layout, [end, gate], &controls)),
        }
    }
}

impl LateSignal {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        suffix: &str,
        ends: [Unknown; 2],
        pairs: &[[Unknown; 2]; 3],
    ) -> Self {
        let unknown = layout.internal_node(name, suffix);
        let own = [unknown, Unknown::GROUND];
        Self {
            unknown,
            equation: Flow::new(layout, own, &[own, pairs[0], pairs[1], pairs[2]]),
            flow: Flow::new(layout, ends, &[own]),
        }
    }
}

/// `quantity`, controlled by one more voltage in front, by which it changes
/// with `slope`.
pub(super) fn with_first(quantity: Dual<3>, slope: f64) -> Dual<4> {
    let mut wider = quantity.lift([1, 2, 3]);
    wider.slope[0] = slope;
    wider
}
