//! The analog half of a mixed module: analog code from all instances, with names that are the same
//! nowhere else, for the compiler of `ohmic-veriloga`. `MIXED.md` beside this crate describes it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_veriloga::text::{Kind, Token};
use ohmic_veriloga::{CHANGE, PART, Place, Problem, code};

use super::module::for_each_item;
use super::scope::{Extent, Role, ScopeId, Symbol};
use super::{Elaborator, Value};
use crate::number::{Literal, parse as parse_number};
use crate::parse;
use crate::problem::Checked;
use crate::tree::{Analog, AnalogKind, ExprKind, Item, Preset, Word};

/// The analog half while it is collected.
#[derive(Default)]
pub(super) struct Half {
    /// The declarations and the code of the flat module.
    pub(super) head: Vec<Token>,
    pub(super) code: Vec<Token>,
    /// The nodes with their declarations.
    pub(super) nodes: Vec<(Arc<str>, [Token; 3])>,
    /// Nodes that turned out to be the same as others.
    pub(super) renamed: HashMap<Arc<str>, Arc<str>>,
    /// The nodes that ports of the netlist and hidden pins are connected to.
    pub(super) terminals: Vec<Arc<str>>,
    /// Which half sets each variable that both use.
    pub(super) border: ohmic_veriloga::Border,
    /// What was made for a piece of text in a scope, so that the same text needs it only once.
    /// The instance that the last code belongs to.
    pub(super) owner: usize,
    pub(super) made: HashMap<(ScopeId, String), Arc<str>>,
    /// How many events and probes have a number between the halves.
    pub(super) numbers: usize,
    /// Whether there is anything for the analog compiler.
    pub(super) is_used: bool,
}

/// A stretch of analog code, with the place where each bracket is closed.
struct Text<'t> {
    tokens: &'t [Token],
    closes: Vec<usize>,
}

impl<'t> Text<'t> {
    fn new(tokens: &'t [Token]) -> Self {
        let mut closes = vec![tokens.len(); tokens.len()];
        let mut open = Vec::new();
        for (at, token) in tokens.iter().enumerate() {
            match token.kind {
                Kind::Sign("(" | "[" | "{" | "'{") => open.push(at),
                Kind::Sign(")" | "]" | "}") => {
                    if let Some(start) = open.pop() {
                        closes[start] = at;
                    }
                }
                _ => {}
            }
        }
        Self { tokens, closes }
    }

    fn is_sign(&self, at: usize, sign: &str) -> bool {
        self.sign(at) == Some(sign)
    }

    fn sign(&self, at: usize) -> Option<&'static str> {
        match self.tokens.get(at)?.kind {
            Kind::Sign(sign) => Some(sign),
            _ => None,
        }
    }

    fn word(&self, at: usize) -> Option<&'t Arc<str>> {
        match &self.tokens.get(at)?.kind {
            Kind::Word(word) | Kind::Escaped(word) => Some(word),
            _ => None,
        }
    }

    /// A word that is not written with a backslash, and so may be a keyword.
    fn keyword(&self, at: usize) -> &'t str {
        match self.tokens.get(at).map(|token| &token.kind) {
            Some(Kind::Word(word)) => word,
            _ => "",
        }
    }

    /// Whether the token at `at` stands in `name(...)`, outside of any parentheses inside.
    fn is_argument_of(&self, at: usize, name: &str) -> bool {
        let opening =
            (0..at).rev().find(|open| self.is_sign(*open, "(") && self.closes[*open] > at);
        opening.is_some_and(|open| open > 0 && self.keyword(open - 1) == name)
    }

    /// The last word of a name with points that starts here, such as `x1.stage[0].out`.
    fn end_of_path(&self, at: usize) -> usize {
        let mut last = at;
        while let Some(point) = self.end_of_operand(last)
            && self.is_sign(point, ".")
            && self.word(point + 1).is_some()
        {
            last = point + 1;
        }
        last
    }

    /// The end of the name, number or group that starts here, with the brackets after it.
    fn end_of_operand(&self, at: usize) -> Option<usize> {
        let mut end = match &self.tokens.get(at)?.kind {
            Kind::Word(_) | Kind::Escaped(_) if !self.is_sign(at + 1, "(") => at + 1,
            Kind::Number(_) => return Some(at + 1),
            Kind::Sign("(" | "{") => return Some(self.closes[at] + 1),
            _ => return None,
        };
        while self.is_sign(end, "[") {
            end = self.closes[end] + 1;
        }
        Some(end.min(self.tokens.len()))
    }
}

