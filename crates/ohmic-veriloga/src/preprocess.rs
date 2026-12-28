//! Compiler directives: macros, includes and conditional text.

use std::collections::HashMap;
use std::rc::Rc;

use ohmic_base::{SourceId, Span};

use crate::Options;
use crate::lexer::split_as;
use crate::library::built_in;
use crate::limits::{INCLUDE_DEPTH, Limits, TEXT_DEPTH};
use crate::names::{Name, Names};
use crate::problem::{Checked, Problem, code, warn};
use crate::source::{Place, SourceFiles, Sources};
use crate::token::{Lexeme, PASTE, Sign, Token};

/// Macros that exist from the beginning. The first two are those of the standard.
const PREDEFINED: [&str; 3] = ["__VAMS_ENABLE__", "__VAMS_COMPACT_MODELING__", "__OHMIC__"];

/// What the text is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Language {
    /// Compact models.
    Analog,
    /// Digital Verilog, where some directives matter to the compiler.
    Digital,
    /// Verilog-AMS, which has both.
    Mixed,
    /// SystemVerilog, which has more signs, and macros that join words.
    System,
}

impl Language {
    /// See [`PREDEFINED`]. Digital languages have only our own one.
    fn predefined(self) -> &'static [&'static str] {
        if self.is_digital() { &PREDEFINED[2..] } else { &PREDEFINED }
    }

    /// Whether there is nothing analog in it.
    fn is_digital(self) -> bool {
        matches!(self, Self::Digital | Self::System)
    }
}

/// Names that belong to directives, so that no macro can have them.
const DIRECTIVES: &[&str] = &[
    "begin_keywords",
    "celldefine",
    "default_discipline",
    "default_nettype",
    "default_transition",
    "define",
    "else",
    "elsif",
    "end_keywords",
    "endcelldefine",
    "endif",
    "ifdef",
    "ifndef",
    "include",
    "line",
    "nounconnected_drive",
    "pragma",
    "resetall",
    "timescale",
    "unconnected_drive",
    "undef",
];

/// The name of an argument, and what stands for it if it is left out.
type Formal = (Name, Option<Vec<Lexeme>>);

/// A text with a name.
#[derive(Debug)]
struct Macro {
    /// Names of the arguments, if it takes any.
    formals: Option<Vec<Formal>>,
    body: Vec<Lexeme>,
}

/// One `` `ifdef `` that is open.
struct Condition {
    place: Place,
    /// Whether the text at present is used.
    active: bool,
    /// Whether an earlier part was used, or the whole lies in unused text.
    decided: bool,
    has_else: bool,
}

/// Reads a file and all that it includes, and replaces the macros.
pub(crate) struct Preprocessor<'a> {
    files: &'a dyn SourceFiles,
    limits: Limits,
    names: &'a mut Names,
    sources: &'a mut Sources,
    warnings: &'a mut Vec<Problem>,
    macros: HashMap<Name, Rc<Macro>>,
    /// Macros whose text is being read.
    active: Vec<Name>,
    /// Files that are being read.
    open_files: usize,
    /// Texts that are being read, inside each other.
    depth: usize,
    bytes: usize,
    tokens: usize,
    out: Vec<Lexeme>,
    language: Language,
}

impl<'a> Preprocessor<'a> {
    pub(crate) fn new(
        files: &'a dyn SourceFiles,
        options: &Options,
        names: &'a mut Names,
        sources: &'a mut Sources,
        warnings: &'a mut Vec<Problem>,
    ) -> Self {
        Self {
            files,
            limits: options.limits,
            names,
            sources,
            warnings,
            macros: HashMap::new(),
            active: Vec::new(),
            open_files: 0,
            depth: 0,
            bytes: 0,
            tokens: 0,
            out: Vec::new(),
            language: Language::Analog,
        }
    }

    /// The same for another language than Verilog-A.
    pub(crate) fn reading(self, language: Language) -> Self {
        Self { language, ..self }
    }

