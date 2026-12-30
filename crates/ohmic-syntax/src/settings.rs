//! Files of statements with a dot that are no netlists: specifications, and descriptions of logic
//! cells. This is what they have in common.

use ohmic_base::{Diagnostic, Dialect, SourceId, Span, parse_number};

use crate::{Arg, Card, Command, Node, Statement, Value, Word, parse_blocks};

/// A statement that is not known or not complete.
pub const BAD_STATEMENT: &str = "E1201";
/// A value that is not a number, or out of its range.
pub const BAD_VALUE: &str = "E1202";
/// A name that the netlist or the file does not have.
pub const UNKNOWN_NAME: &str = "E1203";

/// The file itself is the first text that messages are about.
pub const MAIN_SOURCE: SourceId = SourceId(0);

/// What was read, or why not.
pub type Read<T> = Result<T, Diagnostic>;

/// A name with its value.
#[derive(Clone, Debug)]
pub struct Setting<T> {
    /// In lower case.
    pub name: String,
    /// The value.
    pub value: T,
    /// The place of the name.
    pub span: Span,
}

impl<T> Setting<T> {
    /// The setting `name=value`.
    #[must_use]
    pub fn new(name: &Word, value: T) -> Self {
        Self { name: name.text.clone(), value, span: name.span }
    }
}

/// `.netlist file dialect=name`
#[derive(Clone, Debug)]
pub struct NetlistFile {
    /// The path as written.
    pub path: String,
    /// The place of the path.
    pub span: Span,
    /// The program that the netlist was written for.
    pub dialect: Option<Dialect>,
}

/// `.corner name parameter=value ... lib section=section ...`
#[derive(Clone, Debug)]
pub struct Corner {
    /// As written.
    pub name: String,
    /// The place of the name.
    pub span: Span,
    /// Values of parameters.
    pub parameters: Vec<Setting<f64>>,
    /// Sections of libraries: the one in the netlist, and the one to take.
    pub sections: Vec<Setting<String>>,
}

/// The only statement of a card, if it is one with a dot. An element or a block is neither a
/// command nor a problem.
#[must_use]
pub fn command_of(card: &Card) -> (Option<Command>, Vec<Diagnostic>) {
    let mut tree = parse_blocks([card]);
    let command = match tree.nodes.pop() {
        Some(Node::Statement(Statement::Command(command))) if tree.nodes.is_empty() => {
            Some((*command).clone())
        }
        _ => None,
    };
    (command.filter(|_| tree.diagnostics.is_empty()), tree.diagnostics)
}

/// An error in a statement.
pub fn refuse<T>(message: impl Into<String>, span: Span) -> Read<T> {
    Err(Diagnostic::error(BAD_STATEMENT, message, span))
}

/// An error in a value.
pub fn refuse_value<T>(message: impl Into<String>, span: Span) -> Read<T> {
    Err(Diagnostic::error(BAD_VALUE, message, span))
}

/// One statement with a dot.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    /// The whole file.
    pub text: &'a str,
    /// The statement.
    pub command: &'a Command,
}

impl<'a> Line<'a> {
    /// The text at a place as written. Words are in lower case otherwise.
    #[must_use]
    pub fn written(&self, span: Span) -> String {
        self.text.get(span.start as usize..span.end as usize).unwrap_or_default().to_owned()
    }

    /// The first argument, which must be a name or a text in quotes, and those after it.
    pub fn subject(&self, what: &str) -> Read<(String, Span, &'a [Arg])> {
        match self.command.args.split_first() {
            Some((Arg::Value(Value::Word(word)), rest)) => {
                Ok((self.written(word.span), word.span, rest))
            }
            Some((Arg::Value(Value::Text(text, span)), rest)) if !text.is_empty() => {
                Ok((text.clone(), *span, rest))
            }
            Some((other, _)) => refuse(format!("{what} is missing here"), other.span()),
            None => refuse(format!("{what} is missing"), self.command.name.span),
        }
    }