/// The names that blocks around the present place declare.
#[derive(Default)]
pub(super) struct Locals {
    /// One for each `begin`: the path of the block, and its own names.
    blocks: Vec<(String, HashSet<Arc<str>>)>,
}

impl Locals {
    /// What the flat module calls a local name.
    fn find(&self, name: &str) -> Option<String> {
        let found = self.blocks.iter().rev().find(|(_, names)| names.contains(name));
        found.map(
            |(path, _)| if path.is_empty() { name.to_owned() } else { format!("{path}.{name}") },
        )
    }

    /// Enters the block that begins here, and leaves the one that ends here.
    fn pass(&mut self, text: &Text<'_>, at: usize) {
        match text.keyword(at) {
            "begin" => {
                let mut path = self.blocks.last().map_or(String::new(), |(path, _)| path.clone());
                let mut names = HashSet::new();
                if text.is_sign(at + 1, ":")
                    && let Some(name) = text.word(at + 2)
                {
                    path =
                        if path.is_empty() { name.to_string() } else { format!("{path}.{name}") };
                    names = declared(text, at + 3);
                }
                self.blocks.push((path, names));
            }
            "end" => drop(self.blocks.pop()),
            _ => {}
        }
    }
}

/// The names in the declarations that start here.
fn declared(text: &Text<'_>, mut at: usize) -> HashSet<Arc<str>> {
    let mut names = HashSet::new();
    while matches!(text.keyword(at), "real" | "integer" | "string" | "input" | "output" | "inout") {
        at += 1;
        while at < text.tokens.len() && !text.is_sign(at, ";") {
            match text.word(at) {
                Some(name) => {
                    if !matches!(text.keyword(at), "real" | "integer") {
                        names.insert(name.clone());
                    }
                    at += 1;
                    // Past the range and the value.
                    while at < text.tokens.len() && !text.is_sign(at, ",") && !text.is_sign(at, ";")
                    {
                        at = if text.closes[at] < text.tokens.len() { text.closes[at] } else { at };
                        at += 1;
                    }
                }
                None => at += 1,
            }
        }
        at += 1;
    }
    names
}

/// Which arguments a function sets.
fn outputs(tokens: &[Token]) -> Vec<bool> {
    let mut arguments = Vec::new();
    let text = Text::new(tokens);
    for at in 0..tokens.len() {
        let direction = text.keyword(at);
        if matches!(direction, "input" | "output" | "inout") {
            let names = tokens[at + 1..].iter().take_while(|token| token.kind != Kind::Sign(";"));
            let names = names.filter(|token| match &token.kind {
                Kind::Word(word) => !matches!(&**word, "real" | "integer"),
                kind => matches!(kind, Kind::Escaped(_)),
            });
            arguments.extend(names.map(|_| direction != "input"));
        }
    }
    arguments
}

/// Goes through the analog code of a module and the generated blocks in it.
fn for_each_analog<'a>(items: &'a [Item], visit: &mut dyn FnMut(&'a Analog)) {
    for_each_item(items, &mut |item| {
        if let Item::Analog(analog) = item {
            visit(analog);
        }
    });
}

/// The variables that analog code assigns, with the first place of each.
pub(super) fn assigned(items: &[Item]) -> HashMap<Arc<str>, Place> {
    let mut functions: HashMap<Arc<str>, Vec<bool>> = HashMap::new();
    for_each_analog(items, &mut |analog| {
        if let AnalogKind::Function(name) = &analog.kind {
            functions.insert(name.text.clone(), outputs(&analog.tokens));
        }
    });
    let mut found = HashMap::new();
    for_each_analog(items, &mut |analog| {
        if matches!(analog.kind, AnalogKind::Block) {
            assigned_in(&Text::new(&analog.tokens), &functions, &mut found);
        }
    });
    found
}

