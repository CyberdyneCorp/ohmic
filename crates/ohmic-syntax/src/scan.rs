//! Reads the arguments of a card.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span};

use crate::card::Card;
use crate::code;
use crate::expr::{Expr, Function, Origin, Purpose, parse_braced, parse_prefix};
use crate::statement::{Arg, Definition, Group, Key, Value, Word};

/// How deeply parentheses may nest outside expressions. No statement needs
/// more than two levels.
const MAX_GROUPS: usize = 8;

/// The word before a function of the Laplace variable.
const LAPLACE: &str = "laplace";
/// The parameter with the numbers of a table over the frequency.
const TABLE: &str = "data";
/// The option that names the program whose language a netlist has.
const DIALECT: &str = "dialect";
/// The parameters of a `W` and of its tables that name a file.
const FILES_OF_MATRICES: [&str; 2] = ["rlgcfile", "datafile"];
/// That of a digital device `U` of `PSpice`.
const FILE_OF_DIGITAL: &str = "file";

/// Those of a buffer `B` that name a file or something in it.
const PARTS_OF_CHIPS: [&str; 5] = ["file", "model", "component", "pin", "pair"];

/// A position in the text of a card. It always rests on something other than
/// space.
pub(crate) struct Scanner<'a> {
    card: &'a Card,
    at: usize,
    depth: usize,
    /// What the expressions that come next are for.
    purpose: Purpose,
    warnings: Vec<Diagnostic>,
}

type Scanned<T> = Result<T, Diagnostic>;

impl<'a> Scanner<'a> {
    pub(crate) fn new(card: &'a Card, at: usize) -> Self {
        let mut scanner =
            Self { card, at, depth: 0, purpose: Purpose::Value, warnings: Vec::new() };
        scanner.skip_space();
        scanner
    }

    /// All remaining arguments. Assignments to `expressions` take a whole
    /// expression without quotes.
    pub(crate) fn args(&mut self, expressions: &[&str]) -> Scanned<Vec<Arg>> {
        let args = self.arg_list(expressions)?;
        if self.peek().is_some() {
            let stray = self.error(code::UNBALANCED, "this `)` has no matching `(`");
            while self.take(')') {}
            if !self.at_end() {
                return Err(stray);
            }
            self.warnings.push(Diagnostic::warning(
                code::LOOSE_PARENTHESIS,
                "this `)` has no matching `(` and is ignored",
                stray.span,
            ));
        }
        Ok(args)
    }

    /// The arguments of a statement such as `.print`, where expressions may
    /// stand without quotes: `v(a)-v(b)`. With `has_subject`, the first
    /// argument is not an output but an analysis or a frequency, and never part
    /// of an expression: `dc -i(v1)`.
    pub(crate) fn outputs(&mut self, has_subject: bool) -> Scanned<Vec<Arg>> {
        let mut args = Vec::new();
        while !self.at_end() {
            if self.take(',') {
                continue;
            }
            if !(has_subject && args.is_empty()) {
                let (start, warnings) = (self.at, self.warnings.len());
                self.purpose = Purpose::Output;
                let output = self.output_expression();
                self.purpose = Purpose::Value;
                if let Some(output) = output {
                    args.push(output);
                    continue;
                }
                self.at = start;
                self.warnings.truncate(warnings);
            }
            match self.arg(&[])? {
                Some(arg) => args.push(arg),
                // A stray `)`, which has a message of its own.
                None => args.append(&mut self.args(&[])?),
            }
        }
        Ok(args)
    }

    /// An expression with a voltage or a current in it, unless it is nothing
    /// but the name of a signal such as `vdb(out)`.
    fn output_expression(&mut self) -> Option<Arg> {
        let start = self.at;
        if let Some(inside) = self.quoted_output() {
            return Some(inside);
        }
        self.at = start;
        if let Some(named) = self.named_output() {
            return Some(named);
        }
        self.at = start;
        let word = self.word();
        if word.is_some() && self.card.text()[..self.at].ends_with(char::is_whitespace) {
            // `all (v(a)+v(b))` is no call.
            if self.peek() == Some('(') {
                return None;
            }
        }
        self.at = start;
        let expr = self.expression().ok()?;
        let text = self.card.text()[start..self.at].trim().to_ascii_lowercase();
        // `+v(a)` and `(v(a))` do not name a signal.
        let is_signal = expr.is_signal() && !text.starts_with(['+', '(']);
        (expr.has_probes() && !is_signal).then(|| Arg::Output(Arc::new(expr), text))
    }

