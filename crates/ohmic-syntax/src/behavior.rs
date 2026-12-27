//! The sections of `LOGICEXP`, `PINDLY` and `CONSTRAINT` of `PSpice`: logic
//! expressions, rules for delays, and limits that a part has.
//!
//! They come after the arguments of the element and have a grammar of their own.
//! Reading them settles only the grammar. Whether a name is a node, a variable
//! or a function, and which sections suit a device, is up to the compiler.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Span};

use crate::card::Card;
use crate::code;
use crate::expr::{Expr, Origin, Purpose, parse_prefix};
use crate::statement::Word;

/// How deeply parentheses, `~` and `CASE` may nest.
const DEEPEST: usize = 64;
/// The types of devices that have such sections.
const TYPES: [&str; 3] = ["logicexp", "pindly", "constraint"];
/// The words that begin a section, without their colon.
const SECTIONS: [&str; 8] =
    ["logic", "boolean", "pindly", "tristate", "setup_hold", "width", "freq", "general"];

/// One section with the place of the word that begins it.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// The word without its colon.
    pub name: Word,
    /// What follows it.
    pub content: Content,
}

/// What a section says.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// `name = {formula} ...`, in `LOGIC:` and `BOOLEAN:`.
    Equations(Vec<(Word, Formula)>),
    /// `outputs = {delay} ...`, in `PINDLY:` and `TRISTATE:`.
    Delays(Option<Enable>, Vec<(Vec<Word>, Delay)>),
    /// A limit, in the other sections.
    Limit(Box<Limit>),
}

/// `ENABLE HI node` or `ENABLE LO node`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Enable {
    /// Whether the outputs are on while the node is one.
    pub is_high: bool,
    /// The node.
    pub node: Word,
}

/// How long an output takes to change.
#[derive(Clone, Debug, PartialEq)]
pub enum Delay {
    /// `DELAY(minimum, typical, maximum)`.
    Times([Arc<Expr>; 3]),
    /// `CASE(condition, delay, ..., delay)`: the first one whose condition
    /// holds, or else the last one.
    Case(Vec<(Formula, Self)>, Box<Self>),
}

/// A condition on the times between changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limit {
    /// `CLOCK LH = node`, true for `LH`.
    pub clock: Option<(bool, Word)>,
    /// The word `DATA` or `NODE`, and its nodes.
    pub nodes: Option<(Word, Vec<Word>)>,
    /// Every `name = value`.
    pub values: Vec<(Word, Arc<Expr>)>,
    /// `WHEN {formula}`.
    pub when: Option<Formula>,
    /// The text after `MESSAGE`.
    pub message: Option<String>,
    /// `AFFECTS_ALL`, `AFFECTS_NONE`, or `AFFECTS` with its outputs.
    pub affects: Option<(Word, Vec<Word>)>,
}

/// A logic or boolean expression. Every term comes after those that it
/// combines, and the last one is the result.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// The terms with their places.
    pub terms: Vec<(Term, Span)>,
}

/// One term of a [`Formula`]. Numbers are places in its list.
#[derive(Clone, Debug, PartialEq)]
pub enum Term {
    /// A name or a level without an apostrophe.
    Name(String),
    /// A level such as `'1`, as the letter after the apostrophe.
    Level(char),
    /// `~`.
    Not(usize),
    /// Two or more terms with the same operator between them.
    Join(Join, Vec<usize>),
    /// `==`, or `!=` when it is false.
    Compare(bool, usize, usize),
    /// `function(node, time)`.
    Call(String, Word, Arc<Expr>),
}

/// An operator that joins terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// `&`.
    And,
    /// `^`.
    Xor,
    /// `|`.
    Or,
}

/// Operators from the one that binds least.
const JOINS: [(char, Join); 3] = [('|', Join::Or), ('^', Join::Xor), ('&', Join::And)];

type Parsed<T> = Result<T, Diagnostic>;

