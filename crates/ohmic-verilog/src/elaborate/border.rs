//! The numbers that the halves of a mixed module exchange.

use std::sync::Arc;

use ohmic_veriloga::text::{Kind, Token};
use ohmic_veriloga::{MOVED, Place, Problem, code};

use super::Elaborator;
use super::analog::{indices, number, with_end};
use super::declare::Shape;
use super::scope::{Extent, Role, ScopeId, Symbol, View};
use crate::bits::Bits;
use crate::design::{Code, CodeId, ExprId, Fill, Heard, Node, Op, SignalId, Told};
use crate::parse;
use crate::problem::Checked;
use crate::tree::{Binary, Declared, Kind as Type, Word};

/// The widest whole number of the analog half.
const WHOLE: u32 = 32;

fn text_of(tokens: &[Token]) -> String {
    let mut text = String::new();
    for token in tokens {
        match &token.kind {
            // `\~d ` is a name, and `~d` a calculation.
            Kind::Escaped(word) => text.push_str(&format!("\\{word} ")),
            Kind::Word(word) | Kind::System(word) => {
                if text.ends_with(|last: char| last.is_alphanumeric() || last == '_') {
                    text.push(' ');
                }
                text.push_str(word);
            }
            Kind::Number(number) => text.push_str(number),
            Kind::Sign(sign) => text.push_str(sign),
            Kind::Text(inner) => text.push_str(&format!("{inner:?}")),
            _ => {}
        }
    }
    text
}

fn word(text: &str, place: Place) -> Token {
    Token { kind: Kind::Word(text.into()), place }
}

fn sign(sign: &'static str, place: Place) -> Token {
    Token { kind: Kind::Sign(sign), place }
}

