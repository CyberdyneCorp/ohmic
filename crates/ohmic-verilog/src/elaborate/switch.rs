//! Switches, whose outputs have the strengths of their inputs.
//!
//! What a switch gives is split into drivers with one strength each, see
//! [`Span::share`](crate::strength::Span::share). Which strengths can occur is known when all
//! other drivers are.

use std::collections::BTreeMap;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::scope::ScopeId;
use crate::design::{
    Delays, ExprId, Fill, Gateway, Group, Link, Node, SignalId, Source, Target, Terminal, Watch,
};
use crate::problem::Checked;
use crate::tree::{Expr, NetKind, Strength, Strengths};

/// A set of strengths, with a bit for each.
type Levels = u16;

const STRONG: Levels = 1 << Strength::Strong as u16;

/// `nmos` and its relatives.
pub(super) struct Switch {
    input: Source,
    gateway: Gateway,
    target: Target,
    delays: Option<Delays>,
    place: Place,
}

/// `tran` and its relatives.
pub(super) struct Tie {
    ends: [(SignalId, u32); 2],
    gateway: Gateway,
    place: Place,
}

impl Elaborator<'_> {
    /// Enters a switch from `ends[1]` to `ends[0]`. The rest enables it: one input with the level
    /// that does so, or those of a `cmos`.
    pub(super) fn switch(
        &mut self,
        scope: ScopeId,
        (active, is_resistive): (Option<bool>, bool),
        delays: &[Expr],
        place: Place,
        ends: &[Expr],
    ) -> Checked<()> {
        let input = self.single(scope, &ends[1])?;
        let input =
            self.bit_at(input).map_or(Source::Value(input), |(net, bit)| Source::Net(net, bit));
        self.implicit_net(scope, &ends[0])?;
        let target = self.target(scope, &ends[0], super::scope::Role::Net)?;
        if target.width != 1 {
            return Err(Self::not_single(ends[0].place));
        }
        let delays = self.delays(scope, delays)?;
        let enables: &[bool] = match active {
            Some(true) => &[true],
            Some(false) => &[false],
            None => &[true, false],
        };
        for (level, enable) in enables.iter().zip(&ends[2..]) {
            let enable = Some((self.single(scope, enable)?, *level));
            let (target, gateway) = (target.clone(), Gateway { enable, is_resistive });
            self.switches.push(Switch { input, gateway, target, delays, place });
        }
        Ok(())
    }

    /// Enters a switch that conducts in both directions.
    pub(super) fn tie(
        &mut self,
        scope: ScopeId,
        (active, is_resistive): (Option<bool>, bool),
        delays: &[Expr],
        place: Place,
        ends: &[Expr],
    ) -> Checked<()> {
        if let Some(delay) = delays.first() {
            let what = "the delay of a switch in both directions";
            return Err(Problem::unsupported(delay.place, what).into());
        }
        let mut nets = Vec::new();
        for end in &ends[..2] {
            self.implicit_net(scope, end)?;
            let value = self.single(scope, end)?;
            let is_net = |net: &SignalId| {
                let kind = self.design.signal(*net).net;
                kind.is_some_and(|kind| kind != NetKind::Real)
            };
            let Some(net) = self.bit_at(value).filter(|(net, _)| is_net(net)) else {
                let message = "a switch in both directions needs a fixed bit of a net at each end";
                return Err(Problem::error(code::WRONG_KIND, end.place, message).into());
            };
            nets.push(net);
        }
        let enable = match (active, ends.get(2)) {
            (Some(level), Some(enable)) => Some((self.single(scope, enable)?, level)),
            _ => None,
        };
        let gateway = Gateway { enable, is_resistive };
        self.ties.push(Tie { ends: [nets[0], nets[1]], gateway, place });
        Ok(())
    }

    /// The value of an expression with a single bit.
    fn single(&mut self, scope: ScopeId, expr: &Expr) -> Checked<ExprId> {
        let value = self.alone(scope, expr)?;
        if self.design.expr(value).width == 1 {
            Ok(value)
        } else {
            Err(Self::not_single(expr.place))
        }
    }

    pub(super) fn not_single(place: Place) -> Box<Problem> {
        Problem::error(code::BAD_ARGUMENTS, place, "a gate connects single bits").into()
    }

    /// The bit of a signal that an expression is.
    pub(super) fn bit_at(&self, expr: ExprId) -> Option<(SignalId, u32)> {
        let expr = self.design.expr(expr);
        match &expr.node {
            _ if expr.width != 1 => None,
            Node::Signal(signal) => Some((*signal, 0)),
            Node::Read(part) => Some((part.signal, part.fixed()?)),
            _ => None,
        }
    }

    /// Creates the drivers of all switches, when all others are there.
    pub(super) fn finish_switches(&mut self) -> Checked<()> {
        let (switches, ties) = (std::mem::take(&mut self.switches), std::mem::take(&mut self.ties));
        if switches.is_empty() && ties.is_empty() {
            return Ok(());
        }
        let mut known: BTreeMap<SignalId, Levels> = BTreeMap::new();
        for driver in &self.design.drivers {
            let strengths = driver.strengths;
            *known.entry(driver.net).or_default() |= bit(strengths.zero) | bit(strengths.one);
        }
        let levels = |known: &BTreeMap<SignalId, Levels>, net: SignalId| {
            let of_kind = match self.design.signal(net).net {
                None => STRONG,
                Some(NetKind::Pulled(_)) => bit(Strength::Pull),
                Some(NetKind::Supply(_)) => bit(Strength::Supply),
                Some(NetKind::Stored(charge)) => bit(charge),
                Some(_) => 0,
            };
            // `force` makes every net strong.
            let forced = if self.design.signal(net).holding.is_some() { STRONG } else { 0 };
            known.get(&net).copied().unwrap_or_default() | of_kind | forced
        };
        loop {
            let before = known.clone();
            for switch in &switches {
                let input = match switch.input {
                    Source::Net(net, _) => levels(&known, net),
                    Source::Value(_) => STRONG,
                };
                for part in &switch.target.parts {
                    *known.entry(part.signal).or_default() |=
                        passed(input, switch.gateway.is_resistive);
                }
            }
            for Tie { ends: [(a, _), (b, _)], gateway, .. } in &ties {
                for (from, to) in [(*a, *b), (*b, *a)] {
                    let input = levels(&known, from);
                    *known.entry(to).or_default() |= passed(input, gateway.is_resistive);
                }
            }
            if known == before {
                break;
            }
        }
        let inputs: Vec<Levels> = switches
            .iter()
            .map(|switch| match switch.input {
                Source::Net(net, _) => levels(&known, net),
                Source::Value(_) => STRONG,
            })
            .collect();
        for (switch, input) in switches.iter().zip(inputs) {
            self.place_switch(switch, passed(input, switch.gateway.is_resistive))?;
        }
        self.groups(&ties, &known)
    }

    fn place_switch(&mut self, switch: &Switch, levels: Levels) -> Checked<()> {
        for (level, strength) in shares(levels) {
            let node = Node::Passed(switch.input, switch.gateway, level, strength);
            let value = self.node(node, 1, false, switch.place)?;
            let strengths = Strengths::only(level, strength);
            let id =
                self.drive_with(&switch.target, value, (strengths, switch.delays), switch.place)?;
            if let Source::Net(net, _) = switch.input {
                self.design.signals[net.index()].graded.push(Watch::Assign(id));
            }
        }
        Ok(())
    }

    /// Finds the nets that switches in both directions connect.
    fn groups(&mut self, ties: &[Tie], known: &BTreeMap<SignalId, Levels>) -> Checked<()> {
        let mut group_of: BTreeMap<(SignalId, u32), usize> = BTreeMap::new();
        let mut groups: Vec<Vec<&Tie>> = Vec::new();
        for tie in ties {
            let found = tie.ends.map(|end| group_of.get(&end).copied());
            let group = found[0].or(found[1]).unwrap_or(groups.len());
            if group == groups.len() {
                groups.push(Vec::new());
            }
            groups[group].push(tie);
            // Two groups become one.
            if let [Some(a), Some(b)] = found
                && a != b
            {
                let moved = std::mem::take(&mut groups[b]);
                group_of.values_mut().filter(|group| **group == b).for_each(|group| *group = a);
                groups[a].extend(moved);
            }
            group_of.extend(tie.ends.map(|end| (end, group)));
        }
        for ties in groups.iter().filter(|ties| !ties.is_empty()) {
            self.group(ties, known)?;
        }
        Ok(())
    }

    fn group(&mut self, ties: &[&Tie], known: &BTreeMap<SignalId, Levels>) -> Checked<()> {
        let place = ties[0].place;
        let number = self.design.groups.len() as u32;
        let mut terminals: Vec<Terminal> = Vec::new();
        let mut numbers = BTreeMap::new();
        let mut links = Vec::new();
        for tie in ties {
            let ends = tie.ends.map(|(net, bit)| {
                *numbers.entry((net, bit)).or_insert_with(|| {
                    terminals.push(Terminal { net, bit, drivers: Vec::new() });
                    terminals.len() - 1
                })
            });
            links.push(Link { ends, gateway: tie.gateway });
            if let Some((enable, _)) = tie.gateway.enable {
                let mut reads = Vec::new();
                self.design.reads(enable, &mut reads);
                reads.into_iter().for_each(|signal| self.watch(signal, Watch::Group(number)));
            }
        }
        for terminal in &mut terminals {
            // A level can come through several switches, each of which may weaken it.
            let mut levels = known.get(&terminal.net).copied().unwrap_or_default();
            levels |= passed(levels, false);
            self.count(2 * levels.count_ones() as usize, place)?;
            for (level, strength) in shares(levels) {
                let bit = (terminal.net, terminal.bit, 1);
                let id = self.driver(bit, Strengths::only(level, strength), place, false);
                self.design.drivers[id.index()].is_linked = true;
                terminal.drivers.push((id, level, strength));
            }
            let signal = &mut self.design.signals[terminal.net.index()];
            signal.graded.push(Watch::Group(number));
            self.watch(terminal.net, Watch::Group(number));
        }
        self.design.groups.push(Group { terminals, links, place });
        Ok(())
    }

    /// `wire #3 a;` delays what all drivers of the net make together. They drive a hidden net, and
    /// that drives the net after the delay.
    pub(super) fn finish_delays(&mut self) -> Checked<()> {
        for (net, delays, place) in std::mem::take(&mut self.net_delays) {
            let signal = self.design.signal(net);
            let (width, kind) = (signal.width, signal.net);
            let is_shown = self
                .design
                .ports
                .iter()
                .any(|port| port.signal == net && !port.inputs.is_empty() && port.is_output);
            if is_shown || self.design.groups.iter().any(|group| group.has(net)) {
                let what = "a delay of a net that is an `inout` port or has a switch in both \
                            directions";
                return Err(Problem::unsupported(place, what).into());
            }
            let hidden = self.signal(u64::from(width), Fill::Open, kind, place)?;
            self.design.signals[hidden.index()].fill = self.design.signal(net).fill;
            for driver in self.design.drivers.iter_mut().filter(|driver| driver.net == net) {
                driver.net = hidden;
            }
            let value = self.node(Node::Signal(hidden), width, false, place)?;
            let part = crate::design::Location::whole(net, width);
            let target = Target { width, parts: vec![part], is_text: false };
            self.drive_with(&target, value, (Strengths::STRONG, Some(delays)), place)?;
        }
        Ok(())
    }
}

const fn bit(strength: Strength) -> Levels {
    1 << strength as u16
}

/// What becomes of some strengths in a switch.
fn passed(levels: Levels, is_resistive: bool) -> Levels {
    let each = Strength::ALL.into_iter().filter(|strength| levels & bit(*strength) != 0);
    each.fold(0, |all, strength| all | bit(strength.passed(is_resistive)))
}

/// The drivers that some strengths need.
fn shares(levels: Levels) -> impl Iterator<Item = (bool, Strength)> {
    let found = Strength::ALL.into_iter().skip(1).filter(move |one| levels & bit(*one) != 0);
    found.flat_map(|strength| [(false, strength), (true, strength)])
}
