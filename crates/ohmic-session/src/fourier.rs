//! Carries out `.four` statements.

use ohmic_base::Diagnostic;
use ohmic_circuit::FourierRequest;
use ohmic_measure::{Fourier, FourierOptions, fourier};
use ohmic_results::Table;

use crate::Session;

/// The waveform of a `.four` has too few points.
const FEW_POINTS: &str = "W0902";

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
    /// does: nine harmonics from the last period, unless a statement asks for
    /// others. Other analyses have none.
    #[must_use]
    pub fn fourier(&self, table: &Table) -> Vec<FourierOutcome> {
        if table.info.analysis != "tran" {
            return Vec::new();
        }
        let evaluate = |four: &FourierRequest, signal: &String| FourierOutcome {
            signal: signal.clone(),
            frequency: four.frequency,
            result: fourier(table, signal, four.frequency, &options(four)),
        };
        let requests = self.deck.fourier.iter();
        requests.flat_map(|four| four.signals.iter().map(|signal| evaluate(four, signal))).collect()
    }

    /// Warns of `.four` statements that see little more than the straight lines between the time
    /// points of `table`.
    pub(crate) fn coarse_harmonics(&self, table: &Table) -> Vec<Diagnostic> {
        if table.info.analysis != "tran" {
            return Vec::new();
        }
        let time = table.scale().unwrap_or_default();
        let doubt = |four: &FourierRequest| {
            let options = options(four);
            let points = options.too_few_points(&time, four.frequency)?;
            let message = format!(
                "a period of {} Hz has only {points} time points, too few for {} harmonics",
                four.frequency, options.harmonics
            );
            let step = 1.0 / (options.points_per_period as f64 * four.frequency);
            let help = format!("give `.tran` a longest step of {step:.3e} s as its fourth number");
            Some(Diagnostic::warning(FEW_POINTS, message, four.span).with_help(help))
        };
        self.deck.fourier.iter().filter_map(doubt).collect()
    }
}

/// High harmonics need more points than usual to be told apart.
fn options(four: &FourierRequest) -> FourierOptions {
    let usual = FourierOptions::default();
    let harmonics = four.harmonics.unwrap_or(usual.harmonics);
    FourierOptions {
        harmonics,
        periods: four.periods.unwrap_or(usual.periods),
        points_per_period: usual.points_per_period.max(8 * harmonics),
    }
}
