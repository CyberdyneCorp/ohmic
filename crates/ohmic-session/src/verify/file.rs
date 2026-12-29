//! Reads the text of a specification: statements with a dot, as in a netlist.

use ohmic_base::{Diagnostic, Dialect, Severity, SourceId, Span, parse_number};
use ohmic_syntax::{Arg, Card, Command, Node, Statement, Value, Word, parse_blocks, split_cards};

use super::limit::Bounds;
use super::sampling::{Sampling, sampling};
use crate::linear_values;

/// A statement that is not known or not complete.
pub(super) const BAD_STATEMENT: &str = "E1201";
/// A value that is not a number, or out of its range.
pub(super) const BAD_VALUE: &str = "E1202";
/// A name that the netlist or the specification does not have.
pub(super) const UNKNOWN_NAME: &str = "E1203";

/// The specification itself is the first text that messages are about.
pub(super) const SPECIFICATION: SourceId = SourceId(0);

const STATEMENTS: &str =
    "the statements are .title, .netlist, .meas, .corner, .condition, .limit and .samples";

pub(super) type Read<T> = Result<T, Diagnostic>;

/// Some values of one parameter.
#[derive(Clone, Debug)]
pub(super) struct Setting<T> {
    /// In lower case.
    pub(super) name: String,
    pub(super) value: T,
    pub(super) span: Span,
}

/// `.corner name parameter=value ... lib section=section ...`
#[derive(Clone, Debug)]
pub(super) struct Corner {
    /// As written.
    pub(super) name: String,
    pub(super) span: Span,
    pub(super) parameters: Vec<Setting<f64>>,
    pub(super) sections: Vec<Setting<String>>,
}

/// What `when` demands of a condition.
#[derive(Clone, Debug)]
pub(super) enum Filter {
    /// One of these corners, in lower case.
    Corner(Vec<(String, Span)>),
    /// One of these values of a parameter.
    Parameter(Setting<Vec<(f64, Span)>>),
}

/// `.limit measurement min=value ... when name=value ...`
#[derive(Clone, Debug)]
pub(super) struct Limit {
    /// As written.
    pub(super) name: String,
    pub(super) span: Span,
    pub(super) bounds: Bounds,
    pub(super) unit: String,
    pub(super) filters: Vec<Filter>,
}

/// Everything that a specification says.
#[derive(Clone, Debug, Default)]
pub(super) struct Document {
    pub(super) title: Option<String>,
    pub(super) netlist: Option<String>,
    pub(super) dialect: Option<Dialect>,
    /// `.meas` statements, which are for the netlist.
    pub(super) measures: Vec<Card>,
    pub(super) corners: Vec<Corner>,
    pub(super) axes: Vec<Setting<Vec<f64>>>,
    pub(super) limits: Vec<Limit>,
    pub(super) sampling: Option<Sampling>,
}

/// Reads all statements. Every problem is an error, as a limit that is not read cannot fail.
pub(super) fn read(text: &str) -> (Document, Vec<Diagnostic>) {
    let split = split_cards(SPECIFICATION, text, false, Dialect::Ngspice);
    let mut problems = split.diagnostics;
    let mut document = Document::default();
    for card in &split.cards {
        if matches!(card.keyword().as_str(), ".meas" | ".measure") {
            document.measures.push(card.clone());
            continue;
        }
        let tree = parse_blocks([card]);
        if !tree.diagnostics.is_empty() {
            problems.extend(tree.diagnostics);
            continue;
        }
        let result = match &tree.nodes[..] {
            [Node::Statement(Statement::Command(command))] => {
                Reader { text, command }.add_to(&mut document)
            }
            _ => Err(unknown(card.span(0..card.keyword().len()))),
        };
        problems.extend(result.err());
    }
    let start = Span::new(SPECIFICATION, 0, 0);
    if problems.is_empty() {
        let missing = |what| Diagnostic::error(BAD_STATEMENT, what, start);
        if document.netlist.is_none() {
            problems.push(missing("there is no `.netlist file`"));
        }
        if document.limits.is_empty() {
            problems.push(missing("there is no `.limit`, so there is nothing to verify"));
        }
    }
    for problem in &mut problems {
        problem.severity = Severity::Error;
    }
    (document, problems)
}

fn unknown(span: Span) -> Diagnostic {
    Diagnostic::error(BAD_STATEMENT, "this is no statement of a specification", span)
        .with_help(STATEMENTS)
}

fn refuse<T>(message: impl Into<String>, span: Span) -> Read<T> {
    Err(Diagnostic::error(BAD_STATEMENT, message, span))
}

/// One statement with a dot.
pub(super) struct Reader<'a> {
    /// The whole specification.
    text: &'a str,
    pub(super) command: &'a Command,
}

