//! Load a netlist, run its analyses and sweep it: the public library API.

use std::path::{Path, PathBuf};

use ohmic_base::{SimResult, Span};
use ohmic_circuit::{Deck, Loaded};
use ohmic_device::AnalysisSpec;
use ohmic_measure::Measurement;
use ohmic_results::{Run, Table};

pub use ohmic_circuit::SourceFile;

/// A loaded netlist, ready to run. Clones can run on other threads.
#[derive(Clone)]
pub struct Session {
    deck: Deck,
}

impl Session {
    /// Reads and compiles the netlist at `path`.
    pub fn open(
        path: &Path,
        overrides: &[(String, f64)],
    ) -> std::io::Result<(Option<Self>, Loaded)> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self::parse(path.to_owned(), text, overrides))
    }

    /// Compiles netlist text. There is no session when it has errors; the
    /// diagnostics are in the second value either way.
    #[must_use]
    pub fn parse(
        path: PathBuf,
        text: String,
        overrides: &[(String, f64)],
    ) -> (Option<Self>, Loaded) {
        let mut loaded = ohmic_circuit::load(path, text, overrides);
        (loaded.deck.take().map(|deck| Self { deck }), loaded)
    }

    /// The analyses the netlist asks for.
    #[must_use]
    pub fn analyses(&self) -> &[AnalysisSpec] {
        &self.deck.analyses
    }

    /// The compiled netlist.
    #[must_use]
    pub const fn deck(&self) -> &Deck {
        &self.deck
    }

    /// Runs one analysis.
    pub fn run(&mut self, analysis: &AnalysisSpec, run: &mut Run<'_>) -> SimResult<()> {
        ohmic_engine::run(&mut self.deck.circuit, analysis, run)
    }

    /// Evaluates the `.meas` statements that apply to `table`.
    #[must_use]
    pub fn measure(&self, table: &Table) -> Vec<Measurement> {
        let statements: &[(String, Span)] = &self.deck.measures;
        ohmic_measure::evaluate(statements, table, &self.deck.parameters).0
    }
}
