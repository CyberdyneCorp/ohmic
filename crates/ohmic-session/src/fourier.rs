//! Carries out `.four` statements.

use ohmic_measure::{Fourier, FourierOptions, fourier};
use ohmic_results::Table;

use crate::Session;

/// The harmonics of one variable of a `.four` statement.
#[derive(Clone, Debug, PartialEq)]
pub struct FourierOutcome {
    /// The variable, such as `v(out)`.
    pub signal: String,
    /// The fundamental frequency in hertz.
    pub frequency: f64,
    /// The harmonics, or a sentence saying why there are none.
    pub result: Result<Fourier, String>,
}

impl Session {
    /// Evaluates the `.four` statements on the waveforms in `table`, as ngspice
    /// does: nine harmonics from the last period. Other analyses have none.
    #[must_use]
    pub fn fourier(&self, table: &Table) -> Vec<FourierOutcome> {
        if table.info.analysis != "tran" {
            return Vec::new();
        }
        let options = FourierOptions::default();
        let evaluate = |frequency: f64, signal: &String| FourierOutcome {
            signal: signal.clone(),
            frequency,
            result: fourier(table, signal, frequency, &options),
        };
        let requests = self.deck.fourier.iter();
        requests
            .flat_map(|four| four.signals.iter().map(|signal| evaluate(four.frequency, signal)))
            .collect()
    }
}
