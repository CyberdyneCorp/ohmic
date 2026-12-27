//! Parameters by the names that a netlist uses, and the values they may get.

use std::collections::HashMap;

use ohmic_device::ParamValue;

use crate::form::{Module, Parameter, ParameterId, Type, VariableId};
use crate::numbers::round;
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
pub(super) struct Names {
    known: HashMap<String, Vec<(Named, String)>>,
    /// Whether `m` at an element is the multiplier, although the module has a parameter
    /// of this name.
    has_hidden_m: bool,
}

impl Names {
    pub(super) fn new(module: &Module) -> Self {
        let mut names = Self { known: HashMap::new(), has_hidden_m: false };
        for (index, parameter) in module.parameters.iter().enumerate() {
            let named = Named::Parameter(ParameterId::new(index));
            if !parameter.is_local {
                names.add(&parameter.name, named);
                parameter.aliases.iter().for_each(|alias| names.add(alias, named));
            }
        }
        module.multiplier_aliases.iter().for_each(|alias| names.add(alias, Named::Multiplier));
        for name in ["$mfactor", "m"] {
            if !names.known.contains_key(name) {
                names.add(name, Named::Multiplier);
            }
        }
        if let Ok(Some(Named::Parameter(id))) = names.find("m") {
            names.has_hidden_m = !module.parameters[id.index()].is_instance;
        }
        for (index, variable) in module.variables.iter().enumerate() {
            let is_free = !names.known.contains_key(&variable.name.to_lowercase());
            if variable.is_output && variable.elements.is_none() && is_free {
                names.add(&variable.name, Named::Output(VariableId::new(index)));
            }
        }
        names
    }

    fn add(&mut self, name: &str, named: Named) {
        self.known.entry(name.to_lowercase()).or_default().push((named, name.to_owned()));
    }

    /// What a name in lower case stands for at an element. A colon before it means that
    /// of the model. There `m` can be a parameter for something else, such as a grading
    /// coefficient, but at an element it counts devices, unless the module declares it
    /// for elements.
    pub(super) fn find_at_element(&self, name: &str) -> Result<Option<Named>, String> {
        match name.strip_prefix(':') {
            Some(name) => self.find(name),
            None if name == "m" && self.has_hidden_m => Ok(Some(Named::Multiplier)),
            None => self.find(name),
        }
    }

    /// What a name in lower case stands for in a model.
    pub(super) fn find(&self, name: &str) -> Result<Option<Named>, String> {
        match self.known.get(name).map(Vec::as_slice) {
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
        let is_large = number.abs() > f64::from(i32::MAX);
        let is_refused = is_large || (number.fract() != 0.0 && !parameter.is_type_declared);
        if parameter.value_type == Type::Integer && is_refused {
            return Err(format!("`{name}` is {number}, but it must be a whole number"));
        }
    }
    let kept = numbers.iter().map(|number| kept(parameter, *number));
    given.set(module, id, &kept.collect::<Vec<_>>());
    Ok(())
}

/// The value that a parameter has when a netlist gives this one. The standard rounds
/// for a parameter that is declared as `integer`.
fn kept(parameter: &Parameter, number: f64) -> f64 {
    if parameter.value_type == Type::Integer { f64::from(round(number)) } else { number }
}

/// Tells that a value is rounded, if it is.
pub(super) fn rounding(parameter: &Parameter, name: &str, value: &ParamValue) -> Option<String> {
    let numbers = match value {
        ParamValue::Number(number) => std::slice::from_ref(number),
        ParamValue::List(numbers) => numbers,
        ParamValue::Text(_) => return None,
    };
    let number = numbers.iter().find(|number| kept(parameter, **number) != **number)?;
    let kept = kept(parameter, *number);
    Some(format!("`{name}` is a whole number in the model, so {number} is rounded to {kept}"))
}