    /// The tokens of the model in the file `name`, with [`Token::End`] at the end.
    pub(crate) fn run(
        mut self,
        name: &str,
        text: &str,
        defines: &[(String, String)],
    ) -> Checked<Vec<Lexeme>> {
        // The file comes first, so that its number is 0.
        let tokens = self.load(name.to_owned(), text, None, Place::START)?;
        for name in self.language.predefined() {
            let name = self.names.enter(name);
            self.macros.insert(name, Rc::new(Macro { formals: None, body: Vec::new() }));
        }
        for (name, text) in defines {
            let body = self.load(format!("definition of {name}"), text, None, Place::START)?;
            let name = self.names.enter(name);
            self.macros.insert(name, Rc::new(Macro { formals: None, body }));
        }
        let mut out = self.scan(&tokens)?;
        let end = text.len() as u32;
        let place = Place::new(Span::new(SourceId(0), end, end));
        out.push(Lexeme { token: Token::End, place, first: true });
        Ok(out)
    }

    fn load(
        &mut self,
        name: String,
        text: &str,
        included_at: Option<Place>,
        place: Place,
    ) -> Checked<Vec<Lexeme>> {
        self.bytes = self.bytes.saturating_add(text.len());
        if self.bytes > self.limits.bytes || self.sources.files.len() >= self.limits.files {
            let message = format!(
                "the model has more than {} files or {} bytes",
                self.limits.files, self.limits.bytes
            );
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        let source = self.sources.add(name, text, included_at);
        let tokens = split_as(self.language == Language::System, text, source, self.names);
        self.count(tokens.len(), place)?;
        Ok(tokens)
    }

    /// Notes work, and fails when it is too much.
    fn count(&mut self, tokens: usize, place: Place) -> Checked<()> {
        self.tokens = self.tokens.saturating_add(tokens);
        if self.tokens <= self.limits.tokens {
            return Ok(());
        }
        let message = format!("the model grows beyond {} words and signs", self.limits.tokens);
        Err(Problem::error(code::TOO_LARGE, place, message)
            .with_help("look for macros that repeat their arguments inside each other")
            .into())
    }

    /// Carries out the directives in `tokens`, and returns what is left.
    fn scan(&mut self, tokens: &[Lexeme]) -> Checked<Vec<Lexeme>> {
        if self.depth >= TEXT_DEPTH {
            let place = tokens.first().map_or(Place::START, |lexeme| lexeme.place);
            let message = format!("macros and files are nested more than {TEXT_DEPTH} deep");
            return Err(Problem::error(code::TOO_LARGE, place, message).into());
        }
        self.depth += 1;
        let result = self.scan_text(tokens);
        self.depth -= 1;
        result
    }

    fn scan_text(&mut self, tokens: &[Lexeme]) -> Checked<Vec<Lexeme>> {
        let outer = std::mem::take(&mut self.out);
        let mut reader = Reader { tokens, at: 0 };
        let mut conditions: Vec<Condition> = Vec::new();
        while let Some(lexeme) = reader.next() {
            let active = conditions.last().is_none_or(|condition| condition.active);
            match lexeme.token {
                Token::Directive(name) => {
                    if self.condition(name, lexeme.place, &mut reader, &mut conditions)? {
                        continue;
                    }
                    if active {
                        self.directive(name, lexeme, &mut reader)?;
                    }
                }
                _ if active => {
                    self.count(1, lexeme.place)?;
                    self.out.push(lexeme);
                }
                _ => {}
            }
        }
        if let Some(open) = conditions.last() {
            let message = "this condition has no `endif in the same text";
            return Err(Problem::error(code::BAD_DIRECTIVE, open.place, message).into());
        }
        Ok(std::mem::replace(&mut self.out, outer))
    }

    /// Handles the directives for conditional text. Returns whether it was one.
    fn condition(
        &mut self,
        name: Name,
        place: Place,
        reader: &mut Reader<'_>,
        conditions: &mut Vec<Condition>,
    ) -> Checked<bool> {
        let word = self.names.text(name).to_owned();
        match word.as_str() {
            "ifdef" | "ifndef" => {
                let is_used = conditions.last().is_none_or(|condition| condition.active);
                let is_defined = self.is_defined(reader, place, &word)?;
                let active = is_used && is_defined == (word == "ifdef");
                conditions.push(Condition {
                    place,
                    active,
                    decided: active || !is_used,
                    has_else: false,
                });
            }
            "elsif" | "else" => {
                let is_defined = word == "else" || self.is_defined(reader, place, &word)?;
                let open = conditions.last_mut().filter(|condition| !condition.has_else);
                let Some(open) = open else { return Err(self.unmatched(place, &word)) };
                open.active = !open.decided && is_defined;
                open.decided |= open.active;
                open.has_else = word == "else";
            }
            "endif" => {
                if conditions.pop().is_none() {
                    return Err(self.unmatched(place, &word));
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn unmatched(&self, place: Place, word: &str) -> Box<Problem> {
        let message = format!("there is no open `ifdef for this `{word}");
        Problem::error(code::BAD_DIRECTIVE, place, message).into()
    }

    fn is_defined(&self, reader: &mut Reader<'_>, place: Place, word: &str) -> Checked<bool> {
        let name = self.name_after(reader, place, word)?;
        Ok(self.macros.contains_key(&name.0))
    }

    /// `__FILE__ or `__LINE__. In a macro these are about the place that uses it.
    fn position(&mut self, word: &str, place: Place) -> Token {
        let place = self.sources.outermost(place);
        let file = self.sources.file(place.span);
        if word == "__FILE__" {
            let name = file.map_or("", |file| &file.name);
            return Token::Text(self.names.enter(name));
        }
        let line = file.map_or(0, |file| place.span.line_column(&file.text).0);
        Token::Integer(i32::try_from(line).unwrap_or(i32::MAX))
    }

    /// Reads the name that a directive needs.
    fn name_after(
        &self,
        reader: &mut Reader<'_>,
        place: Place,
        word: &str,
    ) -> Checked<(Name, Place)> {
        match reader.next_on_line() {
            Some(Lexeme { token: Token::Word(name), place, .. }) => Ok((name, place)),
            other => {
                let place = other.map_or(place, |lexeme| lexeme.place);
                let message = format!("`{word} needs the name of a macro");
                Err(Problem::error(code::BAD_DIRECTIVE, place, message).into())
            }
        }
    }

    /// Carries out a directive in used text, or replaces a macro.
    fn directive(&mut self, name: Name, at: Lexeme, reader: &mut Reader<'_>) -> Checked<()> {
        let word = self.names.text(name).to_owned();
        match word.as_str() {
            "timescale"
            | "default_nettype"
            | "resetall"
            | "unconnected_drive"
            | "nounconnected_drive"
                if self.language != Language::Analog =>
            {
                self.out.push(at);
                while let Some(lexeme) = reader.next_on_line() {
                    self.out.push(lexeme);
                }
                self.out.push(Lexeme { token: Token::LineEnd, ..at });
                Ok(())
            }
            "define" => self.define(at.place, reader),
            "undef" => {
                let (name, place) = self.name_after(reader, at.place, &word)?;
                if self.language.predefined().contains(&self.names.text(name)) {
                    let message = "a macro of the standard cannot be removed";
                    warn(self.warnings, Problem::warning(code::NO_EFFECT, place, message));
                } else {
                    self.macros.remove(&name);
                }
                Ok(())
            }
            "undefineall" if self.language == Language::System => {
                let own = self.language.predefined();
                self.macros.retain(|name, _| own.contains(&self.names.text(*name)));
                Ok(())
            }
            "__LINE__" | "__FILE__" if self.language == Language::System => {
                let token = self.position(&word, at.place);
                self.out.push(Lexeme { token, ..at });
                Ok(())
            }
            "include" => self.include(at.place, reader),
            "resetall"
            | "celldefine"
            | "endcelldefine"
            | "nounconnected_drive"
            | "end_keywords" => Ok(()),
            "default_transition" if !self.language.is_digital() => {
                let message = "`default_transition has no effect; a `transition` without times \
                               changes within the next time step";
                let help = "give each `transition` its rise and fall time";
                let problem = Problem::warning(code::NO_EFFECT, at.place, message);
                warn(self.warnings, problem.with_help(help));
                while reader.next_on_line().is_some() {}
                Ok(())
            }
            "timescale" | "default_nettype" | "default_transition" | "unconnected_drive"
            | "begin_keywords" | "line" | "pragma" => {
                let message = match self.language {
                    Language::Analog => format!("`{word} has no effect on analog models"),
                    _ => format!("`{word} has no effect"),
                };
                warn(self.warnings, Problem::warning(code::NO_EFFECT, at.place, message));
                while reader.next_on_line().is_some() {}
                Ok(())
            }
            "default_discipline" => {
                let help = "give every node a discipline, such as `electrical`";
                let problem = Problem::unsupported(at.place, "`default_discipline");
                Err(problem.with_help(help).into())
            }
            "wrealZState" | "wrealXState"
                if self.language != Language::Analog && !self.macros.contains_key(&name) =>
            {
                let state = self.names.enter(&format!("${word}"));
                self.out.push(Lexeme { token: Token::System(state), ..at });
                Ok(())
            }
            _ => self.replace(name, at, reader),
        }
    }

    fn define(&mut self, place: Place, reader: &mut Reader<'_>) -> Checked<()> {
        if !self.active.is_empty() {
            let message = "a macro cannot define another one";
            return Err(Problem::error(code::BAD_DIRECTIVE, place, message).into());
        }
        let (name, at) = self.name_after(reader, place, "define")?;
        let word = self.names.text(name);
        if DIRECTIVES.contains(&word) || self.language.predefined().contains(&word) {
            let message = format!("`{word}` is reserved and cannot be a macro");
            return Err(Problem::error(code::NAME_TAKEN, at, message).into());
        }
        let has_arguments = reader.peek().is_some_and(|next| {
            next.token == Token::Sign(Sign::OpenParen) && next.place.span.start == at.span.end
        });
        let formals = if has_arguments { Some(self.formals(reader)?) } else { None };
        let mut body = Vec::new();
        while let Some(lexeme) = reader.next_on_line() {
            body.push(lexeme);
        }
        self.macros.insert(name, Rc::new(Macro { formals, body }));
        Ok(())
    }

    /// Reads the names of arguments in parentheses.
    fn formals(&self, reader: &mut Reader<'_>) -> Checked<Vec<Formal>> {
        let mut formals = Vec::new();
        let mut place = reader.next().map_or(Place::START, |parenthesis| parenthesis.place);
        while let Some(Lexeme { token: Token::Word(name), place: at, .. }) = reader.next_on_line() {
            place = at;
            if formals.iter().any(|(known, _)| *known == name) {
                break;
            }
            formals.push((name, self.usual_argument(reader)));
            match reader.next_on_line().map(|lexeme| lexeme.token) {
                Some(Token::Sign(Sign::Comma)) => {}
                Some(Token::Sign(Sign::CloseParen)) => return Ok(formals),
                _ => break,
            }
        }
        let message = "the arguments of a macro are different names between commas";
        Err(Problem::error(code::BAD_DIRECTIVE, place, message).into())
    }

    /// `= text` behind the name of an argument, which SystemVerilog has.
    fn usual_argument(&self, reader: &mut Reader<'_>) -> Option<Vec<Lexeme>> {
        let has_one = reader.peek().is_some_and(|next| next.token == Token::Sign(Sign::Assign));
        if self.language != Language::System || !has_one {
            return None;
        }
        reader.next();
        let (mut text, mut depth) = (Vec::new(), 0_usize);
        while let Some(next) = reader.peek().filter(|next| !next.first) {
            match next.token {
                Token::Sign(Sign::Comma | Sign::CloseParen) if depth == 0 => break,
                Token::Sign(Sign::OpenParen | Sign::OpenBrace | Sign::OpenBracket) => depth += 1,
                Token::Sign(Sign::CloseParen | Sign::CloseBrace | Sign::CloseBracket) => {
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
            text.push(next);
            reader.next();
        }
        Some(text)
    }

    fn include(&mut self, place: Place, reader: &mut Reader<'_>) -> Checked<()> {
        let named = reader.next_on_line();
        // The name may come from a macro.
        let named = match named {
            Some(lexeme @ Lexeme { token: Token::Directive(name), .. }) => {
                let text = std::mem::take(&mut self.out);
                self.replace(name, lexeme, reader)?;
                std::mem::replace(&mut self.out, text).first().copied()
            }
            other => other,
        };
        let Some(Lexeme { token: Token::Text(path), place: at, .. }) = named else {
            let message = "`include needs the name of a file in double quotes";
            return Err(Problem::error(code::BAD_DIRECTIVE, place, message).into());
        };
        if self.open_files >= INCLUDE_DEPTH {
            let message = format!("files include each other more than {INCLUDE_DEPTH} deep");
            return Err(Problem::error(code::TOO_LARGE, at, message).into());
        }
        let path = self.names.text(path).to_owned();
        let from = self.sources.file(place.span).map_or_else(String::new, |file| file.name.clone());
        let (name, text) = match self.files.read(&path, &from) {
            Ok(Some(file)) => (file.name, file.text),
            Ok(None) => match built_in(&path) {
                Some(text) => (path, text.to_owned()),
                None => {
                    let message = format!("there is no file `{path}`");
                    return Err(Problem::error(code::BAD_INCLUDE, at, message).into());
                }
            },
            Err(why) => {
                let message = format!("cannot read `{path}`: {why}");
                return Err(Problem::error(code::BAD_INCLUDE, at, message).into());
            }
        };
        let tokens = self.load(name, &text, Some(place), at)?;
        self.open_files += 1;
        // A file is not part of the macro that names it.
        let active = std::mem::take(&mut self.active);
        let mut result = self.scan(&tokens)?;
        self.active = active;
        self.open_files -= 1;
        self.out.append(&mut result);
        Ok(())
    }

    /// Replaces the use of a macro by its text.
    fn replace(&mut self, name: Name, at: Lexeme, reader: &mut Reader<'_>) -> Checked<()> {
        let word = self.names.text(name).to_owned();
        let Some(definition) = self.macros.get(&name).cloned() else {
            let message = format!("there is no macro `{word}`");
            let help = format!("define it before this place with ``define {word}`");
            return Err(Problem::error(code::BAD_MACRO, at.place, message).with_help(help).into());
        };
        if self.active.contains(&name) {
            let message = format!("the macro `{word}` uses itself");
            return Err(Problem::error(code::BAD_MACRO, at.place, message).into());
        }
        let actuals = match &definition.formals {
            Some(formals) => self.actuals(&word, formals, at.place, reader)?,
            None => Vec::new(),
        };
        let expansion = self.sources.expand(self.names.shared(name), at.place);
        let formals = definition.formals.as_deref().unwrap_or(&[]);
        let mut text = Vec::with_capacity(definition.body.len());
        for lexeme in &definition.body {
            let argument = match lexeme.token {
                Token::Word(word) => formals.iter().position(|(formal, _)| *formal == word),
                _ => None,
            };
            let start = text.len();
            match argument {
                Some(index) => {
                    self.count(actuals[index].len(), at.place)?;
                    text.extend_from_slice(&actuals[index]);
                }
                None => {
                    let place = Place { expansion, ..lexeme.place };
                    text.push(Lexeme { place, ..*lexeme });
                }
            }
            self.paste(&mut text, start);
        }
        self.count(definition.body.len() + 1, at.place)?;
        self.active.push(name);
        let mut result = self.scan(&text)?;
        self.active.pop();
        self.out.append(&mut result);
        Ok(())
    }

    /// Joins the words on both sides of ` `` `, if one stands before the token at `start`.
    fn paste(&mut self, text: &mut Vec<Lexeme>, start: usize) {
        let Some(before) = start.checked_sub(2) else { return };
        let is_paste = matches!(text[start - 1].token, Token::Sign(sign) if sign.text() == PASTE);
        let (Token::Word(first), Some(next)) = (text[before].token, text.get(start)) else {
            return;
        };
        let last = match next.token {
            Token::Word(name) => self.names.text(name).to_owned(),
            Token::Integer(value) => value.to_string(),
            _ => return,
        };
        if is_paste {
            let joined = format!("{}{last}", self.names.text(first));
            text[before].token = Token::Word(self.names.enter(&joined));
            text.drain(start - 1..=start);
        }
    }

    /// Reads the arguments of a macro and replaces the macros in them.
    fn actuals(
        &mut self,
        word: &str,
        formals: &[Formal],
        place: Place,
        reader: &mut Reader<'_>,
    ) -> Checked<Vec<Vec<Lexeme>>> {
        let count = formals.len();
        let wrong = |message: String| Problem::error(code::BAD_MACRO, place, message);
        if reader.peek().map(|next| next.token) != Some(Token::Sign(Sign::OpenParen)) {
            return Err(wrong(format!("the macro `{word}` needs {count} arguments")).into());
        }
        reader.next();
        let Some(mut parts) = reader.arguments() else {
            return Err(wrong(format!("the arguments of the macro `{word}` have no end")).into());
        };
        for (at, (_, usual)) in formals.iter().enumerate() {
            let Some(usual) = usual else { continue };
            let given = parts.len();
            match parts.get_mut(at) {
                Some(part) if part.is_empty() => *part = usual,
                None if at == given => parts.push(usual),
                _ => {}
            }
        }
        if parts.len() != count {
            let message = format!(
                "the macro `{word}` takes {count} arguments, but there are {}",
                parts.len()
            );
            return Err(wrong(message).into());
        }
        parts.into_iter().map(|part| self.scan(part)).collect()
    }
}

/// A position in a list of tokens.
struct Reader<'a> {
    tokens: &'a [Lexeme],
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<Lexeme> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Option<Lexeme> {
        let next = self.peek();
        self.at += usize::from(next.is_some());
        next
    }

    /// The next token unless a new line begins there.
    fn next_on_line(&mut self) -> Option<Lexeme> {
        let next = self.peek().filter(|lexeme| !lexeme.first);
        self.at += usize::from(next.is_some());
        next
    }

    /// The parts between commas up to the parenthesis that closes them.
    fn arguments<'b>(&mut self) -> Option<Vec<&'b [Lexeme]>>
    where
        'a: 'b,
    {
        let mut parts = Vec::new();
        let mut depth = 0_usize;
        let mut start = self.at;
        while let Some(lexeme) = self.next() {
            let Token::Sign(sign) = lexeme.token else { continue };
            match sign {
                Sign::OpenParen
                | Sign::OpenBracket
                | Sign::OpenBrace
                | Sign::OpenList
                | Sign::OpenAttribute => depth += 1,
                Sign::Comma | Sign::CloseParen if depth == 0 => {
                    parts.push(&self.tokens[start..self.at - 1]);
                    start = self.at;
                    if sign == Sign::CloseParen {
                        return Some(parts);
                    }
                }
                Sign::CloseParen | Sign::CloseBracket | Sign::CloseBrace | Sign::CloseAttribute => {
                    depth = depth.checked_sub(1)?
                }
                _ => {}
            }
        }
        None
    }
}
