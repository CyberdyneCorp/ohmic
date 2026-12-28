//! What gives nets their values: assignments, gates and ports.

use std::collections::BTreeMap;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::{Role, ScopeId};
use crate::bits::{Bits, limbs};
use crate::design::{
    Assign, AssignId, Delays, Driver, DriverId, ExprId, Fill, Node, SignalId, Target, Watch,
};
use crate::problem::Checked;
use crate::tree::{Assignment, Binary, Expr, Gate, Gates, NetKind, Strengths, Unary};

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
        let value = self.value_for(scope, &assignment.target, &target, &assignment.value)?;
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
        if self.goal_of(target, place)?.is_real {
            Self::number_drive(drive, place)?;
        }
        let delays = self.delays(scope, drive.delays)?;
        self.drive_with(target, value, (drive.strengths, delays), place).map(|_| ())
    }

    /// The same with delays that are calculated already.
    pub(super) fn drive_with(
        &mut self,
        target: &Target,
        value: ExprId,
        (strengths, delays): (Strengths, Option<Delays>),
        place: Place,
    ) -> Checked<AssignId> {
        let mut drivers = Vec::new();
        let mut low = target.width;
        for part in &target.parts {
            low -= part.width;
            let Some(start) = part.fixed() else {
                let message = "the place of a net that is driven must be constant and inside of it";
                return Err(Problem::error(code::BAD_CONSTANT, place, message).into());
            };
            let part = (part.signal, start, part.width);
            let id = self.driver(part, strengths, place, false);
            drivers.push((id, low));
        }
        let delays = match delays {
            None => None,
            Some(delays) => {
                let pending = self.signal(u64::from(target.width), Fill::Unknown, None, place)?;
                let count = self.signal(64, Fill::Zero, None, place)?;
                Some((delays, pending, count))
            }
        };
        let id = AssignId(self.design.assigns.len() as u32);
        self.design.assigns.push(Assign { value, drivers, delays, paths: Vec::new(), place });
        let mut reads = Vec::new();
        self.design.reads(value, &mut reads);
        for signal in reads {
            self.watch(signal, Watch::Assign(id));
        }
        Ok(id)
    }

    /// The driver of a real number has no strength, and the manual does not say when one of
    /// several delays counts.
    fn number_drive(drive: &Drive<'_>, place: Place) -> Checked<()> {
        if drive.strengths != Strengths::STRONG {
            let message = "the driver of a net with a real number has no strength";
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        if drive.delays.len() > 1 {
            let message = "a real number has one delay, as it does not rise or fall like a level";
            return Err(Problem::error(code::WRONG_TYPE, drive.delays[1].place, message).into());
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
        (net, start, width): (SignalId, u32, u32),
        strengths: Strengths,
        place: Place,
        is_outside: bool,
    ) -> DriverId {
        let driver =
            Driver { net, start, width, strengths, place, own: None, is_outside, is_linked: false };
        self.design.drivers.push(driver);
        DriverId(self.design.drivers.len() as u32 - 1)
    }

    /// A gate, or an array of them, where every connection has one bit or one for each.
    pub(super) fn gates(
        &mut self,
        scope: ScopeId,
        gate: Gate,
        drive: &Drive<'_>,
        gates: &Gates,
    ) -> Checked<()> {
        for element in self.elements(scope, gates.range.as_ref())? {
            let ends = gates.ends.iter().map(|end| self.share_of(scope, end, 1, element));
            let ends = ends.collect::<Checked<Vec<Expr>>>()?;
            self.gate(scope, gate, drive, gates.place, &ends)?;
        }
        Ok(())
    }

    fn gate(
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
            Gate::Switch(Some(_), _) => (1, 2, ends.len() == 3),
            Gate::Switch(None, _) => (1, 3, ends.len() == 4),
            Gate::Tie(active, _) => (2, 0, ends.len() == 2 + usize::from(active.is_some())),
        };
        if !fits {
            let message = "this gate has another number of connections";
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        match gate {
            Gate::Switch(active, is_resistive) => {
                return self.switch(scope, (active, is_resistive), drive.delays, place, ends);
            }
            Gate::Tie(active, is_resistive) => {
                return self.tie(scope, (active, is_resistive), drive.delays, place, ends);
            }
            _ => {}
        }
        let (outputs, inputs) = ends.split_at(ends.len().min(outputs).max(ends.len() - inputs));
        let mut values = Vec::new();
        for input in inputs {
            let value = self.alone(scope, input)?;
            if self.design.expr(value).width != 1 {
                return Err(Self::not_single(input.place));
            }
            values.push(value);
        }
        // An enable that is not known can leave one level open and the other one not.
        let parts: &[Option<bool>] = match gate {
            Gate::Switched { .. } => &[Some(false), Some(true)],
            _ => &[None],
        };
        let values: Checked<Vec<_>> = parts
            .iter()
            .map(|level| {
                Ok((*level, self.gate_value(gate, &values, level.unwrap_or(true), place)?))
            })
            .collect();
        let values = values?;
        for output in outputs {
            self.implicit_net(scope, output)?;
            let target = self.target(scope, output, Role::Net)?;
            if target.width != 1 {
                return Err(Self::not_single(output.place));
            }
            for (level, value) in &values {
                let strengths = level.map_or(drive.strengths, |level| drive.strengths.half(level));
                let drive = Drive { strengths, delays: drive.delays };
                self.drive(scope, &drive, &target, *value, place)?;
            }
        }
        Ok(())
    }

    fn gate_value(
        &mut self,
        gate: Gate,
        inputs: &[ExprId],
        level: bool,
        place: Place,
    ) -> Checked<ExprId> {
        let (operator, inverts) = match gate {
            Gate::Switch(..) | Gate::Tie(..) => return Err(Self::not_single(place)),
            Gate::Pull(level) => return self.constant(Bits::flag(level), false, place),
            Gate::Switched { active, inverts } => {
                let (data, enable) = (inputs[0], inputs[1]);
                let node = Node::Switched { data, enable, active, inverts, level };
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
            value = self.gate_value(Gate::Buffer(false), inputs, level, place)?;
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
            let is_number = self.design.signal(net).net == Some(NetKind::Real);
            if is_number && overlap && !self.has_open_numbers {
                self.two_drivers(&drivers);
                continue;
            }
            let is_shared = drivers.windows(2).any(|pair| {
                let (a, b) = (of(&pair[0]), of(&pair[1]));
                // The two halves of one gate count as one driver.
                let is_same = a.place == b.place && a.strengths != b.strengths;
                a.start + a.width > b.start && !is_same
            });
            if self.design.signal(net).net == Some(NetKind::Single) && is_shared {
                if let Some(word) = self.state.driven.get(&net) {
                    let message = format!(
                        "the variable `{}` has a driver, and this is a second one",
                        word.text
                    );
                    let help = "a net, such as `wire logic`, can have several";
                    self.second_driver(&drivers, &message, help);
                    continue;
                }
                let message = "a `uwire` has one driver, and this is a second one";
                self.second_driver(&drivers, message, "declare it as `wire`");
                continue;
            }
            let is_plain = drivers.iter().all(|id| of(id).strengths == Strengths::STRONG);
            let is_simple = is_number
                || matches!(self.design.signal(net).net, Some(NetKind::Wire | NetKind::Single));
            if is_simple && is_plain && !overlap {
                continue;
            }
            for id in &drivers {
                let (width, place) = (self.design.drivers[id.index()].width, Place::START);
                match self.signal(u64::from(width), Fill::Open, None, place) {
                    Ok(own) => self.design.drivers[id.index()].own = Some(own),
                    Err(problem) => return self.report(*problem),
                }
            }
            self.design.signals[net.index()].rivals = self.by_limb(net, &drivers);
        }
    }

    /// The drivers that reach each limb of a net.
    fn by_limb(&self, net: SignalId, drivers: &[DriverId]) -> Vec<Vec<DriverId>> {
        let mut rivals = vec![Vec::new(); limbs(self.design.signal(net).width)];
        for id in drivers {
            let reached = self.design.drivers[id.index()].limbs();
            rivals[reached].iter_mut().for_each(|here| here.push(*id));
        }
        rivals
    }

    /// LRM 2.4, 6.5.3: a net with a real number has one driver.
    fn two_drivers(&mut self, drivers: &[DriverId]) {
        let message = "a net with a real number has one driver, and this is a second one";
        self.second_driver(
            drivers,
            message,
            "drivers can take turns if all others give `` `wrealZState ``",
        );
    }

    fn second_driver(&mut self, drivers: &[DriverId], message: &str, help: &str) {
        let of = |id: &DriverId| &self.design.drivers[id.index()];
        let pairs = drivers.windows(2);
        let mut pairs =
            pairs.filter(|pair| of(&pair[0]).start + of(&pair[0]).width > of(&pair[1]).start);
        let second = pairs.next().map_or(Place::START, |pair| {
            let later = pair[0].max(pair[1]);
            of(&later).place
        });
        self.report(Problem::error(code::WRONG_KIND, second, message).with_help(help));
    }
}
