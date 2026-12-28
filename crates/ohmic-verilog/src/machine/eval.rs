//! Values of expressions.

use ohmic_veriloga::Place;

use super::State;
use crate::bits::{Bits, Limb, limbs};
use crate::design::{Design, ExprId, FunctionId, Location, Node, RealOp};
use crate::limits::CALL_HEIGHT;
use crate::open;
use crate::operate;
use crate::primitive::{Table, level};
use crate::tree::Binary;

impl State {
    /// The value of an expression. After a fault it has no meaning.
    pub(super) fn eval(&mut self, design: &Design, id: ExprId) -> Bits {
        let expr = design.expr(id);
        self.work += 1 + u64::from(expr.width >> 6);
        match &expr.node {
            Node::Constant(bits) => bits.clone(),
            Node::Signal(signal) => self.store.whole(design.signal(*signal)),
            Node::Read(location) => self.read(design, location),
            Node::Unary(operator, value) => operate::unary(*operator, self.eval(design, *value)),
            Node::Binary(operator, a, b, signed) => self.binary(design, *operator, *a, *b, *signed),
            Node::Conditional([condition, yes, no]) => {
                match self.eval(design, *condition).is_true() {
                    Some(true) => self.eval(design, *yes),
                    Some(false) => self.eval(design, *no),
                    None => {
                        let yes = self.eval(design, *yes);
                        yes.merged(&self.eval(design, *no))
                    }
                }
            }
            Node::Concat(parts) => {
                let mut bits = Bits::zero(expr.width);
                let mut low = expr.width;
                for part in parts {
                    let part = self.eval(design, *part);
                    low -= part.width();
                    bits.insert(low, &part);
                }
                bits
            }
            Node::Repeat(part, count) => {
                let part = self.eval(design, *part);
                self.work += u64::from(*count);
                let mut bits = Bits::zero(expr.width);
                (0..*count).for_each(|index| bits.insert(index * part.width(), &part));
                bits
            }
            Node::Resize(value, signed) => self.eval(design, *value).resized(expr.width, *signed),
            Node::Call(function, arguments) => self.call(design, *function, arguments),
            Node::Real(op, operands) => self.real(design, *op, operands, expr.width),
            Node::Time(unit) => Bits::number(64, self.now_in(*unit)),
            Node::Table(outputs, inputs) => {
                let index = inputs.iter().fold(0, |index, input| {
                    index * 3 + usize::from(level(self.eval(design, *input).bit(0)))
                });
                Table::bit(outputs[index])
            }
            Node::Effect(effect) => self.effect(design, effect),
            Node::Pooled(op, operands) => {
                let bits = self.pooled(design, op, operands);
                if bits.width() == expr.width { bits } else { bits.resized(expr.width, false) }
            }
            Node::Passed(input, gateway, level, strength) => {
                self.passed(design, (*input, *gateway), *level, *strength)
            }
            Node::Switched { data, enable, active, inverts, level } => {
                let data = self.eval(design, *data);
                let enable = self.eval(design, *enable);
                operate::switched(&data, &enable, *active, *inverts, *level)
            }
        }
    }

    fn real(&mut self, design: &Design, op: RealOp, operands: &[ExprId], width: u32) -> Bits {
        let mut values = [const { None }; 2];
        for (value, operand) in values.iter_mut().zip(operands) {
            *value = Some(self.eval(design, *operand));
        }
        let number = |at: usize| values[at].as_ref().map_or(0.0, Bits::to_real);
        match op {
            RealOp::OfBits(signed) => {
                let value = values[0].as_ref().and_then(|bits| bits.settled().to_f64(signed));
                Bits::real(value.unwrap_or(0.0))
            }
            RealOp::Round => Bits::from_f64(width, number(0)),
            RealOp::One(calculate) => {
                let a = number(0);
                Bits::real(open::calculated(calculate(a), [a, 0.0]))
            }
            RealOp::Two(calculate) => {
                let (a, b) = (number(0), number(1));
                Bits::real(open::calculated(calculate(a, b), [a, b]))
            }
            RealOp::Test(holds) => Bits::flag(holds(number(0), number(1))),
            RealOp::Time(unit) => Bits::real(self.now as f64 / unit),
        }
    }

    /// The time in units of so many ticks, rounded.
    pub(super) const fn now_in(&self, unit: u64) -> u64 {
        self.now / unit + if self.now % unit * 2 >= unit { 1 } else { 0 }
    }

