//! Modules that do nothing but connect others, as programs for place and route write them.
//!
//! This is for a comparison of circuits, where nothing may be left out in silence: whatever is no
//! connection is an error at its place.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, Sources, code};

use crate::Library;
use crate::bits::Bit;
use crate::limits::WIDEST;
use crate::number::Literal;
use crate::problem::Checked;
pub use crate::tree::Word;
use crate::tree::{
    Assignment, Binary, Choice, Connections, Declaration, Declared, Direction, Expr, ExprKind,
    Instance, Item, Kind, Module, NetKind, Range, Strengths, Type, Unary,
};

/// Most errors that are reported. The rest would say the same.
const PROBLEMS: usize = 20;
/// Most nets of a file, each bit of a vector counted.
const NETS: usize = 1 << 22;
/// Most bits at the pins of all instances and in all assignments.
const ENDS: usize = 1 << 24;

/// A module that only connects.
#[derive(Clone, Debug)]
pub struct Wiring {
    /// Its name.
    pub name: Word,
    /// Its ports in their order.
    pub ports: Vec<Port>,
    /// All nets, those of the ports among them. A vector has one for each bit.
    pub nets: Vec<Net>,
    /// What `assign` makes one net.
    pub joints: Vec<Joint>,
    /// The instances of other modules.
    pub instances: Vec<Placed>,
}

/// A port of a module.
#[derive(Clone, Debug)]
pub struct Port {
    /// Its name.
    pub name: Word,
    /// The numbers of its nets, the leftmost bit first.
    pub nets: Vec<usize>,
}

/// One wire.
#[derive(Clone, Debug)]
pub struct Net {
    /// The name of the wire or of its vector.
    pub name: Arc<str>,
    /// Its number in the vector, if it is a part of one.
    pub bit: Option<i64>,
    /// Where it is declared, or first used.
    pub place: Place,
}

/// What one bit of a pin is connected to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// A net, by its number.
    Net(u32),
    /// A constant level: `1'b0` or `1'b1`.
    Level(bool),
    /// Nothing: `1'bz`.
    Open,
}

/// Two ends that are one net.
#[derive(Clone, Copy, Debug)]
pub struct Joint {
    /// What is on the left side and on the right side.
    pub ends: [End; 2],
    /// Where this is said.
    pub place: Place,
}

/// What stands between the parentheses of a pin.
#[derive(Clone, Debug)]
pub struct Ends {
    /// One for each bit, the leftmost first. Nothing for an empty pair of parentheses.
    pub bits: Vec<End>,
    /// Whether it is a number without a width, which takes that of the pin.
    pub is_flexible: bool,
}

/// What an instance connects.
#[derive(Clone, Debug)]
pub enum Pins {
    /// By the order of the ports.
    Ordered(Vec<Ends>),
    /// By name.
    Named(Vec<(Word, Ends)>),
}

/// The value of a parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    /// A number.
    Number(f64),
    /// A text.
    Text(Arc<str>),
}

/// An instance.
#[derive(Clone, Debug)]
pub struct Placed {
    /// The module or cell that it is made of.
    pub module: Word,
    /// Its own name.
    pub name: Word,
    /// The parameters that it sets by name.
    pub parameters: Vec<(Word, Setting)>,
    /// What its pins are connected to.
    pub pins: Pins,
}

impl Library {
    /// All modules, if they only connect others. The errors name what does more, such as `always`
    /// or an operator.
    pub fn wirings(&self) -> Result<Vec<Wiring>, Vec<Problem>> {
        let mut problems = Vec::new();
        for primitive in &self.file.primitives {
            problems.push(*behaviour(primitive.name.place, "the table of a primitive"));
        }
        let mut room = Room { nets: NETS, ends: ENDS };
        let mut found = Vec::new();
        for module in &self.file.modules {
            let mut reader = Reader::new(module, &self.sources, &mut room);
            found.push(reader.read());
            problems.append(&mut reader.problems);
            if problems.len() >= PROBLEMS {
                break;
            }
        }
        problems.truncate(PROBLEMS);
        if problems.is_empty() { Ok(found) } else { Err(problems) }
    }
}

