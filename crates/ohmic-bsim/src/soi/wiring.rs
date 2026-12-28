//! Matrix entries of a transistor on an insulator, and what is linear in it.

use ohmic_base::Unknown;
use ohmic_device::{EvalContext, Layout, Stamps};
use ohmic_models::kit::{Conductance, Dual, Flow};

use super::nodes::{Contact, Nodes, Shape};
use super::web::Web;

/// The other end of the voltages that are not between two nodes.
const GROUND: Unknown = Unknown::GROUND;

/// A resistance in series with drain or source, which the gate may control.
#[derive(Clone, Debug)]
pub(super) struct Lead {
    pub(super) ends: [Unknown; 2],
    controls: [[Unknown; 2]; 2],
    flow: Flow<4>,
}

/// Everything between the gate terminal and the electrode.
#[derive(Clone, Debug)]
pub(super) struct Gate {
    /// The constant resistance.
    pub(super) electrode: Option<Conductance>,
    /// The one that the channel sets, by its bias and the voltage across.
    pub(super) channel: Option<([Unknown; 2], Flow<6>)>,
}

/// The way of the heat.
#[derive(Clone, Debug)]
pub(super) struct Heat {
    pub(super) resistance: Conductance,
    pub(super) capacitance: Flow<1>,
    /// The power by the voltages and the temperature.
    pub(super) power: Web<1, 5>,
}

/// All entries.
#[derive(Clone, Debug)]
pub(super) struct Wiring {
    /// Gate, drain, source, body and substrate by the voltages from the source
    /// and the temperature.
    pub(super) core: Web<5, 5>,
    /// Drain, source, the bodies of their junctions, and the body by the
    /// voltages of the junctions and the temperature.
    pub(super) ends: Web<5, 3>,
    /// Source and drain.
    pub(super) leads: [Option<Lead>; 2],
    pub(super) gate: Gate,
    /// Overlap charges of the gate with source, drain and substrate.
    pub(super) overlaps: [([Unknown; 2], Flow<1>); 3],
    /// Charges between source, drain and the substrate.
    pub(super) back: [([Unknown; 2], Flow<1>); 2],
    pub(super) contact: Option<Conductance>,
    /// The current from the body to the contact by the voltages from the source,
    /// that of the contact last, and the temperature.
    pub(super) biased_contact: Option<([Unknown; 2], Flow<6>)>,
    /// The current from the gate to the contact.
    pub(super) through_contact: Option<([Unknown; 2], Flow<2>)>,
    /// From the body to the junctions of source and drain.
    pub(super) bodies: Option<[Conductance; 2]>,
    pub(super) heat: Option<Heat>,
}

/// The voltages that control the channel: of gate, drain, body and substrate
/// above the source, and the rise of the temperature.
pub(super) fn core_pairs(nodes: &Nodes) -> [[Unknown; 2]; 5] {
    let source = nodes.source[1];
    [
        [nodes.gate[2], source],
        [nodes.drain[1], source],
        [nodes.body, source],
        [nodes.substrate, source],
        [nodes.temperature, GROUND],
    ]
}

/// Those that control the junctions of source and drain.
pub(super) fn junction_pairs(nodes: &Nodes) -> [[Unknown; 2]; 3] {
    [
        [nodes.junctions[0], nodes.source[1]],
        [nodes.junctions[1], nodes.drain[1]],
        [nodes.temperature, GROUND],
    ]
}

impl Lead {
    fn new(layout: &mut dyn Layout, nodes: &Nodes, ends: [Unknown; 2]) -> Self {
        let controls = [[nodes.gate[2], ends[1]], [nodes.body, ends[1]]];
        let pairs = [ends, controls[0], controls[1], [nodes.temperature, GROUND]];
        Self { ends, controls, flow: Flow::new(layout, ends, &pairs) }
    }

    /// The voltages of gate and body above the inner end.
    pub(super) fn controls(&self, cx: &EvalContext<'_>, polarity: f64) -> [f64; 2] {
        self.controls.map(|[plus, minus]| polarity * cx.across(plus, minus))
    }

    pub(super) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        polarity: f64,
        siemens: Dual<3>,
    ) {
        let across = polarity * cx.across(self.ends[0], self.ends[1]);
        let [by_gate, by_body, by_heat] = siemens.slope.map(|slope| slope * across);
        let slope = [siemens.value, by_gate, by_body, by_heat];
        self.flow.current(out, polarity, Dual { value: siemens.value * across, slope });
    }
}

/// A charge that the voltage between its ends controls.
fn storing(layout: &mut dyn Layout, ends: [Unknown; 2]) -> ([Unknown; 2], Flow<1>) {
    (ends, Flow::storing(layout, ends, &[ends]))
}

impl Wiring {
    pub(super) fn new(layout: &mut dyn Layout, nodes: &Nodes, shape: Shape) -> Self {
        let core = core_pairs(nodes);
        let junctions = junction_pairs(nodes);
        let [drain, source] = [nodes.drain[1], nodes.source[1]];
        let [terminal, middle, electrode] = nodes.gate;
        let leads = [(shape.series[1], nodes.source), (shape.series[0], nodes.drain)]
            .map(|(exists, ends)| exists.then(|| Lead::new(layout, nodes, ends)));
        let edge = if shape.gate == 3 { middle } else { electrode };
        let channel_ends = [if shape.gate == 3 { middle } else { terminal }, electrode];
        let gate = Gate {
            electrode: match shape.gate {
                1 => Some(Conductance::new(layout, [terminal, electrode])),
                3 => Some(Conductance::new(layout, [terminal, middle])),
                _ => None,
            },
            channel: (shape.gate > 1).then(|| {
                let [a, b, c, d, e] = core;
                (channel_ends, Flow::new(layout, channel_ends, &[a, b, c, d, e, channel_ends]))
            }),
        };
        let below = nodes.substrate;
        let has_contact = nodes.contacted != Contact::None;
        let to_contact = [electrode, nodes.contact];
        let heat_node = nodes.temperature;
        Self {
            core: Web::new(layout, [electrode, drain, source, nodes.body, below], &core),
            ends: Web::new(
                layout,
                [drain, source, nodes.junctions[0], nodes.junctions[1], nodes.body],
                &junctions,
            ),
            leads,
            gate,
            overlaps: [source, drain, below].map(|end| storing(layout, [edge, end])),
            back: [source, drain].map(|end| storing(layout, [end, below])),
            contact: (nodes.contacted == Contact::Resistance && !shape.contact_by_bias)
                .then(|| Conductance::new(layout, [nodes.contact, nodes.body])),
            biased_contact: (nodes.contacted == Contact::Resistance && shape.contact_by_bias).then(
                || {
                    let ends = [nodes.body, nodes.contact];
                    let [a, b, c, d, e] = core;
                    let controls = [a, b, c, d, e, [nodes.contact, source]];
                    (ends, Flow::new(layout, ends, &controls))
                },
            ),
            through_contact: has_contact.then(|| {
                let pairs = [to_contact, [heat_node, GROUND]];
                (to_contact, Flow::new(layout, to_contact, &pairs))
            }),
            bodies: shape
                .body
                .then(|| nodes.junctions.map(|end| Conductance::new(layout, [nodes.body, end]))),
            heat: shape.heated.then(|| Heat {
                resistance: Conductance::new(layout, [heat_node, GROUND]),
                capacitance: Flow::storing(layout, [heat_node, GROUND], &[[heat_node, GROUND]]),
                power: Web::new(layout, [heat_node], &core),
            }),
        }
    }
}
