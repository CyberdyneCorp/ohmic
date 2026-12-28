//! What Verilog-AMS adds to the digital language. Analog code is not understood here: it is kept as
//! tokens, which `elaborate::analog` hands to the compiler for Verilog-A.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_veriloga::text::{Kind, Token};
use ohmic_veriloga::{Place, Problem, code};

use super::Parser;
use crate::problem::Checked;
use crate::tree::{
    Analog, AnalogKind, Connect, ConnectEnds, Connections, Direction, Expr, ExprKind, File, Item,
    Resolve, Word,
};

/// Words that Verilog-AMS reserves beyond those of Verilog (annex B of its manual), as far as they
/// decide how a text is read.
const RESERVED: &str = "aliasparam analog branch connect connectmodule connectrules discipline \
    endconnectrules enddiscipline endnature endparamset exclude from ground inf merged nature \
    paramset resolveto split string wreal";

/// Events that the analog half finds.
const ANALOG_EVENTS: [&str; 4] = ["cross", "above", "timer", "absdelta"];

/// System functions that only the analog half can answer.
const ANALOG_VALUES: [&str; 4] = ["$temperature", "$vt", "$simparam", "$simprobe"];

/// The names that decide how a mixed file is read.
#[derive(Clone, Debug, Default)]
pub(super) struct Known {
    /// Whether each discipline is continuous.
    pub(super) disciplines: HashMap<Arc<str>, bool>,
    /// The functions that read a potential or a flow.
    accesses: HashSet<Arc<str>>,
    /// The names in the digital code of the present module, while that is read.
    pub(super) used: HashSet<Arc<str>>,
    pub(super) is_in_code: bool,
}

/// Whether this is the name of an event that only the analog half can find.
pub(crate) fn is_analog_event(kind: &Kind) -> bool {
    matches!(kind, Kind::Word(word) if ANALOG_EVENTS.contains(&&**word))
}

pub(super) fn is_reserved(word: &str) -> bool {
    RESERVED.split(' ').any(|reserved| reserved == word)
}

fn word_at(tokens: &[Token], at: usize) -> Option<&str> {
    match &tokens.get(at)?.kind {
        Kind::Word(word) | Kind::Escaped(word) => Some(&**word),
        _ => None,
    }
}

fn is_sign(tokens: &[Token], at: usize, sign: &str) -> bool {
    matches!(tokens.get(at).map(|token| &token.kind), Some(Kind::Sign(found)) if *found == sign)
}

/// The names of the disciplines for digital signals.
fn discrete_disciplines(tokens: &[Token]) -> HashSet<&str> {
    let word = |at: usize| word_at(tokens, at);
    let mut names = HashSet::new();
    let mut name = None;
    for at in 1..tokens.len() {
        match word(at - 1) {
            Some("discipline") => name = word(at),
            Some("domain") if word(at) == Some("discrete") => names.extend(name),
            _ => {}
        }
    }
    names
}

/// Whether a name stands behind this word, or behind the range there: `logic d` and `logic [1:0] d`
/// declare a net, and `logic = 1` sets a variable that is called so.
fn declares(tokens: &[Token], at: usize) -> bool {
    let mut next = at + 1;
    if is_sign(tokens, next, "[") {
        next = (next..tokens.len()).find(|end| is_sign(tokens, *end, "]")).unwrap_or(next) + 1;
    }
    word_at(tokens, next).is_some()
}

/// Whether a file has more than the compiler for Verilog-A takes: digital code, digital nets, or
/// modules inside others.
pub(crate) fn is_mixed(tokens: &[Token]) -> bool {
    let word = |at: usize| word_at(tokens, at);
    let is_module =
        |at: usize| matches!(word(at), Some("module" | "macromodule" | "connectmodule"));
    let modules: HashSet<&str> =
        (1..tokens.len()).filter(|at| is_module(at - 1)).filter_map(word).collect();
    let discrete = discrete_disciplines(tokens);
    (0..tokens.len()).any(|at| match word(at) {
        Some("initial") => at == 0 || word(at - 1) != Some("analog"),
        Some("always" | "assign" | "reg" | "connectmodule" | "connectrules" | "wreal") => true,
        // Analog code that waits for a digital signal.
        Some("posedge" | "negedge") => true,
        Some(name) if super::words::net(name).is_some() => true,
        Some(name) if discrete.contains(name) => {
            (at == 0 || word(at - 1) != Some("discipline")) && declares(tokens, at)
        }
        Some(name) if modules.contains(name) && (at == 0 || !is_module(at - 1)) => {
            word(at + 1).is_some() || is_sign(tokens, at + 1, "#")
        }
        _ => false,
    })
}

