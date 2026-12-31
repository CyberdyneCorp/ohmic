//! Where analog and digital nets meet inside the hierarchy of a mixed module.
//!
//! Without `connectrules` both sides get a hidden pin, and the netlist joins them with the
//! bridges that it has for the pins of all digital modules. With rules, an instance of the
//! `connectmodule` that fits stands there (LRM 2.4, 7.5 to 7.8).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::Elaborator;
use super::declare::{PortType, Shape};
use super::drive::Drive;
use super::nets::ways;
use super::scope::{Net, Role, ScopeId, Symbol, View};
use super::wreal::{BITS, NUMBER};
use crate::design::{Joint, Node, Port, SignalId, Target};
use crate::problem::Checked;
use crate::tree::{
    Connect, Direction, Expr, ExprKind, Kind, Module, NetKind, Strength, Strengths, Word,
};

/// A port where the two kinds of nets meet.
#[derive(Clone, Debug)]
pub(super) struct Meeting {
    /// What to call it: the path of the port.
    name: String,
    /// The instance with the port.
    instance: String,
    view: View,
    /// The nodes for its bits, from the highest one.
    nodes: Vec<Arc<str>>,
    discipline: Arc<str>,
    /// Whether the port itself is the analog side.
    is_analog_port: bool,
    /// Whether the digital side drives the analog one, and the reverse.
    to_analog: bool,
    to_digital: bool,
    place: Place,
}

/// What a `connectmodule` looks like from outside.
struct Bridge<'a> {
    rule: &'a Connect,
    number: usize,
    module: &'a Module,
    /// The digital port and the analog one, with their disciplines and directions.
    digital: (usize, Direction, Option<Arc<str>>),
    analog: (usize, Direction, Arc<str>),
    /// Whether the digital port has a real number.
    has_number: bool,
}

/// The digital nets that merged connections share: one for each node, rule and direction.
type Shared = HashMap<(Arc<str>, usize), SignalId>;

impl<'a> Elaborator<'a> {
    /// An analog port meets a digital net outside.
    pub(super) fn meet_outside(
        &mut self,
        outer: ScopeId,
        inner: ScopeId,
        word: &Word,
        port: &PortType,
        net: &Net,
        expr: &Expr,
    ) -> Checked<()> {
        let ExprKind::Name(name, choices) = &expr.kind else {
            let message = format!("the analog port `{}` needs a net, or a part of one", word.text);
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        };
        let view = self.view(outer, name)?;
        let width = net.nodes.len() as u32;
        let is_number = self.is_real(view.signal);
        let start = if is_number {
            let found = self.numbers_in(outer, &view, name, choices)?;
            found.filter(|(_, count)| *count == u64::from(width)).map(|(start, _)| start)
        } else {
            let location = self.location(outer, &view, name, choices)?;
            location.fixed().filter(|_| location.width == width)
        };
        let Some(start) = start else {
            let what = if is_number { "real numbers" } else { "bits" };
            let message = format!("the analog port `{}` needs {width} {what} of a net", word.text);
            return Err(Problem::error(code::WRONG_KIND, expr.place, message).into());
        };
        let (takes, gives) = ways(port.direction);
        if view.role != Role::Net && port.direction == Direction::Output {
            return Err(Self::wrong_kind(expr.place, &name.text, "a net, as an output needs"));
        }
        let (vector, arrays) = if is_number {
            (Some(BITS), port.vector.into_iter().collect())
        } else {
            (port.vector, Vec::new())
        };
        let role = if view.role == Role::Net { Role::Net } else { Role::ReadOnly };
        self.meetings.push(Meeting {
            name: self.flat(inner, &word.text),
            instance: self.scope(inner).path.clone(),
            view: View {
                signal: view.signal,
                start,
                vector,
                arrays,
                signed: is_number,
                role,
                data: None,
            },
            nodes: net.nodes.to_vec(),
            discipline: net.discipline.clone(),
            is_analog_port: true,
            to_analog: takes,
            to_digital: gives && role == Role::Net,
            place: expr.place,
        });
        Ok(())
    }

