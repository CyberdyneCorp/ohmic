//! The nodes of a transistor on an insulator.
//!
//! The rules are those of `b4soiset.c` of BSIMSOI 4.4 of the UC Berkeley BSIM
//! Research Group, and changed; see `NOTICE.md`.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{ElementSpec, Layout};
use ohmic_models::kit::device_error;

/// What the parameters say about the nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    /// Whether drain and source have a resistance in series.
    pub(super) series: [bool; 2],
    /// Whether the film is so thin that the body has no potential of its own.
    pub(super) depleted: bool,
    /// Whether the contact of the body has a resistance.
    pub(super) contact: bool,
    /// Whether that depends on the bias.
    pub(super) contact_by_bias: bool,
    /// Whether the transistor heats itself.
    pub(super) heated: bool,
    /// Whether the last node is the temperature.
    pub(super) shows_temperature: bool,
    /// `rgatemod`.
    pub(super) gate: i32,
    /// Whether the junctions have a body of their own: `rbodymod`.
    pub(super) body: bool,
}

/// How the body is reached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Contact {
    /// Not at all: it floats, or there is none.
    None,
    /// Through a resistance.
    Resistance,
    /// The outer node is the body.
    Wire,
}

/// All nodes, the outer ones first. Those that do not exist are ground, or the node outside.
#[derive(Clone, Copy, Debug)]
pub(super) struct Nodes {
    /// Outer and inner drain and source.
    pub(super) drain: [Unknown; 2],
    pub(super) source: [Unknown; 2],
    /// The terminal, the node between both resistances, and the electrode.
    pub(super) gate: [Unknown; 3],
    /// Below the buried oxide.
    pub(super) substrate: Unknown,
    /// The outer contact, and the body.
    pub(super) contact: Unknown,
    pub(super) body: Unknown,
    /// The body at the junctions of source and drain.
    pub(super) junctions: [Unknown; 2],
    /// Its voltage is the temperature rise in kelvin.
    pub(super) temperature: Unknown,
    pub(super) contacted: Contact,
}

/// What the nodes after the fourth one are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Extra {
    contact: Option<Unknown>,
    body: Option<Unknown>,
    temperature: Option<Unknown>,
}

impl Extra {
    fn of(outer: &[Unknown], shows_temperature: bool) -> Self {
        let at = |index: usize| outer.get(index).copied();
        match (outer.len(), shows_temperature) {
            (1, true) => Self { temperature: at(0), ..Self::default() },
            (2, true) => Self { contact: at(0), temperature: at(1), body: None },
            _ => Self { contact: at(0), body: at(1), temperature: at(2) },
        }
    }
}

impl Nodes {
    /// Reserves the inner nodes of the element, which has four to seven outer
    /// ones: drain, gate, source, substrate, contact, body and temperature.
    pub(super) fn new(
        layout: &mut dyn Layout,
        spec: &ElementSpec,
        shape: Shape,
    ) -> SimResult<Self> {
        let name = &spec.name;
        let [drain, gate, source, substrate, ref outer @ ..] = spec.terminals[..] else {
            return Err(device_error(name, "this transistor needs at least four nodes"));
        };
        if outer.len() > 3 {
            return Err(device_error(name, "this transistor has at most seven nodes"));
        }
        let mut behind = |outer: Unknown, exists: bool, suffix: &str| {
            if exists { layout.node_behind(name, suffix, outer) } else { outer }
        };
        let inner_drain = behind(drain, shape.series[0], "drain");
        let inner_source = behind(source, shape.series[1], "source");
        let electrode = behind(gate, shape.gate > 0, "gate");
        let middle = behind(gate, shape.gate == 3, "midgate");
        let mut extra = Extra::of(outer, shape.shows_temperature);
        if shape.depleted {
            (extra.contact, extra.body) = (None, None);
        }
        let (contacted, body) = match extra {
            _ if shape.depleted => (Contact::None, Unknown::GROUND),
            Extra { contact: None, .. } => (Contact::None, behind(inner_source, true, "body")),
            Extra { body: Some(body), .. } => (Contact::Resistance, body),
            Extra { contact: Some(contact), .. } if shape.contact => {
                (Contact::Resistance, behind(contact, true, "body"))
            }
            Extra { contact: Some(contact), .. } => (Contact::Wire, contact),
        };
        let has_junctions = shape.body && !shape.depleted;
        let junctions = ["sbody", "dbody"].map(|suffix| behind(body, has_junctions, suffix));
        let temperature = match (shape.heated, extra.temperature) {
            (false, _) => Unknown::GROUND,
            (true, Some(node)) => node,
            (true, None) => layout.internal_node(name, "temp"),
        };
        layout.other_quantity(temperature);
        Ok(Self {
            drain: [drain, inner_drain],
            source: [source, inner_source],
            gate: [gate, middle, electrode],
            substrate,
            contact: extra.contact.unwrap_or(Unknown::GROUND),
            body,
            junctions,
            temperature,
            contacted,
        })
    }
}