impl Parser {
    /// Everything in a file of Verilog-AMS.
    pub(super) fn mixed_file(&mut self) -> Checked<File> {
        let mut file = File::default();
        while *self.kind() != Kind::End {
            self.attributes()?;
            match self.kind().clone() {
                Kind::Word(word) if matches!(&*word, "nature" | "discipline") => {
                    self.kinds_of_nets(&word, &mut file)?;
                }
                Kind::Word(word) if &*word == "connectrules" => self.connect_rules(&mut file)?,
                Kind::Word(word) if &*word == "paramset" => return self.unsupported(),
                _ => file.modules.push(self.module()?),
            }
        }
        Ok(file)
    }

    /// A nature or a discipline, which the analog compiler checks.
    fn kinds_of_nets(&mut self, word: &str, file: &mut File) -> Checked<()> {
        let start = self.at;
        let end = format!("end{word}");
        self.at += 1;
        let name = self.name()?;
        let (mut has_nature, mut is_discrete) = (false, false);
        while !self.accept_word(&end) {
            let next = |kind: &Kind| match kind {
                Kind::Word(word) | Kind::Escaped(word) => Some(word.clone()),
                _ => None,
            };
            match (next(self.kind()).as_deref(), self.ahead(1)) {
                (Some("access"), Kind::Sign("=")) => {
                    if let (Some(known), Some(access)) =
                        (&mut self.known, next(&self.tokens[self.at + 2].kind))
                    {
                        known.accesses.insert(access);
                    }
                }
                (Some("potential" | "flow"), _) => has_nature = true,
                (Some("domain"), Kind::Word(domain)) => is_discrete = &**domain == "discrete",
                _ if *self.kind() == Kind::End => return Err(self.expected(&format!("`{end}`"))),
                _ => {}
            }
            self.at += 1;
        }
        if word == "discipline"
            && let Some(known) = &mut self.known
        {
            known.disciplines.insert(name.text, has_nature && !is_discrete);
        }
        file.kinds.extend_from_slice(&self.tokens[start..self.at]);
        Ok(())
    }

    /// Whether the word is a discipline, and if so whether that is continuous.
    pub(super) fn discipline(&self) -> Option<bool> {
        let (Kind::Word(word) | Kind::Escaped(word)) = self.kind() else { return None };
        self.known.as_ref()?.disciplines.get(word).copied()
    }

    /// Notes a name in digital code, which makes the net of this name a digital one.
    pub(super) fn note_use(&mut self, word: &Word) {
        if let Some(known) = self.known.as_mut().filter(|known| known.is_in_code) {
            known.used.insert(word.text.clone());
        }
    }

    /// An item that only Verilog-AMS has, if there is one here.
    pub(super) fn mixed_item(&mut self, items: &mut Vec<Item>) -> Checked<bool> {
        if self.known.is_none() {
            return Ok(false);
        }
        let Kind::Word(word) = self.kind().clone() else { return Ok(false) };
        let start = self.at;
        let place = self.place();
        let kind = match &*word {
            "analog" => {
                self.at += 1;
                self.analog()?
            }
            "branch" => {
                self.skip_statement()?;
                AnalogKind::Branch(self.names_of_branch(start))
            }
            "ground" => {
                self.at += 1;
                if self.discipline().is_some() {
                    self.at += 1;
                }
                self.list(Self::name)?;
                self.expect(";")?;
                AnalogKind::Ground
            }
            "wreal" => {
                return Err(Problem::unsupported(place, "`wreal`, a net with a real number,")
                    .with_help("a `real` variable can be read in both halves of a module")
                    .into());
            }
            "aliasparam" | "string" => return self.unsupported(),
            _ => return Ok(false),
        };
        let tokens = self.tokens[start..self.at].into();
        items.push(Item::Analog(Analog { kind, tokens }));
        Ok(true)
    }

    fn analog(&mut self) -> Checked<AnalogKind> {
        if !self.is_word("function") {
            self.skip_statement()?;
            return Ok(AnalogKind::Block);
        }
        let start = self.at;
        self.at += 1;
        if self.is_word("real") || self.is_word("integer") {
            self.at += 1;
        }
        let name = self.name()?;
        while !self.accept_word("endfunction") {
            if matches!(self.kind(), Kind::End) || self.is_word("endmodule") {
                self.at = start;
                return Err(self.expected("a function that ends with `endfunction`"));
            }
            self.at += 1;
        }
        Ok(AnalogKind::Function(name))
    }

