//! Works out the conditions of a specification, and checks its names against the netlist.

use ohmic_base::{Diagnostic, SimResult, Span};
use ohmic_syntax::settings::{MAIN_SOURCE, Setting, UNKNOWN_NAME};

use super::file::{Document, Filter, Limit, Wanted};
use super::limit::Bounds;
use crate::measures::makes;
use crate::optimize::{Objective, Variable};
use crate::points::changed;
use crate::{Session, Variation, grid, product};

/// One combination of a corner and values of parameters.
#[derive(Clone, Debug)]
pub struct Condition {
    /// The name of the corner, if there are corners.
    pub corner: Option<String>,
    /// What differs from the netlist.
    pub variation: Variation,
}

/// A limit, and where it applies.
#[derive(Clone, Debug)]
pub struct Requirement {
    /// The name of the measurement as the specification has it.
    pub measurement: String,
    /// The limits.
    pub bounds: Bounds,
    /// The unit for people, or nothing.
    pub unit: String,
    /// The line of the specification.
    pub line: usize,
    /// The conditions under which it applies, by their place in the list.
    pub conditions: Vec<usize>,
}

/// The values that the netlist gives to elements among the variables, with a `.step` that has no
/// other value.
pub(super) fn given(document: &Document, session: &Session) -> Variation {
    let is_variable = |name: &str| document.variables.iter().any(|v| v.name == name);
    let steps = session.deck().steps.iter().filter(|step| step.values.len() == 1);
    let steps = steps.filter(|step| is_variable(&step.target.to_string()));
    steps.fold(Variation::default(), |point, step| changed(point, &step.target, step.values[0]))
}

/// Every combination of the values, the points that the netlist asks for except for those that
/// are `given`, and the corners, which vary slowest.
pub(super) fn conditions(
    document: &Document,
    session: &Session,
    given: &Variation,
) -> SimResult<Vec<Condition>> {
    let is_given = |name: &str| {
        let corners = document.corners.iter().flat_map(|corner| &corner.parameters);
        let mut names =
            corners.map(|value| &value.name).chain(document.axes.iter().map(|a| &a.name));
        names.any(|given| given == name) || document.variables.iter().any(|v| v.name == name)
    };
    let axes: Vec<_> = document.axes.iter().map(|a| (a.name.clone(), a.value.clone())).collect();
    let mut steps = session.step_points_except(is_given)?;
    for point in &mut steps {
        point.devices.retain(|setting| !given.devices.contains(setting));
    }
    let mut points = product(&grid(&axes)?, &steps)?;
    if !document.corners.is_empty() {
        points = product(
            &points,
            &document.corners.iter().map(Variation::of_corner).collect::<Vec<_>>(),
        )?;
    }
    let corner = |at: usize| {
        let points_per_corner = points.len() / document.corners.len().max(1);
        document.corners.get(at / points_per_corner.max(1)).map(|corner| corner.name.clone())
    };
    let named = (0..points.len()).map(corner).collect::<Vec<_>>();
    let pairs = named.into_iter().zip(points);
    Ok(pairs.map(|(corner, variation)| Condition { corner, variation }).collect())
}

/// Finds names of parameters and sections that the netlist does not have, and parameters that
/// both a corner and `.condition` give, or one of them and the user in `parameters`.
pub(super) fn check_names(
    document: &Document,
    session: &Session,
    parameters: &[(String, f64)],
) -> Vec<Diagnostic> {
    let mut problems = Vec::new();
    let mut report = |message: String, span| {
        problems.push(Diagnostic::error(UNKNOWN_NAME, message, span));
    };
    let axes = document.axes.iter().map(|axis| (&axis.name, axis.span));
    let corners = document.corners.iter().flat_map(|corner| &corner.parameters);
    for (name, span) in axes.chain(corners.clone().map(|value| (&value.name, value.span))) {
        if !session.has_parameter(name) {
            report(format!("the netlist has no parameter `{name}`"), span);
        } else if parameters.iter().any(|(given, _)| given == name) {
            report(format!("`{name}` has another value from outside of the specification"), span);
        }
    }
    for value in corners {
        if document.axes.iter().any(|axis| axis.name == value.name) {
            let message = format!("`{}` has values in `.condition` too", value.name);
            report(message, value.span);
        }
    }
    for section in document.corners.iter().flat_map(|corner| &corner.sections) {
        if !session.has_section(&section.name) {
            let name = &section.name;
            let message = format!("no `.lib` statement of the netlist reads a section `{name}`");
            report(message, section.span);
        }
    }
    problems
}

