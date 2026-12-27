//! What gives nets their values: assignments, gates and ports.

use std::collections::BTreeMap;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Role, ScopeId};
use crate::bits::Bits;
use crate::design::{
    Assign, AssignId, Driver, DriverId, ExprId, Fill, Node, SignalId, Target, Watch,
};
use crate::problem::Checked;
use crate::tree::{Assignment, Binary, Expr, Gate, NetKind, Strengths, Unary};

/// How something drives a net.
pub(super) struct Drive<'e> {
    pub(super) strengths: Strengths,
    pub(super) delays: &'e [Expr],
}

impl Drive<'_> {
    /// Without delay, like a wire.
    pub(super) const PLAIN: Self = Self { strengths: Strengths::STRONG, delays: &[] };
}

impl Elaborator<'_> {
    pub(super) fn continuous(
        &mut self,
        scope: ScopeId,
        drive: &Drive<'_>,
        assignment: &Assignment,
    ) -> Checked<()> {
        self.implicit_net(scope, &assignment.target)?;
        let target = self.target(scope, &assignment.target, Role::Net)?;
        let value = self.for_target(
            scope,
            &assignment.value,
            self.goal_of(&target, assignment.target.place)?,
        )?;
        self.drive(scope, drive, &target, value, assignment.target.place)
    }

    /// Lets `value` drive the net bits of `target`, which are as many.
    pub(super) fn drive(
        &mut self,
        scope: ScopeId,
        drive: &Drive<'_>,
        target: &Target,
        value: ExprId,
        place: Place,
    ) -> Checked<()> {
        let mut drivers = Vec::new();
        let mut low = target.width;
        for part in &target.parts {
            low -= part.width;
            let Some(start) = part.fixed() else {
                let message = "the place of a net that is driven must be constant and inside of it";
                return Err(Problem::error(code::BAD_CONSTANT, place, message).into());
            };
            let id = self.driver(part.signal, start, part.width, drive.strengths, false);
            drivers.push((id, low));
        }
        let delays = match self.delays(scope, drive.delays)? {
            None => None,
            Some(delays) => {
                let pending = self.signal(u64::from(target.width), Fill::Unknown, None, place)?;
                let count = self.signal(64, Fill::Zero, None, place)?;
                Some((delays, pending, count))
            }
        };
        let id = AssignId(self.design.assigns.len() as u32);
        self.design.assigns.push(Assign { value, drivers, delays, place });
        let mut reads = Vec::new();
        self.design.reads(value, &mut reads);
        for signal in reads {
            self.watch(signal, Watch::Assign(id));
        }
        Ok(())
    }

    /// Notes that somebody wants to know when `signal` changes.
    pub(super) fn watch(&mut self, signal: SignalId, watch: Watch) {
        let watches = &mut self.design.signals[signal.index()].watches;
        // The same reader enters all its signals at once.
        if watches.last() != Some(&watch) {
            watches.push(watch);
        }
    }

    pub(super) fn driver(
        &mut self,
        net: SignalId,
        start: u32,
        width: u32,
        strengths: Strengths,
        is_outside: bool,
    ) -> DriverId {
        let driver = Driver { net, start, width, strengths, own: None, is_outside };
        self.design.drivers.push(driver);
        DriverId(self.design.drivers.len() as u32 - 1)
    }

    pub(super) fn gate(
        &mut self,
        scope: ScopeId,
        gate: Gate,
        drive: &Drive<'_>,
        place: Place,
        ends: &[Expr],
    ) -> Checked<()> {
        let (outputs, inputs, fits) = match gate {
            Gate::And(_) | Gate::Or(_) | Gate::Xor(_) => (1, ends.len() - 1, ends.len() >= 2),
            Gate::Buffer(_) => (ends.len() - 1, 1, ends.len() >= 2),
            Gate::Switched { .. } => (1, 2, ends.len() == 3),
            Gate::Pull(_) => (ends.len(), 0, true),
        };
        if !fits {
            let message = "this gate has another number of connections";
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        let (outputs, inputs) = ends.split_at(ends.len().min(outputs).max(ends.len() - inputs));
        let mut values = Vec::new();
        for input in inputs {
            let value = self.alone(scope, input)?;
            if self.design.expr(value).width != 1 {
                let message = "a gate connects single bits";
                return Err(Problem::error(code::BAD_ARGUMENTS, input.place, message).into());
            }
            values.push(value);
        }
        let value = self.gate_value(gate, &values, place)?;
        for output in outputs {
            self.implicit_net(scope, output)?;
            let target = self.target(scope, output, Role::Net)?;
            if target.width != 1 {
                let message = "a gate connects single bits";
                return Err(Problem::error(code::BAD_ARGUMENTS, output.place, message).into());
            }
            self.drive(scope, drive, &target, value, place)?;
        }
        Ok(())
    }

    fn gate_value(&mut self, gate: Gate, inputs: &[ExprId], place: Place) -> Checked<ExprId> {
        let (operator, inverts) = match gate {
            Gate::Pull(level) => return self.constant(Bits::flag(level), false, place),
            Gate::Switched { active, inverts } => {
                let (data, enable) = (inputs[0], inputs[1]);
                let node = Node::Switched { data, enable, active, inverts };
                return self.node(node, 1, false, place);
            }
            Gate::And(inverts) => (Binary::And, inverts),
            Gate::Or(inverts) => (Binary::Or, inverts),
            Gate::Xor(inverts) => (Binary::Xor, inverts),
            // A buffer makes `x` of `z`, as two inverters do.
            Gate::Buffer(inverts) => {
                let value = self.unary(Unary::Invert, inputs[0], place)?;
                return if inverts { Ok(value) } else { self.unary(Unary::Invert, value, place) };
            }
        };
        let mut value = inputs[0];
        if inputs.len() == 1 {
            value = self.gate_value(Gate::Buffer(false), inputs, place)?;
        }
        for input in &inputs[1..] {
            value = self.binary(operator, value, *input, false, place)?;
        }
        if inverts { self.unary(Unary::Invert, value, place) } else { Ok(value) }
    }

    /// Finds the nets where drivers compete, or where their strength matters. Their drivers get
    /// signals of their own.
    pub(super) fn finish_nets(&mut self) {
        let mut nets: BTreeMap<SignalId, Vec<DriverId>> = BTreeMap::new();
        for (index, driver) in self.design.drivers.iter().enumerate() {
            nets.entry(driver.net).or_default().push(DriverId(index as u32));
        }
        for (net, mut drivers) in nets {
            let of = |id: &DriverId| &self.design.drivers[id.index()];
            drivers.sort_by_key(|id| of(id).start);
            let overlap = drivers.windows(2).any(|pair| {
                let (a, b) = (of(&pair[0]), of(&pair[1]));
                a.start + a.width > b.start
            });
            let is_plain = drivers.iter().all(|id| of(id).strengths == Strengths::STRONG);
            if self.design.signal(net).net == Some(NetKind::Wire) && is_plain && !overlap {
                continue;
            }
            for id in &drivers {
                let (width, place) = (self.design.drivers[id.index()].width, Place::START);
                match self.signal(u64::from(width), Fill::Open, None, place) {
                    Ok(own) => self.design.drivers[id.index()].own = Some(own),
                    Err(problem) => return self.report(*problem),
                }
            }
            self.design.signals[net.index()].rivals = drivers;
        }
    }
}
