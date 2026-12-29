//! Concurrent assertions, properties and sequences, IEEE 1800-2017, chapter 16.
//!
//! The text of a `sequence` or `property` is kept. Each use reads it again with the arguments in the
//! places of their names.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_veriloga::text::{Kind, Token};
use ohmic_veriloga::{Place, Problem, code};

use super::Parser;
use crate::problem::Checked;
use crate::tree::{
    Binary, Claim, ClaimKind, EventTerm, Expr, ExprKind, Item, Least, Moment, Property, Repetition,
    Rule, Sequence, Span, SpanEnd, StatementKind, Timing, Word,
};

/// How many tokens all uses of sequences and properties may have together.
const MOST_TOKENS: usize = 1 << 20;

/// How many brackets may stand behind one another, as in `a[*2][*3]`.
const MOST_REPEATS: usize = 8;

/// Words of properties that are not there yet.
const MISSING: [&str; 21] = [
    "always",
    "s_always",
    "nexttime",
    "s_nexttime",
    "s_eventually",
    "eventually",
    "until",
    "s_until",
    "until_with",
    "s_until_with",
    "implies",
    "iff",
    "strong",
    "intersect",
    "within",
    "first_match",
    "accept_on",
    "reject_on",
    "sync_accept_on",
    "sync_reject_on",
    "case",
];

/// A `sequence` or `property` with a name.
#[derive(Clone, Debug)]
pub(super) struct Template {
    is_property: bool,
    /// The names of its arguments, with what they are if nothing is given.
    formals: Vec<(Word, Option<Vec<Token>>)>,
    body: Vec<Token>,
}

pub(super) type Templates = HashMap<Arc<str>, Arc<Template>>;

impl Parser {
    /// Whether an assertion about a property comes behind so many tokens.
    pub(super) fn is_rule(&self, ahead: usize) -> bool {
        let is = |at: usize, words: &[&str]| matches!(self.ahead(at), Kind::Word(word) if words.contains(&&**word));
        is(ahead, &["assert", "assume", "cover"]) && is(ahead + 1, &["property", "sequence"])
    }

    /// `name: assert property (@(posedge clk) disable iff (reset) a |-> b) else ...`
    pub(super) fn rule(&mut self) -> Checked<Item> {
        let place = self.place();
        let name = if self.is_name() {
            let name = self.name()?;
            self.expect(":")?;
            Some(name)
        } else {
            None
        };
        let kind = self.claim_kind().unwrap_or(ClaimKind::Assert);
        self.at += 1;
        if self.is_word("sequence") {
            let what = "`cover sequence`";
            return Err(Problem::unsupported(self.place(), what)
                .with_help("`cover property` counts how often a sequence is found")
                .into());
        }
        self.expect_word("property")?;
        self.expect("(")?;
        let mut rule = self.specification()?;
        self.expect(")")?;
        let place = place.to(self.last_place());
        let (pass, fail) = self.outcomes(kind)?;
        // The condition of the claim is the property.
        let condition = Expr { kind: ExprKind::Null, place, height: 0 };
        rule.claim = Claim { kind, when: Moment::Now, name, condition, pass, fail };
        rule.place = place;
        Ok(Item::Rule(Box::new(rule)))
    }

    /// `default disable iff (reset);`, behind the first word.
    pub(super) fn usual_disable(&mut self) -> Checked<Item> {
        let disable = self.disable_iff()?;
        self.expect(";")?;
        Ok(Item::DefaultDisable(disable))
    }

    fn disable_iff(&mut self) -> Checked<Expr> {
        self.expect_word("disable")?;
        self.expect_word("iff")?;
        self.expect("(")?;
        let condition = self.expression()?;
        self.expect(")")?;
        Ok(condition)
    }