/// Finds names of parts in `.tolerance` and `.faults` that the netlist does not have.
pub(super) fn check_parts(document: &Document, session: &Session) -> Vec<Diagnostic> {
    if document.tolerances.is_empty() && document.faults.is_none() {
        return Vec::new();
    }
    let found = match session.inventory() {
        Ok(found) => found,
        Err(error) => {
            let start = Span::new(MAIN_SOURCE, 0, 0);
            return vec![Diagnostic::error(UNKNOWN_NAME, error.to_string(), start)];
        }
    };
    let tolerances = document.tolerances.iter().flat_map(|tolerance| {
        tolerance.names.iter().filter_map(|name| tolerance.problem(name, &found, session))
    });
    let faults = document.faults.iter().flat_map(|rules| rules.problems(&found.parts));
    tolerances.chain(faults).collect()
}

/// Finds what each variable changes in the netlist.
pub(super) fn variables(
    document: &Document,
    session: &Session,
    warnings: &mut Vec<Diagnostic>,
) -> (Vec<Variable>, Vec<Diagnostic>) {
    let corners = document.corners.iter().flat_map(|corner| &corner.parameters);
    let given: Vec<&String> =
        document.axes.iter().map(|axis| &axis.name).chain(corners.map(|v| &v.name)).collect();
    let (mut variables, mut problems) = (Vec::new(), Vec::new());
    for variable in &document.variables {
        let found = if given.contains(&&variable.name) {
            Err(format!("`{}` has values in the conditions too", variable.name))
        } else {
            variable.resolve(session, warnings)
        };
        match found {
            Ok(found) => variables.push(found),
            Err(message) => {
                problems.push(Diagnostic::error(UNKNOWN_NAME, message, variable.span));
            }
        }
    }
    (variables, problems)
}

/// Finds out where the measurement that should be small or large counts.
pub(super) fn objective(
    document: &Document,
    session: &Session,
    conditions: &[Condition],
    problems: &mut Vec<Diagnostic>,
) -> Option<Objective> {
    let Wanted { is_largest, subject } = document.objective.as_ref()?;
    match (Plan { session, conditions }).places(subject) {
        Ok(conditions) => Some(Objective {
            measurement: subject.name.clone(),
            is_largest: *is_largest,
            unit: subject.unit.clone(),
            conditions,
        }),
        Err(problem) => {
            problems.push(*problem);
            None
        }
    }
}

/// Finds out where each limit applies. One that applies nowhere is an error.
pub(super) fn requirements(
    document: &Document,
    text: &str,
    session: &Session,
    conditions: &[Condition],
) -> (Vec<Requirement>, Vec<Diagnostic>) {
    let (mut requirements, mut problems) = (Vec::new(), Vec::new());
    let plan = Plan { session, conditions };
    for limit in &document.limits {
        match plan.places(limit) {
            Ok(places) => requirements.push(Requirement {
                measurement: limit.name.clone(),
                bounds: limit.bounds,
                unit: limit.unit.clone(),
                line: limit.span.line_column(text).0,
                conditions: places,
            }),
            Err(problem) => problems.push(*problem),
        }
    }
    (requirements, problems)
}

struct Plan<'a> {
    session: &'a Session,
    conditions: &'a [Condition],
}

