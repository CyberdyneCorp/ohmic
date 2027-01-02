//! Reads the text of a specification: statements with a dot, as in a netlist.

use ohmic_base::{Diagnostic, Dialect, Severity, Span, parse_number};
use ohmic_syntax::settings::{
    BAD_STATEMENT, BAD_VALUE, Corner, Line, MAIN_SOURCE, NetlistFile, Read, Setting, assignments,
    command_of, divided, number, numbers, refuse, share, single, word,
};
use ohmic_syntax::{Arg, Card, Value, Word, split_cards};

use super::limit::Bounds;
use super::sampling::{Sampling, sampling};
use crate::faults::{FaultRules, fault_rules};
use crate::linear_values;
use crate::optimize::{Given, variable};
use crate::rank::{Tolerance, tolerance};

const STATEMENTS: &str = "the statements are .title, .netlist, .meas, .corner, .condition, .limit, \
                          .samples, .variable, .minimize, .maximize, .tolerance and .faults";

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
    pub(super) variables: Vec<Given>,
    pub(super) objective: Option<Wanted>,
    pub(super) tolerances: Vec<Tolerance>,
    pub(super) faults: Option<FaultRules>,
}

/// `.minimize measurement unit=text when name=value ...`, or `.maximize`.
#[derive(Clone, Debug)]
pub(super) struct Wanted {
    pub(super) is_largest: bool,
    /// The measurement and where it counts. The bounds are empty.
    pub(super) subject: Limit,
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
        let asks_otherwise = !document.tolerances.is_empty() || document.faults.is_some();
        if document.limits.is_empty() && document.objective.is_none() && !asks_otherwise {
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
            "minimize" | "maximize" => document.objective.is_some(),
            "faults" => document.faults.is_some(),
            _ => false,
        };
        if is_repeated && name.ends_with("imize") {
            return refuse("only one measurement can be as small or as large as possible", span);
        }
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
            "variable" => {
                let variable = variable(&self.0)?;
                if document.variables.iter().any(|known| known.name == variable.name) {
                    return refuse("there is a `.variable` for it already", variable.span);
                }
                document.variables.push(variable);
            }
            "minimize" | "maximize" => {
                document.objective = Some(self.objective(name == "maximize")?);
            }
            "tolerance" => document.tolerances.push(tolerance(&self.0)?),
            "faults" => document.faults = Some(fault_rules(&self.0)?),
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
                unit = self.unit(name, values)?;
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
        Ok(Limit { name, span, bounds, unit, filters: filters(when, span)? })
    }

    fn objective(&self, is_largest: bool) -> Read<Wanted> {
        let (name, span, rest) = self.0.subject("the name of the measurement")?;
        let (own, when) = divided(rest, "when");
        let mut unit = String::new();
        for (key, values) in assignments(own)? {
            if key.text != "unit" {
                return refuse("only `unit=` and, after `when`, conditions can follow", key.span);
            }
            unit = self.unit(key, values)?;
        }
        let filters = filters(when, span)?;
        let subject = Limit { name, span, bounds: Bounds::default(), unit, filters };
        Ok(Wanted { is_largest, subject })
    }

    fn unit(&self, name: &Word, values: &[Value]) -> Read<String> {
        match values {
            [Value::Text(text, _)] => Ok(text.clone()),
            _ => Ok(self.0.written(single(name, values)?.span)),
        }
    }
}

/// What stands after `when`.
fn filters(when: Option<&[Arg]>, span: Span) -> Read<Vec<Filter>> {
    match when {
        Some([]) => refuse("`when` needs `name=value` after it", span),
        Some(args) => assignments(args)?.into_iter().map(filter).collect(),
        None => Ok(Vec::new()),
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