    /// `name=par('expression')` gives the result a name.
    fn named_output(&mut self) -> Option<Arg> {
        let name = self.word()?;
        if !self.take('=') {
            return None;
        }
        let start = self.at;
        let is_wrapped = self.word().is_some_and(|word| word.text == "par");
        self.at = start;
        match self.quoted_output().filter(|_| is_wrapped)? {
            Arg::Output(expr, _) => Some(Arg::Output(expr, name.text)),
            _ => None,
        }
    }

    /// `{expression}`, `'expression'` or `par('expression')`.
    fn quoted_output(&mut self) -> Option<Arg> {
        let start = self.at;
        let wrapped = self.word().is_some_and(|word| word.text == "par") && self.take('(');
        if !wrapped {
            self.at = start;
        }
        if !matches!(self.peek(), Some('\'' | '"' | '{')) {
            return None;
        }
        let open = self.at;
        let quoted = self.quoted().ok()?;
        let text = self.card.text()[open..self.at].trim();
        let text = text[1..text.len() - 1].trim().to_ascii_lowercase();
        if wrapped && !self.take(')') {
            return None;
        }
        match quoted {
            Value::Expr(expr) if expr.has_probes() => Some(Arg::Output(expr, text)),
            _ => None,
        }
    }

    /// What was odd in the text read so far, but clear enough.
    pub(crate) fn take_warnings(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.warnings)
    }

    /// The present position, for [`rewind`](Self::rewind).
    pub(crate) fn position(&self) -> usize {
        self.at
    }

    /// Goes back to an earlier position.
    pub(crate) fn rewind(&mut self, position: usize) {
        self.at = position;
    }

    /// Fails unless nothing is left.
    pub(crate) fn finish(&self) -> Scanned<()> {
        if self.at_end() {
            return Ok(());
        }
        Err(self.error(code::MALFORMED_STATEMENT, "this text is not expected here"))
    }

    /// Whether nothing is left.
    pub(crate) fn at_end(&self) -> bool {
        self.peek().is_none()
    }

    /// The next word, if one comes next.
    pub(crate) fn word(&mut self) -> Option<Word> {
        let mut length = word_length(self.rest());
        if length == 0 {
            return None;
        }
        // `params:` is a word of its own even when no space follows it.
        const PARAMS: &str = "params:";
        if self.rest().get(..PARAMS.len()).is_some_and(|start| start.eq_ignore_ascii_case(PARAMS)) {
            length = PARAMS.len();
        }
        let text = self.rest()[..length].to_ascii_lowercase();
        let span = self.card.span(self.at..self.at + length);
        self.advance(length);
        Some(Word { text, span })
    }

    /// A word, or a value in quotes or braces.
    pub(crate) fn value(&mut self) -> Scanned<Value> {
        if let Some('\'' | '"' | '{') = self.peek() {
            return self.quoted();
        }
        let unexpected = self.error(code::MALFORMED_STATEMENT, "unexpected character");
        self.word().map(Value::Word).ok_or(unexpected)
    }

    /// `name=expression ...`, where commas may separate the definitions.
    /// `name(arguments)=expression` defines a function.
    pub(crate) fn definitions(&mut self) -> Scanned<Vec<Definition>> {
        let mut found = Vec::new();
        while !self.at_end() {
            let start = self.at;
            let Some(name) = self.word() else {
                return Err(self.error(code::MALFORMED_STATEMENT, "expected a parameter name"));
            };
            // PSpice repeats it between the parameters.
            if name.text == "params:" {
                continue;
            }
            if self.peek() == Some('(') {
                self.at = start;
                found.push(Definition::Function(Arc::new(self.function_definition()?)));
            } else {
                // `.PARAM name value` is legal in PSpice.
                let is_optional = self.card.dialect() == Dialect::Pspice
                    && self.peek().is_some_and(|c| c.is_ascii_digit() || "{.+-".contains(c));
                if !is_optional {
                    self.expect_equals(&name)?;
                }
                let value = match self.text_definition()? {
                    Some(text) => text,
                    None => self.expression()?,
                };
                found.push(Definition::Parameter(name, Arc::new(value)));
            }
            self.take(',');
        }
        if found.is_empty() {
            return Err(self.error(code::MALFORMED_STATEMENT, "expected `name=value`"));
        }
        Ok(found)
    }

    /// The value of a parameter of ngspice that is text: `"0110"`, or the texts of others
    /// as in `first{second}`.
    fn text_definition(&mut self) -> Scanned<Option<Expr>> {
        if !self.card.dialect().is_ngspice() {
            return Ok(None);
        }
        if self.peek() == Some('"') {
            let Value::Text(text, span) = self.quoted()? else { return Ok(None) };
            return Ok(Some(Expr::text(&text, span)));
        }
        let start = self.at;
        let length = word_length(self.rest());
        if length == 0 || !self.rest()[length..].starts_with('{') {
            return Ok(None);
        }
        let mut names = Vec::new();
        while let Some(piece) = self.joined_name() {
            names.push(piece);
        }
        if !self.at_end() && !self.rest().starts_with(ends_word) {
            return Err(self.error(code::GLUED_EXPRESSION, "a space is missing here"));
        }
        let span = self.card.span(start..self.at);
        self.skip_space();
        Ok(Some(Expr::join(names, span)))
    }

    /// The next `name` or `{name}` that no space separates from the one before it.
    fn joined_name(&mut self) -> Option<(String, Span)> {
        let is_braced = self.rest().starts_with('{');
        let start = self.at + usize::from(is_braced);
        let length = word_length(&self.card.text()[start..]);
        let end = start + length;
        if length == 0 || (is_braced && !self.card.text()[end..].starts_with('}')) {
            return None;
        }
        self.at = end + usize::from(is_braced);
        Some((self.card.text()[start..end].to_ascii_lowercase(), self.card.span(start..end)))
    }

    /// `name(arguments) {expression}`, with an optional `=` before the body.
    pub(crate) fn function_definition(&mut self) -> Scanned<Function> {
        let malformed = "a function is defined as `name(x, y) {expression}`";
        let Some(name) = self.word() else {
            return Err(self.error(code::MALFORMED_STATEMENT, malformed));
        };
        if !self.take('(') {
            return Err(self.error(code::MALFORMED_STATEMENT, malformed));
        }
        let mut arguments: Vec<String> = Vec::new();
        while !self.take(')') {
            match self.word() {
                Some(word) if arguments.contains(&word.text) => {
                    let message = format!("the argument `{}` appears twice", word.text);
                    return Err(Diagnostic::error(code::MALFORMED_STATEMENT, message, word.span));
                }
                Some(word) => arguments.push(word.text),
                None => return Err(self.error(code::MALFORMED_STATEMENT, malformed)),
            }
            self.take(',');
        }
        self.take('=');
        let body = self.expression()?;
        Ok(Function { name: name.text, arguments, body, span: name.span })
    }

    /// The longest expression from here on, with or without quotes.
    pub(crate) fn expression(&mut self) -> Scanned<Expr> {
        if self.at_end() {
            return Err(self.error(code::BAD_ASSIGNMENT, "a value is missing here"));
        }
        let origin = Origin::Card(self.card);
        let (expr, end) = parse_prefix(self.card.text(), self.at, &origin, self.purpose)?;
        self.at = end;
        Ok(expr)
    }

    /// The condition of an `.if`, in which `=` compares.
    pub(crate) fn condition(&mut self) -> Scanned<Expr> {
        if self.at_end() {
            return Err(self.error(code::BAD_ASSIGNMENT, "a condition is missing here"));
        }
        self.purpose = Purpose::Condition;
        self.expression()
    }

    pub(crate) fn error(&self, code: &'static str, message: &str) -> Diagnostic {
        let length = self.peek().map_or(0, char::len_utf8);
        // At the end there is nothing to point at, so point at the last character.
        let start = if length == 0 { self.last_character() } else { self.at };
        let end = if length == 0 { self.card.text().len() } else { self.at + length };
        Diagnostic::error(code, message, self.card.span(start..end))
    }

    fn last_character(&self) -> usize {
        self.card.text().char_indices().next_back().map_or(0, |(index, _)| index)
    }

    fn arg_list(&mut self, expressions: &[&str]) -> Scanned<Vec<Arg>> {
        let mut args = Vec::new();
        loop {
            while self.take(',') {}
            if self.peek() == Some('=') {
                self.misplaced_equals(&args)?;
                continue;
            }
            if follows_laplace(&args) {
                self.purpose = Purpose::Transfer;
            }
            let arg = self.arg(expressions)?;
            self.purpose = Purpose::Value;
            match arg {
                Some(arg) => args.push(arg),
                None => {
                    // Large netlists have a million short lists.
                    args.shrink_to_fit();
                    return Ok(args);
                }
            }
        }
    }

    /// One argument, or `None` at the end of the list.
    fn arg(&mut self, expressions: &[&str]) -> Scanned<Option<Arg>> {
        Ok(Some(match self.peek() {
            None | Some(')') => return Ok(None),
            Some('(') => self.group(None, self.at)?,
            Some('\'' | '"' | '{') => Arg::Value(self.quoted()?),
            Some('}') => {
                return Err(self.error(code::UNBALANCED, "this `}` has no matching `{`"));
            }
            Some(_) => self.word_arg(expressions)?,
        }))
    }

    /// `TABLE {expression} = (x, y) ...` and its relatives are the only place
    /// where `=` follows something other than a word, and there it separates
    /// nothing.
    fn misplaced_equals(&mut self, args: &[Arg]) -> Scanned<()> {
        if let [.., Arg::Value(Value::Word(table)), Arg::Value(Value::Expr(_))] = args
            && matches!(&*table.text, "table" | LAPLACE | "freq" | "chebyshev")
        {
            self.take('=');
            return Ok(());
        }
        Err(self.error(code::BAD_ASSIGNMENT, "there is no name before this `=`"))
    }

    fn word_arg(&mut self, expressions: &[&str]) -> Scanned<Arg> {
        let start = self.at;
        let Some(word) = self.word() else {
            return Err(self.error(code::MALFORMED_STATEMENT, "unexpected character"));
        };
        let end = start + word_length(&self.card.text()[start..]);
        // `+{delay}` is a relative time of a stimulus of PSpice.
        let glued = self.at == end && word.text != "+";
        match self.peek() {
            Some('(') if glued => {
                let group = self.group(Some(word), start)?;
                if self.peek() == Some('=')
                    && let Arg::Group(group) = group
                {
                    return self.assignment(group_key(*group)?, expressions);
                }
                Ok(group)
            }
            Some('{' | '\'' | '"') if glued => Err(self
                .error(code::GLUED_EXPRESSION, "an expression cannot be part of a name")
                .with_help(if word.text.starts_with(['/', '~']) {
                    "names of nodes have no braces or quotes; in a schematic, give the net another \
                     name with a label"
                } else {
                    "separate it from the word before it with a space"
                })),
            Some('=') => self.assignment(Key { name: word, arguments: Vec::new() }, expressions),
            _ => Ok(Arg::Value(Value::Word(word))),
        }
    }

    fn assignment(&mut self, key: Key, expressions: &[&str]) -> Scanned<Arg> {
        let mut values = self.assigned_values(&key, expressions)?;
        // The cards of a design kit have a hundred thousand of them, mostly with one value.
        values.shrink_to_fit();
        Ok(Arg::Assign(Box::new(key), values))
    }

    fn assigned_values(&mut self, key: &Key, expressions: &[&str]) -> Scanned<Vec<Value>> {
        self.expect_equals(&key.name)?;
        if key.name.text == LAPLACE {
            self.purpose = Purpose::Transfer;
        }
        if key.arguments.is_empty() && expressions.contains(&key.name.text.as_str()) {
            let expr = self.expression()?;
            return Ok(vec![Value::Expr(Arc::new(expr))]);
        }
        if let Some(choice) = self.unquoted_choice(key) {
            return Ok(vec![choice]);
        }
        let mut values = Vec::new();
        if self.take('[') {
            while !self.take(']') {
                values.push(self.bracketed_value()?);
                self.take(',');
            }
            return Ok(values);
        }
        if let Some(value) = self.grouped_operand() {
            return Ok(vec![value]);
        }
        if self.take('(') {
            while !self.take(')') {
                if key.name.text == TABLE && self.take('(') {
                    self.row(key, &mut values)?;
                } else {
                    values.push(self.assigned_value(key)?);
                }
                self.take(',');
            }
            return Ok(values);
        }
        loop {
            values.push(self.assigned_value(key)?);
            // In `ic=1,2` the comma continues the list; in `is=1, n=2` it ends it.
            let comma = self.at;
            if !self.take(',') || self.at_end() || self.assignment_follows() {
                return Ok(values);
            }
            if matches!(self.peek(), Some('(' | ')' | ',')) {
                self.at = comma;
                return Ok(values);
            }
        }
    }

    /// The value of `r = (time<1m ? {a} : b)`, which ngspice reads without quotes.
    fn unquoted_choice(&mut self, key: &Key) -> Option<Value> {
        let is_value = matches!(key.name.text.as_str(), "r" | "c") && key.arguments.is_empty();
        if !is_value || !self.rest().contains('?') {
            return None;
        }
        let start = self.at;
        let expr = self.expression().ok();
        let text = &self.card.text()[start..self.at];
        let found = expr.filter(|_| text.contains('?') && !text.starts_with(['{', '\'', '"']));
        if found.is_none() {
            self.at = start;
        }
        found.map(|expr| Value::Expr(Arc::new(expr)))
    }

    /// The rest of `(1meg 2.5 -0.5)`, a row of a table.
    fn row(&mut self, key: &Key, values: &mut Vec<Value>) -> Scanned<()> {
        while !self.take(')') {
            values.push(self.assigned_value(key)?);
            self.take(',');
        }
        Ok(())
    }

    fn assignment_follows(&self) -> bool {
        let mut ahead = Self::new(self.card, self.at);
        // `v(` starts a key such as `v(out)=1`.
        ahead.word().is_some() && matches!(ahead.peek(), Some('=' | '('))
    }

    /// One value of a list such as `in_gain=[1 2 {k}]`.
    fn bracketed_value(&mut self) -> Scanned<Value> {
        if let Some('\'' | '"' | '{') = self.peek() {
            return self.quoted();
        }
        let start = self.at;
        let length = word_length(self.rest());
        let length = self.rest()[..length].find(']').unwrap_or(length);
        if length == 0 {
            return Err(self.error(code::UNBALANCED, "this list has no closing `]`"));
        }
        let text = self.rest()[..length].to_ascii_lowercase();
        let span = self.card.span(start..start + length);
        self.advance(length);
        Ok(Value::Word(Word { text, span }))
    }

    /// The name of a file as it is written, perhaps in quotes.
    fn file_name(&mut self) -> Option<Value> {
        let start = self.at;
        let rest = self.rest();
        let quote = self.peek().filter(|quote| matches!(quote, '\'' | '"'));
        let (name, length) = if let Some(quote) = quote {
            let (name, _) = rest[1..].split_once(quote)?;
            (name, name.len() + 2)
        } else {
            let name = &rest[..word_length(rest)];
            (name, name.len())
        };
        let value = Value::Text(name.to_owned(), self.card.span(start..start + length));
        (!name.is_empty()).then(|| {
            self.advance(length);
            value
        })
    }

    /// Whether a parameter is the name of a file, or one that keeps its capital letters. A path
    /// is no quotient.
    fn names_file(&self, key: &Key) -> bool {
        let is_digital =
            self.card.dialect() == Dialect::Pspice && self.card.keyword().starts_with('u');
        FILES_OF_MATRICES.contains(&key.name.text.as_str())
            || is_digital && key.name.text == FILE_OF_DIGITAL
            || self.card.keyword().starts_with('b')
                && PARTS_OF_CHIPS.contains(&key.name.text.as_str())
    }

    fn assigned_value(&mut self, key: &Key) -> Scanned<Value> {
        if self.names_file(key)
            && let Some(name) = self.file_name()
        {
            return Ok(name);
        }
        match self.peek() {
            Some('\'' | '"' | '{') => return self.quoted(),
            // The inner one of `r=((l+dl)/w)`.
            Some('(') => {
                if let Some(value) = self.call_or_product(self.at) {
                    return Ok(value);
                }
            }
            None | Some('=' | ',' | ')') => {
                let message = format!("`{}` needs a value after its `=`", key.name.text);
                return Err(self.error(code::BAD_ASSIGNMENT, &message));
            }
            _ => {}
        }
        let start = self.at;
        let length = word_length(self.rest());
        let Some(word) = self.word() else {
            return Err(self.error(code::BAD_ASSIGNMENT, "expected a value"));
        };
        let glued = self.at == start + length;
        // In `level=4(is=1f` the parenthesis starts a group of its own.
        let grouped =
            self.peek() == Some('(') && self.card.dialect().parse_number(&word.text).is_some();
        if glued
            && !grouped
            && self.peek() == Some('(')
            && let Some(value) = self.call_or_product(start)
        {
            return Ok(value);
        }
        if glued && !grouped && matches!(self.peek(), Some('(' | '{' | '\'' | '"')) {
            return Err(self
                .error(code::GLUED_EXPRESSION, "an expression needs braces here")
                .with_help(format!("write `{}={{...}}`", key.name.text)));
        }
        // The name `ngspice-hs` is no difference.
        if key.name.text == DIALECT && self.card.keyword().starts_with(".opt") {
            return Ok(Value::Word(word));
        }
        Ok(self.unquoted_expression(start, length).unwrap_or(Value::Word(word)))
    }

    /// Reads `w=2*wn` as an expression, as ngspice does. Anything else stays a
    /// word: numbers, names, and text that is not an expression.
    fn unquoted_expression(&self, start: usize, length: usize) -> Option<Value> {
        let text = &self.card.text()[start..start + length];
        let operator = text.char_indices().any(|(at, c)| at > 0 && "*/+-<>".contains(c));
        if !operator || self.card.dialect().parse_number(text).is_some() {
            return None;
        }
        let span = self.card.span(start..start + length);
        let expr = Expr::parse_as(self.card.dialect(), text, span).ok()?;
        Some(Value::Expr(Arc::new(expr)))
    }

    /// Reads `r=rs*(l/w)` or `vto=agauss(0.7, 0.1, 3)` from `start` on, as
    /// ngspice does: spaces may only stand inside the parentheses. `None` when
    /// the text is not one expression.
    fn call_or_product(&mut self, start: usize) -> Option<Value> {
        let rest = &self.card.text()[start..];
        let mut depth = 0_usize;
        let ends_here = |(_, c): &(usize, char)| {
            match c {
                '(' => depth += 1,
                ')' if depth > 0 => depth -= 1,
                _ => return depth == 0 && ends_word(*c),
            }
            false
        };
        let length = rest.char_indices().find(ends_here).map_or(rest.len(), |(at, _)| at);
        let text = &self.card.text()[..start + length];
        let origin = Origin::Card(self.card);
        let (expr, stop) = parse_prefix(text, start, &origin, self.purpose).ok()?;
        if stop < text.len() {
            return None;
        }
        self.at = stop;
        self.skip_space();
        Some(Value::Expr(Arc::new(expr)))
    }

    /// Reads `(l+dl)*rs`, where the parenthesis does not start a list of values.
    fn grouped_operand(&mut self) -> Option<Value> {
        if self.peek() != Some('(') {
            return None;
        }
        let after = self.at + matching(self.rest(), b'(', b')')?;
        let is_operand = self.card.text()[after..].starts_with(|c| "*/%+-^?<>&|".contains(c));
        is_operand.then(|| self.call_or_product(self.at)).flatten()
    }

    fn group(&mut self, name: Option<Word>, start: usize) -> Scanned<Arg> {
        let open = self.at;
        if self.depth == MAX_GROUPS {
            return Err(self.error(code::UNBALANCED, "parentheses nest too deeply"));
        }
        self.depth += 1;
        self.take('(');
        let args = self.arg_list(&[])?;
        self.depth -= 1;
        let end = (self.at + 1).min(self.card.text().len());
        if !self.take(')') {
            // The list can only have ended with the statement.
            let message = "this `(` has no matching `)`; the list ends with the statement";
            let span = self.card.span(open..open + 1);
            self.warnings.push(Diagnostic::warning(code::LOOSE_PARENTHESIS, message, span));
        }
        Ok(Arg::Group(Box::new(Group { name, args, span: self.card.span(start..end) })))
    }

    /// A value in braces, single quotes or double quotes.
    fn quoted(&mut self) -> Scanned<Value> {
        let open = self.at;
        let rest = self.rest();
        let length = match rest.as_bytes()[0] {
            b'{' => matching(rest, b'{', b'}'),
            quote => rest.bytes().skip(1).position(|byte| byte == quote).map(|at| at + 2),
        };
        let Some(length) = length else {
            let message = format!("this `{}` is never closed", &rest[..1]);
            let span = self.card.span(open..open + 1);
            return Err(Diagnostic::error(code::UNCLOSED_QUOTE, message, span));
        };
        let end = open + length;
        let value = if rest.starts_with('"') && !self.quotes_expressions() {
            Value::Text(rest[1..length - 1].to_owned(), self.card.span(open..end))
        } else {
            // Limiting the text to the closing quote keeps an incomplete
            // expression from reading on after it.
            let inside = &self.card.text()[..end - 1];
            let origin = Origin::Card(self.card);
            let parse = if rest.starts_with('{') { parse_braced } else { parse_prefix };
            let (expr, stop) = parse(inside, open + 1, &origin, self.purpose)?;
            if stop < inside.len() {
                self.at = stop;
                return Err(self.error(code::EXPRESSION_SYNTAX, "expected an operator here"));
            }
            Value::Expr(Arc::new(expr))
        };
        self.at = end;
        // After a quote ngspice needs no space, as in `'vcc'500n`.
        if self.card.dialect().is_ngspice() && rest.starts_with('\'') {
            self.skip_space();
            return Ok(value);
        }
        if !self.at_end() && !self.rest().starts_with(|c| ends_word(c) || matches!(c, ')' | ']')) {
            return Err(self.error(code::GLUED_EXPRESSION, "a space is missing here"));
        }
        self.skip_space();
        Ok(value)
    }

    /// Whether double quotes enclose expressions, as in HSPICE, where only the
    /// names of files are text.
    fn quotes_expressions(&self) -> bool {
        let is_file = |word: &str| matches!(word, ".include" | ".inc" | ".lib" | ".hdl" | ".load");
        self.card.dialect() == Dialect::Hspice && !is_file(&self.card.keyword())
    }

    fn expect_equals(&mut self, name: &Word) -> Scanned<()> {
        if self.take('=') {
            return Ok(());
        }
        let message = format!("`{}` needs `=` and a value", name.text);
        Err(Diagnostic::error(code::BAD_ASSIGNMENT, message, name.span))
    }

    pub(crate) fn take(&mut self, symbol: char) -> bool {
        let found = self.peek() == Some(symbol);
        if found {
            self.advance(symbol.len_utf8());
        }
        found
    }

    pub(crate) fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn rest(&self) -> &'a str {
        &self.card.text()[self.at..]
    }

    fn advance(&mut self, length: usize) {
        self.at += length;
        self.skip_space();
    }

    fn skip_space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }
}

