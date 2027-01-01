//! Which analyses to run, and with which values: names and texts of the caller.

use ohmic_circuit::{Deck, StepTarget};
use ohmic_session::{DeviceSetting, Session, Variation, device_name, product};

use crate::failure::{Failure, Outcome};

/// Every analysis by the name of its statement.
const NAMES: [&str; 18] = [
    "op", "dc", "tran", "ac", "noise", "tf", "sens", "pz", "sp", "disto", "stb", "pss", "hb",
    "pnoise", "pac", "pxf", "loadpull", "env",
];

/// What a run gets for its analyses.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Analyses {
    /// Those of the netlist with these names. No names means all.
    Named(Vec<String>),
    /// Whole statements in place of those of the netlist.
    Written(Vec<String>),
}

impl Analyses {
    /// Reads text with one statement on each line. The dot at the start may be missing.
    pub(crate) fn new(text: Option<&str>) -> Outcome<Self> {
        let Some(text) = text else { return Ok(Self::Named(Vec::new())) };
        let statements = statements(text)?;
        let names = statements.iter().map(|text| text.trim_start_matches('.').to_lowercase());
        if names.clone().all(|name| NAMES.contains(&name.as_str())) {
            return Ok(Self::Named(names.collect()));
        }
        Ok(Self::Written(statements))
    }
}

/// The statements in `text`, each with its dot. Anything but an analysis is refused, since it would
/// change the circuit.
fn statements(text: &str) -> Outcome<Vec<String>> {
    let mut statements: Vec<String> = Vec::new();
    for line in text.split(['\n', '\r']).map(str::trim).filter(|line| !line.is_empty()) {
        if line.starts_with('+')
            && let Some(last) = statements.last_mut()
        {
            last.push('\n');
            last.push_str(line);
            continue;
        }
        let bare = line.strip_prefix('.').unwrap_or(line);
        let name = bare.split_whitespace().next().unwrap_or(bare).to_lowercase();
        if !NAMES.contains(&name.as_str()) {
            let known = NAMES.join(", ");
            return Err(Failure::argument(format!(
                "`{line}` is not an analysis; they are {known}"
            )));
        }
        statements.push(format!(".{bare}"));
    }
    if statements.is_empty() {
        return Err(Failure::argument("no analysis is given; null stands for all of the netlist"));
    }
    Ok(statements)
}

/// What a name such as `r`, `r2[r]` or `x1.m1[w]` stands for.
#[derive(Clone, PartialEq, Eq)]
enum Target {
    Parameter(String),
    Device { instance: String, parameter: String },
}

impl Target {
    fn new(name: &str) -> Outcome<Self> {
        let name = name.trim().to_lowercase();
        if name.is_empty() {
            return Err(Failure::argument("a name is empty"));
        }
        Ok(match quantity(&name) {
            Some((instance, parameter)) => Self::Device { instance, parameter },
            None => Self::Parameter(name),
        })
    }

    fn at(&self, value: f64) -> Variation {
        match self {
            Self::Parameter(name) => Variation::of_parameters(vec![(name.clone(), value)]),
            Self::Device { instance, parameter } => Variation::of_device(DeviceSetting {
                instance: instance.clone(),
                parameter: parameter.clone(),
                value,
            }),
        }
    }
}

/// Splits `m1[gm]`, or `@m.x1.m1[gm]` as ngspice writes it, into a device and one of its
/// quantities. The text is in lower case.
pub(crate) fn quantity(name: &str) -> Option<(String, String)> {
    let (device, rest) = name.trim().trim_start_matches('@').split_once('[')?;
    let quantity = rest.strip_suffix(']')?;
    Some((device_name(device.trim()).to_owned(), quantity.trim().to_owned()))
}

/// What the names stand for. Nothing may be named twice, in whatever way.
fn targets<'a>(names: impl Iterator<Item = &'a str>) -> Outcome<Vec<Target>> {
    let mut found = Vec::new();
    for name in names {
        let target = Target::new(name)?;
        if found.contains(&target) {
            return Err(Failure::argument(format!("`{name}` is given twice")));
        }
        found.push(target);
    }
    Ok(found)
}

fn check_finite(name: &str, value: f64) -> Outcome<()> {
    if value.is_finite() {
        return Ok(());
    }
    Err(Failure::argument(format!("`{name}`: a value must be finite, but this is {value}")))
}

/// The point at which each name has its value.
pub(crate) fn point(values: &[(String, f64)]) -> Outcome<Variation> {
    values.iter().try_for_each(|(name, value)| check_finite(name, *value))?;
    let targets = targets(values.iter().map(|(name, _)| name.as_str()))?;
    let points = targets.iter().zip(values).map(|(target, (_, value))| target.at(*value));
    Ok(points.fold(Variation::default(), |all, one| all.combined(&one)))
}

/// The values of `.param` statements that a netlist is loaded with.
pub(crate) fn parameters(values: &[(String, f64)]) -> Outcome<Vec<(String, f64)>> {
    let point = point(values)?;
    if let Some(device) = point.devices.first() {
        return Err(Failure::argument(format!(
            "`{}[{}]` is a value of a device, which only a circuit that is loaded can change",
            device.instance, device.parameter
        )));
    }
    Ok(point.parameters)
}

