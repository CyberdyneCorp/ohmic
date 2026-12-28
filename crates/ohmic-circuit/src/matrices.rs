//! Model parameters that are matrices, written as `r=1 0 1 l=...` without
//! parentheses or commas.

use ohmic_syntax::{Arg, Key, Value};

use crate::args::{Flat, Positional};

/// Parameters, each with all values up to the next one.
type Lists<'a> = Vec<(&'a Key, Vec<Value>)>;

/// The parameters of a model of this type if they can be matrices, and nothing
/// otherwise. What comes before the first parameter is not among them.
pub(crate) fn lists<'a>(kind: Option<&str>, args: &'a [Arg]) -> Lists<'a> {
    let mut found = Vec::new();
    if matches!(kind, Some("cpl" | "w" | "sp")) {
        collect(args, &mut found);
    }
    found
}

/// Puts `lists` in the place of all arguments, if there are any.
pub(crate) fn replace<'a>(flat: &mut Flat<'a>, lists: &'a Lists<'_>) {
    if !lists.is_empty() {
        flat.positional = Positional::default();
        flat.assigned = lists.iter().map(|(key, values)| (*key, &values[..])).collect();
    }
}

fn collect<'a>(args: &'a [Arg], found: &mut Lists<'a>) {
    for arg in args {
        match arg {
            Arg::Assign(key, values) => found.push((key, values.clone())),
            Arg::Group(group) => {
                if let (Some((_, values)), Some(name)) = (found.last_mut(), &group.name) {
                    values.push(Value::Word(name.clone()));
                }
                collect(&group.args, found);
            }
            Arg::Value(value) => {
                if let Some((_, values)) = found.last_mut() {
                    values.push(value.clone());
                }
            }
            Arg::Output(..) => {}
        }
    }
}
