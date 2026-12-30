//! What to change in a schematic, for messages about the netlist that a program such as KiCad or
//! Xschem wrote from it.

use ohmic_base::Diagnostic;
use ohmic_syntax::{Arg, Element, Value};

use crate::code;

/// How to give the file of a model or subcircuit that a netlist lacks.
pub(crate) const MISSING_LIBRARY: &str = "read its file with `.include` or `.lib`; in a schematic, \
     the simulation model of the symbol in KiCad does it, or a code block in Xschem";

/// What helps when the name of a node needs quotes.
pub(crate) const PLAIN_NAME: &str =
    "names of nodes have no spaces; in a schematic, give the net another name with a label";

/// Marks for parts that are not on the board.
const NOT_FITTED: [&str; 5] = ["dnp", "dnf", "np", "nm", "nc"];

/// What helps when the value of a part is `text`, as people write it on a drawing.
pub(crate) fn help_for_value(text: &str) -> Option<String> {
    if NOT_FITTED.contains(&text) {
        return Some(
            "leave this part out of the simulation: in KiCad with `Exclude from simulation`, in \
             Xschem with `spice_ignore=true`"
                .to_owned(),
        );
    }
    if let Some(number) = letter_as_point(text) {
        return Some(format!("write {number}; a letter cannot stand for the decimal point"));
    }
    text.starts_with(char::is_alphabetic)
        .then(|| "a part of a schematic needs a number as its value".to_owned())
}

/// `4.7k` for `4k7`, as values are printed on parts.
fn letter_as_point(text: &str) -> Option<String> {
    let letter = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (whole, rest) = text.split_at(letter);
    let (unit, fraction) = rest.split_at(1);
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit());
    if !is_number(whole) || !is_number(fraction) {
        return None;
    }
    let number = format!("{whole}.{fraction}");
    match unit {
        "r" => Some(format!("`{number}`")),
        "m" => Some(format!("`{number}meg` for millions or `{number}m` for thousandths")),
        "k" | "g" | "t" | "u" | "n" | "p" | "f" => Some(format!("`{number}{unit}`")),
        _ => None,
    }
}

/// Whether this is a symbol that KiCad writes as `U1 __U1`, without nodes, because it has no model.
pub(crate) fn is_without_model(element: &Element) -> bool {
    matches!(&element.args[..], [Arg::Value(Value::Word(word))]
        if word.text.strip_prefix("__") == Some(&element.name.text))
}

pub(crate) fn without_model(element: &Element) -> Diagnostic {
    let message = format!("the symbol `{}` has no model for the simulation", element.name.text);
    Diagnostic::error(code::INCOMPLETE_ELEMENT, message, element.span).with_help(
        "in KiCad, give it a simulation model, or mark it with `Exclude from simulation` if the \
         simulation does not need it",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_parts_become_numbers() {
        let written = |text: &str| letter_as_point(text).unwrap_or_default();
        assert_eq!(written("4k7"), "`4.7k`");
        assert_eq!(written("0r1"), "`0.1`");
        assert_eq!(written("2m2"), "`2.2meg` for millions or `2.2m` for thousandths");
        for other in ["k", "4k", "k7", "2n2222a", "1e5", "10\u{b5}", ""] {
            assert_eq!(written(other), "", "{other}");
        }
    }
}
