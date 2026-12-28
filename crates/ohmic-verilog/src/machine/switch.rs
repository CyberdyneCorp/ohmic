//! Strengths of single bits, and switches.

use super::{Event, State};
use crate::bits::{Bit, Bits, LIMB};
use crate::design::{Design, Gateway, SignalId, Source};
use crate::strength::Span;
use crate::tree::{NetKind, Strength, Strengths};

/// Which drivers of a net count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    All,
    /// Those inside of the module.
    Inside,
    /// All but the switches in both directions.
    Unlinked,
}

impl State {
    /// The level of one bit of a net with its strength, as its drivers make it.
    pub(super) fn span(&self, design: &Design, net: SignalId, bit: u32, whose: Whose) -> Span {
        let signal = design.signal(net);
        let mut span = Span::of_net(signal.net);
        if signal.rivals.is_empty() && span == Span::OPEN && !signal.is_stored() {
            let bit = self.beneath(design, net, bit, 1).bit(0);
            return Span::new(bit, Strengths::STRONG);
        }
        for id in signal.rivals.get((bit / LIMB) as usize).into_iter().flatten() {
            let driver = &design.drivers[id.index()];
            let counts = match whose {
                Whose::All => true,
                Whose::Inside => !driver.is_outside,
                Whose::Unlinked => !driver.is_linked,
            };
            if let Some(own) = driver.own
                && counts
                && (driver.start..driver.start + driver.width).contains(&bit)
            {
                let value = self.store.bit(design.signal(own), bit - driver.start);
                span = span.join(Span::new(value, driver.strengths), signal.net);
            }
        }
        // Charge counts if nothing drives the net but weaker charge or as much.
        if let Some(NetKind::Stored(charge)) = signal.net
            && matches!(
                span.most(),
                Strength::Open | Strength::Small | Strength::Medium | Strength::Large
            )
            && span.most() <= charge
        {
            let kept = self.beneath(design, net, bit, 1).bit(0);
            span = span.join(Span::new(kept, Strengths { zero: charge, one: charge }), signal.net);
        }
        span
    }

    /// The same as everybody sees it: `force` is strong.
    pub(super) fn seen(&self, design: &Design, net: SignalId, bit: u32) -> Span {
        if self.forced(design, net).is_some_and(|forced| forced.bit(bit) == Bit::One) {
            return Span::new(self.store.bit(design.signal(net), bit), Strengths::STRONG);
        }
        self.span(design, net, bit, Whose::All)
    }

    /// One share of what a switch lets through.
    pub(super) fn passed(
        &mut self,
        design: &Design,
        (input, gateway): (Source, Gateway),
        level: bool,
        strength: Strength,
    ) -> Bits {
        let span = match input {
            Source::Net(net, bit) => self.seen(design, net, bit),
            Source::Value(value) => Span::new(self.eval(design, value).bit(0), Strengths::STRONG),
        };
        let state = self.gateway(design, gateway);
        one_bit(through(span, gateway, state).share(level, strength))
    }

    /// Whether a switch conducts, if that is known.
    fn gateway(&mut self, design: &Design, gateway: Gateway) -> Option<bool> {
        let Some((enable, active)) = gateway.enable else { return Some(true) };
        self.eval(design, enable).is_true().map(|enable| enable == active)
    }

    pub(super) fn queue_group(&mut self, design: &Design, index: u32) {
        let place = design.assigns.len() + design.holds.len() + index as usize;
        if !std::mem::replace(&mut self.queued[place], true) {
            self.active.push_back(Event::Group(index));
        }
    }

    /// Finds the levels of nets that switches connect in both directions. Each one gets what comes
    /// from the others, without what it gives itself.
    pub(super) fn solve_group(&mut self, design: &Design, index: u32) {
        self.queued[design.assigns.len() + design.holds.len() + index as usize] = false;
        let group = &design.groups[index as usize];
        let states: Vec<Option<bool>> =
            group.links.iter().map(|link| self.gateway(design, link.gateway)).collect();
        let given: Vec<Span> = group
            .terminals
            .iter()
            .map(|terminal| {
                if self.forced(design, terminal.net).is_some() {
                    self.seen(design, terminal.net, terminal.bit)
                } else {
                    self.span(design, terminal.net, terminal.bit, Whose::Unlinked)
                }
            })
            .collect();
        for (number, terminal) in group.terminals.iter().enumerate() {
            let mut spans = given.clone();
            spans[number] = Span::OPEN;
            let mut is_new = true;
            while is_new && self.fault.is_none() {
                is_new = false;
                self.count(design, 2 * group.links.len() as u64, group.place);
                let links = group.links.iter().zip(&states);
                for (link, state) in links.clone().chain(links.rev()) {
                    let [a, b] = link.ends;
                    for (from, to) in [(a, b), (b, a)] {
                        let kind = design.signal(group.terminals[to].net).net;
                        let new = spans[to].join(through(spans[from], link.gateway, *state), kind);
                        is_new |= new != spans[to];
                        spans[to] = new;
                    }
                }
            }
            for (driver, level, strength) in &terminal.drivers {
                self.drive(design, *driver, &one_bit(spans[number].share(*level, *strength)));
            }
        }
    }
}

fn through(span: Span, gateway: Gateway, state: Option<bool>) -> Span {
    match state {
        Some(true) => span.passed(gateway.is_resistive),
        Some(false) => Span::OPEN,
        None => span.passed(gateway.is_resistive).perhaps(),
    }
}

fn one_bit(bit: Bit) -> Bits {
    let mut bits = Bits::zero(1);
    bits.set_bit(0, bit);
    bits
}