    /// A digital port meets an analog net outside.
    pub(super) fn meet_inside(
        &mut self,
        inner: ScopeId,
        word: &Word,
        port: &PortType,
        own: &View,
        (nodes, discipline): (Vec<Arc<str>>, Arc<str>),
    ) -> Checked<()> {
        let (takes, gives) = ways(port.direction);
        if takes && own.role != Role::Net {
            return Err(Self::wrong_kind(word.place, &word.text, "a net, as an input must be"));
        }
        self.meetings.push(Meeting {
            name: self.flat(inner, &word.text),
            instance: self.scope(inner).path.clone(),
            view: own.clone(),
            nodes,
            discipline,
            is_analog_port: false,
            to_analog: gives,
            to_digital: takes,
            place: word.place,
        });
        Ok(())
    }

    /// Joins the halves at all places where they meet.
    pub(super) fn join_halves(&mut self) {
        // A rule that no place needs has to be right as well.
        for rule in self.around.connects {
            let result = self.shape_of(rule).map(drop);
            self.check(result);
        }
        let mut shared = Shared::new();
        let mut done = 0;
        // A connect module can have places of this kind inside.
        while done < self.meetings.len() && !self.is_stopped {
            let meetings = self.meetings.split_off(done);
            self.meetings.extend(meetings.iter().cloned());
            done = self.meetings.len();
            let result = self.join(meetings, &mut shared);
            self.check(result);
        }
    }

    fn join(&mut self, meetings: Vec<Meeting>, shared: &mut Shared) -> Checked<()> {
        let mut groups: BTreeMap<(SignalId, u32, u32, Arc<str>), Vec<Meeting>> = BTreeMap::new();
        let mut rest = Vec::new();
        for meeting in meetings {
            if meeting.is_analog_port {
                let Meeting { view, discipline, .. } = &meeting;
                let key = (view.signal, view.start, view.all_bits(), discipline.clone());
                groups.entry(key).or_default().push(meeting);
            } else {
                rest.push(meeting);
            }
        }
        for group in groups.into_values() {
            self.join_analog_ports(group)?;
        }
        for meeting in rest {
            if self.around.has_rules {
                self.join_by_rule(&meeting, shared)?;
            } else {
                self.hidden_pin(&meeting)?;
            }
        }
        Ok(())
    }

    /// Analog ports of one discipline on one digital net share a node, unless a rule splits them.
    fn join_analog_ports(&mut self, group: Vec<Meeting>) -> Checked<()> {
        let is_driven = |this: &Self, view: &View| {
            view.role != Role::Net
                || this.design.drivers.iter().any(|driver| driver.net == view.signal)
        };
        let mut group = group;
        for meeting in &mut group {
            // An `inout` port gives the net its value if nothing digital does.
            if meeting.to_analog && meeting.to_digital {
                meeting.to_analog = is_driven(self, &meeting.view);
            }
        }
        let Some(first) = group.first().cloned() else { return Ok(()) };
        let mut whole = first;
        for other in &group[1..] {
            whole.to_analog |= other.to_analog;
            whole.to_digital |= other.to_digital;
        }
        // Only an input: something inside of it takes what is not driven.
        if !self.around.has_rules {
            self.same_nodes(&whole, &group);
            return self.hidden_pin(&whole);
        }
        let bridge = self.bridge(&whole)?;
        if bridge.rule.is_split {
            return group.iter().try_for_each(|meeting| {
                let bridge = self.bridge(meeting)?;
                let path = format!("{}__{}", meeting.instance, port_of(&meeting.name));
                self.place_bridges(&bridge, meeting, &path)
            });
        }
        self.same_nodes(&whole, &group);
        let path = format!("{}__{}__{}", whole.name, bridge.module.name.text, whole.discipline);
        self.place_bridges(&bridge, &whole, &path)
    }

    fn same_nodes(&mut self, whole: &Meeting, group: &[Meeting]) {
        for other in &group[1..] {
            for (node, same) in other.nodes.iter().zip(&whole.nodes) {
                self.half.renamed.insert(node.clone(), same.clone());
            }
        }
    }