fn assigned_in(
    text: &Text<'_>,
    functions: &HashMap<Arc<str>, Vec<bool>>,
    found: &mut HashMap<Arc<str>, Place>,
) {
    let mut locals = Locals::default();
    let mut note = |locals: &Locals, at: usize| {
        if let Some(name) = text.word(at)
            && locals.find(name).is_none()
        {
            found.entry(name.clone()).or_insert(text.tokens[at].place);
        }
    };
    for at in 0..text.tokens.len() {
        locals.pass(text, at);
        if let Kind::System(name) = &text.tokens[at].kind {
            // These change their first argument.
            let is_random = ["$random", "$arandom", "$rdist_", "$dist_"];
            if is_random.iter().any(|start| name.starts_with(start)) && text.is_sign(at + 1, "(") {
                note(&locals, at + 2);
            }
            continue;
        }
        let Some(name) = text.word(at) else { continue };
        let end = text.end_of_operand(at).unwrap_or(at + 1);
        if text.is_sign(end, "=") {
            note(&locals, at);
        }
        if let Some(outputs) = functions.get(name).filter(|_| text.is_sign(at + 1, "(")) {
            let (mut next, end) = (at + 2, text.closes[at + 1]);
            for is_output in outputs {
                if *is_output {
                    note(&locals, next);
                }
                while next < end && !text.is_sign(next, ",") {
                    next = if text.closes[next] < end { text.closes[next] + 1 } else { next + 1 };
                }
                next += 1;
            }
        }
    }
}

impl<'a> Elaborator<'a> {
    /// The name that something in a scope has in the flat module.
    pub(super) fn flat(&self, scope: ScopeId, name: &str) -> String {
        // The first part of the path is the module of the netlist itself.
        match self.scope(scope).path.split_once('.') {
            Some((_, path)) => format!("{path}.{name}"),
            None => name.to_owned(),
        }
    }

    /// Collects the analog items of a module or a generated block.
    pub(super) fn analog(&mut self, scope: ScopeId, item: &'a Item) -> Checked<()> {
        let Item::Analog(analog) = item else { return Ok(()) };
        self.half.is_used = true;
        let mut out = Vec::new();
        let text = Text::new(&analog.tokens);
        match &analog.kind {
            AnalogKind::Block => {
                self.rewrite(scope, &text, &mut Locals::default(), &mut out)?;
                self.add_code(scope, out);
            }
            AnalogKind::Function(_) => {
                let mut names = HashSet::new();
                for at in 0..text.tokens.len() {
                    names.extend(declared(&text, at));
                }
                // `analog function real` begins with a type as well.
                if let AnalogKind::Function(name) = &analog.kind {
                    names.remove(&name.text);
                }
                let mut locals = Locals { blocks: vec![(String::new(), names)] };
                self.rewrite(scope, &text, &mut locals, &mut out)?;
                self.half.head.append(&mut out);
            }
            AnalogKind::Branch(_) | AnalogKind::Ground => {
                self.rewrite(scope, &text, &mut Locals::default(), &mut out)?;
                self.half.head.append(&mut out);
            }
        }
        Ok(())
    }

    /// The scope of the instance around a generated block.
    fn instance_of(&self, scope: ScopeId) -> ScopeId {
        let mut scope = scope;
        while let Some(outer) = self.scope(scope).parent {
            scope = outer;
        }
        scope
    }

    /// Adds statements to the flat module. Those of each instance have their own unnamed branches.
    pub(super) fn add_code(&mut self, scope: ScopeId, mut code: Vec<Token>) {
        let owner = self.instance_of(scope);
        if owner.0 != self.half.owner
            && let Some(first) = code.first()
        {
            let place = first.place;
            // The path begins with the module of the element.
            let path = self.scope(owner).path.split_once('.').map_or("", |(_, path)| path);
            let name = format!("{path} #{}", owner.0);
            let word = |text: &str| Token { kind: Kind::Word(text.into()), place };
            let end = Token { kind: Kind::Sign(";"), place };
            self.half.code.extend([word(PART), word(&name), end]);
            self.half.owner = owner.0;
        }
        self.half.code.append(&mut code);
    }

    /// Enters the names of branches and analog functions, which code may use before their text.
    pub(super) fn analog_names(&mut self, scope: ScopeId, items: &'a [Item]) {
        for item in items {
            let Item::Analog(analog) = item else { continue };
            let names = match &analog.kind {
                AnalogKind::Branch(names) => &names[..],
                AnalogKind::Function(name) => std::slice::from_ref(name),
                _ => continue,
            };
            for word in names {
                let flat = self.flat(scope, &word.text).into();
                let result = self.enter(scope, word, Symbol::Analog(flat));
                self.check(result);
            }
        }
    }

