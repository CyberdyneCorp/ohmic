//! Delays of the paths through a module, chapter 14 of the standard.
//!
//! An output with such delays gets a signal of its own inside. What is outside follows it, one bit
//! at a time, after the delay of the paths whose inputs changed last.

use std::collections::{BTreeMap, HashMap};

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Role, ScopeId, Symbol, View};
use crate::bits::Bits;
use crate::design::{
    Delay, Delays, Fill, Location, Node, Origin, PathDelay, SignalId, Target, Watch,
};
use crate::problem::Checked;
use crate::tree::{Edge, Expr, ExprKind, Item, Path, Strengths, When};

/// Outputs with paths: what they drive outside, by their signals inside.
pub(super) type PathOutputs = BTreeMap<SignalId, (Target, Place)>;

/// Whether a path ends at a port.
pub(super) fn has_path(items: &[Item], port: &str) -> bool {
    items.iter().any(|item| match item {
        Item::Path(path) => path
            .outputs
            .iter()
            .any(|end| matches!(&end.kind, ExprKind::Name(word, _) if *word.text == *port)),
        _ => false,
    })
}

impl Elaborator<'_> {
    /// Collects the paths of all modules, and drives the outputs that have some.
    pub(super) fn finish_paths(&mut self, paths: &[(ScopeId, &Path)]) -> Checked<()> {
        let mut found: HashMap<(SignalId, u32), Vec<PathDelay>> = HashMap::new();
        let mut origins = HashMap::new();
        for (scope, path) in paths {
            let result = self.path((*scope, path), &mut origins, &mut found);
            self.check(result);
        }
        for (inside, (target, place)) in std::mem::take(&mut self.path_outputs) {
            let width = self.design.signal(inside).width;
            for bit in 0..target.width {
                let Some(end) = super::array::slice_of(&target, bit, 1) else { continue };
                let value = if bit < width {
                    let part = Location::bit(inside, width, bit);
                    self.node(Node::Read(Box::new(part)), 1, false, place)?
                } else {
                    self.constant(Bits::zero(1), false, place)?
                };
                let delays = found.remove(&(inside, bit));
                let none = Delays { rise: Delay::Fixed(0), fall: Delay::Fixed(0), off: None };
                let timed = delays.is_some().then_some(none);
                let id = self.drive_with(&end, value, (Strengths::STRONG, timed), place)?;
                self.design.assigns[id.index()].paths = delays.unwrap_or_default();
            }
        }
        Ok(())
    }

    fn path(
        &mut self,
        (scope, path): (ScopeId, &Path),
        origins: &mut HashMap<(SignalId, u32, u32, Edge), u32>,
        found: &mut HashMap<(SignalId, u32), Vec<PathDelay>>,
    ) -> Checked<()> {
        let mut delays = Vec::new();
        for delay in &path.delays {
            match self.delay(scope, delay)? {
                Delay::Fixed(ticks) => delays.push(ticks),
                Delay::Scaled(..) => {
                    let message = "the delay of a path must be constant";
                    return Err(Problem::error(code::BAD_CONSTANT, delay.place, message).into());
                }
            }
        }
        let delays = transitions(&delays);
        let condition = match &path.when {
            When::If(condition) => Some(self.alone(scope, condition)?),
            _ => None,
        };
        let is_otherwise = matches!(path.when, When::Otherwise);
        for output in &path.outputs {
            let (view, (first, width)) = self.port_part(scope, output)?;
            if !self.path_outputs.contains_key(&view.signal) {
                let message = "a path ends at an `output` of its module that is digital";
                return Err(Problem::error(code::WRONG_KIND, output.place, message).into());
            }
            for input in &path.inputs {
                let (source, (start, count)) = self.port_part(scope, input)?;
                if !path.is_full && count != width {
                    let message = format!(
                        "`=>` connects bit by bit, and here are {count} and {width}; `*>` connects \
                         all with all"
                    );
                    return Err(Problem::error(code::WRONG_KIND, input.place, message).into());
                }
                for bit in 0..width {
                    let part = if path.is_full { (start, count) } else { (start + bit, 1) };
                    let origin =
                        self.origin((source.signal, part.0, part.1, path.edge), origins, input)?;
                    let path = PathDelay { origin, condition, is_otherwise, delays };
                    found.entry((view.signal, first + bit)).or_default().push(path);
                }
            }
        }
        Ok(())
    }

    /// A port, and the bits of its signal that an expression names.
    fn port_part(&mut self, scope: ScopeId, expr: &Expr) -> Checked<(View, (u32, u32))> {
        let ExprKind::Name(word, choices) = &expr.kind else {
            return Err(Self::not_single(expr.place));
        };
        if !matches!(self.find(scope, &word.text), Some((_, Symbol::Signal(_)))) {
            return Err(Self::wrong_kind(word.place, &word.text, "a digital port of this module"));
        }
        let view = self.view(scope, word)?;
        let part = self.location(scope, &view, word, choices)?;
        let Some(start) = part.fixed() else {
            let message = "a path needs a fixed part of a port";
            return Err(Problem::error(code::BAD_CONSTANT, expr.place, message).into());
        };
        Ok((view, (start, part.width)))
    }

    /// The input of a path, which remembers when it changed.
    fn origin(
        &mut self,
        part: (SignalId, u32, u32, Edge),
        origins: &mut HashMap<(SignalId, u32, u32, Edge), u32>,
        input: &Expr,
    ) -> Checked<u32> {
        if let Some(known) = origins.get(&part) {
            return Ok(*known);
        }
        let (signal, start, width, edge) = part;
        let last = self.signal(u64::from(width), Fill::Unknown, None, input.place)?;
        let moment = self.signal(64, Fill::Zero, None, input.place)?;
        let number = self.design.origins.len() as u32;
        self.design.origins.push(Origin { signal, start, edge, last, moment });
        self.watch(signal, Watch::Origin(number));
        origins.insert(part, number);
        Ok(number)
    }

    /// Notes an output that has paths. `inside` is its own signal.
    pub(super) fn path_output(&mut self, inside: &View, target: Target, place: Place) {
        self.path_outputs.insert(inside.signal, (target, place));
    }

    /// The port of the netlist for an output with paths: the signal that follows the one inside.
    pub(super) fn path_port(&mut self, inside: &View, place: Place) -> Checked<View> {
        let kind = crate::tree::NetKind::Wire;
        let width = inside.all_bits();
        let signal = self.signal(u64::from(width), Fill::Open, Some(kind), place)?;
        let target = Target { width, parts: vec![Location::whole(signal, width)], is_text: false };
        self.path_output(inside, target, place);
        Ok(View { signal, role: Role::Net, ..inside.clone() })
    }
}

/// The delays for all changes between 0, 1, `z` and `x`, in the order of table 14-1 of the standard:
/// 01, 10, 0z, z1, 1z, z0, 0x, x1, 1x, x0, xz, zx.
fn transitions(given: &[u64]) -> [u64; 12] {
    let first = match *given {
        [all] => [all; 6],
        [rise, fall] => [rise, fall, rise, rise, fall, fall],
        [rise, fall, off] => [rise, fall, off, rise, off, fall],
        _ => std::array::from_fn(|at| given.get(at).copied().unwrap_or_default()),
    };
    let [zero_one, one_zero, zero_open, open_one, one_open, open_zero] = first;
    let unknown = [
        zero_one.min(zero_open),
        zero_one.max(open_one),
        one_zero.min(one_open),
        one_zero.max(open_zero),
        one_open.max(zero_open),
        open_one.min(open_zero),
    ];
    std::array::from_fn(|at| match at {
        0..6 => first[at],
        _ => given.get(at).copied().unwrap_or(unknown[at - 6]),
    })
}