    /// The clock, what turns the property off, and the property.
    fn specification(&mut self) -> Checked<Rule> {
        if let Some(template) = self.template_here()
            && self.is_alone()
        {
            return self.nested(|parser| parser.expanded(&template, Self::specification));
        }
        let mut events = if self.is_sign("@") { Some(self.clock_events()?) } else { None };
        let disable = if self.is_word("disable") { Some(self.disable_iff()?) } else { None };
        if events.is_none() && self.is_sign("@") {
            events = Some(self.clock_events()?);
        }
        if events.is_some()
            && disable.is_none()
            && let Some(template) = self.template_here()
            && self.is_alone()
        {
            // The property itself can say what turns it off.
            let rule = self.nested(|parser| parser.expanded(&template, Self::specification))?;
            if rule.events.is_some() {
                return Err(self.second_clock());
            }
            return Ok(Rule { events, ..rule });
        }
        let property = self.property()?;
        let nothing = Expr { kind: ExprKind::Null, place: self.place(), height: 0 };
        let claim = Claim {
            kind: ClaimKind::Assert,
            when: Moment::Now,
            name: None,
            condition: nothing,
            pass: None,
            fail: None,
        };
        Ok(Rule { claim, events, disable, property, place: self.place() })
    }

    fn second_clock(&self) -> Box<Problem> {
        Problem::unsupported(self.place(), "a second clock in a property")
            .with_help("one event at the start of the property is the clock of all its parts")
            .into()
    }

    fn clock_events(&mut self) -> Checked<Vec<EventTerm>> {
        match self.timing()? {
            Timing::Events(events) => Ok(events),
            _ => Err(self.expected("an event such as `@(posedge clk)`")),
        }
    }

    /// The sequence or property whose name comes next.
    fn template_here(&self) -> Option<Arc<Template>> {
        match self.kind() {
            Kind::Word(word) | Kind::Escaped(word) => self.templates.get(word).cloned(),
            _ => None,
        }
    }

    /// Whether the name that comes next, with its arguments, is all up to the closing parenthesis.
    fn is_alone(&self) -> bool {
        let end = if self.is_sign_ahead(1, "(") { self.closing(1) + 1 } else { 1 };
        matches!(self.ahead(end), Kind::End | Kind::Sign(")" | ";"))
    }

    /// How far the parenthesis is that closes the one so many tokens ahead.
    fn closing(&self, from: usize) -> usize {
        let (mut at, mut depth) = (from, 0_usize);
        loop {
            match self.ahead(at) {
                Kind::Sign("(" | "'(") => depth += 1,
                Kind::Sign(")") => depth = depth.saturating_sub(1),
                Kind::End => return at,
                _ => {}
            }
            if depth == 0 {
                return at;
            }
            at += 1;
        }
    }

    /// `sequence name(a, b); ... endsequence`
    pub(super) fn template(&mut self) -> Checked<Item> {
        let is_property = self.is_word("property");
        let end = if is_property { "endproperty" } else { "endsequence" };
        self.at += 1;
        let name = self.name()?;
        let formals = if self.accept("(") { self.formals()? } else { Vec::new() };
        self.expect(";")?;
        let start = self.at;
        while !self.is_word(end) {
            if *self.kind() == Kind::End {
                return Err(self.expected(&format!("`{end}`")));
            }
            self.at += 1;
        }
        let mut body = self.tokens[start..self.at].to_vec();
        if body.last().is_some_and(|token| token.kind == Kind::Sign(";")) {
            body.pop();
        }
        self.at += 1;
        self.end_label(Some(&name))?;
        let template = Arc::new(Template { is_property, formals, body });
        self.checked_template(&name, &template)?;
        self.templates.insert(name.text.clone(), template);
        Ok(Item::Sequence(name))
    }

    /// Refuses a sequence or property that belongs to no module, once it has been read.
    pub(super) fn no_templates(&self) -> Checked<()> {
        if self.templates.is_empty() {
            return Ok(());
        }
        let what = "a sequence or property outside of a module or interface";
        Err(Problem::unsupported(self.last_place(), what).into())
    }

