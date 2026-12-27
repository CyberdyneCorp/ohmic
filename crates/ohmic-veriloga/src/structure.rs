//! Which unknowns and equations a device has.
//!
//! A model is followed twice. The first time shows what each branch does and which
//! flows and derivatives need an unknown. From this follows which nodes are one.

use ohmic_device::Groups;

use crate::form::{BranchId, ExprId, ExprKind, Module, NodeId, NoiseId, Quantity};
use crate::graph::Id;
use crate::trace::{Subject, Trace, drive};

/// A quantity that needs an unknown of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Extra {
    /// The flow through a branch.
    Flow(BranchId),
    /// The flow into the device through a terminal.
    Terminal(NodeId),
    /// The time derivative in an expression, if this is not only added up. The number
    /// tells apart several uses of the expression, as in a function or loop.
    Rate(ExprId, u32),
    /// An integral over time.
    Integral(ExprId, u32),
    /// A noise source that reaches more than one equation.
    Noise(NoiseId, u32),
    /// A state of a filter, by the use and the order of the derivative.
    State(ExprId, u32, u32),
    /// The input, 0, or the output, 1, of a delay. The number before tells apart several
    /// uses.
    Delay(ExprId, u32, u32),
}

/// The unknowns of a device.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Structure {
    /// For each node the one that stands for it, or nothing for ground.
    pub(crate) roots: Vec<Option<NodeId>>,
    /// Branches that nothing drives: their flow is zero.
    pub(crate) is_open: Vec<bool>,
    /// Branches whose nodes are one.
    pub(crate) is_joined: Vec<bool>,
    /// Unknowns besides the potentials of nodes.
    pub(crate) extras: Vec<Extra>,
}

impl Structure {
    /// Finds the structure from the first look at a device.
    pub(crate) fn new(module: &Module, subject: &Subject, trace: &Trace) -> Self {
        let ground = module.nodes.len();
        let mut groups = Groups::new(ground + 1);
        let mut structure = Self {
            roots: Vec::new(),
            is_open: Vec::new(),
            is_joined: Vec::new(),
            extras: trace.extras.clone(),
        };
        for (index, (branch, driven)) in module.branches.iter().zip(&trace.drives).enumerate() {
            let flow = Extra::Flow(BranchId::new(index));
            let is_read = structure.extras.contains(&flow);
            let kind = trace.graph.number(driven.kind);
            let uses = branch.uses;
            let is_probe = is_read && !uses.drives_potential && !uses.drives_flow;
            let is_open = kind == Some(drive::NONE) && !is_probe;
            let potential = &driven.potential;
            let is_short = kind == Some(drive::POTENTIAL)
                && potential.is_plain()
                && trace.graph.number(potential.still) == Some(0.0);
            let ends = [branch.high, branch.low].map(|node| node.map_or(ground, NodeId::index));
            let is_joined = is_short && !is_read && {
                let mut is_outside = |end: usize| {
                    let mut members = (0..subject.connected).chain([ground]);
                    let group = groups.of(end);
                    members.any(|member| groups.of(member) == group)
                };
                // Two nodes of the circuit must stay two, with a current between them.
                let may_join = !ends.map(&mut is_outside).iter().all(|is| *is)
                    || groups.of(ends[0]) == groups.of(ends[1]);
                if may_join {
                    groups.join(ends[0], ends[1]);
                }
                may_join
            };
            let needs_flow = kind != Some(drive::FLOW) && !is_open && !is_joined;
            if needs_flow && !is_read {
                structure.extras.push(flow);
            }
            structure.is_open.push(is_open);
            structure.is_joined.push(is_joined);
        }
        let is_open = &structure.is_open;
        structure.extras.retain(|extra| match extra {
            Extra::Flow(branch) => !is_open[branch.index()],
            _ => true,
        });
        structure.add_noise(trace);
        let ground = groups.of(ground);
        structure.roots = (0..module.nodes.len())
            .map(|index| groups.of(index))
            .map(|root| (root != ground).then(|| NodeId::new(root)))
            .collect();
        structure
    }

    /// Gives an unknown to each noise source that reaches several branches.
    fn add_noise(&mut self, trace: &Trace) {
        for (index, source) in trace.noise.iter().enumerate() {
            let reaches =
                |noise: &Vec<(u32, Id)>| noise.iter().any(|(known, _)| *known as usize == index);
            // The flow into a terminal has the noise of all branches there.
            let is_seen = self.extras.iter().any(|extra| matches!(extra, Extra::Terminal(_)));
            let count = trace
                .drives
                .iter()
                .filter(|driven| reaches(&driven.flow.noise) || reaches(&driven.potential.noise))
                .count();
            if count > 1 || (is_seen && count > 0) {
                self.extras.push(Extra::Noise(source.key.0, source.key.1));
            }
        }
    }

    /// For each node whether it is joined with one that a `ddx` names. Such nodes stay
    /// apart there: a derivative by one of them keeps the potentials of the others.
    pub(crate) fn named(&self, module: &Module) -> Vec<bool> {
        let mut roots = Vec::new();
        for expr in &module.exprs {
            if let ExprKind::PartialDerivative { by: Quantity::Potential(node), .. } = expr.kind {
                roots.push(self.roots[node.index()]);
            }
        }
        self.roots.iter().map(|root| roots.contains(root)).collect()
    }

    /// Whether a noise source has an unknown.
    pub(crate) fn has_noise(&self, (source, count): (NoiseId, u32)) -> Option<u32> {
        let extra = Extra::Noise(source, count);
        self.extras.iter().position(|known| *known == extra).map(|index| index as u32)
    }
}