    fn binary(
        &mut self,
        design: &Design,
        operator: Binary,
        a: ExprId,
        b: ExprId,
        signed: bool,
    ) -> Bits {
        let a = self.eval(design, a);
        // The rest of a condition matters only if it can change the result.
        match (operator, a.is_true()) {
            (Binary::AndAlso, Some(false)) => return Bits::flag(false),
            (Binary::OrElse, Some(true)) => return Bits::flag(true),
            _ => {}
        }
        let counts_down = design.expr(b).signed;
        let b = self.eval(design, b);
        let (width, size) = (u64::from(a.width()), limbs(a.width()) as u64);
        if size > 1 {
            self.count(
                design,
                match operator {
                    Binary::Multiply => size * size,
                    Binary::Divide | Binary::Remainder => width * size,
                    Binary::Power => width * size * size,
                    _ => 0,
                },
                Place::START,
            );
            if self.fault.is_some() {
                return a;
            }
        }
        operate::binary(operator, a, &b, signed, counts_down)
    }

    /// Where a location is now: the first bit of its vector in the signal, and the lowest bit in that
    /// vector. There is none if an index is unknown or outside of its range.
    pub(super) fn place(&mut self, design: &Design, location: &Location) -> Option<(u32, i64)> {
        let mut start = location.start;
        let mut is_inside = true;
        for element in &location.elements {
            let index = self.eval(design, element.index);
            match element.place(&index, design.expr(element.index).signed) {
                Some(offset) => start += offset,
                None => is_inside = false,
            }
        }
        let mut shift = location.shift;
        if let Some((index, subtracts)) = location.select {
            let bits = self.eval(design, index);
            let index = bits.to_i64(design.expr(index).signed)?;
            shift = if subtracts { shift.checked_sub(index)? } else { shift.checked_add(index)? };
        }
        is_inside.then_some((start, shift))
    }

    /// The part of a location that lies in its vector: the first bit in the signal, how many bits of
    /// the location come before it, and the width.
    pub(super) fn visible(
        location: &Location,
        (start, shift): (u32, i64),
    ) -> Option<(u32, u32, u32)> {
        let end = shift.checked_add(i64::from(location.width))?.min(i64::from(location.vector));
        let low = shift.max(0);
        if low >= end {
            return None;
        }
        Some((start + low as u32, (low - shift) as u32, (end - low) as u32))
    }

    fn read(&mut self, design: &Design, location: &Location) -> Bits {
        if !location.hops.is_empty() {
            return self.read_beyond(design, location);
        }
        let signal = design.signal(location.signal);
        let visible = self.place(design, location).and_then(|place| Self::visible(location, place));
        match visible {
            Some((start, 0, width)) if width == location.width => {
                self.store.read(signal, start, width)
            }
            Some((start, before, width)) => {
                let mut bits = Bits::filled(location.width, Limb::X);
                bits.insert(before, &self.store.read(signal, start, width));
                bits
            }
            None => Bits::unknown(location.width),
        }
    }

    fn call(&mut self, design: &Design, id: FunctionId, arguments: &[ExprId]) -> Bits {
        let function = &design.functions[id.index()];
        let result = design.signal(function.result);
        let values: Vec<Bits> = arguments.iter().map(|value| self.eval(design, *value)).collect();
        let code = &design.codes[function.code.index()];
        self.height += function.height;
        if self.height > CALL_HEIGHT {
            let place = code.places.first().copied().unwrap_or(Place::START);
            self.fail("functions call each other too often without coming back", place);
        }
        if self.fault.is_some() {
            self.height -= function.height;
            return Bits::unknown(result.width);
        }
        let locals = function.locals.iter().flatten().map(|local| design.signal(*local));
        let outer: Vec<Bits> = locals.clone().map(|local| self.store.whole(local)).collect();
        self.work += outer.len() as u64;
        locals.clone().for_each(|local| self.store.clear(local));
        for (signal, value) in function.arguments.iter().zip(&values) {
            self.store.write(design.signal(*signal), 0, value);
        }
        self.run_function(design, code);
        let value = self.store.whole(result);
        for (local, outer) in locals.zip(&outer) {
            self.store.write(local, 0, outer);
        }
        self.height -= function.height;
        value
    }
}
