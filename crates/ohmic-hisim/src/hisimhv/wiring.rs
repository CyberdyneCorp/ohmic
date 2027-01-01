//! The nodes and matrix entries of a transistor.
//!
//! Which nodes there are is derived from `hsmhv2set.c` of HiSIM_HV 2.2.0 of
//! Hiroshima University and STARC, and changed; see `NOTICE.md`.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{ElementSpec, Layout};
use ohmic_models::kit::{Conductance, Flow, Series, Web, device_error};

use super::evaluation::CONTROLS;

/// The other end of the voltages that are not between two nodes.
const GROUND: Unknown = Unknown::GROUND;

/// What the parameters say about the nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is one node or pair of nodes")]
pub(super) struct Shape {
    /// Whether source and drain have a resistance in series.
    pub(super) series: [bool; 2],
    /// Whether the gate has one.
    pub(super) gate: bool,
    /// Whether the substrate has resistances.
    pub(super) substrate: bool,
    /// Whether the charges lag behind the voltages.
    pub(super) lags: bool,
    /// Whether the transistor heats itself.
    pub(super) heats: bool,
    /// Whether a fifth node is that of the substrate.
    pub(super) has_substrate_node: bool,
}

/// The nodes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Nodes {
    /// Source and drain, inside and at the terminals.
    pub(super) inner: [Unknown; 2],
    pub(super) outer: [Unknown; 2],
    pub(super) gate: Unknown,
    pub(super) body: Unknown,
    /// The bulk at the junctions of source and drain.
    pub(super) junctions: [Unknown; 2],
    pub(super) substrate: Option<Unknown>,
    pub(super) heat: Unknown,
}

/// Charges of channel and bulk that follow the voltages with a delay.
#[derive(Clone, Debug)]
pub(super) struct Lag {
    /// Unknowns with the charges by the capacitance of the gate, in volts.
    pub(super) charges: [Unknown; 2],
    /// Gate, drain, source, body and the equations of both charges, by the
    /// inner voltages, the temperature and the unknowns.
    pub(super) web: Web<6, 6>,
}

/// The way of the heat.
#[derive(Clone, Debug)]
pub(super) struct Warming {
    pub(super) resistance: Conductance,
    pub(super) capacitance: Flow<1>,
    pub(super) power: Web<1, CONTROLS>,
}

/// All entries.
#[derive(Clone, Debug)]
pub(super) struct Wiring {
    /// Gate, drain, source, body, and the terminals of drain and source.
    pub(super) core: Web<6, CONTROLS>,
    /// From the bulk to the terminals of source and drain, by the voltage and the
    /// temperature.
    pub(super) junctions: [Flow<2>; 2],
    pub(super) gate: Series,
    /// From the bulk to the body, and from there to the junctions of drain and
    /// source.
    pub(super) substrate: Option<[Conductance; 3]>,
    pub(super) lag: Option<Lag>,
    pub(super) heat: Option<Warming>,
}

impl Nodes {
    /// The voltages that control the transistor.
    pub(super) fn core(&self) -> [[Unknown; 2]; CONTROLS] {
        let source = self.inner[0];
        let above = |node| [node, source];
        [
            above(self.gate),
            above(self.inner[1]),
            above(self.body),
            above(self.outer[1]),
            above(self.outer[0]),
            above(self.substrate.unwrap_or(source)),
            [self.heat, GROUND],
        ]
    }

    /// Those that control the junctions of source and drain.
    pub(super) fn ends(&self) -> [[Unknown; 2]; 2] {
        [0, 1].map(|end| [self.junctions[end], self.outer[end]])
    }

    /// Reserves the nodes of the element.
    fn new(layout: &mut dyn Layout, spec: &ElementSpec, shape: Shape) -> SimResult<(Self, Series)> {
        let name = &spec.name;
        let refuse = |message: &str| Err(device_error(name, message));
        let [drain, gate, source, bulk, ref more @ ..] = spec.terminals[..] else {
            return refuse("this transistor needs four nodes");
        };
        let (substrate, heat) = match (more, shape.has_substrate_node) {
            ([], _) => (None, None),
            ([substrate], true) => (Some(*substrate), None),
            ([heat], false) => (None, Some(*heat)),
            ([substrate, heat], true) => (Some(*substrate), Some(*heat)),
            ([_, _], false) => {
                return refuse(
                    "with six nodes the fifth is the substrate, which needs `cosubnode` = 1",
                );
            }
            _ => return refuse("this transistor has six nodes at most"),
        };
        if heat.is_some() && !shape.heats {
            return refuse(
                "a node for the temperature needs a transistor that heats itself: `coselfheat` = 1 \
                 and `rth0` above zero",
            );
        }
        let mut behind = |exists: bool, suffix: &str, node: Unknown| {
            if exists { layout.node_behind(name, suffix, node) } else { node }
        };
        let inner =
            [behind(shape.series[0], "source", source), behind(shape.series[1], "drain", drain)];
        let body = behind(shape.substrate, "body", bulk);
        let junctions =
            [behind(shape.substrate, "sbody", bulk), behind(shape.substrate, "dbody", bulk)];
        let (series, inside) = Series::new(layout, name, "gate", gate, shape.gate);
        let heat = match heat {
            Some(node) => node,
            None if shape.heats => layout.internal_node(name, "temp"),
            None => GROUND,
        };
        layout.other_quantity(heat);
        let outer = [source, drain];
        Ok((Self { inner, outer, gate: inside, body, junctions, substrate, heat }, series))
    }
}

impl Wiring {
    /// Reserves the nodes and entries of the element.
    pub(super) fn new(
        layout: &mut dyn Layout,
        spec: &ElementSpec,
        shape: Shape,
    ) -> SimResult<(Nodes, Self)> {
        let (nodes, gate) = Nodes::new(layout, spec, shape)?;
        let heat = [nodes.heat, GROUND];
        let bulk = spec.terminals[3];
        let [source_end, drain_end] = nodes.junctions;
        let substrate = shape.substrate.then(|| {
            [[bulk, nodes.body], [nodes.body, drain_end], [nodes.body, source_end]]
                .map(|ends| Conductance::new(layout, ends))
        });
        let core = nodes.core();
        let ([source, drain], [outer_source, outer_drain]) = (nodes.inner, nodes.outer);
        let inner = [nodes.gate, drain, source, nodes.body];
        let rows = [nodes.gate, drain, source, nodes.body, outer_drain, outer_source];
        let wiring = Self {
            core: Web::new(layout, rows, &core),
            junctions: nodes.ends().map(|ends| Flow::storing(layout, ends, &[ends, heat])),
            gate,
            substrate,
            lag: shape.lags.then(|| Lag::new(layout, &spec.name, inner, core)),
            heat: shape.heats.then(|| Warming {
                resistance: Conductance::new(layout, heat),
                capacitance: Flow::storing(layout, heat, &[heat]),
                power: Web::new(layout, [nodes.heat], &core),
            }),
        };
        Ok((nodes, wiring))
    }
}

impl Lag {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        [gate, drain, source, body]: [Unknown; 4],
        core: [[Unknown; 2]; CONTROLS],
    ) -> Self {
        let charges = ["channel", "bulk"].map(|suffix| layout.internal_node(name, suffix));
        for row in charges {
            layout.settle_fast(row);
        }
        let [channel, bulk] = charges;
        let [a, b, c, .., heat] = core;
        let controls = [a, b, c, heat, [channel, GROUND], [bulk, GROUND]];
        let rows = [gate, drain, source, body, channel, bulk];
        Self { charges, web: Web::new(layout, rows, &controls) }
    }
}