/// Every combination of the values of several names. The first varies fastest.
pub(crate) fn combinations(axes: &[(String, Vec<f64>)]) -> Outcome<Vec<Variation>> {
    let targets = targets(axes.iter().map(|(name, _)| name.as_str()))?;
    let mut points = vec![Variation::default()];
    for (target, (name, values)) in targets.iter().zip(axes) {
        if values.is_empty() {
            return Err(Failure::argument(format!("`{name}` has no values")));
        }
        values.iter().try_for_each(|value| check_finite(name, *value))?;
        let column: Vec<_> = values.iter().map(|value| target.at(*value)).collect();
        points = product(&points, &column)?;
    }
    Ok(points)
}

/// Points that each have a value for every name. `values` has one point after the other.
pub(crate) fn rows(names: &[String], values: &[f64]) -> Outcome<Vec<Variation>> {
    if names.is_empty() {
        return Err(Failure::argument("points need at least one name"));
    }
    if values.is_empty() {
        return Err(Failure::argument("there are no points"));
    }
    let targets = targets(names.iter().map(String::as_str))?;
    let row = |row: &[f64]| {
        names.iter().zip(row).try_for_each(|(name, value)| check_finite(name, *value))?;
        let point = targets.iter().zip(row).map(|(target, value)| target.at(*value));
        Ok(point.fold(Variation::default(), |all, one| all.combined(&one)))
    };
    values.chunks(names.len()).map(row).collect()
}

/// The one point of a netlist without a sweep.
pub(crate) fn only_point(session: &Session, names: &[String]) -> Outcome<Variation> {
    let mut points = session.step_points()?;
    session.retain_needed(&mut points, names)?;
    let count = points.len();
    match points.pop() {
        Some(point) if count == 1 => Ok(point),
        _ => Err(Failure::argument(format!(
            "the netlist asks for {count} points with {}; use ohmic_circuit_sweep",
            sweeps_of(session.deck())
        ))),
    }
}

/// What asks for several points, for a message.
fn sweeps_of(deck: &Deck) -> &'static str {
    if !deck.alterations.is_empty() {
        "`.alter`"
    } else if deck.sweeps.is_empty() {
        "`.step`"
    } else {
        "`sweep`"
    }
}

/// The given points at every point of the netlist. A `.step` of a parameter that they name has no
/// effect.
pub(crate) fn with_steps(session: &Session, given: &[Variation]) -> Outcome<Vec<Variation>> {
    let is_named = |name: &str| {
        given.iter().flat_map(|point| &point.parameters).any(|(given, _)| given == name)
    };
    let deck = session.deck();
    let steps = deck.steps.iter().map(|step| &step.target);
    let mut fixed = Vec::new();
    for target in steps.chain(deck.sweeps.iter().flat_map(|sweep| &sweep.targets)) {
        match target {
            StepTarget::Parameter(name) if is_named(name) => fixed.push(name.clone()),
            StepTarget::Parameter(_) => {}
            StepTarget::Device { instance, parameter } => {
                let is_same = |set: &DeviceSetting| {
                    (&*set.instance, &*set.parameter) == (&**instance, &**parameter)
                };
                if given.iter().flat_map(|point| &point.devices).any(is_same) {
                    let message = format!("`{instance}` is swept by the netlist as well");
                    return Err(Failure::argument(message));
                }
            }
        }
    }
    let steps = session.step_points_except(|name| fixed.iter().any(|given| given == name))?;
    Ok(product(given, &steps)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message<T>(outcome: Outcome<T>) -> String {
        outcome.err().map(|failure| failure.message).unwrap_or_default()
    }

    #[test]
    fn names_choose_and_statements_replace() {
        let named = |names: &[&str]| Analyses::Named(names.iter().map(|&n| n.to_owned()).collect());
        assert_eq!(Analyses::new(None), Ok(named(&[])));
        assert_eq!(Analyses::new(Some("TRAN\n.op\n")), Ok(named(&["tran", "op"])));
        let written = Analyses::Written(vec![".tran 1u\n+ 1m".to_owned(), ".op".to_owned()]);
        assert_eq!(Analyses::new(Some("tran 1u\n+ 1m\nop")), Ok(written));
        assert!(message(Analyses::new(Some(".param r=1"))).contains("is not an analysis"));
        assert!(message(Analyses::new(Some(" \n"))).contains("no analysis is given"));
    }

    #[test]
    fn values_have_names_that_make_sense() {
        let of = |values: &[(&str, f64)]| {
            let values: Vec<_> = values.iter().map(|&(n, v)| (n.to_owned(), v)).collect();
            point(&values)
        };
        let made = of(&[("R", 1.0), ("X1.M1[W]", 2.0)]).unwrap();
        assert_eq!(made.parameters, [("r".to_owned(), 1.0)]);
        assert_eq!((&*made.devices[0].instance, &*made.devices[0].parameter), ("x1.m1", "w"));
        assert_eq!(message(of(&[("r", 1.0), (" R", 2.0)])), "` R` is given twice");
        assert!(message(of(&[("r", f64::NAN)])).contains("must be finite"));
        assert_eq!(message(of(&[(" ", 1.0)])), "a name is empty");
    }

    #[test]
    fn the_first_axis_varies_fastest() {
        let axes = [("a".to_owned(), vec![1.0, 2.0]), ("b".to_owned(), vec![3.0, 4.0])];
        let points = combinations(&axes).unwrap();
        let values: Vec<Vec<f64>> =
            points.iter().map(|p| p.parameters.iter().map(|v| v.1).collect()).collect();
        assert_eq!(values, [[1.0, 3.0], [2.0, 3.0], [1.0, 4.0], [2.0, 4.0]]);
        assert_eq!(message(combinations(&[("a".to_owned(), vec![])])), "`a` has no values");
    }
}