    /// Lets the netlist join the two sides, as it does with the pins of a digital module.
    fn hidden_pin(&mut self, meeting: &Meeting) -> Checked<()> {
        let Meeting { view, nodes, name, place, .. } = meeting;
        self.count(nodes.len(), *place)?;
        let is_real = self.is_real(view.signal);
        if is_real && meeting.to_digital && meeting.to_analog {
            return Err(Self::both_ways(meeting));
        }
        let weak = Strengths { zero: Strength::Outside, one: Strength::Outside };
        let strengths: &[Strengths] = match (meeting.to_digital, meeting.to_analog) {
            (false, _) => &[],
            (true, false) => &[Strengths::STRONG],
            (true, true) => &[Strengths::STRONG, weak],
        };
        let inputs = strengths
            .iter()
            .map(|strengths| {
                self.driver((view.signal, view.start, view.all_bits()), *strengths, *place, true)
            })
            .collect();
        self.design.ports.push(Port {
            name: name.clone(),
            signal: view.signal,
            start: view.start,
            width: view.all_bits(),
            is_real,
            inputs,
            is_output: meeting.to_analog,
            range: None,
        });
        for (at, node) in nodes.iter().enumerate() {
            let terminal = self.terminal(node);
            let bit = (nodes.len() > 1).then(|| nodes.len() - 1 - at);
            let name = bit.map_or_else(|| name.clone(), |bit| format!("{name}[{bit}]"));
            self.design.joints.push(Joint { name, terminal });
        }
        Ok(())
    }

    fn both_ways(meeting: &Meeting) -> Box<Problem> {
        let message = format!(
            "at `{}` a real number and an analog net meet in both directions, and a net with a \
             real number has one driver",
            meeting.name
        );
        Problem::error(code::WRONG_KIND, meeting.place, message)
            .with_help("use `input` or `output` for the port")
            .into()
    }

    /// The number of the terminal at a node.
    pub(super) fn terminal(&mut self, node: &Arc<str>) -> usize {
        let node = self.half.renamed.get(node).unwrap_or(node).clone();
        let terminals = &mut self.half.terminals;
        terminals.iter().position(|known| *known == node).unwrap_or_else(|| {
            terminals.push(node);
            terminals.len() - 1
        })
    }