    /// The names after the closing parenthesis of `branch (a, b) x, y;`.
    fn names_of_branch(&self, start: usize) -> Vec<Word> {
        let tokens = &self.tokens[start..self.at];
        let last = tokens.iter().rposition(|token| token.kind == Kind::Sign(")")).unwrap_or(0);
        let names = tokens[last..].iter().filter_map(|token| match &token.kind {
            Kind::Word(text) | Kind::Escaped(text) => {
                Some(Word { text: text.clone(), place: token.place })
            }
            _ => None,
        });
        names.collect()
    }

    /// Passes one analog statement.
    pub(super) fn skip_statement(&mut self) -> Checked<()> {
        self.nested(|parser| {
            parser.attributes()?;
            let Kind::Word(word) = parser.kind().clone() else {
                if parser.accept("@") {
                    if parser.is_sign("(") {
                        parser.skip_parentheses()?;
                    } else {
                        parser.at += 1;
                    }
                    return parser.skip_statement();
                }
                return parser.skip_to_semicolon();
            };
            match &*word {
                "initial" => {
                    parser.at += 1;
                    parser.skip_statement()
                }
                "begin" => {
                    parser.at += 1;
                    if parser.accept(":") {
                        parser.name()?;
                    }
                    while !parser.accept_word("end") {
                        parser.skip_statement()?;
                    }
                    Ok(())
                }
                "if" | "for" | "while" | "repeat" => {
                    parser.at += 1;
                    parser.skip_parentheses()?;
                    parser.skip_statement()?;
                    if &*word == "if" && parser.accept_word("else") {
                        parser.skip_statement()?;
                    }
                    Ok(())
                }
                "case" | "casex" | "casez" => {
                    parser.at += 1;
                    parser.skip_parentheses()?;
                    while !parser.accept_word("endcase") {
                        parser.skip_label()?;
                        parser.skip_statement()?;
                    }
                    Ok(())
                }
                "endmodule" => Err(parser.expected("an analog statement")),
                _ => parser.skip_to_semicolon(),
            }
        })
    }

    /// `1, 2:` or `default` with or without a colon.
    fn skip_label(&mut self) -> Checked<()> {
        if self.accept_word("default") {
            self.accept(":");
            return Ok(());
        }
        while !self.accept(":") {
            if matches!(self.kind(), Kind::End | Kind::Sign(";")) {
                return Err(self.expected("`:`"));
            }
            self.skip_one()?;
        }
        Ok(())
    }

    fn skip_to_semicolon(&mut self) -> Checked<()> {
        while !self.accept(";") {
            if self.is_word("end") || self.is_word("endmodule") {
                return Err(self.expected("`;`"));
            }
            self.skip_one()?;
        }
        Ok(())
    }

    /// A token, or everything in parentheses.
    fn skip_one(&mut self) -> Checked<()> {
        if self.is_sign("(") {
            return self.skip_parentheses();
        }
        if *self.kind() == Kind::End {
            return Err(self.expected("`;`"));
        }
        self.at += 1;
        Ok(())
    }

    fn skip_parentheses(&mut self) -> Checked<()> {
        let start = self.place();
        self.expect("(")?;
        let mut depth = 1;
        while depth > 0 {
            match self.kind() {
                Kind::Sign("(") => depth += 1,
                Kind::Sign(")") => depth -= 1,
                Kind::End => {
                    let message = "this parenthesis is not closed";
                    return Err(Problem::error(code::SYNTAX, start, message).into());
                }
                _ => {}
            }
            self.at += 1;
        }
        Ok(())
    }

    /// `V(a, b)` or `$temperature` in digital code, if it is there.
    pub(super) fn probe(&mut self) -> Checked<Option<Expr>> {
        let Some(known) = &self.known else { return Ok(None) };
        let is_probe = match self.kind() {
            Kind::Word(word) => known.accesses.contains(word) && self.is_sign_ahead(1, "("),
            Kind::System(name) => ANALOG_VALUES.contains(&&**name),
            _ => false,
        };
        if !is_probe { Ok(None) } else { self.analog_value().map(Some) }
    }

    /// A name with everything in the parentheses after it, for the analog compiler.
    fn analog_value(&mut self) -> Checked<Expr> {
        let (start, place) = (self.at, self.place());
        self.at += 1;
        if self.is_sign("(") {
            self.skip_parentheses()?;
        }
        let kind = ExprKind::Probe(self.tokens[start..self.at].into());
        Ok(Expr { kind, place: place.to(self.last_place()), height: 1 })
    }

    /// An event of the analog half in an event control of the digital one, if there is one here.
    pub(super) fn analog_event(&mut self) -> Checked<Option<Expr>> {
        let is_event = is_analog_event(self.kind());
        if self.known.is_none() || !is_event || !self.is_sign_ahead(1, "(") {
            return Ok(None);
        }
        self.analog_value().map(Some)
    }

