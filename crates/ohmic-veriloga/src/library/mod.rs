//! Files that every model may include without having them.

const CONSTANTS: &str = include_str!("constants.vams");
const DISCIPLINES: &str = include_str!("disciplines.vams");

/// The text of a built-in file. Older models use the second names.
pub(crate) fn built_in(path: &str) -> Option<&'static str> {
    match path {
        "constants.vams" | "constants.h" => Some(CONSTANTS),
        "disciplines.vams" | "disciplines.h" | "discipline.h" => Some(DISCIPLINES),
        _ => None,
    }
}