/// Splits a card into its arguments and its sections. `None` if it is no device
/// that has sections, or has none. A section with an unknown name counts as well.
pub(crate) fn split(card: &Card) -> Option<(Card, usize)> {
    let mut words = card.text().split(|c: char| c.is_whitespace() || c == '(');
    let kind = words.by_ref().skip(1).find(|word| !word.is_empty())?;
    if !TYPES.iter().any(|name| kind.eq_ignore_ascii_case(name)) {
        return None;
    }
    let text = card.text();
    let starts = text.char_indices().filter(|&(at, _)| {
        text[..at].ends_with(|c: char| c.is_whitespace())
            && (section_length(&text[at..]).is_some() || unknown_length(&text[at..]).is_some())
    });
    let start = starts.map(|(at, _)| at).next()?;
    Some((card.before(start), start))
}

/// The length of the word that begins a section, without its colon.
fn section_length(text: &str) -> Option<usize> {
    let length = text.find(|c: char| !(c.is_ascii_alphabetic() || c == '_'))?;
    let is_section = SECTIONS.iter().any(|name| text[..length].eq_ignore_ascii_case(name));
    (is_section && text[length..].trim_start().starts_with(':')).then_some(length)
}

/// The length of a word that looks like the begin of a section, because a colon and
/// a space follow. No node has such a name.
fn unknown_length(text: &str) -> Option<usize> {
    let length = text.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    let after = text[length..].trim_start().strip_prefix(':')?;
    (length > 0 && !after.starts_with(|c: char| !c.is_whitespace())).then_some(length)
}

/// Reads the sections of `card` from `start` on.
pub(crate) fn sections(card: &Card, start: usize) -> Parsed<Vec<Section>> {
    let mut parser = Parser { card, at: start, depth: 0 };
    let mut sections = Vec::new();
    while let Some(length) = section_length(parser.rest()) {
        let name = parser.take_word(length);
        parser.expect(':')?;
        let content = match name.text.as_str() {
            "logic" | "boolean" => Content::Equations(parser.equations()?),
            "pindly" => Content::Delays(None, parser.delays()?),
            "tristate" => {
                let enable = parser.enable()?;
                Content::Delays(Some(enable), parser.delays()?)
            }
            _ => Content::Limit(Box::new(parser.limit()?)),
        };
        sections.push(Section { name, content });
    }
    if let Some(length) = unknown_length(parser.rest()) {
        let name = parser.take_word(length);
        let message =
            format!("there is no section `{}:`, only `{}:`", name.text, SECTIONS.join(":`, `"));
        return Err(Diagnostic::error(code::EXPRESSION_SYNTAX, message, name.span));
    }
    Ok(sections)
}

/// A place in the text, always on something other than space.
struct Parser<'a> {
    card: &'a Card,
    at: usize,
    depth: usize,
}