    fn rewrite(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        locals: &mut Locals,
        out: &mut Vec<Token>,
    ) -> Checked<()> {
        let mut at = 0;
        while let Some(token) = text.tokens.get(at) {
            self.count(1, token.place)?;
            if text.keyword(at) == "for"
                && let Some(end) = self.unrolled(scope, text, at, locals, out)?
            {
                at = end;
                continue;
            }
            if text.is_sign(at, "@") {
                at = self.event_control(scope, text, at, locals, out)?;
                continue;
            }
            if text.is_sign(at, "<")
                && at > 0
                && text.is_sign(at - 1, "(")
                && self.instance_of(scope) != ScopeId(0)
            {
                let what = "the flow through a port of an instance";
                return Err(Problem::unsupported(token.place, what).into());
            }
            if let Some(end) = self.digital_operator(scope, text, at, locals, out)? {
                at = end;
                continue;
            }
            locals.pass(text, at);
            at = match &token.kind {
                Kind::Word(_) | Kind::Escaped(_) => self.name(scope, text, at, locals, out)?,
                Kind::System(name) => self.system_name(scope, text, at, &name.clone(), out)?,
                Kind::Number(number) if number.contains('\'') => {
                    out.push(Token {
                        kind: Kind::Number(known_number(number, token.place)?),
                        ..*token
                    });
                    at + 1
                }
                _ => {
                    out.push(token.clone());
                    at + 1
                }
            };
        }
        Ok(())
    }

    /// Writes a name with what belongs to it, and returns where the text goes on.
    fn name(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        at: usize,
        locals: &Locals,
        out: &mut Vec<Token>,
    ) -> Checked<usize> {
        let token = &text.tokens[at];
        let Some(name) = text.word(at) else { return Ok(at + 1) };
        let place = token.place;
        let write = |name: &str| Token { kind: Kind::Word(name.into()), place };
        if let Some(local) = locals.find(name) {
            let is_function = locals.blocks.first().is_some_and(|(path, _)| path.is_empty())
                && locals.blocks[0].1.contains(name);
            out.push(if is_function { token.clone() } else { write(&self.flat(scope, &local)) });
            return Ok(at + 1);
        }
        let word = Word { text: name.clone(), place };
        let symbol = self.find(scope, name).map(|(_, symbol)| symbol.clone());
        match symbol {
            Some(Symbol::Node(_)) => self.node_name(scope, text, (at, at), out),
            Some(Symbol::Analog(flat)) => {
                out.push(write(&flat));
                Ok(at + 1)
            }
            Some(Symbol::Parameter(value)) => {
                let end = text.end_of_operand(at).unwrap_or(at + 1);
                let value = if end == at + 1 {
                    value
                } else {
                    self.value(scope, &parsed(&text.tokens[at..end])?)?
                };
                number(&value, place, out)?;
                Ok(end)
            }
            Some(Symbol::Signal(view)) if view.role == Role::Analog => {
                let flat = self.flat_variable(view.signal, &word);
                out.push(write(&flat));
                Ok(at + 1)
            }
            Some(Symbol::Signal(_)) => self.told_name(scope, text, at, locals, out),
            Some(Symbol::Event(_)) => {
                Err(Self::wrong_kind(place, name, "a value; an event stands behind `@`"))
            }
            // Analog blocks are written before the instances inside, whose names are still unknown.
            Some(Symbol::Block(..)) | None if text.end_of_path(at) > at => {
                self.node_name(scope, text, (at, text.end_of_path(at)), out)
            }
            Some(Symbol::Function(..)) if text.is_sign(at + 1, "(") => {
                Err(Problem::unsupported(place, "a digital function in analog code")
                    .with_help("write it as `analog function`")
                    .into())
            }
            _ => {
                out.push(token.clone());
                Ok(at + 1)
            }
        }
    }