    /// Reads the text once with the names of the arguments, for mistakes in what nobody uses.
    fn checked_template(&mut self, name: &Word, template: &Template) -> Checked<()> {
        let first = template.body.first().map(|token| &token.kind);
        if let Some(Kind::Word(word)) = first
            && ["int", "logic", "bit", "reg", "byte", "integer", "local", "var"].contains(&&**word)
        {
            let what = "a variable in a sequence or property";
            return Err(Problem::unsupported(template.body[0].place, what)
                .with_help("`$past` gives a value from before")
                .into());
        }
        let outer = self.open(template.body.clone(), name.place);
        let result = self.specification().and_then(|_| self.finished());
        self.close(outer);
        result
    }

    fn formals(&mut self) -> Checked<Vec<(Word, Option<Vec<Token>>)>> {
        if self.accept(")") {
            return Ok(Vec::new());
        }
        let list = self.list(|parser| {
            if parser.is_word("local") {
                let what = "a `local` argument of a sequence or property";
                return Err(Problem::unsupported(parser.place(), what).into());
            }
            // Its type says nothing that the expression in its place does not say.
            while !matches!(parser.ahead(1), Kind::Sign("," | ")" | "=") | Kind::End) {
                parser.at += 1;
            }
            let name = parser.name()?;
            let usual = if parser.accept("=") { Some(parser.argument_text()) } else { None };
            Ok((name, usual))
        })?;
        self.expect(")")?;
        Ok(list)
    }

    /// The tokens of an argument, up to the next comma or the closing parenthesis.
    fn argument_text(&mut self) -> Vec<Token> {
        let start = self.at;
        let mut depth = 0_usize;
        loop {
            match self.kind() {
                Kind::Sign("(" | "[" | "{" | "'(" | "'{") => depth += 1,
                Kind::Sign(")" | "," | ";") if depth == 0 => break,
                Kind::Sign(")" | "]" | "}") => depth = depth.saturating_sub(1),
                Kind::End => break,
                _ => {}
            }
            self.at += 1;
        }
        self.tokens[start..self.at].to_vec()
    }

    /// The arguments of a use, in the order of the names.
    fn given(&mut self, template: &Template) -> Checked<Vec<Vec<Token>>> {
        let place = self.place();
        let wrong = |message: String| Box::new(Problem::error(code::BAD_ARGUMENTS, place, message));
        let mut found: Vec<Option<Vec<Token>>> = vec![None; template.formals.len()];
        let mut next = 0;
        if self.accept("(") && !self.accept(")") {
            loop {
                let is_named = self.accept(".");
                let at = if is_named {
                    let name = self.name()?;
                    self.expect("(")?;
                    template.formals.iter().position(|(known, _)| known.text == name.text)
                } else {
                    next += 1;
                    Some(next - 1)
                };
                let text = self.argument_text();
                if is_named {
                    self.expect(")")?;
                }
                let slot = at.and_then(|at| found.get_mut(at)).filter(|slot| slot.is_none());
                let Some(slot) = slot else {
                    return Err(wrong("these arguments do not fit the declaration".to_owned()));
                };
                *slot = Some(text).filter(|text| !text.is_empty());
                if !self.accept(",") {
                    self.expect(")")?;
                    break;
                }
            }
        }
        let formals = template.formals.iter().zip(found);
        let all = formals.map(|((name, usual), given)| {
            given
                .or_else(|| usual.clone())
                .ok_or_else(|| wrong(format!("the argument `{}` is missing", name.text)))
        });
        all.collect()
    }

