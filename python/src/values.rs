//! Numbers and names that come from Python.

use std::path::PathBuf;

use ohmic_base::parse_number;
use ohmic_session::{DeviceSetting, Variation, device_name};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyMapping, PyString};

/// A finite number, or text with a SPICE suffix such as `4.7k`.
pub(crate) struct Number(pub(crate) f64);

impl<'py> FromPyObject<'_, 'py> for Number {
    type Error = PyErr;

    fn extract(value: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        let number = if let Ok(text) = value.cast::<PyString>() {
            let text = text.to_cow()?;
            let number = parse_number(text.trim());
            number.ok_or_else(|| PyValueError::new_err(format!("`{text}` is not a number")))?
        } else {
            value.extract::<f64>()?
        };
        if number.is_finite() {
            Ok(Self(number))
        } else {
            Err(PyValueError::new_err(format!("a value must be finite, but this is {number}")))
        }
    }
}

/// The value of a variable such as `PDK_ROOT`, for the names of files in a netlist.
pub(crate) fn of_environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// Netlist text that Python calls by the name of a file in its messages.
pub(crate) struct Text {
    pub(crate) path: PathBuf,
    pub(crate) text: String,
}

/// What a name such as `r`, `r2[r]` or `x1.m1[w]` stands for.
#[derive(PartialEq, Eq)]
pub(crate) enum Target {
    Parameter(String),
    Device { instance: String, parameter: String },
}

impl Target {
    pub(crate) fn new(name: &str) -> PyResult<Self> {
        let name = name.trim().to_lowercase();
        if name.is_empty() {
            return Err(PyValueError::new_err("a name is empty"));
        }
        Ok(match quantity(&name) {
            Some((instance, parameter)) => Self::Device { instance, parameter },
            None => Self::Parameter(name),
        })
    }

    /// A point of a sweep at which this has a value.
    pub(crate) fn at(&self, value: f64) -> Variation {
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

/// A name as it was given, what it stands for, and what belongs to it.
type Item<'py> = (String, Target, Bound<'py, PyAny>);

/// The items of a mapping with names as keys. Nothing may be named twice, in whatever way.
pub(crate) fn items<'py>(values: &Bound<'py, PyAny>) -> PyResult<Vec<Item<'py>>> {
    let mapping = values
        .cast::<PyMapping>()
        .map_err(|_| PyTypeError::new_err("expected a mapping of names to values"))?;
    let mut found: Vec<Item<'py>> = Vec::new();
    for item in mapping.items()?.iter() {
        let (name, value) = item.extract::<(String, Bound<'py, PyAny>)>()?;
        let target = Target::new(&name)?;
        if found.iter().any(|(_, known, _)| *known == target) {
            return Err(given_twice(&name));
        }
        found.push((name, target, value));
    }
    Ok(found)
}

fn given_twice(name: &str) -> PyErr {
    PyValueError::new_err(format!("`{name}` is given twice"))
}

/// The value that every name in a mapping gets.
pub(crate) fn point(values: &Bound<'_, PyAny>) -> PyResult<Variation> {
    let mut point = Variation::default();
    for (name, target, value) in items(values)? {
        point = point.combined(&target.at(named(&name, &value)?));
    }
    Ok(point)
}

/// A number, with its name in the exception if it is none.
pub(crate) fn named(name: &str, value: &Bound<'_, PyAny>) -> PyResult<f64> {
    let number = value.extract::<Number>();
    let number = number.map_err(|error| {
        let py = value.py();
        let message = format!("`{name}`: {}", error.value(py));
        if error.is_instance_of::<PyTypeError>(py) {
            PyTypeError::new_err(message)
        } else {
            PyValueError::new_err(message)
        }
    });
    number.map(|Number(number)| number)
}

/// The values of `.param` statements that a netlist is loaded with.
pub(crate) fn parameters(values: Option<&Bound<'_, PyAny>>) -> PyResult<Vec<(String, f64)>> {
    let Some(values) = values else { return Ok(Vec::new()) };
    let point = point(values)?;
    if let Some(device) = point.devices.first() {
        return Err(PyValueError::new_err(format!(
            "`{}` is a value of a device; give it to `with_values`",
            device.label()
        )));
    }
    Ok(point.parameters)
}

/// The values in a mapping and in keyword arguments together.
pub(crate) fn merged<'py>(
    values: Option<&Bound<'py, PyAny>>,
    named: Option<&Bound<'py, PyDict>>,
    py: Python<'py>,
) -> PyResult<Variation> {
    let first = values.map_or_else(|| Ok(Variation::default()), point)?;
    let second = point(named.unwrap_or(&PyDict::new(py)).as_any())?;
    let is_double = |(name, _): &(String, f64)| first.parameters.iter().any(|(n, _)| n == name);
    if let Some((name, _)) = second.parameters.iter().find(|given| is_double(given)) {
        return Err(given_twice(name));
    }
    let is_double = |set: &&DeviceSetting| {
        let mut others = first.devices.iter();
        others.any(|other| (&other.instance, &other.parameter) == (&set.instance, &set.parameter))
    };
    if let Some(set) = second.devices.iter().find(is_double) {
        return Err(given_twice(&format!("{}[{}]", set.instance, set.parameter)));
    }
    Ok(first.combined(&second))
}