    /// Writes a node, here or in another module, whose name goes from the token `first` to `last`.
    fn node_name(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        (first, last): (usize, usize),
        out: &mut Vec<Token>,
    ) -> Checked<usize> {
        let place = text.tokens[first].place;
        let name = match text.word(first) {
            Some(word) if first == last => word.clone(),
            _ => match parsed(&text.tokens[first..=last])?.kind {
                ExprKind::Name(word, _) => word.text,
                _ => return Err(Self::name_elsewhere(place)),
            },
        };
        let Some((_, Symbol::Node(net))) = self.find(scope, &name) else {
            return Err(Self::name_elsewhere(place));
        };
        // Any other access could be a flow. Its branch would be a new one here, which is a short circuit.
        if first < last && !text.is_argument_of(first, "V") {
            return Err(Self::name_elsewhere(place));
        }
        let end = text.end_of_operand(last).unwrap_or(last + 1);
        let nodes = if end == last + 1 {
            net.nodes.to_vec()
        } else {
            let expr = parsed(&text.tokens[first..end])?;
            self.nodes_of(scope, &expr)?.unwrap_or_default()
        };
        let [node] = &nodes[..] else {
            let message = format!("`{name}` is a vector; analog code uses one element of it");
            return Err(Problem::error(code::WRONG_KIND, place, message).into());
        };
        out.push(Token { kind: Kind::Word(node.clone()), place });
        Ok(end)
    }

    fn name_elsewhere(place: Place) -> Box<Problem> {
        Problem::unsupported(place, "a name inside of another module")
            .with_help("digital code can read the voltage of a node there, as in `V(x1.out)`")
            .into()
    }

    fn system_name(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        at: usize,
        name: &str,
        out: &mut Vec<Token>,
    ) -> Checked<usize> {
        let token = &text.tokens[at];
        let sign = |sign| Token { kind: Kind::Sign(sign), place: token.place };
        match name {
            "$realtime" => {
                let unit = self.scope(scope).timescale.unit;
                let time = Token { kind: Kind::System("$abstime".into()), place: token.place };
                let units = Kind::Number(format!("1e{}", -unit));
                let units = Token { kind: units, place: token.place };
                out.extend([sign("("), time, sign("*"), units, sign(")")]);
                Ok(at + 1)
            }
            "$param_given" if text.is_sign(at + 1, "(") => {
                let Some(name) = text.word(at + 2) else {
                    return Err(Self::wrong_kind(token.place, name, "used with a parameter"));
                };
                let word = Word { text: name.clone(), place: text.tokens[at + 2].place };
                let is_given = match self.find(scope, name) {
                    Some((owner, Symbol::Parameter(_))) => self.scope(owner).given.contains(name),
                    Some(_) => return Err(Self::wrong_kind(word.place, name, "a parameter")),
                    None => return Err(Self::unknown_name(&word)),
                };
                let number = Kind::Number(u8::from(is_given).to_string());
                out.push(Token { kind: number, place: token.place });
                Ok(text.closes[at + 1] + 1)
            }
            "$port_connected" if text.is_sign(at + 1, "(") && text.closes[at + 1] == at + 3 => {
                let port = text.word(at + 2).cloned().unwrap_or_default();
                let port = Word { text: port, place: text.tokens[at + 2].place };
                let is_connected = self.is_connected(scope, &port)?;
                let number = Kind::Number(u8::from(is_connected).to_string());
                out.push(Token { kind: number, place: token.place });
                Ok(at + 4)
            }
            _ => {
                out.push(token.clone());
                Ok(at + 1)
            }
        }
    }

    /// Whether analog code decides the value of a piece of text.
    fn uses_analog(&self, scope: ScopeId, tokens: &[Token], locals: &Locals) -> bool {
        tokens.iter().any(|token| match &token.kind {
            Kind::Word(name) | Kind::Escaped(name) => {
                locals.find(name).is_some()
                    || match self.find(scope, name) {
                        Some((_, Symbol::Signal(view))) => view.role == Role::Analog,
                        Some((_, Symbol::Node(_) | Symbol::Analog(_))) => true,
                        _ => false,
                    }
            }
            _ => false,
        })
    }

    fn uses_digital(&self, scope: ScopeId, tokens: &[Token], locals: &Locals) -> bool {
        tokens.iter().any(|token| match &token.kind {
            Kind::Word(name) | Kind::Escaped(name) => {
                locals.find(name).is_none()
                    && matches!(self.find(scope, name), Some((_, Symbol::Signal(view)))
                        if view.role != Role::Analog)
            }
            _ => false,
        })
    }

