//! Parameters by the names a netlist uses.

use std::ffi::CString;

use ohmic_base::SimError;
use ohmic_device::ParamValue;

use crate::native::{Module, Parameter, Value, ValueKind};

/// An error that names the element.
pub(crate) fn device_error(instance: &str, message: impl Into<String>) -> SimError {
    SimError::Device { instance: instance.to_owned(), message: message.into() }
}

/// The name of the multiplier in Verilog-A.
pub(crate) const MULTIPLIER: &str = "$mfactor";

/// The number of the parameter called `name`, which is in lower case. Outputs,
/// which follow the parameters that can be set, count only if none of those has
/// the name.
///
/// Verilog-A tells `Rs` from `rs`, but netlists do not. The multiplier, which
/// is `$mfactor` in Verilog-A, is `m` unless the module has an `m` of its own.
pub(crate) fn find(module: &Module, name: &str) -> Result<Option<usize>, String> {
    let by_name = |wanted: &str| {
        let is_named = |parameter: &Parameter| {
            parameter.names.iter().any(|name| name.to_lowercase() == wanted)
        };
        let all = module.parameters.iter().enumerate();
        let mut found = all.filter(|(_, p)| is_named(p)).map(|(id, _)| id);
        match (found.next(), found.next()) {
            (Some(first), Some(second)) if first < module.settable && second >= module.settable => {
                Ok(Some(first))
            }
            (Some(first), Some(second)) => Err(format!(
                "`{wanted}` can mean `{}` or `{}`, which differ only in case",
                module.parameters[first].names[0], module.parameters[second].names[0]
            )),
            (first, _) => Ok(first),
        }
    };
    match by_name(name)? {
        None if name == "m" => by_name(MULTIPLIER),
        found => Ok(found),
    }
}

/// Converts a value from a netlist to the type of a parameter.
pub(crate) fn convert(
    name: &str,
    parameter: &Parameter,
    value: &ParamValue,
) -> Result<Value, String> {
    let numbers = match (value, parameter.kind) {
        (ParamValue::Text(text), ValueKind::Text) if parameter.length == 0 => {
            let text = CString::new(text.as_str())
                .map_err(|_| format!("`{name}` cannot contain a zero byte"))?;
            return Ok(Value::Text(text));
        }
        (_, ValueKind::Text) if parameter.length > 0 => {
            return Err(format!("`{name}` is a list of texts, which is not supported"));
        }
        (_, ValueKind::Text) => return Err(format!("`{name}` needs a text in double quotes")),
        (ParamValue::Text(_), _) => return Err(format!("`{name}` needs a number")),
        (ParamValue::Number(number), _) => vec![*number],
        (ParamValue::List(numbers), _) => numbers.clone(),
    };
    let expected = parameter.length.max(1);
    if numbers.len() != expected {
        let given = numbers.len();
        return Err(format!("`{name}` takes {expected} values, not {given}"));
    }
    if parameter.kind == ValueKind::Real {
        return match numbers.iter().find(|number| !number.is_finite()) {
            Some(number) => Err(format!("`{name}` cannot be {number}")),
            None => Ok(Value::Real(numbers)),
        };
    }
    let whole = |number: &f64| {
        let fits = number.fract() == 0.0 && *number >= f64::from(i32::MIN);
        (fits && *number <= f64::from(i32::MAX))
            .then_some(*number as i32)
            .ok_or_else(|| format!("`{name}` is {number}, but it must be a whole number"))
    };
    numbers.iter().map(whole).collect::<Result<_, _>>().map(Value::Integer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameter(kind: ValueKind, length: usize) -> Parameter {
        Parameter { names: vec!["P".to_owned()], kind, length }
    }

    #[test]
    fn values_must_have_the_type_and_length_of_the_parameter() {
        let real = parameter(ValueKind::Real, 0);
        let integer = parameter(ValueKind::Integer, 0);
        let list = parameter(ValueKind::Real, 2);
        let text = parameter(ValueKind::Text, 0);
        let number = ParamValue::Number(1.5);
        assert_eq!(convert("p", &real, &number), Ok(Value::Real(vec![1.5])));
        assert!(convert("p", &integer, &number).unwrap_err().contains("whole number"));
        let two = ParamValue::Number(2.0);
        assert_eq!(convert("p", &integer, &two), Ok(Value::Integer(vec![2])));
        assert!(convert("p", &integer, &ParamValue::Number(1e10)).is_err());
        assert!(convert("p", &list, &number).unwrap_err().contains("takes 2 values"));
        let pair = ParamValue::List(vec![1.0, 2.0]);
        assert_eq!(convert("p", &list, &pair), Ok(Value::Real(vec![1.0, 2.0])));
        assert!(convert("p", &real, &pair).is_err());
        assert!(convert("p", &real, &ParamValue::Number(f64::NAN)).is_err());
        assert!(convert("p", &text, &number).unwrap_err().contains("double quotes"));
        let word = ParamValue::Text("a".to_owned());
        assert_eq!(convert("p", &text, &word), Ok(Value::Text(c"a".to_owned())));
        assert!(convert("p", &real, &word).is_err());
    }
}
