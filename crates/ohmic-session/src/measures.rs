//! Evaluates `.meas` statements, and checks them before a simulation.

use std::borrow::Borrow;
use std::collections::HashMap;

use ohmic_base::Diagnostic;
use ohmic_circuit::Deck;
use ohmic_device::AnalysisSpec;
use ohmic_measure::{Measurement, Names};
use ohmic_results::raw::INTEGRATED_NOISE;
use ohmic_results::{
    BALANCE, DISTORTION, ENVELOPE, LOAD_PULL, LOSSES, Openings, PERIODIC_AC, PERIODIC_NOISE,
    PERIODIC_TRANSFER, RATINGS, SHOOTING, STABILITY, Table, TableInfo,
};

use crate::Session;

/// The analysis names a `.meas` statement can start with.
const ANALYSES: [&str; 38] = [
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
    "stb",
    "stbinfo",
    "pss",
    "pssfreq",
    "pssinfo",
    "hb",
    "hbtime",
    "hberror",
    "pnoise",
    "pnoiseinfo",
    "loadpull",
    "loadpullinfo",
    "pac",
    "pacharm",
    "pacinfo",
    "pxf",
    "pxfharm",
    "pxfinfo",
    "env",
    "envharm",
    "envfft",
    "envinfo",
    "losses",
    "ratings",
];

/// The single values that `.noise` adds, which measurements know by name.
const TOTALS: [&str; 2] = ["onoise_total", "inoise_total"];

/// The code of the warning about a measurement without its analysis.
const NO_ANALYSIS: &str = "W0901";

/// What measurements can use: parameters and the functions of the netlist.
fn names<'a>(deck: &'a Deck, parameters: &'a HashMap<String, f64>) -> Names<'a> {
    Names { parameters, functions: &deck.functions, dialect: deck.dialect }
}

impl Session {
    /// Evaluates the `.meas` statements that apply to the tables of one
    /// analysis, and reports malformed ones and `.four` with too few time points. Partial tables
    /// are left out, because events late in a waveform are missing from them.
    ///
    /// The totals of `.noise` are single values, so they are known by name:
    /// `.meas noise snr param='1/onoise_total'`.
    #[must_use]
    pub fn measure<T: Borrow<Table>>(&self, tables: &[T]) -> (Vec<Measurement>, Vec<Diagnostic>) {
        let complete = || tables.iter().map(Borrow::borrow).filter(|table: &&Table| table.complete);
        let is_total = |table: &&Table| table.info.analysis == INTEGRATED_NOISE;
        let mut known = self.deck.parameters.clone();
        for table in complete().filter(is_total) {
            let values = table.info.variables.iter().zip(&table.columns);
            known.extend(values.filter_map(|(v, column)| Some((v.name.clone(), *column.first()?))));
        }
        let (mut measurements, mut diagnostics) = (Vec::new(), Vec::new());
        for table in complete().filter(|table| !is_total(table)) {
            let (values, found) =
                ohmic_measure::evaluate_in(&self.deck.measures, table, names(&self.deck, &known));
            measurements.extend(values);
            diagnostics.extend(found);
            diagnostics.extend(self.coarse_harmonics(table));
        }
        (measurements, diagnostics)
    }
}

/// The names in a statement, in lower case.
fn words(text: &str) -> impl Iterator<Item = String> {
    let is_end = |c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.'));
    text.split(is_end).map(str::to_lowercase)
}

/// Whether `name` is the part of an element in one of [`TOTALS`].
fn is_part(name: &str) -> bool {
    TOTALS.iter().any(|total| name.strip_prefix(total).is_some_and(|rest| rest.starts_with('_')))
}

/// The statement that makes the table `name`. One `.disto`, `.pss`, `.hb`, `.pnoise`,
/// `.pac`, `.pxf`, `.loadpull` or `.env` makes several.
pub(crate) fn statement_of(name: &str) -> &str {
    match name {
        name if DISTORTION.contains(&name) => "disto",
        name if STABILITY.contains(&name) => STABILITY[0],
        name if SHOOTING.contains(&name) => SHOOTING[0],
        name if BALANCE.contains(&name) => BALANCE[0],
        name if PERIODIC_NOISE.contains(&name) => PERIODIC_NOISE[0],
        name if PERIODIC_AC.contains(&name) => PERIODIC_AC[0],
        name if PERIODIC_TRANSFER.contains(&name) => PERIODIC_TRANSFER[0],
        name if LOAD_PULL.contains(&name) => LOAD_PULL[0],
        name if ENVELOPE.contains(&name) => ENVELOPE[0],
        name => name,
    }
}

/// Whether an analysis makes the table `name`, if the netlist has the statement for it.
pub(crate) fn makes(spec: &AnalysisSpec, name: &str) -> bool {
    match name {
        LOSSES => matches!(spec.name(), "op" | "tran"),
        RATINGS => matches!(spec.name(), "op" | "dc" | "tran"),
        name => spec.name() == statement_of(name),
    }
}

/// Reports malformed statements and statements for an analysis that the
/// netlist does not request, which would otherwise vanish without a word.
pub(crate) fn check(deck: &Deck) -> Vec<Diagnostic> {
    let requested = |name: &str| {
        let has_statement = match name {
            LOSSES => deck.has_losses(),
            RATINGS => deck.has_ratings(),
            _ => true,
        };
        has_statement && deck.analyses.iter().any(|spec| makes(spec, name))
    };
    let mut found = Vec::new();
    for (text, span) in &deck.measures {
        let first = text.split_whitespace().next().unwrap_or("").to_lowercase();
        if ANALYSES.contains(&first.as_str()) && !requested(&first) {
            let message = match &*first {
                LOSSES => "this measurement needs `.losses` with `.op` or `.tran`".to_owned(),
                RATINGS => {
                    "this measurement needs `.ratings` with `.op`, `.dc` or `.tran`".to_owned()
                }
                _ => format!("this measurement needs a `.{first}` analysis, and there is none"),
            };
            found.push(Diagnostic::warning(NO_ANALYSIS, message, *span));
        }
    }
    for analysis in ANALYSES {
        // Syntax errors do not depend on the data, so an empty table finds them.
        let info = TableInfo {
            analysis,
            title: String::new(),
            complex: matches!(analysis, "ac" | "pz" | "sp" | "stb" | "pssfreq" | "hb")
                || DISTORTION.contains(&analysis),
            variables: Vec::new(),
        };
        let table =
            Table { info, columns: Vec::new(), complete: true, openings: Openings::default() };
        let mut known = deck.parameters.clone();
        // A request without `.noise` has its own warning already.
        let has_totals = |spec: &AnalysisSpec| match spec {
            AnalysisSpec::Noise { sweep, .. } => ohmic_engine::has_noise_totals(sweep),
            _ => false,
        };
        if analysis == "noise" && (!requested("noise") || deck.analyses.iter().any(has_totals)) {
            known.extend(TOTALS.map(|name| (name.to_owned(), 1.0)));
            // The parts of the elements get their names when the analysis runs.
            let words = deck.measures.iter().flat_map(|(text, _)| words(text));
            known.extend(words.filter(|word| is_part(word)).map(|word| (word, 1.0)));
        }
        for diagnostic in ohmic_measure::evaluate_in(&deck.measures, &table, names(deck, &known)).1
        {
            if !found.contains(&diagnostic) {
                found.push(diagnostic);
            }
        }
    }
    found
}