    /// A signal of the digital half with its brackets.
    fn told_name(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        at: usize,
        locals: &Locals,
        out: &mut Vec<Token>,
    ) -> Checked<usize> {
        let token = &text.tokens[at];
        let end = text.end_of_operand(at).unwrap_or(at + 1);
        if text.is_sign(end, "=") || text.is_sign(end, "<=") && self.is_statement(text, at) {
            let name = text.word(at).map_or("", |name| name);
            let message =
                format!("`{name}` belongs to the digital half, and analog code cannot set it");
            return Err(Problem::error(code::WRONG_KIND, token.place, message).into());
        }
        let has_analog_index = self.uses_analog(scope, &text.tokens[at + 1..end], locals);
        if !has_analog_index {
            let flat = self.told(scope, &text.tokens[at..end])?;
            out.push(Token { kind: Kind::Word(flat), place: token.place });
            return Ok(end);
        }
        let word = Word { text: text.word(at).cloned().unwrap_or_default(), place: token.place };
        if text.closes[at + 1] + 1 != end {
            let what = "a digital value with several analog indices";
            return Err(Problem::unsupported(token.place, what).into());
        }
        let flat = self.told_elements(scope, &word)?;
        out.push(Token { kind: Kind::Word(flat), place: token.place });
        let index = Text::new(&text.tokens[at + 1..end]);
        self.rewrite(scope, &index, &mut Locals { blocks: locals.blocks.clone() }, out)?;
        Ok(end)
    }

    /// Whether a statement begins here.
    fn is_statement(&self, text: &Text<'_>, at: usize) -> bool {
        at == 0
            || matches!(text.sign(at - 1), Some(";"))
            || matches!(text.keyword(at - 1), "begin" | "else" | "analog" | "end")
    }

    /// What the digital half works out with all four values of its bits: a comparison with `===`,
    /// `~d`, `|d` and `{a, b}`.
    fn digital_operator(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        at: usize,
        locals: &Locals,
        out: &mut Vec<Token>,
    ) -> Checked<Option<usize>> {
        let is_unary =
            matches!(text.sign(at), Some("~" | "&" | "|" | "^" | "~&" | "~|" | "~^" | "^~"))
                && (at == 0 || !ends_operand(&text.tokens[at - 1].kind));
        let after = |start: usize| {
            let start = start + usize::from(text.is_sign(start, "~"));
            text.end_of_operand(start)
        };
        let Some(mut end) = after(if is_unary { at + 1 } else { at }) else { return Ok(None) };
        let is_compared = matches!(text.sign(end), Some("===" | "!=="));
        if is_compared {
            let Some(other) = after(end + 1) else { return Ok(None) };
            end = other;
        }
        let end = end.min(text.tokens.len());
        let tokens = &text.tokens[at..end];
        let is_ours = is_unary || is_compared || text.is_sign(at, "{");
        if !is_ours || !self.uses_digital(scope, tokens, locals) {
            return Ok(None);
        }
        if self.uses_analog(scope, tokens, locals) {
            let what = "an operation on bits with values of both halves";
            return Err(Problem::unsupported(text.tokens[at].place, what).into());
        }
        let before = at.checked_sub(1).and_then(|at| text.sign(at));
        if is_compared && (before.is_some_and(binds) || text.sign(end).is_some_and(calculates)) {
            let message = "an operand of `===` or `!==` that is calculated needs parentheses here";
            return Err(Problem::error(code::SYNTAX, text.tokens[at].place, message).into());
        }
        let flat = self.told(scope, tokens)?;
        out.push(Token { kind: Kind::Word(flat), place: text.tokens[at].place });
        Ok(Some(end))
    }