impl Reader<'_> {
    fn add_to(&self, document: &mut Document) -> Read<()> {
        let span = self.command.name.span;
        let name = self.command.name.text.as_str();
        let is_repeated = match name {
            "title" => document.title.is_some(),
            "netlist" => document.netlist.is_some(),
            "samples" => document.sampling.is_some(),
            _ => false,
        };
        if is_repeated {
            return refuse(format!("there is a `.{name}` already"), span);
        }
        match name {
            "title" => document.title = Some(self.command.text.clone()),
            "netlist" => self.netlist(document)?,
            "corner" => {
                let corner = self.corner()?;
                let same = |known: &Corner| known.name.eq_ignore_ascii_case(&corner.name);
                if document.corners.iter().any(same) {
                    return refuse("there is a corner of this name already", corner.span);
                }
                document.corners.push(corner);
            }
            "condition" => {
                for axis in self.axes()? {
                    if document.axes.iter().any(|known| known.name == axis.name) {
                        return refuse("this parameter has its values already", axis.span);
                    }
                    document.axes.push(axis);
                }
            }
            "limit" => document.limits.push(self.limit()?),
            "samples" => document.sampling = Some(sampling(self)?),
            _ => return Err(unknown(span)),
        }
        Ok(())
    }

    /// The text at a place as written. Words are in lower case otherwise.
    fn written(&self, span: Span) -> String {
        self.text.get(span.start as usize..span.end as usize).unwrap_or_default().to_owned()
    }

    /// The first argument, which must be a name or a text in quotes, and those after it.
    pub(super) fn subject(&self, what: &str) -> Read<(String, Span, &[Arg])> {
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

    fn netlist(&self, document: &mut Document) -> Read<()> {
        let (path, _, rest) = self.subject("the name of the netlist")?;
        for (name, values) in assignments(rest)? {
            let word = single(name, values)?;
            if name.text != "dialect" {
                return refuse("only `dialect=name` can follow the file", name.span);
            }
            let dialect = word.text.parse();
            document.dialect = Some(
                dialect
                    .map_err(|message: String| Diagnostic::error(BAD_VALUE, message, word.span))?,
            );
        }
        document.netlist = Some(path);
        Ok(())
    }

    fn corner(&self) -> Read<Corner> {
        let (name, span, rest) = self.subject("the name of the corner")?;
        let (parameters, sections) = divided(rest, "lib")?;
        if parameters.is_empty() && sections.is_none() && !rest.is_empty() {
            return refuse("a corner has parameters `name=value`", rest[0].span());
        }
        let mut corner = Corner { name, span, parameters: Vec::new(), sections: Vec::new() };
        for (name, values) in assignments(parameters)? {
            let value = number(single(name, values)?)?;
            corner.parameters.push(setting(name, value));
        }
        if let Some(sections) = sections {
            if sections.is_empty() {
                return refuse("`lib` needs `section=section` after it", span);
            }
            for (name, values) in assignments(sections)? {
                corner.sections.push(setting(name, single(name, values)?.text.clone()));
            }
        }
        Ok(corner)
    }

    fn axes(&self) -> Read<Vec<Setting<Vec<f64>>>> {
        let mut axes = Vec::new();
        for (name, values) in assignments(&self.command.args)? {
            let values = match values {
                [Value::Word(word)] if word.text.contains(':') => range(word)?,
                _ => numbers(values)?.into_iter().map(|(value, _)| value).collect(),
            };
            axes.push(setting(name, values));
        }
        if axes.is_empty() {
            return refuse("expected `parameter=value,value,...`", self.command.name.span);
        }
        Ok(axes)
    }

    fn limit(&self) -> Read<Limit> {
        let (name, span, rest) = self.subject("the name of the measurement")?;
        let (own, when) = divided(rest, "when")?;
        let mut bounds = Bounds::default();
        let (mut tolerance, mut unit) = (None, String::new());
        for (name, values) in assignments(own)? {
            if name.text == "unit" {
                unit = match values {
                    [Value::Text(text, _)] => text.clone(),
                    _ => self.written(single(name, values)?.span),
                };
                continue;
            }
            let word = single(name, values)?;
            let place = match name.text.as_str() {
                "min" => &mut bounds.least,
                "max" => &mut bounds.most,
                "target" => &mut bounds.target,
                "tol" => {
                    tolerance = Some(word);
                    continue;
                }
                _ => {
                    let known = "a limit has min, max, target, tol, unit and, after `when`, \
                                 conditions";
                    return refuse(known, name.span);
                }
            };
            *place = Some(number(word)?);
        }
        complete(&mut bounds, tolerance, span)?;
        let filters = match when {
            Some([]) => return refuse("`when` needs `name=value` after it", span),
            Some(args) => assignments(args)?.into_iter().map(filter).collect::<Read<_>>()?,
            None => Vec::new(),
        };
        Ok(Limit { name, span, bounds, unit, filters })
    }
}