    /// `from (0:inf) exclude 3` after the value of a parameter.
    pub(super) fn allowed_values(&mut self) -> Checked<Arc<[Token]>> {
        let start = self.at;
        if self.known.is_some() && (self.is_word("from") || self.is_word("exclude")) {
            let mut depth = 0_usize;
            loop {
                match self.kind() {
                    // An open interval may end with another bracket than it begins with.
                    Kind::Sign("(" | "[") => depth += 1,
                    Kind::Sign(")" | "]") if depth > 0 => depth -= 1,
                    Kind::Sign("," | ";" | ")") if depth == 0 => break,
                    Kind::End => return Err(self.expected("`;`")),
                    _ => {}
                }
                self.at += 1;
            }
        }
        Ok(self.tokens[start..self.at].into())
    }

    /// `connectrules name; ... endconnectrules`
    fn connect_rules(&mut self, file: &mut File) -> Checked<()> {
        let place = self.place();
        self.at += 1;
        self.name()?;
        self.expect(";")?;
        if file.has_rules {
            return Err(Problem::unsupported(place, "a second `connectrules`").into());
        }
        file.has_rules = true;
        while !self.accept_word("endconnectrules") {
            self.expect_word("connect")?;
            let name = self.name()?;
            let rest = self.tokens[self.at..].iter().map(|token| &token.kind);
            let mut rest = rest.take_while(|kind| !matches!(kind, Kind::Sign(";")));
            if rest.any(|kind| matches!(kind, Kind::Word(word) if **word == *"resolveto")) {
                file.resolves.push(self.resolution(name)?);
                continue;
            }
            file.connects.push(self.connect(name)?);
        }
        Ok(())
    }

    /// `connect a, b resolveto c;` after its first name.
    fn resolution(&mut self, first: Word) -> Checked<Resolve> {
        let is_continuous = self.known_discipline(&first)?;
        let mut disciplines = vec![first.text];
        // The manual has the commas in its syntax, but not in its examples.
        while !self.accept_word("resolveto") {
            self.accept(",");
            disciplines.push(self.discipline_like(is_continuous)?);
        }
        let is_excluded = self.accept_word("exclude");
        let to = if is_excluded { None } else { Some(self.discipline_like(is_continuous)?) };
        self.expect(";")?;
        Ok(Resolve { disciplines, to })
    }

    /// The name of a discipline of the same domain as the others in a rule.
    fn discipline_like(&mut self, is_continuous: bool) -> Checked<Arc<str>> {
        let name = self.name()?;
        if self.known_discipline(&name)? != is_continuous {
            let message = "`resolveto` takes disciplines that are all continuous or all discrete";
            return Err(Problem::error(code::WRONG_TYPE, name.place, message).into());
        }
        Ok(name.text)
    }

    /// Whether the discipline with this name is continuous.
    fn known_discipline(&self, name: &Word) -> Checked<bool> {
        let known = self.known.as_ref().and_then(|known| known.disciplines.get(&name.text));
        known.copied().ok_or_else(|| {
            let message = format!("there is no discipline `{}`", name.text);
            Problem::error(code::UNKNOWN_NAME, name.place, message).into()
        })
    }

    /// `connect module merged #(.p(1)) input a, output b;` after the name of the module.
    fn connect(&mut self, module: Word) -> Checked<Connect> {
        let is_split = self.accept_word("split");
        if !is_split {
            self.accept_word("merged");
        }
        let parameters = if self.accept("#") {
            self.expect("(")?;
            self.connections()?
        } else {
            Connections::Ordered(Vec::new())
        };
        let mut ends = None;
        if !self.is_sign(";") {
            let first = (self.direction(), self.name()?.text);
            self.expect(",")?;
            let second = (self.direction(), self.name()?.text);
            let place = module.place;
            ends = Some(match (first.0, second.0) {
                (None, None) => ConnectEnds { directions: None, disciplines: [first.1, second.1] },
                (Some(a), Some(b)) if a != b || a == Direction::Inout => {
                    ConnectEnds { directions: Some([a, b]), disciplines: [first.1, second.1] }
                }
                _ => return Err(wrong_directions(place)),
            });
        }
        self.expect(";")?;
        Ok(Connect { module, is_split, parameters, ends })
    }
}

fn wrong_directions(place: Place) -> Box<Problem> {
    let message = "a rule has an `input` and an `output`, two `inout`, or no directions";
    Problem::error(code::SYNTAX, place, message).into()
}