    /// `@(...)`, where the digital half finds some of the events.
    fn event_control(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        at: usize,
        locals: &mut Locals,
        out: &mut Vec<Token>,
    ) -> Checked<usize> {
        let place = text.tokens[at].place;
        let sign = |sign| Token { kind: Kind::Sign(sign), place };
        let has_list = text.is_sign(at + 1, "(");
        let (mut start, end) =
            if has_list { (at + 2, text.closes[at + 1]) } else { (at + 1, at + 2) };
        let end = end.min(text.tokens.len());
        out.extend([text.tokens[at].clone(), sign("(")]);
        while start < end {
            let mut stop = start;
            while stop < end && !(text.is_sign(stop, ",") || text.keyword(stop) == "or") {
                stop = if text.closes[stop] < end { text.closes[stop] + 1 } else { stop + 1 };
            }
            let term = &text.tokens[start..stop];
            let is_analog = matches!(
                text.keyword(start),
                "initial_step" | "final_step" | "cross" | "above" | "timer" | "absdelta"
            );
            if is_analog || term.is_empty() {
                self.rewrite(scope, &Text::new(term), locals, out)?;
            } else {
                let flat = self.told_event(scope, term)?;
                let word = |text: Arc<str>| Token { kind: Kind::Word(text), place };
                out.extend([word(CHANGE.into()), sign("("), word(flat), sign(")")]);
            }
            if stop < end {
                out.push(Token { kind: Kind::Word("or".into()), place });
            }
            start = stop + 1;
        }
        out.push(sign(")"));
        Ok(end + usize::from(has_list))
    }

    /// Repeats the body of a loop over a `genvar`, whose value may choose a node.
    fn unrolled(
        &mut self,
        scope: ScopeId,
        text: &Text<'_>,
        at: usize,
        locals: &mut Locals,
        out: &mut Vec<Token>,
    ) -> Checked<Option<usize>> {
        let Some(variable) = text.word(at + 2).filter(|name| locals.find(name).is_none()) else {
            return Ok(None);
        };
        if !matches!(self.find(scope, variable), Some((_, Symbol::Genvar))) {
            return Ok(None);
        }
        let place = text.tokens[at].place;
        let wrong = || {
            let message = "a loop over a `genvar` looks like `for (i = 0; i < 8; i = i + 1)`";
            Problem::error(code::SYNTAX, place, message)
        };
        let head = &text.tokens[at + 2..text.closes[at + 1].min(text.tokens.len())];
        let parts: Vec<&[Token]> = head.split(|token| token.kind == Kind::Sign(";")).collect();
        let [first, condition, next] = parts[..] else { return Err(wrong().into()) };
        let is_set = |part: &[Token]| {
            part.len() > 2
                && part[1].kind == Kind::Sign("=")
                && matches!(&part[0].kind, Kind::Word(name) if name == variable)
        };
        if !is_set(first) || !is_set(next) {
            return Err(wrong().into());
        }
        let start = text.closes[at + 1] + 1;
        let end = start + parse::statement_length(&text.tokens[start.min(text.tokens.len())..])?;
        let body = &text.tokens[start..end];
        let sign = |word: &str| Token { kind: Kind::Word(word.into()), place };
        let mut value = self.whole_constant(scope, &parsed(&first[2..])?)?;
        out.push(sign("begin"));
        loop {
            self.count(1 + body.len() / 16, place)?;
            let condition = parsed(&with_value(condition, variable, value))?;
            if !self.is_true(scope, &condition)? {
                break;
            }
            let body = with_value(body, variable, value);
            self.rewrite(scope, &Text::new(&body), locals, out)?;
            value =
                self.whole_constant(scope, &parsed(&with_value(&next[2..], variable, value))?)?;
        }
        out.push(sign("end"));
        Ok(Some(end))
    }

    /// Writes the limits of a parameter into the analog half, which checks them.
    pub(super) fn limit_parameter(
        &mut self,
        scope: ScopeId,
        preset: &Preset,
        value: &Value,
    ) -> Checked<()> {
        if preset.allowed.is_empty() {
            return Ok(());
        }
        self.half.is_used = true;
        let place = preset.name.place;
        let kind = if matches!(value, Value::Real(_)) { "real" } else { "integer" };
        let flat = self.flat(scope, &preset.name.text);
        let word = |word: &str| Token { kind: Kind::Word(word.into()), place };
        let mut out = vec![word("parameter"), word(kind), word(&flat)];
        out.push(Token { kind: Kind::Sign("="), place });
        number(value, place, &mut out)?;
        self.rewrite(scope, &Text::new(&preset.allowed), &mut Locals::default(), &mut out)?;
        out.push(Token { kind: Kind::Sign(";"), place });
        self.half.head.append(&mut out);
        Ok(())
    }