impl Plan<'_> {
    fn places(&self, limit: &Limit) -> Result<Vec<usize>, Box<Diagnostic>> {
        let measured = self.measured(limit)?;
        let mut places: Vec<usize> = (0..self.conditions.len()).collect();
        for filter in &limit.filters {
            let fits = self.fitting(filter)?;
            places.retain(|&at| fits[at]);
        }
        if places.is_empty() {
            let message =
                "no condition fits all that stands after `when`, so this limit never applies";
            return Err(error(message, limit.span));
        }
        places.retain(|&at| measured[at]);
        if places.is_empty() {
            let message = format!(
                "`{}` is not measured where this limit applies, because its analysis does not run",
                limit.name
            );
            return Err(error(message, limit.span));
        }
        Ok(places)
    }

    /// Whether an analysis runs under each condition that gives the measurement.
    fn measured(&self, limit: &Limit) -> Result<Vec<bool>, Box<Diagnostic>> {
        // The tables with the measurement, in the netlist and after each block of `.alter`.
        let mut names = Vec::new();
        let tables: Vec<Vec<&'static str>> = self
            .session
            .decks()
            .map(|deck| {
                let subjects = deck.measures.iter();
                let subjects =
                    subjects.filter_map(|(text, _)| ohmic_measure::subject(text, deck.dialect));
                let subjects: Vec<_> = subjects.collect();
                names.extend(subjects.iter().map(|(_, name)| name.clone()));
                let own =
                    subjects.iter().filter(|(_, name)| name.eq_ignore_ascii_case(&limit.name));
                own.map(|(table, _)| *table).collect()
            })
            .collect();
        if tables.iter().all(Vec::is_empty) {
            names.dedup();
            let message = format!("the netlist has no measurement `{}`", limit.name);
            let help = if names.is_empty() {
                "add one with `.meas`, here or in the netlist".to_owned()
            } else {
                format!("it measures {}", names.join(", "))
            };
            return Err(Box::new(
                Diagnostic::error(UNKNOWN_NAME, message, limit.span).with_help(help),
            ));
        }
        let chosen = self.session.chosen(&[]).unwrap_or_default();
        let is_measured = |condition: &Condition| {
            let version = condition.variation.version();
            let analyses = chosen.get(version).into_iter().flatten();
            analyses.filter(|(place, _)| condition.variation.runs(*place)).any(|(_, spec)| {
                tables
                    .get(version)
                    .is_some_and(|tables| tables.iter().any(|table| makes(spec, table)))
            })
        };
        Ok(self.conditions.iter().map(is_measured).collect())
    }

    /// Which conditions a filter lets through. Every value in it must occur.
    fn fitting(&self, filter: &Filter) -> Result<Vec<bool>, Box<Diagnostic>> {
        let mut fits = vec![false; self.conditions.len()];
        let mut mark = |missing: String, span, is_same: &dyn Fn(&Condition) -> bool| {
            let mut found = false;
            for (fits, condition) in fits.iter_mut().zip(self.conditions) {
                if is_same(condition) {
                    *fits = true;
                    found = true;
                }
            }
            if found { Ok(()) } else { Err(error(missing, span)) }
        };
        match filter {
            Filter::Corner(corners) => {
                for (name, span) in corners {
                    let is_same = |condition: &Condition| {
                        condition.corner.as_ref().is_some_and(|own| own.eq_ignore_ascii_case(name))
                    };
                    mark(format!("there is no corner `{name}`"), *span, &is_same)?;
                }
            }
            Filter::Parameter(Setting { name, value: values, span }) => {
                if !self.conditions.iter().any(|condition| own_value(condition, name).is_some()) {
                    let message = format!("no condition gives a value to `{name}`");
                    return Err(error(message, *span));
                }
                let own = self.conditions.iter().filter_map(|condition| own_value(condition, name));
                let largest = own.map(f64::abs).fold(0.0, f64::max);
                for (value, span) in values {
                    // A range that passes zero misses it by rounding.
                    let rounding = 1e-9 * value.abs() + 1e-15 * largest;
                    let usual = self.session.deck().parameters.get(name).copied();
                    let is_same = |condition: &Condition| {
                        let own = own_value(condition, name).or(usual);
                        own.is_some_and(|own| (own - value).abs() <= rounding)
                    };
                    mark(format!("no condition has this value of `{name}`"), *span, &is_same)?;
                }
            }
        }
        Ok(fits)
    }
}

fn own_value(condition: &Condition, name: &str) -> Option<f64> {
    condition.variation.values().find(|(own, _)| own == name).map(|(_, value)| value)
}

fn error(message: impl Into<String>, span: Span) -> Box<Diagnostic> {
    Box::new(Diagnostic::error(UNKNOWN_NAME, message, span))
}