/// How much more a file may ask for.
struct Room {
    nets: usize,
    ends: usize,
}

fn behaviour(place: Place, what: &str) -> Box<Problem> {
    let message = format!("{what} is behaviour, and only connections can be compared");
    let help = "a netlist behind synthesis has modules, wires, `assign` between nets and instances";
    Box::new(Problem::error(code::UNSUPPORTED, place, message).with_help(help))
}

fn error(code: &'static str, place: Place, message: String) -> Box<Problem> {
    Box::new(Problem::error(code, place, message))
}

/// The nets of a name.
struct Vector {
    first: usize,
    range: Option<(i64, i64)>,
    direction: Option<Direction>,
}

impl Vector {
    /// The nets from the bit `left` to the bit `right`, or nothing if one is not there.
    fn slice(&self, left: i64, right: i64) -> Option<Vec<usize>> {
        let (first, last) = self.range?;
        let at = |bit: i64| {
            let is_inside = (first.min(last)..=first.max(last)).contains(&bit);
            is_inside.then(|| self.first + bit.abs_diff(first) as usize)
        };
        let (start, end) = (at(left)?, at(right)?);
        (start <= end).then(|| (start..=end).collect())
    }

    fn all(&self) -> Vec<usize> {
        let width = self.range.map_or(1, |(left, right)| left.abs_diff(right) as usize + 1);
        (self.first..self.first + width).collect()
    }
}

struct Reader<'a> {
    module: &'a Module,
    sources: &'a Sources,
    room: &'a mut Room,
    parameters: HashMap<Arc<str>, &'a Expr>,
    known: HashMap<Arc<str>, Vector>,
    found: Wiring,
    problems: Vec<Problem>,
}

impl<'a> Reader<'a> {
    fn new(module: &'a Module, sources: &'a Sources, room: &'a mut Room) -> Self {
        let found = Wiring {
            name: module.name.clone(),
            ports: Vec::new(),
            nets: Vec::new(),
            joints: Vec::new(),
            instances: Vec::new(),
        };
        let (parameters, known) = (HashMap::new(), HashMap::new());
        Self { module, sources, room, parameters, known, found, problems: Vec::new() }
    }