/// Whether the next argument is the function in `LAPLACE {input} = {function}`.
fn follows_laplace(args: &[Arg]) -> bool {
    matches!(args, [.., Arg::Value(Value::Word(word)), Arg::Value(Value::Expr(_))]
        if word.text == LAPLACE)
}

fn ends_word(c: char) -> bool {
    c.is_whitespace() || matches!(c, ',' | '(' | ')' | '=' | '{' | '}' | '\'' | '"')
}

fn word_length(text: &str) -> usize {
    text.find(ends_word).unwrap_or(text.len())
}

/// The length of `text` up to the bracket that closes its first one.
fn matching(text: &str, opening: u8, closing: u8) -> Option<usize> {
    let mut open = 0_usize;
    for (at, byte) in text.bytes().enumerate() {
        if byte == opening {
            open += 1;
        } else if byte == closing {
            open = open.saturating_sub(1);
            if open == 0 {
                return Some(at + 1);
            }
        }
    }
    None
}

/// Turns `v(out)` before an `=` into a key.
fn group_key(group: Group) -> Scanned<Key> {
    let span = group.span;
    let words = group.args.into_iter().map(|arg| match arg {
        Arg::Value(Value::Word(word)) => Some(word),
        _ => None,
    });
    match (group.name, words.collect()) {
        (Some(name), Some(arguments)) => Ok(Key { name, arguments }),
        _ => {
            let message = "only a name such as `v(out)` can stand before `=`";
            Err(Diagnostic::error(code::BAD_ASSIGNMENT, message, span))
        }
    }
}