/// Whether a name ends before this character.
fn ends_name(c: char) -> bool {
    c.is_whitespace() || "~&^|(){}=!',;\"".contains(c)
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.card.text()[self.at..]
    }

    fn advance(&mut self, length: usize) {
        self.at += length;
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn error<T>(&self, message: impl Into<String>) -> Parsed<T> {
        let text = self.card.text();
        // At the end of the statement the last character is the best place.
        let length = self.rest().chars().next().map(char::len_utf8);
        let range = length.map_or_else(
            || text.char_indices().next_back().map_or(0, |(at, _)| at)..text.len(),
            |length| self.at..self.at + length,
        );
        Err(Diagnostic::error(code::EXPRESSION_SYNTAX, message, self.card.span(range)))
    }

    fn take(&mut self, symbol: &str) -> bool {
        let found = self.rest().starts_with(symbol);
        if found {
            self.advance(symbol.len());
        }
        found
    }

    fn expect(&mut self, symbol: char) -> Parsed<()> {
        if self.take(symbol.encode_utf8(&mut [0; 4])) {
            return Ok(());
        }
        self.error(format!("expected `{symbol}` here"))
    }

    fn take_word(&mut self, length: usize) -> Word {
        let text = self.rest()[..length].to_ascii_lowercase();
        let span = self.card.span(self.at..self.at + length);
        self.advance(length);
        Word { text, span }
    }

    /// The next name without taking it, empty if there is none.
    fn peek_name(&self) -> &'a str {
        let rest = self.rest();
        &rest[..rest.find(ends_name).unwrap_or(rest.len())]
    }

    fn name(&mut self, what: &str) -> Parsed<Word> {
        let length = self.peek_name().len();
        // The word that begins the next section is no name.
        if length == 0 || section_length(self.rest()).is_some() {
            return self.error(format!("expected {what} here"));
        }
        Ok(self.take_word(length))
    }

    /// Whether the section ends here.
    fn at_end(&self) -> bool {
        self.rest().is_empty() || section_length(self.rest()).is_some()
    }

    /// Runs `parse` one level deeper.
    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth == DEEPEST {
            return self.error("this nests too deeply");
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn equations(&mut self) -> Parsed<Vec<(Word, Formula)>> {
        let mut equations = Vec::new();
        while !self.at_end() {
            let name = self.name("the name of a node or a variable")?;
            self.expect('=')?;
            equations.push((name, self.braced_formula()?));
            self.take(",");
        }
        Ok(equations)
    }

    fn enable(&mut self) -> Parsed<Enable> {
        const USAGE: &str = "`TRISTATE:` begins with `ENABLE HI` or `ENABLE LO` and a node";
        if !self.peek_name().eq_ignore_ascii_case("enable") {
            return self.error(USAGE);
        }
        self.take_word("enable".len());
        let is_high = match self.peek_name().to_ascii_lowercase().as_str() {
            "hi" => true,
            "lo" => false,
            _ => return self.error(USAGE),
        };
        self.take_word(2);
        self.take("=");
        Ok(Enable { is_high, node: self.name("the enable node")? })
    }

    fn delays(&mut self) -> Parsed<Vec<(Vec<Word>, Delay)>> {
        let mut delays = Vec::new();
        while !self.at_end() {
            let mut outputs = Vec::new();
            while outputs.is_empty() || !self.take("=") {
                outputs.push(self.name("an output or `=`")?);
                self.take(",");
            }
            self.expect('{')?;
            let delay = self.delay()?;
            self.expect('}')?;
            delays.push((outputs, delay));
            self.take(",");
        }
        Ok(delays)
    }

    /// Whether `DELAY(` or `CASE(` comes next.
    fn at_delay(&self) -> bool {
        let name = self.peek_name();
        let is_delay = ["delay", "case"].iter().any(|word| name.eq_ignore_ascii_case(word));
        is_delay && self.rest()[name.len()..].trim_start().starts_with('(')
    }

    fn delay(&mut self) -> Parsed<Delay> {
        if !self.at_delay() {
            return self.error("expected `DELAY(minimum, typical, maximum)` or `CASE(...)` here");
        }
        let word = self.take_word(self.peek_name().len());
        self.expect('(')?;
        let delay = if word.text == "delay" {
            let minimum = self.value()?;
            self.expect(',')?;
            let typical = self.value()?;
            self.expect(',')?;
            Delay::Times([minimum, typical, self.value()?])
        } else {
            self.nested(Self::cases)?
        };
        self.expect(')')?;
        Ok(delay)
    }

    fn cases(&mut self) -> Parsed<Delay> {
        let mut cases = Vec::new();
        while !self.at_delay() {
            let condition = self.formula()?;
            self.expect(',')?;
            cases.push((condition, self.delay()?));
            if !self.take(",") {
                return self.error("`CASE` ends with a delay for when no condition holds");
            }
        }
        Ok(Delay::Case(cases, Box::new(self.delay()?)))
    }

    /// A number, or an expression with parameters.
    fn value(&mut self) -> Parsed<Arc<Expr>> {
        let origin = Origin::Card(self.card);
        let (value, end) = parse_prefix(self.card.text(), self.at, &origin, Purpose::Value)?;
        self.at = end;
        self.advance(0);
        Ok(Arc::new(value))
    }

    fn braced_formula(&mut self) -> Parsed<Formula> {
        self.expect('{')?;
        let formula = self.formula()?;
        self.expect('}')?;
        Ok(formula)
    }

    fn formula(&mut self) -> Parsed<Formula> {
        let mut terms = Vec::new();
        self.join(0, &mut terms)?;
        Ok(Formula { terms })
    }

    /// Terms with the operator number `level` between them, or a tighter one.
    fn join(&mut self, level: usize, terms: &mut Vec<(Term, Span)>) -> Parsed<usize> {
        let Some(&(symbol, operator)) = JOINS.get(level) else { return self.comparison(terms) };
        let start = self.at;
        let mut parts = vec![self.join(level + 1, terms)?];
        while self.take(symbol.encode_utf8(&mut [0; 4])) {
            parts.push(self.join(level + 1, terms)?);
        }
        if let [only] = parts[..] {
            return Ok(only);
        }
        Ok(self.push(terms, Term::Join(operator, parts), start))
    }

    fn comparison(&mut self, terms: &mut Vec<(Term, Span)>) -> Parsed<usize> {
        let start = self.at;
        let mut left = self.operand(terms)?;
        loop {
            let is_equal = self.take("==");
            if !is_equal && !self.take("!=") {
                return Ok(left);
            }
            let right = self.operand(terms)?;
            left = self.push(terms, Term::Compare(is_equal, left, right), start);
        }
    }

    fn operand(&mut self, terms: &mut Vec<(Term, Span)>) -> Parsed<usize> {
        let start = self.at;
        if self.take("~") {
            let operand = self.nested(|parser| parser.operand(terms))?;
            return Ok(self.push(terms, Term::Not(operand), start));
        }
        if self.take("(") {
            let inside = self.nested(|parser| parser.join(0, terms))?;
            self.expect(')')?;
            return Ok(inside);
        }
        let term = if self.rest().starts_with('\'') {
            self.at += 1;
            let mut name = self.peek_name().chars().map(|c| c.to_ascii_lowercase());
            let (Some(level @ ('0' | '1' | 'x' | 'r' | 'f')), None) = (name.next(), name.next())
            else {
                return self.error("a level is `'0`, `'1`, `'X`, `'R` or `'F`");
            };
            self.advance(1);
            Term::Level(level)
        } else {
            let word = self.name("a name, a level, `~` or `(`")?;
            if self.take("(") { self.call(word)? } else { Term::Name(word.text) }
        };
        Ok(self.push(terms, term, start))
    }

    /// The arguments of a function and the parenthesis after them.
    fn call(&mut self, function: Word) -> Parsed<Term> {
        let node = self.name("a node")?;
        self.expect(',')?;
        let time = self.value()?;
        self.expect(')')?;
        Ok(Term::Call(function.text, node, time))
    }

    /// Adds a term that begins at `start` and ends here.
    fn push(&self, terms: &mut Vec<(Term, Span)>, term: Term, start: usize) -> usize {
        let end = start + self.card.text()[start..self.at].trim_end().len();
        terms.push((term, self.card.span(start..end)));
        terms.len() - 1
    }

    fn limit(&mut self) -> Parsed<Limit> {
        let mut limit = Limit::default();
        while !self.at_end() {
            let word = self.name("a part of this limit")?;
            let is_repeated = match word.text.as_str() {
                "clock" => limit.clock.replace(self.clock()?).is_some(),
                "data" => {
                    let nodes = self.counted_names()?;
                    limit.nodes.replace((word.clone(), nodes)).is_some()
                }
                "node" => {
                    self.expect('=')?;
                    let nodes = vec![self.name("a node")?];
                    limit.nodes.replace((word.clone(), nodes)).is_some()
                }
                "when" => {
                    self.take("=");
                    limit.when.replace(self.braced_formula()?).is_some()
                }
                "message" => {
                    self.take("=");
                    limit.message.replace(self.text()?).is_some()
                }
                "affects_all" | "affects_none" => {
                    limit.affects.replace((word.clone(), Vec::new())).is_some()
                }
                "affects" => {
                    let outputs = self.counted_names()?;
                    limit.affects.replace((word.clone(), outputs)).is_some()
                }
                _ => {
                    self.expect('=')?;
                    let is_known = limit.values.iter().any(|(known, _)| known.text == word.text);
                    limit.values.push((word.clone(), self.value()?));
                    is_known
                }
            };
            if is_repeated {
                let message = format!("`{}` appears twice in this section", word.text);
                return Err(Diagnostic::error(code::MALFORMED_STATEMENT, message, word.span));
            }
            self.take(",");
        }
        Ok(limit)
    }

    /// `LH = node` or `HL = node`.
    fn clock(&mut self) -> Parsed<(bool, Word)> {
        let is_rising = match self.peek_name().to_ascii_lowercase().as_str() {
            "lh" => true,
            "hl" => false,
            _ => return self.error("expected the edge of the clock here, `LH` or `HL`"),
        };
        self.take_word(2);
        self.expect('=')?;
        Ok((is_rising, self.name("the node of the clock")?))
    }

    /// `(n) = name ...` with n names.
    fn counted_names(&mut self) -> Parsed<Vec<Word>> {
        self.expect('(')?;
        let count = self.peek_name().parse::<usize>().ok().filter(|&count| count > 0);
        let Some(count) = count else { return self.error("expected the number of nodes here") };
        self.take_word(self.peek_name().len());
        self.expect(')')?;
        self.expect('=')?;
        let mut names = Vec::new();
        while names.len() < count {
            names.push(self.name(&format!("{} more nodes", count - names.len()))?);
            self.take(",");
        }
        Ok(names)
    }

    /// Text in double quotes.
    fn text(&mut self) -> Parsed<String> {
        let inside = self.rest().strip_prefix('"').and_then(|rest| rest.split_once('"'));
        let Some((text, _)) = inside else {
            return self.error("expected text in double quotes here");
        };
        self.advance(text.len() + 2);
        Ok(text.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::{Dialect, SourceId};

    use super::*;
    use crate::card::split_cards;

    fn card(text: &str) -> Card {
        split_cards(SourceId(0), text, false, Dialect::Pspice).cards.remove(0)
    }

    fn read(text: &str) -> Parsed<Vec<Section>> {
        let card = card(&format!("U1 {text}"));
        let (_, start) = split(&card).unwrap();
        sections(&card, start)
    }

    /// The formula with a parenthesis around every operator.
    fn show(formula: &Formula) -> String {
        let mut shown: Vec<String> = Vec::new();
        for (term, _) in &formula.terms {
            let text = match term {
                Term::Name(name) => name.clone(),
                Term::Level(level) => format!("'{level}"),
                Term::Not(operand) => format!("~{}", shown[*operand]),
                Term::Join(join, parts) => {
                    let symbol = JOINS.iter().find(|(_, known)| known == join).unwrap().0;
                    let parts: Vec<_> = parts.iter().map(|part| shown[*part].as_str()).collect();
                    format!("({})", parts.join(&symbol.to_string()))
                }
                Term::Compare(is_equal, left, right) => {
                    let symbol = if *is_equal { "==" } else { "!=" };
                    format!("({}{symbol}{})", shown[*left], shown[*right])
                }
                Term::Call(name, node, _) => format!("{name}({})", node.text),
            };
            shown.push(text);
        }
        shown.pop().unwrap()
    }

    fn formula(text: &str) -> String {
        let sections = read(&format!("LOGICEXP(1,1) a y t io LOGIC: y = {{ {text} }}")).unwrap();
        let Content::Equations(equations) = &sections[0].content else { panic!() };
        show(&equations[0].1)
    }

    #[test]
    fn operators_bind_in_the_order_of_the_manual() {
        for (text, expected) in [
            ("a | b ^ c & d", "(a|(b^(c&d)))"),
            ("a&b&c|d", "((a&b&c)|d)"),
            ("~a & ~(b | c)", "(~a&~(b|c))"),
            ("~~A", "~~a"),
            ("clr!='0 & d == 1 ^ CHANGED ( CLK , 0 )", "(((clr!='0)&(d==1))^changed(clk))"),
            ("LCN+4 & I/O0 | 'X", "((lcn+4&i/o0)|'x)"),
        ] {
            assert_eq!(formula(text), expected, "{text}");
        }
    }

    /// Lines may break anywhere, with comments between and behind them.
    #[test]
    fn a_statement_can_span_many_lines() {
        let text = "\
U1 PINDLY (2,1,1) p g a b oe clk y z ; pins
+ io MNTYMXDLY=1
+
* a comment
+ BOOLEAN:  ; the clock isn't slow
+   CK = { CHANGED_LH(CLK, 0)
+      & clk != '0 } ; it's '0 before
+ TRISTATE:
+ENABLE LO = OE
+   Y, Z = {
+     CASE(
+       CK & TRN_$H, DELAY(-1, 13NS, {2*t}), ; Rule
* between
+       DELAY(1n,2n,3n) ) }
+ WIDTH: NODE=CLK MIN_LO = 25NS
+   MIN_HI=w/2 WHEN {oe=='0} MESSAGE = \"Too; short\" ERRORLIMIT=3
";
        let card = card(text);
        let (args, start) = split(&card).unwrap();
        assert_eq!(args.text(), "U1 PINDLY (2,1,1) p g a b oe clk y z io MNTYMXDLY=1");
        let sections = sections(&card, start).unwrap();
        let names: Vec<_> = sections.iter().map(|section| section.name.text.as_str()).collect();
        assert_eq!(names, ["boolean", "tristate", "width"]);
        let Content::Equations(equations) = &sections[0].content else { panic!() };
        assert_eq!(show(&equations[0].1), "(changed_lh(clk)&(clk!='0))");
        let Content::Delays(Some(enable), delays) = &sections[1].content else { panic!() };
        assert_eq!((enable.is_high, enable.node.text.as_str()), (false, "oe"));
        let (outputs, Delay::Case(cases, _)) = &delays[0] else { panic!() };
        assert_eq!(outputs.len(), 2);
        assert_eq!(show(&cases[0].0), "(ck&trn_$h)");
        let Content::Limit(limit) = &sections[2].content else { panic!() };
        assert_eq!(limit.message.as_deref(), Some("Too; short"));
        let names: Vec<_> = limit.values.iter().map(|(name, _)| name.text.as_str()).collect();
        assert_eq!(names, ["min_lo", "min_hi", "errorlimit"]);
        let span = limit.values[1].0.span;
        assert_eq!(&text[span.start as usize..span.end as usize], "MIN_HI");
    }

    #[test]
    fn other_devices_have_no_sections() {
        for text in ["U1 INV p g a y t io", "U1 LOGICEXP(1,1) p g a width y io", "X1 a width: 3"] {
            assert!(split(&card(text)).is_none(), "{text}");
        }
    }

    #[test]
    fn a_space_may_stand_before_the_colon() {
        let sections =
            read("LOGICEXP(1,1) p g a y t io LOGIC : y = {a} LOGIC\n+ : z = {a}").unwrap();
        assert_eq!(sections.len(), 2);
    }

    #[test]
    fn mistakes_have_reasons() {
        let deep = format!("LOGICEXP(1,1) LOGIC: y = {{ {}a }}", "~".repeat(5000));
        for (text, expected) in [
            ("LOGICEXP(1,1) LOGIC: y = a", "expected `{`"),
            ("LOGICEXP(1,1) LOGIC: y = { a", "expected `}`"),
            ("LOGICEXP(1,1) LOGIC: y = { a b }", "expected `}`"),
            ("LOGICEXP(1,1) LOGIC: y = { a & }", "expected a name"),
            ("LOGICEXP(1,1) LOGIC: y = { a == '2 }", "a level is"),
            ("LOGICEXP(1,1) LOGIC: y = { f(a) }", "expected `,`"),
            ("LOGICEXP(1,1) LOGIC: = { a }", "expected the name"),
            (&deep, "too deeply"),
            ("PINDLY(1,0,0) TRISTATE: y = {DELAY(1,1,1)}", "ENABLE"),
            ("PINDLY(1,0,0) TRISTATE: ENABLE x y = {DELAY(1,1,1)}", "ENABLE"),
            ("PINDLY(1,0,0) PINDLY: y = {DELAY(1,1)}", "expected `,`"),
            ("PINDLY(1,0,0) PINDLY: y = {CASE(a, DELAY(1,1,1))}", "no condition holds"),
            ("PINDLY(1,0,0) PINDLY: y = {CASE(a, 3, DELAY(1,1,1))}", "expected `DELAY"),
            ("PINDLY(1,0,0) PINDLY: y { DELAY(1,1,1) }", "expected an output or `=`"),
            ("CONSTRAINT(1) WIDTH: NODE = a NODE = b", "appears twice"),
            ("CONSTRAINT(1) WIDTH: MIN_HI = 1n MIN_HI = 2n", "appears twice"),
            ("CONSTRAINT(1) SETUP_HOLD: CLOCK = a", "edge of the clock"),
            ("CONSTRAINT(1) SETUP_HOLD: DATA(2) = a WIDTH: NODE = b", "1 more nodes"),
            ("CONSTRAINT(1) GENERAL: MESSAGE = text", "double quotes"),
            ("CONSTRAINT(1) GENERAL: MESSAGE = \"text", "double quotes"),
        ] {
            let message = read(text).unwrap_err().message;
            assert!(message.contains(expected), "{message} for {}", &text[..text.len().min(70)]);
        }
    }
}