/// Works out the limits around a target, and checks that some value fits.
fn complete(bounds: &mut Bounds, tolerance: Option<&Word>, span: Span) -> Read<()> {
    match (bounds.target, tolerance) {
        (Some(_), _) if bounds.least.is_some() || bounds.most.is_some() => {
            return refuse("give either `target` with `tol`, or `min` and `max`", span);
        }
        (Some(target), Some(word)) => {
            let width = match share(word) {
                Some(share) => share * target.abs(),
                None => number(word)?,
            };
            if width <= 0.0 {
                let message = "the tolerance must be above zero; that of a target of zero cannot \
                               be in percent";
                return Err(Diagnostic::error(BAD_VALUE, message, word.span));
            }
            (bounds.least, bounds.most) = (Some(target - width), Some(target + width));
        }
        (None, None) => {}
        _ => return refuse("`target` and `tol` need each other", span),
    }
    match (bounds.least, bounds.most) {
        (None, None) => refuse("a limit needs `min`, `max`, or `target` with `tol`", span),
        (Some(least), Some(most)) if least > most => {
            Err(Diagnostic::error(BAD_VALUE, "`min` is above `max`, so no value can pass", span))
        }
        _ => Ok(()),
    }
}

fn filter((name, values): (&Word, &[Value])) -> Read<Filter> {
    if name.text != "corner" {
        let value = numbers(values)?;
        return Ok(Filter::Parameter(setting(name, value)));
    }
    let corner = |value: &Value| match value {
        Value::Text(text, span) => Ok((text.clone(), *span)),
        other => word(other).map(|word| (word.text.clone(), word.span)),
    };
    values.iter().map(corner).collect::<Read<_>>().map(Filter::Corner)
}

fn setting<T>(name: &Word, value: T) -> Setting<T> {
    Setting { name: name.text.clone(), value, span: name.span }
}

/// The arguments before a keyword, and those after it if it is there.
fn divided<'a>(args: &'a [Arg], keyword: &str) -> Read<(&'a [Arg], Option<&'a [Arg]>)> {
    let is_keyword =
        |arg: &Arg| matches!(arg, Arg::Value(Value::Word(word)) if word.text == keyword);
    Ok(match args.iter().position(is_keyword) {
        Some(at) => (&args[..at], Some(&args[at + 1..])),
        None => (args, None),
    })
}

/// `name=value` or `name=value,value` for every argument, each name once.
pub(super) fn assignments<'a>(args: &'a [Arg]) -> Read<Vec<(&'a Word, &'a [Value])>> {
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

fn word(value: &Value) -> Read<&Word> {
    match value {
        Value::Word(word) => Ok(word),
        other => {
            let message = "expected a plain number, or a name; one with other signs needs quotes";
            refuse(message, other.span())
        }
    }
}

/// The only value of `name`.
pub(super) fn single<'a>(name: &Word, values: &'a [Value]) -> Read<&'a Word> {
    match values {
        [value] => word(value),
        _ => refuse(format!("`{}` takes one value", name.text), name.span),
    }
}

pub(super) fn number(word: &Word) -> Read<f64> {
    // In a netlist this would be a unit, and `50%` would be 50.
    if word.text.contains('%') {
        let message = "a percentage is only for `tol`, `yield`, `confidence` and `width`";
        return Err(Diagnostic::error(BAD_VALUE, message, word.span));
    }
    let message = || format!("`{}` is not a number", word.text);
    parse_number(&word.text).ok_or_else(|| Diagnostic::error(BAD_VALUE, message(), word.span))
}

/// `5%` as 0.05.
pub(super) fn share(word: &Word) -> Option<f64> {
    Some(parse_number(word.text.strip_suffix('%')?)? / 100.0)
}

fn numbers(values: &[Value]) -> Read<Vec<(f64, Span)>> {
    values.iter().map(|value| word(value).and_then(|word| Ok((number(word)?, word.span)))).collect()
}

/// `start:stop:step`, as on the command line.
fn range(word: &Word) -> Read<Vec<f64>> {
    let refuse = |message: String| Diagnostic::error(BAD_VALUE, message, word.span);
    let parts: Option<Vec<f64>> = word.text.split(':').map(parse_number).collect();
    let Some([start, stop, step]) = parts.as_deref() else {
        return Err(refuse("a range is written start:stop:step".to_owned()));
    };
    linear_values(*start, *stop, *step).map_err(|error| refuse(error.to_string()))
}