    /// Reads the text of a sequence or property with the arguments that come next.
    fn expanded<T>(
        &mut self,
        template: &Template,
        read: impl FnOnce(&mut Self) -> Checked<T>,
    ) -> Checked<T> {
        let place = self.place();
        self.at += 1;
        let given = self.given(template)?;
        let mut text = Vec::with_capacity(template.body.len());
        for token in &template.body {
            let formal = match &token.kind {
                Kind::Word(word) | Kind::Escaped(word) => {
                    template.formals.iter().position(|(name, _)| name.text == *word)
                }
                _ => None,
            };
            let Some(at) = formal else {
                text.push(token.clone());
                continue;
            };
            let sign = |sign: &'static str| Token { kind: Kind::Sign(sign), place: token.place };
            // One token needs no parentheses, and may be a number in front of `$`.
            let is_single = given[at].len() == 1;
            text.extend((!is_single).then(|| sign("(")));
            text.extend(given[at].iter().cloned());
            text.extend((!is_single).then(|| sign(")")));
        }
        self.expanded_tokens += text.len();
        if self.expanded_tokens > MOST_TOKENS {
            let message = "the sequences and properties of this file are too long together";
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        let outer = self.open(text, place);
        let result = read(self).and_then(|result| self.finished().map(|()| result));
        self.close(outer);
        result
    }

    /// Lets the parser read other tokens for a while.
    fn open(&mut self, mut tokens: Vec<Token>, place: Place) -> (Vec<Token>, usize) {
        tokens.push(Token { kind: Kind::End, place });
        (std::mem::replace(&mut self.tokens, tokens), std::mem::take(&mut self.at))
    }

    fn close(&mut self, (tokens, at): (Vec<Token>, usize)) {
        (self.tokens, self.at) = (tokens, at);
    }

    fn finished(&self) -> Checked<()> {
        if *self.kind() == Kind::End {
            return Ok(());
        }
        if self.is_sign(".") {
            let what = "`.triggered` or `.matched` of a sequence";
            return Err(Problem::unsupported(self.place(), what).into());
        }
        if matches!(self.kind(), Kind::Word(word) if MISSING.contains(&&**word)) {
            return self.unsupported();
        }
        Err(self.expected("the end of the sequence or property"))
    }

    /// `a |-> b`, `a |=> b`, or a property without them.
    fn property(&mut self) -> Checked<Property> {
        self.nested(|parser| {
            let first = parser.either()?;
            let overlaps = parser.accept("|->");
            if !overlaps && !parser.accept("|=>") {
                return match parser.kind() {
                    Kind::Word(word) if MISSING.contains(&&**word) => parser.unsupported(),
                    _ => Ok(first),
                };
            }
            let first = parser.as_sequence(first, "in front of an implication")?;
            Ok(Property::Implies(first, overlaps, Box::new(parser.property()?)))
        })
    }

    /// A property that has to be a sequence at this place.
    fn as_sequence(&self, property: Property, at: &str) -> Checked<Sequence> {
        match property {
            Property::Sequence(sequence) => Ok(sequence),
            Property::Not(_) | Property::And(_) | Property::If(..) | Property::Implies(..) => {
                let what = format!("a property that is no plain sequence {at}");
                Err(Problem::unsupported(self.last_place(), what).into())
            }
        }
    }

    /// `a or b`
    fn either(&mut self) -> Checked<Property> {
        let first = self.both()?;
        if !self.is_word("or") {
            return Ok(first);
        }
        let mut parts = vec![self.as_sequence(first, "in front of `or`")?];
        while self.accept_word("or") {
            let next = self.both()?;
            parts.push(self.as_sequence(next, "behind `or`")?);
        }
        Ok(Property::Sequence(Sequence::Or(parts)))
    }

    /// `a and b`
    fn both(&mut self) -> Checked<Property> {
        let place = self.place();
        let mut parts = vec![self.single()?];
        while self.accept_word("and") {
            let next = self.single()?;
            // Two conditions are one condition.
            if let (
                Some(Property::Sequence(Sequence::Value(a))),
                Property::Sequence(Sequence::Value(b)),
            ) = (parts.last(), &next)
            {
                let below = a.height.max(b.height);
                let kind = ExprKind::Binary(Binary::AndAlso, Box::new([a.clone(), b.clone()]));
                let value = self.node(kind, place, below)?;
                parts.pop();
                parts.push(Property::Sequence(Sequence::Value(value)));
            } else {
                parts.push(next);
            }
        }
        Ok(match parts.pop() {
            Some(only) if parts.is_empty() => only,
            last => {
                parts.extend(last);
                Property::And(parts)
            }
        })
    }

    fn single(&mut self) -> Checked<Property> {
        if self.accept_word("not") {
            let inner = self.nested(Self::single)?;
            return Ok(Property::Not(self.as_sequence(inner, "behind `not`")?));
        }
        if self.accept_word("if") {
            self.expect("(")?;
            let condition = self.expression()?;
            self.expect(")")?;
            let yes = Box::new(self.property()?);
            let no = if self.accept_word("else") { Some(Box::new(self.property()?)) } else { None };
            return Ok(Property::If(condition, yes, no));
        }
        if matches!(self.kind(), Kind::Word(word) if MISSING.contains(&&**word)) {
            return self.unsupported();
        }
        // `weak` is what a property without a word is.
        if self.is_word("weak") && self.is_sign_ahead(1, "(") {
            self.at += 2;
            let inner = self.property()?;
            self.expect(")")?;
            return Ok(inner);
        }
        let is_whole = |parser: &Self, end: usize| {
            matches!(parser.ahead(end), Kind::Sign(")" | "|->" | "|=>" | ";") | Kind::End)
                || matches!(parser.ahead(end), Kind::Word(word) if ["and", "or", "else"].contains(&&**word))
        };
        // Only what stands alone can be more than a sequence.
        if self.is_sign("(") && self.has_sequence() && is_whole(self, self.closing(0) + 1) {
            self.at += 1;
            let inner = self.property()?;
            self.expect(")")?;
            return Ok(inner);
        }
        if let Some(template) = self.template_here().filter(|template| template.is_property) {
            return self.nested(|parser| {
                parser.expanded(&template, |parser| {
                    if parser.is_sign("@") || parser.is_word("disable") {
                        return Err(parser.second_clock());
                    }
                    parser.property()
                })
            });
        }
        self.throughout().map(Property::Sequence)
    }

    /// Whether the parentheses that begin here have something in them that no expression has.
    fn has_sequence(&self) -> bool {
        (0..self.closing(0)).any(|at| match self.ahead(at) {
            Kind::Sign("##" | "|->" | "|=>") => true,
            Kind::Sign("[") => self.is_repetition(at),
            Kind::Word(word) => {
                ["and", "or", "not", "throughout", "if", "weak"].contains(&&**word)
                    || MISSING.contains(&&**word)
                    || self.templates.contains_key(word)
            }
            Kind::Escaped(word) => self.templates.contains_key(word),
            _ => false,
        })
    }

    /// Whether the parentheses that begin here have a comma, as in `(a, x = 1)`.
    fn has_statement(&self) -> bool {
        let mut depth = 0_usize;
        (0..self.closing(0)).any(|at| {
            match self.ahead(at) {
                Kind::Sign("(" | "[" | "{" | "'(" | "'{") => depth += 1,
                Kind::Sign(")" | "]" | "}") => depth = depth.saturating_sub(1),
                Kind::Sign(",") => return depth == 1,
                _ => {}
            }
            false
        })
    }

    /// Whether the bracket so many tokens ahead begins `[*3]`, `[->3]`, `[=3]` or `[+]`.
    pub(super) fn is_repetition(&self, ahead: usize) -> bool {
        self.is_sign_ahead(ahead, "[")
            && (["*", "->", "="].iter().any(|sign| self.is_sign_ahead(ahead + 1, sign))
                || self.is_sign_ahead(ahead + 1, "+") && self.is_sign_ahead(ahead + 2, "]"))
    }

    /// `ready throughout a ##1 b`
    fn throughout(&mut self) -> Checked<Sequence> {
        let first = self.chain()?;
        if !self.is_word("throughout") {
            return Ok(first);
        }
        let Sequence::Value(condition) = first else {
            return Err(self.expected("a condition, not a sequence, in front of `throughout`"));
        };
        self.at += 1;
        Ok(Sequence::Throughout(condition, Box::new(self.nested(Self::throughout)?)))
    }

    /// `a ##1 b ##[2:3] c`
    fn chain(&mut self) -> Checked<Sequence> {
        let first = if self.is_sign("##") { None } else { Some(self.repeated()?) };
        let mut links = Vec::new();
        while self.accept("##") {
            let gap = if self.accept("[") {
                self.span()?
            } else if self.accept("(") {
                let count = self.expression()?;
                self.expect(")")?;
                Span { least: Least::Value(count), most: SpanEnd::Same }
            } else {
                Span { least: Least::Value(self.simple_value()?), most: SpanEnd::Same }
            };
            links.push((gap, self.repeated()?));
        }
        match first {
            Some(first) if links.is_empty() => Ok(first),
            first => Ok(Sequence::Chain(first.map(Box::new), links)),
        }
    }

    /// `2:3]`, `2:$]`, `2]`, `*]` or `+]`
    fn span(&mut self) -> Checked<Span> {
        if self.accept("*") || self.is_sign("+") {
            let least = if self.accept("+") { Least::One } else { Least::Zero };
            self.expect("]")?;
            return Ok(Span { least, most: SpanEnd::Open });
        }
        let least = Least::Value(self.expression()?);
        let most = if !self.accept(":") {
            SpanEnd::Same
        } else if self.accept("$") {
            SpanEnd::Open
        } else {
            SpanEnd::Value(self.expression()?)
        };
        self.expect("]")?;
        Ok(Span { least, most })
    }

    /// A condition or sequence with `[*3]` and the like behind it.
    fn repeated(&mut self) -> Checked<Sequence> {
        let mut inner = self.element()?;
        let mut depth = 0;
        while self.is_repetition(0) {
            depth += 1;
            if depth > MOST_REPEATS {
                let message = format!("more than {MOST_REPEATS} repetitions of repetitions");
                return Err(Problem::error(code::TOO_LARGE, self.place(), message).into());
            }
            self.at += 1;
            let kind = if self.is_sign("+") {
                Repetition::Straight
            } else if self.accept("->") {
                Repetition::Goto
            } else if self.accept("=") {
                Repetition::Loose
            } else {
                self.expect("*")?;
                Repetition::Straight
            };
            let span = if self.accept("]") {
                Span { least: Least::Zero, most: SpanEnd::Open }
            } else {
                self.span()?
            };
            if kind != Repetition::Straight && !matches!(inner, Sequence::Value(_)) {
                return Err(self.expected("a condition, not a sequence, in front of `[->` or `[=`"));
            }
            inner = Sequence::Repeat(Box::new(inner), kind, span);
        }
        Ok(inner)
    }

    fn element(&mut self) -> Checked<Sequence> {
        if self.is_sign("@") {
            return Err(self.second_clock());
        }
        if matches!(self.kind(), Kind::Word(word) if MISSING.contains(&&**word)) {
            return self.unsupported();
        }
        if self.is_sign("(") && self.has_statement() {
            let what = "a statement in a sequence";
            return Err(Problem::unsupported(self.place(), what).into());
        }
        if self.is_sign("(") && self.has_sequence() {
            self.at += 1;
            let inner = self.property()?;
            self.expect(")")?;
            return self.as_sequence(inner, "as a part of a sequence");
        }
        if let Some(template) = self.template_here() {
            return self.nested(|parser| {
                parser.expanded(&template, |parser| {
                    if parser.is_sign("@") {
                        return Err(parser.second_clock());
                    }
                    let inner = parser.property()?;
                    parser.as_sequence(inner, "as a part of a sequence")
                })
            });
        }
        self.expression().map(Sequence::Value)
    }

    /// Refuses a concurrent assertion among statements.
    pub(super) fn no_rule_here(&self) -> Checked<Option<StatementKind>> {
        let what = "an assertion about a property inside a procedure";
        Err(Problem::unsupported(self.place(), what)
            .with_help("it can stand beside the procedures of the module")
            .into())
    }
}
