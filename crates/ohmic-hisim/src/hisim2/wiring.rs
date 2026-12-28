//! The nodes and matrix entries of a transistor.
//!
//! Which nodes there are is derived from `hsm2set.c` of HiSIM2 2.8.0 of Hiroshima
//! University and STARC, and changed; see `NOTICE.md`.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{ElementSpec, Layout};
use ohmic_models::kit::{Conductance, Flow, Series, Web, device_error};

/// What the parameters say about the nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    /// Whether drain, source and gate have a resistance in series.
    pub(super) series: [bool; 3],
    /// Whether the substrate has resistances.
    pub(super) substrate: bool,
    /// Whether the charges lag behind the voltages.
    pub(super) lags: bool,
}

/// The inner nodes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Nodes {
    pub(super) drain: Unknown,
    pub(super) gate: Unknown,
    pub(super) source: Unknown,
    pub(super) body: Unknown,
    /// The substrate at the junctions of source and drain.
    pub(super) junctions: [Unknown; 2],
}

/// Charges of channel and bulk that follow the voltages with a delay.
#[derive(Clone, Debug)]
pub(super) struct Lag {
    /// Unknowns with the charges by the capacitance of the gate, in volts.
    pub(super) charges: [Unknown; 2],
    /// Gate, drain, source, body and the equations of both charges, by the
    /// voltages from the source and the unknowns.
    pub(super) web: Web<6, 5>,
}

/// All entries.
#[derive(Clone, Debug)]
pub(super) struct Wiring {
    /// Gate, drain, source and body by the voltages from the source.
    pub(super) core: Web<4, 3>,
    /// From the substrate to source and drain.
    pub(super) junctions: [Flow<1>; 2],
    /// Of drain, source and gate.
    pub(super) series: [Series; 3],
    /// In the order of `SUBSTRATE`.
    pub(super) substrate: Option<[Conductance; 5]>,
    pub(super) lag: Option<Lag>,
}

impl Nodes {
    /// The voltages that control the channel: of gate, drain and body above the
    /// source.
    pub(super) fn core(&self) -> [[Unknown; 2]; 3] {
        [self.gate, self.drain, self.body].map(|node| [node, self.source])
    }

    /// Those that control the junctions of source and drain.
    pub(super) fn ends(&self) -> [[Unknown; 2]; 2] {
        [[self.junctions[0], self.source], [self.junctions[1], self.drain]]
    }
}

impl Wiring {
    /// Reserves the nodes and entries of the element.
    pub(super) fn new(
        layout: &mut dyn Layout,
        spec: &ElementSpec,
        shape: Shape,
    ) -> SimResult<(Nodes, Self)> {
        let name = &spec.name;
        let [drain, gate, source, bulk] = spec.terminals[..] else {
            return Err(device_error(name, "this transistor needs four nodes"));
        };
        let outer = [(drain, "drain"), (source, "source"), (gate, "gate")];
        let mut inner = [drain, source, gate];
        let series = std::array::from_fn(|index| {
            let (node, suffix) = outer[index];
            let (series, behind) = Series::new(layout, name, suffix, node, shape.series[index]);
            inner[index] = behind;
            series
        });
        let mut behind = |suffix| {
            if shape.substrate { layout.node_behind(name, suffix, bulk) } else { bulk }
        };
        let nodes = Nodes {
            drain: inner[0],
            source: inner[1],
            gate: inner[2],
            body: behind("body"),
            junctions: [behind("sbody"), behind("dbody")],
        };
        let [source_end, drain_end] = nodes.junctions;
        let substrate = shape.substrate.then(|| {
            [
                [bulk, nodes.body],
                [nodes.body, drain_end],
                [nodes.body, source_end],
                [bulk, drain_end],
                [bulk, source_end],
            ]
            .map(|ends| Conductance::new(layout, ends))
        });
        let core = nodes.core();
        let rows = [nodes.gate, nodes.drain, nodes.source, nodes.body];
        let wiring = Self {
            core: Web::new(layout, rows, &core),
            junctions: nodes.ends().map(|ends| Flow::storing(layout, ends, &[ends])),
            series,
            substrate,
            lag: shape.lags.then(|| Lag::new(layout, name, rows, core)),
        };
        Ok((nodes, wiring))
    }
}

impl Lag {
    fn new(
        layout: &mut dyn Layout,
        name: &str,
        [gate, drain, source, body]: [Unknown; 4],
        core: [[Unknown; 2]; 3],
    ) -> Self {
        let charges = ["channel", "bulk"].map(|suffix| layout.internal_node(name, suffix));
        for row in charges {
            layout.settle_fast(row);
        }
        let [channel, bulk] = charges;
        let [a, b, c] = core;
        let controls = [a, b, c, [channel, Unknown::GROUND], [bulk, Unknown::GROUND]];
        let rows = [gate, drain, source, body, channel, bulk];
        Self { charges, web: Web::new(layout, rows, &controls) }
    }
}