    /// The first rule for the disciplines and directions at a place. A warning names a later one
    /// with another module.
    fn bridge(&mut self, meeting: &Meeting) -> Checked<Bridge<'a>> {
        let around = self.around;
        let digital = self.digital_disciplines.get(&meeting.view.signal).cloned();
        let is_real = self.is_real(meeting.view.signal);
        let wanted = match (meeting.to_analog, meeting.to_digital) {
            (true, true) => (Direction::Inout, Direction::Inout),
            (false, true) => (Direction::Output, Direction::Input),
            _ => (Direction::Input, Direction::Output),
        };
        let mut found: Option<Bridge<'a>> = None;
        for rule in around.connects {
            let bridge = self.shape_of(rule)?;
            let same = digital.as_ref().zip(bridge.digital.2.as_ref()).is_none_or(|(a, b)| a == b);
            if same
                && bridge.has_number == is_real
                && bridge.analog.2 == meeting.discipline
                && (bridge.digital.1, bridge.analog.1) == wanted
            {
                let Some(first) = &found else {
                    found = Some(bridge);
                    continue;
                };
                let names = [first, &bridge].map(|bridge| bridge.module.name.text.clone());
                if names[0] != names[1] {
                    let [first, other] = names;
                    let message = format!(
                        "the rules for `{first}` and `{other}` both fit at `{}`; the first counts",
                        meeting.name
                    );
                    self.warn(meeting.place, message);
                    break;
                }
            }
        }
        if let Some(bridge) = found {
            return Ok(bridge);
        }
        let shown = digital.as_deref().unwrap_or(if is_real { "wreal" } else { "logic" });
        let (from, to) = match (meeting.to_analog, meeting.to_digital) {
            (true, true) => return Err(self.no_rule(meeting, shown, "in both directions")),
            (true, false) => (shown, &*meeting.discipline),
            _ => (&*meeting.discipline, shown),
        };
        Err(self.no_rule(meeting, shown, &format!("from `{from}` to `{to}`")))
    }

    fn no_rule(&self, meeting: &Meeting, digital: &str, way: &str) -> Box<Problem> {
        let message = format!(
            "no `connect` in the `connectrules` joins `{digital}` and `{}` at `{}` {way}",
            meeting.discipline, meeting.name
        );
        Problem::error(code::WRONG_TYPE, meeting.place, message).into()
    }

    /// What a rule makes of its module.
    fn shape_of(&mut self, rule: &'a Connect) -> Checked<Bridge<'a>> {
        let place = rule.module.place;
        let around = self.around;
        let found = around.modules.iter().enumerate();
        let mut found = found.filter(|(_, module)| module.name.text == rule.module.text);
        let Some((number, module)) = found.next().filter(|(_, module)| module.connects) else {
            let message = format!("there is no `connectmodule {}`", rule.module.text);
            return Err(Problem::error(code::UNKNOWN_NAME, place, message).into());
        };
        let wrong = |message: &str| -> Box<Problem> {
            Problem::error(code::WRONG_KIND, module.name.place, message).into()
        };
        if module.ports.len() != 2 {
            return Err(wrong("a `connectmodule` has two ports, one analog and one digital"));
        }
        let mut ends = Vec::new();
        for (at, word) in module.ports.iter().enumerate() {
            let (direction, own) = super::nets::port_of(module, word)
                .ok_or_else(|| wrong("a port of this `connectmodule` has no direction"))?;
            let analog = self.discipline_of(number, &word.text, word.place)?;
            ends.push((at, direction, own, analog));
        }
        let analog = ends.iter().position(|end| end.3.is_some());
        let digital = ends.iter().position(|end| end.3.is_none());
        let (Some(analog), Some(digital)) = (analog, digital) else {
            return Err(wrong("a `connectmodule` has two ports, one analog and one digital"));
        };
        let mut result = Bridge {
            rule,
            number,
            module,
            digital: (digital, ends[digital].1, ends[digital].2.clone()),
            analog: (analog, ends[analog].1, ends[analog].3.clone().unwrap_or_default()),
            has_number: self.is_number_port(number, &module.ports[digital])?,
        };
        if let Some(given) = &rule.ends {
            self.override_ends(given, &mut result, place)?;
        }
        Ok(result)
    }

    /// `connect m input a, output b;`: the rule gives other disciplines to the ports.
    fn override_ends(
        &self,
        given: &crate::tree::ConnectEnds,
        bridge: &mut Bridge<'_>,
        place: Place,
    ) -> Checked<()> {
        let kinds = [0, 1].map(|at| self.around.kinds.get(&given.disciplines[at]).copied());
        let analog = match kinds {
            [Some(true), Some(false)] => 0,
            [Some(false), Some(true)] => 1,
            _ => {
                let message = "a rule names one continuous and one discrete discipline";
                return Err(Problem::error(code::WRONG_TYPE, place, message).into());
            }
        };
        let own = [bridge.analog.1, bridge.digital.1];
        if given.directions.is_some_and(|given| [given[analog], given[1 - analog]] != own) {
            let message = "the directions of this rule are not those of its `connectmodule`";
            return Err(Problem::error(code::WRONG_KIND, place, message).into());
        }
        bridge.analog.2 = given.disciplines[analog].clone();
        bridge.digital.2 = Some(given.disciplines[1 - analog].clone());
        Ok(())
    }

    /// One digital port on an analog net.
    fn join_by_rule(&mut self, meeting: &Meeting, shared: &mut Shared) -> Checked<()> {
        let bridge = self.bridge(meeting)?;
        let is_both = meeting.to_analog && meeting.to_digital;
        // A net that is driven from both sides cannot be shared through an assignment.
        if bridge.rule.is_split || is_both {
            let path = format!("{}__{}", meeting.instance, port_of(&meeting.name));
            return self.place_bridges(&bridge, meeting, &path);
        }
        for (at, node) in meeting.nodes.iter().enumerate() {
            let bit = meeting.nodes.len() as u32 - 1 - at as u32;
            let key = (node.clone(), rule_number(self.around.connects, bridge.rule));
            let own = self.one_net(&meeting.view, bit);
            let common = match shared.get(&key) {
                Some(signal) => *signal,
                None => {
                    let is_real = self.is_real(own.signal);
                    let kind = if is_real { NUMBER } else { Kind::Net(NetKind::Wire) };
                    let (signed, vector) = (is_real, own.vector);
                    let shape = Shape { kind, signed, vector, arrays: Vec::new(), data: None };
                    let view = self.shaped(&shape, meeting.place)?;
                    shared.insert(key, view.signal);
                    let whole = Meeting {
                        view: view.clone(),
                        nodes: vec![node.clone()],
                        ..meeting.clone()
                    };
                    let digital = bridge.digital.2.as_deref().unwrap_or("logic");
                    let path = format!("{node}__{}__{digital}", bridge.module.name.text);
                    self.place_bridges(&bridge, &whole, &path)?;
                    view.signal
                }
            };
            let common = View { signal: common, start: 0, ..own.clone() };
            let (from, to) = if meeting.to_analog { (&own, &common) } else { (&common, &own) };
            let value = self.bit_of(from, meeting.place)?;
            let target = self.target_of(to);
            self.drive(ScopeId(0), &Drive::PLAIN, &target, value, meeting.place)?;
        }
        Ok(())
    }

    fn target_of(&self, view: &View) -> Target {
        let mut target = Self::whole_target(view);
        for part in &mut target.parts {
            part.start = view.start;
        }
        target
    }

    fn bit_of(&mut self, view: &View, place: Place) -> Checked<crate::design::ExprId> {
        let location = self.target_of(view).parts.swap_remove(0);
        let width = location.width;
        self.node(Node::Read(Box::new(location)), width, view.signed, place)
    }

    /// Places a connect module at every bit.
    fn place_bridges(&mut self, bridge: &Bridge<'a>, meeting: &Meeting, path: &str) -> Checked<()> {
        let count = meeting.nodes.len();
        for (at, node) in meeting.nodes.iter().enumerate() {
            let bit = (count - 1 - at) as u32;
            let path = if count > 1 { format!("{path}[{bit}]") } else { path.to_owned() };
            let view = self.one_net(&meeting.view, bit);
            self.deeper(meeting.place, |this| {
                this.place_bridge(bridge, &view, node, (path, meeting.place))
            })?;
        }
        Ok(())
    }

    fn place_bridge(
        &mut self,
        bridge: &Bridge<'a>,
        view: &View,
        node: &Arc<str>,
        (path, place): (String, Place),
    ) -> Checked<()> {
        self.count(1, place)?;
        self.count_text(path.len(), place)?;
        let module = bridge.module;
        let path = path.strip_prefix(&format!("{}.", self.design.name)).unwrap_or(&path).to_owned();
        let scope = self.module_scope(module, format!("{}.{path}", self.design.name));
        self.scopes[scope.0].module = bridge.number;
        // The parameters of a rule are constants, and see no module.
        let mut given = self.overrides(scope, module, &bridge.rule.parameters)?;
        let ports = self.header(scope, module, &mut given);
        for (at, word) in module.ports.iter().enumerate() {
            self.scopes[scope.0].ports.insert(word.text.clone());
            let Some(port) = ports.get(&word.text) else { continue };
            let range = if port.has_number() { port.elements } else { port.vector };
            if range.is_some() {
                let what = "a vector as a port of a `connectmodule`";
                return Err(Problem::unsupported(word.place, what).into());
            }
            if at == bridge.analog.0 {
                let nodes = [node.clone()].into();
                let discipline = bridge.analog.2.clone();
                self.enter(scope, word, Symbol::Node(Net { nodes, vector: None, discipline }))?;
            } else if matches!(port.kind, Kind::Net(NetKind::Wire) | NUMBER) {
                self.enter(scope, word, Symbol::Signal(view.clone()))?;
            } else {
                let own = self.own_port(scope, word, port)?;
                let value = self.bit_of(&own, word.place)?;
                let target = self.target_of(view);
                self.drive(scope, &Drive::PLAIN, &target, value, word.place)?;
            }
        }
        self.body(scope, &module.items);
        Ok(())
    }
}

fn rule_number(rules: &[Connect], rule: &Connect) -> usize {
    rules.iter().position(|known| std::ptr::eq(known, rule)).unwrap_or(0)
}

/// The last part of a path.
fn port_of(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, port)| port)
}

impl Elaborator<'_> {
    /// One bit of a view without arrays, or one real number. They count from the last one.
    fn one_net(&self, view: &View, place: u32) -> View {
        let is_real = self.is_real(view.signal);
        let width = view.width();
        let distance = if is_real { view.all_bits() - (place + 1) * width } else { place };
        View {
            signal: view.signal,
            start: view.start + distance,
            vector: is_real.then_some(BITS),
            arrays: Vec::new(),
            signed: is_real,
            role: view.role,
            data: None,
        }
    }
}
