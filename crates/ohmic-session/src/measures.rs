//! Checks `.meas` statements before a simulation.

use ohmic_base::Diagnostic;
use ohmic_circuit::Deck;
use ohmic_results::{DISTORTION, Table, TableInfo};

/// The analysis names a `.meas` statement can start with.
const ANALYSES: [&str; 14] = [
    "op",
    "dc",
    "tran",
    "ac",
    "noise",
    "tf",
    "sens",
    "pz",
    "sp",
    "disto2",
    "disto3",
    "distosum",
    "distodiff",
    "distoim3",
];

/// The code of the warning about a measurement without its analysis.
const NO_ANALYSIS: &str = "W0901";

/// Reports malformed statements and statements for an analysis that the
/// netlist does not request, which would otherwise vanish without a word.
pub(crate) fn check(deck: &Deck) -> Vec<Diagnostic> {
    let requested = |name: &str| {
        // One `.disto` makes several tables.
        let name = if DISTORTION.contains(&name) { "disto" } else { name };
        deck.analyses.iter().any(|spec| spec.name() == name)
    };
    let mut found = Vec::new();
    for (text, span) in &deck.measures {
        let first = text.split_whitespace().next().unwrap_or("").to_lowercase();
        if ANALYSES.contains(&first.as_str()) && !requested(&first) {
            let message =
                format!("this measurement needs a `.{first}` analysis, and there is none");
            found.push(Diagnostic::warning(NO_ANALYSIS, message, *span));
        }
    }
    for analysis in ANALYSES {
        // Syntax errors do not depend on the data, so an empty table finds them.
        let info = TableInfo {
            analysis,
            title: String::new(),
            complex: matches!(analysis, "ac" | "pz" | "sp") || DISTORTION.contains(&analysis),
            variables: Vec::new(),
        };
        let table = Table { info, columns: Vec::new(), complete: true };
        for diagnostic in ohmic_measure::evaluate(&deck.measures, &table, &deck.parameters).1 {
            if !found.contains(&diagnostic) {
                found.push(diagnostic);
            }
        }
    }
    found
}
