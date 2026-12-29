//! Arrays of instances and gates, 7.1.5 and 12.1.2 of the standard.

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Extent, ScopeId};
use crate::design::{ExprId, Location, Node, Target};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{Binary, Expr, ExprKind, Range};

/// Which element of an array an instance is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Element {
    /// The number behind its name.
    pub(super) index: i64,
    /// How many come after it.
    pub(super) after: u32,
    pub(super) count: u32,
}

impl Elaborator<'_> {
    /// The elements of an array, or a single one that is none.
    pub(super) fn elements(
        &mut self,
        scope: ScopeId,
        range: Option<&Range>,
    ) -> Checked<Vec<Option<Element>>> {
        let Some(range) = range else { return Ok(vec![None]) };
        let Extent { left, right } = self.extent(scope, range)?;
        let count = left.abs_diff(right) + 1;
        self.count(usize::try_from(count).unwrap_or(usize::MAX), range.left.place)?;
        let count = count as u32;
        let step = if left > right { -1 } else { 1 };
        // Icarus Verilog begins with the element on the right.
        Ok((0..count)
            .rev()
            .map(|at| {
                let index = left + step * i64::from(at);
                Some(Element { index, after: count - 1 - at, count })
            })
            .collect())
    }

    /// What an element connects to a port of so many bits: all of the expression if it has as many,
    /// or else its own part.
    pub(super) fn share_of(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        width: u32,
        element: Option<Element>,
    ) -> Checked<Expr> {
        let Some(Element { after, count, .. }) = element else { return Ok(expr.clone()) };
        let found = match self.nodes_of(scope, expr)? {
            Some(nodes) => nodes.len() as u32,
            None => self.vector_size(scope, expr)?.width,
        };
        if found == width {
            return Ok(expr.clone());
        }
        if u64::from(found) != u64::from(width) * u64::from(count) {
            let message = if count == 1 {
                format!("the port has {width} bits, and what is connected to it has {found}")
            } else {
                format!(
                    "each of {count} instances takes {width} bits, and this has {found}: it needs as \
                 many as one of them, or as all together"
                )
            };
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        }
        let kind = ExprKind::Slice(Box::new(expr.clone()), after * width, width);
        Ok(Expr { kind, place: expr.place, height: expr.height + 1 })
    }

    pub(super) fn slice(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        (low, width): (u32, u32),
    ) -> Checked<ExprId> {
        let value = self.alone(scope, expr)?;
        self.cut(value, low, width, expr.place)
    }

    /// So many bits of a value, from the bit `low` on.
    pub(super) fn cut(
        &mut self,
        mut value: ExprId,
        mut low: u32,
        width: u32,
        place: Place,
    ) -> Checked<ExprId> {
        if low == 0 && self.design.expr(value).width == width {
            return self.with_sign(value, false, place);
        }
        if let Some(bits) = self.known(value) {
            let bits = bits.extract(low, width);
            return self.constant(bits, false, place);
        }
        // The part of a concatenation in which all of it lies.
        while let Node::Concat(parts) = &self.design.expr(value).node {
            let mut start = self.design.expr(value).width;
            let part = parts.iter().find(|part| {
                start -= self.design.expr(**part).width;
                start <= low
            });
            let is_inside = |part: &&ExprId| low - start + width <= self.design.expr(**part).width;
            let Some(part) = part.filter(is_inside) else { break };
            (value, low) = (*part, low - start);
        }
        let part = match &self.design.expr(value).node {
            Node::Signal(signal) => {
                Some(Location::whole(*signal, self.design.signal(*signal).width))
            }
            Node::Read(part) => Some((**part).clone()),
            _ => None,
        };
        if let Some(mut part) = part {
            (part.shift, part.width) = (part.shift + i64::from(low), width);
            return self.node(Node::Read(Box::new(part)), width, false, place);
        }
        let low =
            self.constant(crate::bits::Bits::number(INTEGER, u64::from(low)), false, place)?;
        let shifted = self.binary(Binary::ShiftRight, value, low, false, place)?;
        self.resized(shifted, width, false, place)
    }
}

/// So many bits of a target, from the bit `low` on.
pub(super) fn slice_of(target: &Target, low: u32, width: u32) -> Option<Target> {
    let mut parts = Vec::new();
    let mut start = target.width;
    for part in &target.parts {
        start -= part.width;
        let (first, last) = (low.max(start), (low + width).min(start + part.width));
        if first < last {
            let begin = part.fixed()?;
            let (elements, select) = (Vec::new(), None);
            let (start, width) = (begin + first - start, last - first);
            let signal = part.signal;
            parts.push(Location {
                signal,
                start,
                elements,
                vector: width,
                shift: 0,
                select,
                width,
                hops: Vec::new(),
            });
        }
    }
    Some(Target { parts, width, is_text: false })
}