    /// A piece of analog text inside digital code, such as a probe.
    pub(super) fn analog_piece(&mut self, scope: ScopeId, tokens: &[Token]) -> Checked<Vec<Token>> {
        let mut out = Vec::new();
        self.rewrite(scope, &Text::new(tokens), &mut Locals::default(), &mut out)?;
        Ok(out)
    }
}

/// Reads an expression of the digital half.
pub(super) fn parsed(tokens: &[Token]) -> Checked<crate::tree::Expr> {
    parse::expression(with_end(tokens))
}

pub(super) fn with_end(tokens: &[Token]) -> Vec<Token> {
    let place = tokens.last().map_or(Place::START, |token| token.place);
    tokens.iter().cloned().chain([Token { kind: Kind::End, place }]).collect()
}

/// The text with a number in place of a name.
fn with_value(tokens: &[Token], name: &Arc<str>, value: i64) -> Vec<Token> {
    let mut out = Vec::with_capacity(tokens.len());
    for token in tokens {
        match &token.kind {
            Kind::Word(word) if word == name => whole(value, token.place, &mut out),
            _ => out.push(token.clone()),
        }
    }
    out
}

/// Whether an operator comes before a comparison that follows it.
fn calculates(sign: &str) -> bool {
    let shifts = ["<<", ">>", "<<<", ">>>"];
    matches!(sign, "+" | "-" | "*" | "/" | "%" | "**" | "<" | "<=" | ">" | ">=")
        || shifts.contains(&sign)
}

/// Whether an operator takes the operand after it before a comparison does.
fn binds(sign: &str) -> bool {
    calculates(sign) || matches!(sign, "!" | "~" | "==" | "!=" | "===" | "!==")
}

fn ends_operand(kind: &Kind) -> bool {
    match kind {
        Kind::Word(word) => !matches!(&**word, "begin" | "else" | "analog" | "end"),
        Kind::Escaped(_) | Kind::System(_) | Kind::Number(_) => true,
        Kind::Sign(sign) => matches!(*sign, ")" | "]" | "}"),
        _ => false,
    }
}

fn whole(value: i64, place: Place, out: &mut Vec<Token>) {
    let digits = Token { kind: Kind::Number(value.unsigned_abs().to_string()), place };
    in_parentheses(value < 0, digits, out);
}

fn in_parentheses(is_negative: bool, digits: Token, out: &mut Vec<Token>) {
    let sign = |sign| Token { kind: Kind::Sign(sign), place: digits.place };
    if is_negative {
        out.extend([sign("("), sign("-"), digits.clone(), sign(")")]);
    } else {
        out.push(digits);
    }
}

/// Writes the value of a parameter.
pub(super) fn number(value: &Value, place: Place, out: &mut Vec<Token>) -> Checked<()> {
    let value = match value {
        Value::Real(value) => *value,
        Value::Bits(bits, signed) => {
            if let Some(value) = bits.to_i64(*signed).filter(|value| i32::try_from(*value).is_ok())
            {
                whole(value, place, out);
                return Ok(());
            }
            bits.to_f64(*signed).ok_or_else(|| unknown_bits(place))?
        }
        Value::Type(_) => return Err(Elaborator::no_number(place)),
    };
    let digits = Token { kind: Kind::Number(format!("{:e}", value.abs())), place };
    in_parentheses(value.is_sign_negative(), digits, out);
    Ok(())
}

/// A number with a base for the analog half, which has none.
fn known_number(text: &str, place: Place) -> Checked<String> {
    let wrong = |message| Problem::error(code::SYNTAX, place, message);
    match parse_number(text).map_err(wrong)? {
        Literal::Vector { bits, signed, .. } => {
            let value = bits.to_f64(signed).ok_or_else(|| unknown_bits(place))?;
            Ok(if value.abs() < 2_f64.powi(31) { format!("{value}") } else { format!("{value:e}") })
        }
        Literal::Real(value) => Ok(format!("{value:e}")),
    }
}

fn unknown_bits(place: Place) -> Box<Problem> {
    let message = "bits that are `x` or `z` can only be compared with `===` or `!==` here";
    Problem::error(code::WRONG_KIND, place, message).into()
}

/// The elements of a vector or an array from the smallest index, as an analog array has them.
pub(super) fn indices(extent: Extent) -> std::ops::RangeInclusive<i64> {
    extent.left.min(extent.right)..=extent.left.max(extent.right)
}
