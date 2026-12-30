//! Reads the text of a specification: statements with a dot, as in a netlist.

use ohmic_base::{Diagnostic, Dialect, Severity, Span, parse_number};
use ohmic_syntax::settings::{
    BAD_STATEMENT, BAD_VALUE, Corner, Line, MAIN_SOURCE, NetlistFile, Read, Setting, assignments,
    command_of, divided, number, numbers, refuse, share, single, word,
};
use ohmic_syntax::{Card, Value, Word, split_cards};

use super::limit::Bounds;
use super::sampling::{Sampling, sampling};
use crate::linear_values;

const STATEMENTS: &str =
    "the statements are .title, .netlist, .meas, .corner, .condition, .limit and .samples";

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
    pub(super) netlist: Option<NetlistFile>,
    /// `.meas` statements, which are for the netlist.
    pub(super) measures: Vec<Card>,
    pub(super) corners: Vec<Corner>,
    pub(super) axes: Vec<Setting<Vec<f64>>>,
    pub(super) limits: Vec<Limit>,
    pub(super) sampling: Option<Sampling>,
}

/// Reads all statements. Every problem is an error, as a limit that is not read cannot fail.
pub(super) fn read(text: &str) -> (Document, Vec<Diagnostic>) {
    let split = split_cards(MAIN_SOURCE, text, false, Dialect::Ngspice);
    let mut problems = split.diagnostics;
    let mut document = Document::default();
    for card in &split.cards {
        if matches!(card.keyword().as_str(), ".meas" | ".measure") {
            document.measures.push(card.clone());
            continue;
        }
        let (command, found) = command_of(card);
        if !found.is_empty() {
            problems.extend(found);
            continue;
        }
        let result = match &command {
            Some(command) => Reader(Line { text, command }).add_to(&mut document),
            None => Err(unknown(card.span(0..card.keyword().len()))),
        };
        problems.extend(result.err());
    }
    let start = Span::new(MAIN_SOURCE, 0, 0);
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

/// One statement of a specification.
struct Reader<'a>(Line<'a>);

impl Reader<'_> {
    fn add_to(&self, document: &mut Document) -> Read<()> {
        let span = self.0.command.name.span;
        let name = self.0.command.name.text.as_str();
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
            "title" => document.title = Some(self.0.command.text.clone()),
            "netlist" => document.netlist = Some(self.0.netlist()?),
            "corner" => {
                let corner = self.0.corner()?;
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
            "samples" => document.sampling = Some(sampling(&self.0)?),
            _ => return Err(unknown(span)),
        }
        Ok(())
    }

    fn axes(&self) -> Read<Vec<Setting<Vec<f64>>>> {
        let mut axes = Vec::new();
        for (name, values) in assignments(&self.0.command.args)? {
            let values = match values {
                [Value::Word(word)] if word.text.contains(':') => range(word)?,
                _ => numbers(values)?.into_iter().map(|(value, _)| value).collect(),
            };
            axes.push(Setting::new(name, values));
        }
        if axes.is_empty() {
            return refuse("expected `parameter=value,value,...`", self.0.command.name.span);
        }
        Ok(axes)
    }

    fn limit(&self) -> Read<Limit> {
        let (name, span, rest) = self.0.subject("the name of the measurement")?;
        let (own, when) = divided(rest, "when");
        let mut bounds = Bounds::default();
        let (mut tolerance, mut unit) = (None, String::new());
        for (name, values) in assignments(own)? {
            if name.text == "unit" {
                unit = match values {
                    [Value::Text(text, _)] => text.clone(),
                    _ => self.0.written(single(name, values)?.span),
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
        return Ok(Filter::Parameter(Setting::new(name, value)));
    }
    let corner = |value: &Value| match value {
        Value::Text(text, span) => Ok((text.clone(), *span)),
        other => word(other).map(|word| (word.text.clone(), word.span)),
    };
    values.iter().map(corner).collect::<Read<_>>().map(Filter::Corner)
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