impl Elaborator<'_> {
    /// Declares a variable of the flat module.
    fn declare_flat(&mut self, flat: &str, is_real: bool, arrays: &[Extent], place: Place) {
        let kind = if is_real { "real" } else { "integer" };
        self.half.head.extend([word(kind, place), word(flat, place)]);
        for extent in arrays {
            let (first, last) = (*indices(*extent).start(), *indices(*extent).end());
            self.half.head.push(sign("[", place));
            for (end, after) in [(first, ":"), (last, "]")] {
                if end < 0 {
                    self.half.head.push(sign("-", place));
                }
                let digits = Kind::Number(end.unsigned_abs().to_string());
                self.half.head.extend([Token { kind: digits, place }, sign(after, place)]);
            }
        }
    }

    /// The variable of the analog half that has the value of an expression of the digital half.
    pub(super) fn told(&mut self, scope: ScopeId, tokens: &[Token]) -> Checked<Arc<str>> {
        let text = text_of(tokens);
        let key = (scope, text);
        if let Some(known) = self.half.made.get(&key) {
            return Ok(known.clone());
        }
        let place = tokens.first().map_or(Place::START, |token| token.place);
        let expr = parse::expression(with_end(tokens))?;
        let is_real = self.size(scope, &expr)?.is_real;
        let value = if is_real { self.real(scope, &expr)? } else { self.alone(scope, &expr)? };
        let flat: Arc<str> = self.flat(scope, &key.1).into();
        self.declare_flat(&flat, is_real || !self.is_small(value), &[], place);
        self.half.head.push(sign(";", place));
        self.tell(&flat, 0, value, is_real);
        self.half.made.insert(key, flat.clone());
        Ok(flat)
    }

    /// Whether a value fits into an integer of the analog half.
    fn is_small(&self, value: ExprId) -> bool {
        let expr = self.design.expr(value);
        expr.width < WHOLE || expr.width == WHOLE && expr.signed
    }

    fn tell(&mut self, flat: &Arc<str>, element: u32, value: ExprId, is_real: bool) {
        self.half.border.outside.insert(flat.to_string());
        self.design.told.push(Told { variable: flat.to_string(), element, value, is_real });
    }

    /// An array of the analog half with all bits of a vector, or all elements of an array.
    pub(super) fn told_elements(&mut self, scope: ScopeId, name: &Word) -> Checked<Arc<str>> {
        let key = (scope, format!("{}[]", name.text));
        if let Some(known) = self.half.made.get(&key) {
            return Ok(known.clone());
        }
        let view = self.view(scope, name)?;
        let extent = match (&view.arrays[..], view.vector) {
            ([], Some(extent)) => extent,
            ([extent], _) => *extent,
            _ => {
                let what = "a digital array of several dimensions with an analog index";
                return Err(Problem::unsupported(name.place, what).into());
            }
        };
        let flat: Arc<str> = self.flat(scope, &key.1).into();
        let mut is_small = true;
        let is_real = self.is_real(view.signal);
        for (element, index) in indices(extent).enumerate() {
            self.count(1, name.place)?;
            let mut tokens = vec![word(&name.text, name.place), sign("[", name.place)];
            let index = Bits::number(64, index.cast_unsigned());
            number(&super::Value::Bits(index, true), name.place, &mut tokens)?;
            tokens.push(sign("]", name.place));
            let expr = parse::expression(with_end(&tokens))?;
            let value = if is_real { self.real(scope, &expr)? } else { self.alone(scope, &expr)? };
            is_small &= self.is_small(value);
            self.tell(&flat, element as u32, value, is_real);
        }
        self.declare_flat(&flat, is_real || !is_small, &[extent], name.place);
        self.half.head.push(sign(";", name.place));
        self.half.made.insert(key, flat.clone());
        Ok(flat)
    }

    /// The variable of the analog half that counts how often an event of the digital half happens.
    pub(super) fn told_event(&mut self, scope: ScopeId, tokens: &[Token]) -> Checked<Arc<str>> {
        let key = (scope, format!("@{}", text_of(tokens)));
        if let Some(known) = self.half.made.get(&key) {
            return Ok(known.clone());
        }
        let place = tokens.first().map_or(Place::START, |token| token.place);
        let term = parse::event(with_end(tokens))?;
        let flat: Arc<str> = self.flat(scope, &key.1).into();
        let outer = std::mem::take(&mut self.code);
        let result = self.counter(scope, &term, place);
        self.code = outer;
        let value = result?;
        self.declare_flat(&flat, false, &[], place);
        self.half.head.push(sign(";", place));
        self.tell(&flat, 0, value, false);
        self.half.made.insert(key, flat.clone());
        Ok(flat)
    }

    /// `always @(term) count = count + 1`
    fn counter(
        &mut self,
        scope: ScopeId,
        term: &crate::tree::EventTerm,
        place: Place,
    ) -> Checked<ExprId> {
        // One bit less than an integer has, so that it stays positive.
        let width = WHOLE - 1;
        let signal = self.signal(u64::from(width), Fill::Zero, None, place)?;
        let count = self.node(Node::Signal(signal), width, false, place)?;
        let one = self.constant(Bits::number(width, 1), false, place)?;
        let next = self.binary(Binary::Add, count, one, false, place)?;
        let view = View {
            signal,
            start: 0,
            vector: Some(Extent { left: i64::from(width) - 1, right: 0 }),
            arrays: Vec::new(),
            signed: false,
            role: Role::Variable,
        };
        self.code = Code::default();
        let events = crate::tree::Timing::Events(vec![term.clone()]);
        self.wait(scope, &events, place)?;
        self.code.push(Op::Assign(Box::new(Self::whole_target(&view)), next), place);
        self.code.push(Op::Jump(0), place);
        let code = std::mem::take(&mut self.code);
        self.design.codes.push(code);
        self.design.processes.push(CodeId(self.design.codes.len() as u32 - 1));
        Ok(count)
    }

    /// Declares a variable that analog code sets.
    pub(super) fn analog_variable(
        &mut self,
        scope: ScopeId,
        shape: &Shape,
        declared: &Declared,
    ) -> Checked<()> {
        let word_ = &declared.name;
        let place = word_.place;
        if !matches!(shape.kind, Type::Real | Type::Integer) {
            let message = format!(
                "analog code sets `{}`, and only a `real` or an `integer` can be set there",
                word_.text
            );
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        if shape.arrays.len() > 1 {
            let what = "an array of several dimensions in analog code";
            return Err(Problem::unsupported(place, what).into());
        }
        let mut view = self.shaped(shape, place)?;
        view.role = Role::Analog;
        self.design.signals[view.signal.index()].fill = Fill::Zero;
        let flat: Arc<str> = self.flat(scope, &word_.text).into();
        self.declare_flat(&flat, shape.kind == Type::Real, &shape.arrays, place);
        if let Some(value) = &declared.value {
            let value = self.value(scope, value)?;
            let mut tokens = vec![sign("=", place)];
            number(&value, place, &mut tokens)?;
            self.half.head.append(&mut tokens);
        }
        self.half.head.push(sign(";", place));
        self.half.is_used = true;
        let falls = shape.arrays.iter().any(|extent| extent.falls());
        self.owned.insert(view.signal, (flat, falls));
        self.enter(scope, word_, Symbol::Signal(view))
    }

    /// The name in the flat module of a variable that belongs to analog code.
    pub(super) fn flat_variable(&self, signal: SignalId, word: &Word) -> Arc<str> {
        self.owned.get(&signal).map_or_else(|| word.text.clone(), |(flat, _)| flat.clone())
    }

    /// The signal with the value of a probe in digital code.
    pub(super) fn probe(&mut self, scope: ScopeId, tokens: &[Token]) -> Checked<ExprId> {
        self.ask_analog(scope, tokens, false)
    }

    /// The signal that counts an event which the analog half finds.
    pub(super) fn analog_event(&mut self, scope: ScopeId, tokens: &[Token]) -> Checked<SignalId> {
        let id = self.ask_analog(scope, tokens, true)?;
        match self.design.expr(id).node {
            Node::Signal(signal) => Ok(signal),
            _ => {
                let place = tokens.first().map_or(Place::START, |token| token.place);
                Err(Problem::unsupported(place, "this event").into())
            }
        }
    }

    fn ask_analog(&mut self, scope: ScopeId, tokens: &[Token], is_event: bool) -> Checked<ExprId> {
        let place = tokens.first().map_or(Place::START, |token| token.place);
        let key = (scope, format!("{}{}", if is_event { "@" } else { "" }, text_of(tokens)));
        let known = self.half.made.get(&key).cloned();
        let known = known.and_then(|flat| self.probes.get(&flat).copied());
        if let Some(signal) = known {
            return self.node(Node::Signal(signal), 64, true, place);
        }
        let signal = self.signal(64, Fill::Zero, None, place)?;
        self.design.signals[signal.index()].is_real = true;
        self.half.is_used = true;
        self.half.numbers += 1;
        let flat: Arc<str> = format!("{} #{}", key.1, self.half.numbers).into();
        self.declare_flat(&flat, true, &[], place);
        self.half.head.push(sign(";", place));
        let mut value = self.analog_piece(scope, tokens)?;
        if let Some(Token { kind: Kind::Word(name), .. }) = value.first_mut()
            && is_event
            && &**name == "absdelta"
        {
            // Users can only write it in digital code.
            *name = MOVED.into();
        }
        let mut code = vec![word("analog", place)];
        if is_event {
            code.extend([sign("@", place), sign("(", place)]);
            code.append(&mut value);
            code.extend([sign(")", place), word(&flat, place), sign("=", place)]);
            let one = Token { kind: Kind::Number("1".into()), place };
            code.extend([word(&flat, place), sign("+", place), one]);
        } else {
            code.extend([word(&flat, place), sign("=", place)]);
            code.append(&mut value);
        }
        code.push(sign(";", place));
        self.add_code(scope, code);
        self.half.border.shared.insert(flat.to_string());
        let variable = flat.to_string();
        let heard =
            Heard { variable, element: 0, signal, start: 0, width: 64, is_real: true, is_event };
        self.design.heard.push(heard);
        self.probes.insert(flat.clone(), signal);
        self.half.made.insert(key, flat);
        self.node(Node::Signal(signal), 64, true, place)
    }

    /// Notes which variables of the analog half digital code or a file of `$dumpvars` reads. The
    /// signals of these files have to be known.
    pub(super) fn finish_heard(&mut self) {
        let mut read = vec![false; self.design.signals.len()];
        for expr in &self.design.exprs {
            match &expr.node {
                Node::Signal(signal) => read[signal.index()] = true,
                Node::Read(location) => read[location.signal.index()] = true,
                _ => {}
            }
        }
        for dumped in self.design.dumps.iter().flat_map(|dump| &dump.signals) {
            read[dumped.signal.index()] = true;
        }
        let mut owned: Vec<_> = self.owned.iter().filter(|(id, _)| read[id.index()]).collect();
        owned.sort_by_key(|(id, _)| **id);
        for (signal, (flat, falls)) in owned {
            let (is_real, width) = {
                let known = self.design.signal(*signal);
                (known.is_real, if known.is_real { 64 } else { WHOLE })
            };
            let count = self.design.signal(*signal).width / width;
            for place in 0..count {
                let element = if *falls { count - 1 - place } else { place };
                let (variable, start) = (flat.to_string(), place * width);
                let signal = *signal;
                let is_event = false;
                let heard = Heard { variable, element, signal, start, width, is_real, is_event };
                self.design.heard.push(heard);
            }
            self.half.border.shared.insert(flat.to_string());
        }
    }
}