    /// Reads `.netlist`.
    pub fn netlist(&self) -> Read<NetlistFile> {
        let (path, span, rest) = self.subject("the name of the netlist")?;
        let mut file = NetlistFile { path, span, dialect: None };
        for (name, values) in assignments(rest)? {
            let word = single(name, values)?;
            if name.text != "dialect" {
                return refuse("only `dialect=name` can follow the file", name.span);
            }
            let dialect = word.text.parse();
            file.dialect = Some(
                dialect
                    .map_err(|message: String| Diagnostic::error(BAD_VALUE, message, word.span))?,
            );
        }
        Ok(file)
    }

    /// Reads `.corner`.
    pub fn corner(&self) -> Read<Corner> {
        let (name, span, rest) = self.subject("the name of the corner")?;
        let (parameters, sections) = divided(rest, "lib");
        if parameters.is_empty() && sections.is_none() && !rest.is_empty() {
            return refuse("a corner has parameters `name=value`", rest[0].span());
        }
        let mut corner = Corner { name, span, parameters: Vec::new(), sections: Vec::new() };
        for (name, values) in assignments(parameters)? {
            corner.parameters.push(Setting::new(name, number(single(name, values)?)?));
        }
        if let Some(sections) = sections {
            if sections.is_empty() {
                return refuse("`lib` needs `section=section` after it", span);
            }
            for (name, values) in assignments(sections)? {
                corner.sections.push(Setting::new(name, single(name, values)?.text.clone()));
            }
        }
        Ok(corner)
    }
}

/// The arguments before a keyword, and those after it if it is there.
#[must_use]
pub fn divided<'a>(args: &'a [Arg], keyword: &str) -> (&'a [Arg], Option<&'a [Arg]>) {
    let is_keyword =
        |arg: &Arg| matches!(arg, Arg::Value(Value::Word(word)) if word.text == keyword);
    match args.iter().position(is_keyword) {
        Some(at) => (&args[..at], Some(&args[at + 1..])),
        None => (args, None),
    }
}

/// `name=value` or `name=value,value` for every argument, each name once.
pub fn assignments(args: &[Arg]) -> Read<Vec<(&Word, &[Value])>> {
    let mut found: Vec<(&Word, &[Value])> = Vec::new();
    for arg in args {
        let (name, values) = match arg {
            Arg::Assign(key, values) if key.arguments.is_empty() => (&key.name, &values[..]),
            other => return refuse("expected `name=value` here", other.span()),
        };
        if found.iter().any(|(known, _)| known.text == name.text) {
            return refuse(format!("`{}` appears twice", name.text), name.span);
        }
        found.push((name, values));
    }
    Ok(found)
}

/// A value that must be a word.
pub fn word(value: &Value) -> Read<&Word> {
    match value {
        Value::Word(word) => Ok(word),
        other => {
            let message = "expected a plain number, or a name; one with other signs needs quotes";
            refuse(message, other.span())
        }
    }
}

/// The only value of `name`.
pub fn single<'a>(name: &Word, values: &'a [Value]) -> Read<&'a Word> {
    match values {
        [value] => word(value),
        _ => refuse(format!("`{}` takes one value", name.text), name.span),
    }
}

/// A number without a percent sign.
pub fn number(word: &Word) -> Read<f64> {
    // In a netlist this would be a unit, and `50%` would be 50.
    if word.text.contains('%') {
        return refuse_value("a percentage is only for shares, such as `tol`", word.span);
    }
    parse_number(&word.text)
        .map_or_else(|| refuse_value(format!("`{}` is not a number", word.text), word.span), Ok)
}

/// `5%` as 0.05.
#[must_use]
pub fn share(word: &Word) -> Option<f64> {
    Some(parse_number(word.text.strip_suffix('%')?)? / 100.0)
}

/// A list of numbers with their places.
pub fn numbers(values: &[Value]) -> Read<Vec<(f64, Span)>> {
    values.iter().map(|value| word(value).and_then(|word| Ok((number(word)?, word.span)))).collect()
}