    fn note<T>(&mut self, result: Checked<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(problem) => {
                if self.problems.len() < PROBLEMS {
                    self.problems.push(*problem);
                }
                None
            }
        }
    }

    fn read(&mut self) -> Wiring {
        let module = self.module;
        if module.idle_level.is_some() {
            let found = behaviour(module.name.place, "a level for open pins");
            self.note::<()>(Err(found));
        }
        // Names can be used in front of their declarations.
        for item in &module.items {
            if let Item::Declaration(declaration) = item {
                let done = self.declaration(declaration);
                self.note(done);
            }
        }
        let done = self.ports();
        self.note(done);
        let mut names = HashSet::new();
        for item in &module.items {
            let done = self.item(item, &mut names);
            self.note(done);
        }
        let empty = Wiring {
            name: module.name.clone(),
            ports: Vec::new(),
            nets: Vec::new(),
            joints: Vec::new(),
            instances: Vec::new(),
        };
        std::mem::replace(&mut self.found, empty)
    }

    fn declaration(&mut self, declaration: &'a Declaration) -> Checked<()> {
        match declaration {
            Declaration::Parameters { values, .. } => {
                let values = values.iter().map(|preset| (preset.name.text.clone(), &preset.value));
                self.parameters.extend(values);
                Ok(())
            }
            Declaration::Signals { direction, kind, names, strengths, delays } => {
                if let Some(delay) = delays.first() {
                    return Err(behaviour(delay.place, "a delay"));
                }
                let usual = match kind.kind {
                    Some(Kind::Net(NetKind::Supply(_))) => Strengths::SUPPLY,
                    _ => Strengths::STRONG,
                };
                if let Some(declared) = names.first().filter(|_| *strengths != usual) {
                    return Err(behaviour(declared.name.place, "a strength"));
                }
                names.iter().try_for_each(|declared| self.signal(*direction, kind, declared))
            }
            Declaration::Genvar(words) => match words.first() {
                Some(word) => Err(behaviour(word.place, "`genvar`")),
                None => Ok(()),
            },
            // Only SystemVerilog has the others, which is not read here.
            Declaration::Named(_, Declared { name, .. }) => Err(behaviour(name.place, "a type")),
            Declaration::Types { .. } | Declaration::Import(_) => {
                Err(behaviour(self.module.name.place, "a type"))
            }
        }
    }

    fn signal(
        &mut self,
        direction: Option<Direction>,
        kind: &'a Type,
        declared: &'a Declared,
    ) -> Checked<()> {
        let Declared { name, array, .. } = declared;
        let is_wire = match kind.kind {
            None => true,
            Some(Kind::Net(net)) => {
                matches!(net, NetKind::Wire | NetKind::Single | NetKind::Supply(_))
            }
            Some(_) => false,
        };
        if !is_wire || kind.shape.is_some() || kind.discipline.is_some() || !array.is_empty() {
            let what = format!("`{}`, which is not declared as a plain `wire`,", name.text);
            return Err(behaviour(name.place, &what));
        }
        let range = kind.range.as_ref().map(|range| self.range(range)).transpose()?;
        if let Some(known) = self.known.get_mut(&name.text) {
            // `output y; wire y;` declares one net in two steps.
            let is_second = known.direction.is_some() != direction.is_some();
            if !is_second || known.range != range {
                let message = format!("`{}` is declared twice", name.text);
                return Err(error(code::NAME_TAKEN, name.place, message));
            }
            known.direction = known.direction.or(direction);
            return Ok(());
        }
        let first = self.found.nets.len();
        self.add(name, range, direction)?;
        if let Some(Kind::Net(NetKind::Supply(level))) = kind.kind {
            let place = name.place;
            let nets = first..self.found.nets.len();
            let joint = |net| Joint { ends: [End::Net(net as u32), End::Level(level)], place };
            self.found.joints.extend(nets.map(joint));
        }
        Ok(())
    }

    fn add(
        &mut self,
        name: &Word,
        range: Option<(i64, i64)>,
        direction: Option<Direction>,
    ) -> Checked<()> {
        let bits: Vec<Option<i64>> = match range {
            None => vec![None],
            Some((left, right)) if left >= right => (right..=left).rev().map(Some).collect(),
            Some((left, right)) => (left..=right).map(Some).collect(),
        };
        self.room.nets = self.room.nets.checked_sub(bits.len()).ok_or_else(|| {
            error(code::TOO_LARGE, name.place, format!("the file has more than {NETS} nets"))
        })?;
        let first = self.found.nets.len();
        let net = |bit| Net { name: name.text.clone(), bit, place: name.place };
        self.found.nets.extend(bits.into_iter().map(net));
        self.known.insert(name.text.clone(), Vector { first, range, direction });
        Ok(())
    }

    fn range(&self, range: &Range) -> Checked<(i64, i64)> {
        let (left, right) = (self.whole(&range.left, 0)?, self.whole(&range.right, 0)?);
        if left.abs_diff(right) >= u64::from(WIDEST) {
            let message = format!("a vector has at most {WIDEST} bits");
            return Err(error(code::TOO_LARGE, range.left.place, message));
        }
        Ok((left, right))
    }

    /// A whole number that is known from the text, for the number of a bit.
    fn whole(&self, expr: &Expr, depth: usize) -> Checked<i64> {
        let wrong = || {
            let message = "the number of a bit must be a plain number here".to_owned();
            error(code::BAD_CONSTANT, expr.place, message)
        };
        // A parameter could be defined by itself.
        if depth > 20 {
            return Err(wrong());
        }
        let small = |value: i64| Some(value).filter(|value| value.unsigned_abs() < 1 << 31);
        let value = match &expr.kind {
            ExprKind::Number(Literal::Vector { bits, signed, .. }) => bits.to_i64(*signed),
            ExprKind::Name(word, choices) if choices.is_empty() => {
                let preset = self.parameters.get(&word.text).ok_or_else(wrong)?;
                Some(self.whole(preset, depth + 1)?)
            }
            ExprKind::Unary(Unary::Minus, value) => Some(-self.whole(value, depth + 1)?),
            ExprKind::Binary(operator, sides) => {
                let [a, b] = [&sides[0], &sides[1]].map(|side| self.whole(side, depth + 1));
                match operator {
                    Binary::Add => Some(a? + b?),
                    Binary::Subtract => Some(a? - b?),
                    Binary::Multiply => Some(a? * b?),
                    _ => None,
                }
            }
            _ => None,
        };
        value.and_then(small).ok_or_else(wrong)
    }

    fn ports(&mut self) -> Checked<()> {
        if !self.module.faces.is_empty() {
            let place = self.module.name.place;
            return Err(Problem::unsupported(place, "a port that is no plain name").into());
        }
        let mut seen = HashSet::new();
        for name in &self.module.ports {
            if !seen.insert(&name.text) {
                let message = format!("the port `{}` is there twice", name.text);
                return Err(error(code::NAME_TAKEN, name.place, message));
            }
            let known = self.known.get(&name.text);
            let Some(known) = known.filter(|known| known.direction.is_some()) else {
                let message = format!("the port `{}` has no direction", name.text);
                return Err(error(code::UNKNOWN_NAME, name.place, message));
            };
            self.found.ports.push(Port { name: name.clone(), nets: known.all() });
        }
        let lost = self.known.iter().filter(|(name, known)| {
            known.direction.is_some() && !self.module.ports.iter().any(|port| port.text == **name)
        });
        if let Some((name, known)) = lost.min_by_key(|(_, known)| known.first) {
            let message = format!("`{name}` has a direction, but is no port of the module");
            return Err(error(code::UNKNOWN_NAME, self.found.nets[known.first].place, message));
        }
        Ok(())
    }

    fn item(&mut self, item: &'a Item, names: &mut HashSet<Arc<str>>) -> Checked<()> {
        let (place, what) = match item {
            Item::Declaration(Declaration::Signals { names, .. }) => {
                for declared in names {
                    let Some(value) = &declared.value else { continue };
                    let name = declared.name.clone();
                    let (place, height) = (name.place, 0);
                    let target = Expr { kind: ExprKind::Name(name, Vec::new()), place, height };
                    self.assign(&target, value)?;
                }
                return Ok(());
            }
            Item::Declaration(_) => return Ok(()),
            Item::Assign { strengths, delays, assignments } => {
                return self.assignments(*strengths, delays, assignments);
            }
            Item::Instances { module, strengths, parameters, instances } => {
                if strengths.is_some() {
                    return Err(behaviour(module.place, "a strength"));
                }
                let parameters = self.settings(module, parameters)?;
                for instance in instances {
                    let done = self.instance(module, &parameters, instance, names);
                    self.note(done);
                }
                return Ok(());
            }
            Item::Always(statement) => (statement.place, "`always`"),
            Item::Initial(statement) => (statement.place, "`initial`"),
            Item::Special(special, statement) => (statement.place, special.name()),
            Item::Function(routine) => (routine.name.place, "a function"),
            Item::Task(routine) => (routine.name.place, "a task"),
            Item::Gates { instances, .. } => {
                let place = instances.first().map_or(self.module.name.place, |gate| gate.place);
                (place, "a gate of Verilog itself")
            }
            Item::Path(path) => {
                let first = path.inputs.first().map_or(self.module.name.place, |from| from.place);
                (first, "the delay of a path")
            }
            Item::Overrides(values) => {
                let place = values.first().map_or(self.module.name.place, |(name, _)| name.place);
                (place, "`defparam`")
            }
            Item::For { variable, .. } => (variable.place, "`for`"),
            Item::If { condition, .. } => (condition.place, "`if`"),
            Item::Case { value, .. } => (value.place, "`case`"),
            _ => (self.module.name.place, "a part of this module"),
        };
        Err(behaviour(place, what))
    }

    fn assignments(
        &mut self,
        strengths: Strengths,
        delays: &[Expr],
        assignments: &[Assignment],
    ) -> Checked<()> {
        if let Some(delay) = delays.first() {
            return Err(behaviour(delay.place, "a delay"));
        }
        for Assignment { target, value } in assignments {
            if strengths != Strengths::STRONG {
                return Err(behaviour(target.place, "a strength"));
            }
            let done = self.assign(target, value);
            self.note(done);
        }
        Ok(())
    }

    fn assign(&mut self, target: &Expr, value: &Expr) -> Checked<()> {
        let left = self.ends(target, true)?;
        let mut right = self.ends(value, false)?;
        right.fit(left.bits.len());
        let (to, from) = (left.bits.len(), right.bits.len());
        if to != from {
            let message = format!("the left side has {to} bits and the right side {from}");
            return Err(error(code::WRONG_TYPE, target.place, message));
        }
        if let Some(end) = left.bits.iter().find(|end| !matches!(end, End::Net(_))) {
            let message = format!("{} cannot be on the left side", end.name());
            return Err(error(code::WRONG_KIND, target.place, message));
        }
        let pairs = left.bits.into_iter().zip(right.bits);
        let joints = pairs.map(|(left, right)| Joint { ends: [left, right], place: target.place });
        self.found.joints.extend(joints);
        Ok(())
    }

    fn settings(&self, module: &Word, parameters: &Connections) -> Checked<Vec<(Word, Setting)>> {
        let named = match parameters {
            Connections::Ordered(list) if list.is_empty() => return Ok(Vec::new()),
            Connections::Named(list) => list,
            _ => {
                let what = "a parameter without its name, or a delay,";
                return Err(Problem::unsupported(module.place, what).into());
            }
        };
        let mut found: Vec<(Word, Setting)> = Vec::new();
        for (name, value) in named {
            let Some(value) = value else { continue };
            if found.iter().any(|(known, _)| known.text == name.text) {
                let message = format!("the parameter `{}` is given twice", name.text);
                return Err(error(code::NAME_TAKEN, name.place, message));
            }
            let number = |value: &Expr| match &value.kind {
                ExprKind::Number(Literal::Real(value)) => Some(*value),
                ExprKind::Number(Literal::Vector { bits, signed, .. }) => bits.to_f64(*signed),
                _ => None,
            };
            let setting = match &value.kind {
                ExprKind::Text(text) => Some(Setting::Text(text.clone())),
                ExprKind::Unary(Unary::Minus, value) => {
                    number(value).map(|value| Setting::Number(-value))
                }
                _ => number(value).map(Setting::Number),
            };
            let Some(setting) = setting else {
                let message = "a parameter needs a plain number or a text here".to_owned();
                return Err(error(code::BAD_CONSTANT, value.place, message));
            };
            found.push((name.clone(), setting));
        }
        Ok(found)
    }

    fn instance(
        &mut self,
        module: &Word,
        parameters: &[(Word, Setting)],
        instance: &Instance,
        names: &mut HashSet<Arc<str>>,
    ) -> Checked<()> {
        let Instance { name, range, connections } = instance;
        if name.text.is_empty() {
            let message = format!("an instance of `{}` needs a name", module.text);
            return Err(error(code::SYNTAX, name.place, message));
        }
        if range.is_some() {
            return Err(Problem::unsupported(name.place, "an array of instances").into());
        }
        if !names.insert(name.text.clone()) {
            let message = format!("there are two instances `{}`", name.text);
            return Err(error(code::NAME_TAKEN, name.place, message));
        }
        let pins = match connections {
            Connections::Ordered(list) => {
                let ends = list.iter().map(|value| self.pin(value.as_ref()));
                Pins::Ordered(ends.collect::<Checked<_>>()?)
            }
            Connections::Named(list) => {
                let mut seen = HashSet::new();
                let mut pins = Vec::new();
                for (pin, value) in list {
                    if !seen.insert(&pin.text) {
                        let message = format!("the pin `{}` is connected twice", pin.text);
                        return Err(error(code::NAME_TAKEN, pin.place, message));
                    }
                    pins.push((pin.clone(), self.pin(value.as_ref())?));
                }
                Pins::Named(pins)
            }
            Connections::Rest(_, place) => {
                return Err(Problem::unsupported(*place, "`.*`").into());
            }
        };
        let (module, parameters) = (module.clone(), parameters.to_vec());
        self.found.instances.push(Placed { module, name: name.clone(), parameters, pins });
        Ok(())
    }

    fn pin(&mut self, value: Option<&Expr>) -> Checked<Ends> {
        let nothing = Ends { bits: Vec::new(), is_flexible: false };
        value.map_or(Ok(nothing), |value| self.ends(value, true))
    }

    /// The bits of an expression that only connects. `declares` says that an unknown name stands for a
    /// new wire, as in the connections of an instance.
    fn ends(&mut self, expr: &Expr, declares: bool) -> Checked<Ends> {
        let mut is_flexible = false;
        let bits = match &expr.kind {
            ExprKind::Name(word, choices) => self.name(expr, word, choices, declares)?,
            ExprKind::Number(Literal::Vector { bits, sized, .. }) => {
                is_flexible = !sized;
                let levels = (0..bits.width()).rev().map(|at| match bits.bit(at) {
                    Bit::Zero => Ok(End::Level(false)),
                    Bit::One => Ok(End::Level(true)),
                    Bit::Open => Ok(End::Open),
                    Bit::Unknown => {
                        let message = "no layout has a wire with the level `x`".to_owned();
                        Err(error(code::BAD_VALUE, expr.place, message))
                    }
                });
                levels.collect::<Checked<Vec<End>>>()?
            }
            ExprKind::Concat(parts) => self.parts(parts, declares)?,
            ExprKind::Repeat(count, parts) => {
                let times = self.whole(count, 0)?;
                let once = self.parts(parts, false)?;
                let width = usize::try_from(times).ok().and_then(|n| n.checked_mul(once.len()));
                let Some(width) = width.filter(|width| (1..=WIDEST as usize).contains(width))
                else {
                    let message = format!("this must have 1 to {WIDEST} bits");
                    return Err(error(code::TOO_LARGE, expr.place, message));
                };
                once.iter().copied().cycle().take(width).collect()
            }
            ExprKind::Number(Literal::Real(_)) | ExprKind::Text(_) => {
                let message = "a net or a level is needed here".to_owned();
                return Err(error(code::WRONG_KIND, expr.place, message));
            }
            ExprKind::Unary(..) | ExprKind::Binary(..) | ExprKind::Conditional(_) => {
                return Err(behaviour(expr.place, "an operator"));
            }
            ExprKind::Call(..) | ExprKind::System(..) => {
                return Err(behaviour(expr.place, "a function"));
            }
            _ => return Err(behaviour(expr.place, "this expression")),
        };
        if bits.len() > WIDEST as usize {
            let message = format!("this has more than {WIDEST} bits");
            return Err(error(code::TOO_LARGE, expr.place, message));
        }
        self.room.ends = self.room.ends.checked_sub(bits.len()).ok_or_else(|| {
            let message = format!("the file connects more than {ENDS} bits");
            error(code::TOO_LARGE, expr.place, message)
        })?;
        Ok(Ends { bits, is_flexible })
    }

    fn parts(&mut self, parts: &[Expr], declares: bool) -> Checked<Vec<End>> {
        let mut bits = Vec::new();
        for part in parts {
            let found = self.ends(part, declares)?;
            if found.is_flexible {
                let message = "a number in braces needs a width, such as `1'b0`".to_owned();
                return Err(error(code::BAD_CONSTANT, part.place, message));
            }
            bits.extend(found.bits);
        }
        Ok(bits)
    }

    fn name(
        &mut self,
        expr: &Expr,
        word: &Word,
        choices: &[Choice],
        declares: bool,
    ) -> Checked<Vec<End>> {
        if self.is_elsewhere(word) {
            let message = format!("`{}` is the name of something in another module", word.text);
            return Err(error(code::NOT_HERE, word.place, message));
        }
        let is_new = !self.known.contains_key(&word.text);
        if is_new && declares && choices.is_empty() && self.module.has_implicit_nets {
            self.add(word, None, None)?;
        }
        let wrong = |message: String| Err(error(code::BAD_VALUE, expr.place, message));
        let Some(known) = self.known.get(&word.text) else {
            let message = format!("there is no net `{}`", word.text);
            return Err(error(code::UNKNOWN_NAME, word.place, message));
        };
        let (left, right) = match choices {
            [] => return Ok(numbered(known.all())),
            [Choice::One(at)] => {
                let at = self.whole(at, 0)?;
                (at, at)
            }
            [Choice::Range(left, right)] => (self.whole(left, 0)?, self.whole(right, 0)?),
            _ => return wrong("only `[3]` and `[3:0]` can choose bits here".to_owned()),
        };
        let Some((first, last)) = known.range else {
            return wrong(format!("`{}` is a single wire and has no bits to choose", word.text));
        };
        match known.slice(left, right) {
            Some(nets) => Ok(numbered(nets)),
            None => wrong(format!(
                "`{}` has the bits [{first}:{last}], and not [{left}:{right}]",
                word.text
            )),
        }
    }

    /// Whether a name with points is a path. An escaped name can have points, too.
    fn is_elsewhere(&self, word: &Word) -> bool {
        if !word.text.contains('.') {
            return false;
        }
        let span = word.place.span;
        let text = self.sources.file(span).map_or("", |file| &file.text);
        let written = text.get(span.start as usize..span.end as usize).unwrap_or_default();
        written.trim_end().strip_prefix('\\') != Some(&*word.text)
    }
}

/// Numbers of nets, of which there are fewer than [`NETS`].
fn numbered(nets: Vec<usize>) -> Vec<End> {
    nets.into_iter().map(|net| End::Net(net as u32)).collect()
}

impl End {
    fn name(self) -> &'static str {
        match self {
            Self::Net(_) => "a net",
            Self::Level(false) => "`1'b0`",
            Self::Level(true) => "`1'b1`",
            Self::Open => "`1'bz`",
        }
    }
}

impl Ends {
    /// Gives a number without a width as many bits as it needs.
    pub fn fit(&mut self, width: usize) {
        if !self.is_flexible {
            return;
        }
        // The highest bit repeats if it is `z`; those of other numbers begin with 0.
        let first = self.bits.first().copied().filter(|end| *end == End::Open);
        let first = first.unwrap_or(End::Level(false));
        while self.bits.len() < width {
            self.bits.insert(0, first);
        }
        let more = self.bits.len() - width;
        // Dropping a 1 would change the number. The width then does not fit, which is an error.
        if self.bits[..more].iter().all(|end| *end == first) {
            self.bits.drain(..more);
        }
    }
}
