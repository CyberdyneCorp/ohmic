//! Parameters by the names that a netlist uses, and the values they may get.

use std::collections::HashMap;

use ohmic_device::ParamValue;

use crate::form::{Module, ParameterId, Type, VariableId};
use crate::settings::Given;

/// What a name of a device stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Named {
    Parameter(ParameterId),
    /// The number of parallel devices.
    Multiplier,
    Output(VariableId),
}

/// The names of a module in lower case, since netlists do not tell `Rs` from `rs`.
#[derive(Debug)]
pub(super) struct Names(HashMap<String, Vec<(Named, String)>>);

impl Names {
    pub(super) fn new(module: &Module) -> Self {
        let mut names = Self(HashMap::new());
        for (index, parameter) in module.parameters.iter().enumerate() {
            let named = Named::Parameter(ParameterId::new(index));
            if !parameter.is_local {
                names.add(&parameter.name, named);
                parameter.aliases.iter().for_each(|alias| names.add(alias, named));
            }
        }
        module.multiplier_aliases.iter().for_each(|alias| names.add(alias, Named::Multiplier));
        for name in ["$mfactor", "m"] {
            if !names.0.contains_key(name) {
                names.add(name, Named::Multiplier);
            }
        }
        for (index, variable) in module.variables.iter().enumerate() {
            let is_free = !names.0.contains_key(&variable.name.to_lowercase());
            if variable.is_output && variable.elements.is_none() && is_free {
                names.add(&variable.name, Named::Output(VariableId::new(index)));
            }
        }
        names
    }

    fn add(&mut self, name: &str, named: Named) {
        self.0.entry(name.to_lowercase()).or_default().push((named, name.to_owned()));
    }

    /// What a name in lower case stands for.
    pub(super) fn find(&self, name: &str) -> Result<Option<Named>, String> {
        match self.0.get(name).map(Vec::as_slice) {
            None | Some([]) => Ok(None),
            Some([(named, _)]) => Ok(Some(*named)),
            Some([(_, first), (_, second), ..]) => {
                Err(format!("`{name}` can mean `{first}` or `{second}`, which differ only in case"))
            }
        }
    }
}

/// Gives a value from a netlist to a parameter, if it has the right type and size.
pub(super) fn assign(
    given: &mut Given,
    module: &Module,
    id: ParameterId,
    name: &str,
    value: &ParamValue,
) -> Result<(), String> {
    let parameter = &module.parameters[id.index()];
    let is_text = parameter.value_type == Type::Text;
    let numbers = match value {
        ParamValue::Text(text) if is_text && parameter.elements.is_none() => {
            given.set_text(module, id, text);
            return Ok(());
        }
        _ if is_text && parameter.elements.is_some() => {
            return Err(format!("`{name}` is a list of texts, which is not supported"));
        }
        _ if is_text => return Err(format!("`{name}` needs a text in double quotes")),
        ParamValue::Text(_) => return Err(format!("`{name}` needs a number")),
        ParamValue::Number(number) => std::slice::from_ref(number),
        ParamValue::List(numbers) => numbers,
    };
    let expected = crate::settings::count(parameter);
    if numbers.len() != expected {
        let count = numbers.len();
        let values = if expected == 1 { "value" } else { "values" };
        return Err(format!("`{name}` takes {expected} {values}, not {count}"));
    }
    for number in numbers {
        if !number.is_finite() {
            return Err(format!("`{name}` cannot be {number}"));
        }
        let is_whole = number.fract() == 0.0 && number.abs() <= f64::from(i32::MAX);
        if parameter.value_type == Type::Integer && !is_whole {
            return Err(format!("`{name}` is {number}, but it must be a whole number"));
        }
    }
    given.set(module, id, numbers);
    Ok(())
}
