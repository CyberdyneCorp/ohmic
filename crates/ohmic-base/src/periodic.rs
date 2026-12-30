//! Why there is no periodic steady state, or nothing that builds on one.

use std::fmt;

/// Why an analysis of a periodic steady state gives no result: shooting, harmonic
/// balance, the noise around either, or load-pull.
///
/// Its text names no statement of a netlist, so any program can show it. An analysis
/// that a netlist asked for says in [`SimError::Periodic`](crate::SimError::Periodic)
/// what to change there. Unknowns are given by name, ready to print.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PeriodicFailure {
    /// No source changes with time, and nobody said what shows an oscillation.
    NoSource,
    /// An oscillator was asked for, but a source changes with time.
    SourceChanges,
    /// The circuit rests, or no amplitude was found at which it oscillates by itself.
    NoOscillation,
    /// The oscillation was there at first and dies out.
    DiesOut,
    /// What should show the oscillation repeats twice in each period of the circuit.
    EvenHarmonics,
    /// Harmonic balance found an oscillation that the circuit leaves again.
    OtherOscillation {
        /// Frequency in hertz and amplitude of the oscillation found.
        found: [f64; 2],
        /// Those that the circuit goes over to, unless it comes to rest.
        followed: Option<[f64; 2]>,
    },
    /// Rounding errors decide a quantity of the steady state.
    Rounding {
        /// The unknown, or nothing for the frequency.
        unknown: Option<String>,
        /// About how much they are worth, in units of its tolerance.
        effect: f64,
    },
    /// Rounding errors decide how noise reaches the output.
    NoiseRounding,
    /// A source does not repeat with any of the frequencies.
    SourceNotPeriodic {
        /// An unknown that it acts on.
        unknown: String,
        /// The frequencies asked for, in hertz.
        frequencies: Vec<f64>,
        /// The time in seconds from which on it was watched.
        start: f64,
    },
    /// A source rests where the period begins, and changes later.
    SourceNotBegun {
        /// An unknown that it acts on.
        unknown: String,
        /// The start of the period in seconds.
        start: f64,
        /// When it begins to change, in seconds.
        change: f64,
    },
    /// A source neither repeats with a carrier nor changes slowly beside it.
    SignalTooFast {
        /// An unknown that it acts on.
        unknown: String,
        /// Where it changes too fast, in seconds.
        time: f64,
    },
    /// Two products of two tones have the same frequency.
    SameFrequency {
        /// The multiples of both tones for each of the two products.
        products: [[i32; 2]; 2],
    },
    /// The equations take too much memory. Fewer harmonics or points take less.
    TooLarge(PeriodicSize),
    /// The iterations came to their limit.
    NotConverged {
        /// How many there were.
        iterations: u32,
        /// What was wrong at the last one.
        trouble: String,
    },
    /// Some charge or flux stays what it is at the start, so there are many steady states.
    Conserved,
    /// The time steps cannot be made small enough for the tolerance.
    TooFewSteps {
        /// Time steps in a period.
        steps: usize,
        /// The error that they leave, as a share of the value.
        error: f64,
        /// The unknown with this error, or nothing for the period.
        unknown: Option<String>,
    },
    /// The steady state is not stable, so there is no noise around it.
    Unstable,
    /// The noise still changes when the time steps are halved.
    NoiseNotConverged {
        /// By how much, as a share of the noise.
        change: f64,
    },
    /// A jump hides how noise shifts the phase of an oscillator.
    NoiseJump,
    /// The equations for noise and small signals have no solution, as with an ideal resonator.
    NoiseUndamped,
    /// Phase noise was asked for at the harmonic itself.
    NoOffset,
    /// Transmission lines, which only harmonic balance takes.
    TransmissionLines,
    /// A device with a delay, which only harmonic balance takes.
    Delay {
        /// The device.
        instance: String,
    },
    /// A device that remembers the past.
    Memory {
        /// The device.
        instance: String,
    },
    /// Digital parts, or others with events.
    Events,
    /// No point of the load-pull belongs to a passive impedance.
    NoPassivePoint,
    /// The source port of a load-pull has no signal at the fundamental.
    NoSignal,
    /// No source has a small signal, whose way through the circuit was asked for.
    NoSmallSignal,
    /// A load-pull with two tones has no source port, and no source follows the second tone.
    NoSecondTone,
    /// The load of a load-pull has a signal of its own.
    LoadHasSignal {
        /// The voltage source that is the load.
        name: String,
    },
    /// Load-pull asks for a port, and the circuit has none with this name.
    NoPort {
        /// The name.
        name: String,
    },
    /// Load-pull asks for a supply, and the circuit has no voltage source with this name.
    NoSupply {
        /// The name.
        name: String,
    },
}

/// What takes too much memory in a [`PeriodicFailure::TooLarge`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PeriodicSize {
    /// The times at which harmonic balance evaluates the devices, for both tones.
    Times([usize; 2]),
    /// The waveforms.
    Waveforms {
        /// Points in the period.
        points: usize,
        /// Unknowns of the circuit.
        unknowns: usize,
    },
    /// The matrix between both ends of the period, of a circuit with this many charges.
    Charges(usize),
    /// The matrix of harmonic balance, whose equations iteration does not solve.
    Equations,
    /// The matrix that converts noise between the products of two tones.
    Products,
}

impl fmt::Display for PeriodicSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Times([first, second]) => write!(
                f,
                "{first} by {second} times are too many; ask for fewer harmonics or points"
            ),
            Self::Waveforms { points, unknowns } => write!(
                f,
                "{points} points of a circuit with {unknowns} unknowns take too much memory; ask \
                 for fewer points or harmonics"
            ),
            Self::Charges(count) => write!(
                f,
                "shooting is not possible with {count} charges, because the matrix between the \
                 ends of the period would take too much memory; simulate over time until the \
                 circuit has settled"
            ),
            Self::Equations => f.write_str(
                "the equations of harmonic balance are too many to solve directly, and iteration \
                 does not converge; ask for fewer harmonics",
            ),
            Self::Products => f.write_str(
                "the two tones have too many products for the noise of this circuit; ask for fewer \
                 harmonics or a lower order",
            ),
        }
    }
}

impl PeriodicFailure {
    /// The text of a failure without data.
    const fn sentence(&self) -> &'static str {
        match self {
            Self::NoSource => {
                "no source changes with time, so the circuit rests or oscillates by itself; to \
                 find an oscillation, say which quantity shows it"
            }
            Self::SourceChanges => {
                "an oscillation of the circuit itself was asked for, but a source changes with time"
            }
            Self::NoOscillation => {
                "no oscillation of the circuit itself was found; check the bias, the frequency and \
                 the quantity that should show it"
            }
            Self::DiesOut => {
                "the oscillation dies out, so the only steady state found is that of rest; settle \
                 for longer to see whether the circuit oscillates"
            }
            Self::EvenHarmonics => {
                "the quantity that should show the oscillation repeats twice in each period of the \
                 circuit, so it shows only even harmonics; take one that shows the fundamental"
            }
            Self::NoiseRounding => {
                "rounding decides how noise reaches the output: some node is held by next to \
                 nothing beside large conductances"
            }
            Self::Conserved => {
                "some charge or flux stays whatever it is at the start, so there is no single \
                 steady state; look for an inductor across a voltage source or a node that only \
                 capacitors reach"
            }
            Self::Unstable => {
                "the steady state is not stable, so that noise drives the circuit away from it; it \
                 may repeat only after several periods"
            }
            Self::NoiseJump => {
                "the derivatives of the circuit do not tell how noise shifts the oscillation, \
                 because something jumps at a moment that a voltage or current decides, such as an \
                 `if` in an expression; give it a steep but smooth slope"
            }
            Self::NoiseUndamped => {
                "the equations for small signals around the periodic state have no solution that \
                 rounding does not decide; a disturbance may live on for ever, as in an ideal resonator"
            }
            Self::NoOffset => "at the offset zero there is only the oscillation itself",
            Self::TransmissionLines => {
                "shooting does not support transmission lines; harmonic balance does"
            }
            Self::Events => {
                "periodic steady states do not support digital parts, bridges and code models that \
                 remember the past"
            }
            Self::NoPassivePoint => "no point of the grid belongs to a passive impedance",
            Self::NoSignal => "the source port has no signal at the frequency given",
            Self::NoSmallSignal => "no source has a small signal",
            Self::NoSecondTone => {
                "nothing in the circuit follows the second tone; name the source port, which sends \
                 it, or add a source with its frequency"
            }
            // The others have data, and `fmt` writes them.
            _ => "there is no periodic steady state",
        }
    }
}

/// How messages call an unknown, or what stands in its place.
fn quoted(unknown: Option<&String>, otherwise: &str) -> String {
    unknown.map_or_else(|| otherwise.to_owned(), |name| format!("`{name}`"))
}

impl PeriodicFailure {
    /// Writes what is wrong with a port or a supply of a load-pull, or a sentence without data.
    fn about_port(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LoadHasSignal { name } => {
                write!(f, "the load `{name}` has a signal of its own")
            }
            Self::NoPort { name } => {
                write!(f, "`{name}` is not a voltage source that is a port")
            }
            Self::NoSupply { name } => write!(f, "there is no voltage source `{name}`"),
            _ => f.write_str(self.sentence()),
        }
    }
}

impl fmt::Display for PeriodicFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherOscillation { found: [frequency, amplitude], followed } => {
                write!(
                    f,
                    "harmonic balance found an oscillation of {frequency:.4e} Hz with an amplitude \
                     of {amplitude:.3e}, but in a transient analysis it "
                )?;
                match followed {
                    Some([frequency, amplitude]) => write!(
                        f,
                        "goes over to {frequency:.4e} Hz with an amplitude of {amplitude:.3e}"
                    )?,
                    None => f.write_str("does not go on")?,
                }
                f.write_str("; ask for more harmonics, or use shooting")
            }
            Self::Rounding { unknown, effect } => write!(
                f,
                "rounding errors decide {}: they are worth about {effect:.1e} times its \
                 tolerance. Something holds it too weakly next to the large currents or charges \
                 around it; a resistance to ground helps",
                quoted(unknown.as_ref(), "the frequency")
            ),
            Self::SourceNotPeriodic { unknown, frequencies, start } => {
                let frequencies: Vec<String> = frequencies
                    .iter()
                    .map(|&frequency| format!("{} Hz", frequency as f32))
                    .collect();
                write!(
                    f,
                    "the source that acts on `{unknown}` does not repeat with {} from {start:e} s \
                     on; every source must follow one of the frequencies asked for",
                    frequencies.join(" or ")
                )
            }
            Self::SourceNotBegun { unknown, start, change } => write!(
                f,
                "the source that acts on `{unknown}` is still at rest at {start:e} s and begins to \
                 change at {change:e} s; settle at least that long"
            ),
            Self::SignalTooFast { unknown, time } => write!(
                f,
                "the source that acts on `{unknown}` changes within a period of the carrier at {time:e} s \
                 and does not repeat with it; give the signal and its carrier a source each, or \
                 check the frequency of the carrier"
            ),
            Self::SameFrequency { products: [a, b] } => write!(
                f,
                "the products {} f1 + {} f2 and {} f1 + {} f2 have the same frequency; use one \
                 tone at the common divisor of the frequencies, or fewer harmonics",
                a[0], a[1], b[0], b[1]
            ),
            Self::TooLarge(size) => size.fmt(f),
            Self::NotConverged { iterations, trouble } => {
                write!(f, "no steady state after {iterations} iterations: {trouble}")
            }
            Self::TooFewSteps { steps, error, unknown } => write!(
                f,
                "{steps} time steps per period leave an error of {error:.1e} in {}, above the \
                 relative tolerance; the waveform may jump, or the tolerance may be too small",
                quoted(unknown.as_ref(), "the period")
            ),
            Self::NoiseNotConverged { change } => write!(
                f,
                "the noise still changes by {:.1} % when the time steps are halved; more points \
                 may help",
                100.0 * change
            ),
            Self::Delay { instance } => {
                write!(f, "`{instance}` has a delay, which works only in harmonic balance")
            }
            Self::Memory { instance } => write!(
                f,
                "`{instance}` remembers the past, which periodic steady states do not support"
            ),
            _ => self.about_port(f),
        }
    }
}

impl std::error::Error for PeriodicFailure {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SimError;

    /// One failure of each kind.
    fn examples() -> Vec<PeriodicFailure> {
        use PeriodicFailure::*;
        let name = || "x1.out".to_owned();
        vec![
            NoSource,
            SourceChanges,
            NoOscillation,
            DiesOut,
            EvenHarmonics,
            OtherOscillation { found: [1e6, 2.0], followed: Some([2e6, 1.0]) },
            OtherOscillation { found: [1e6, 2.0], followed: None },
            Rounding { unknown: Some(name()), effect: 3.0 },
            Rounding { unknown: None, effect: 3.0 },
            NoiseRounding,
            SourceNotPeriodic { unknown: name(), frequencies: vec![1e3, 2e3], start: 0.0 },
            SourceNotBegun { unknown: name(), start: 0.0, change: 1.0 },
            SignalTooFast { unknown: name(), time: 1.0 },
            SameFrequency { products: [[1, 0], [0, 1]] },
            TooLarge(PeriodicSize::Times([9, 9])),
            TooLarge(PeriodicSize::Waveforms { points: 9, unknowns: 9 }),
            TooLarge(PeriodicSize::Charges(9)),
            TooLarge(PeriodicSize::Equations),
            TooLarge(PeriodicSize::Products),
            NotConverged { iterations: 9, trouble: Conserved.to_string() },
            Conserved,
            TooFewSteps { steps: 9, error: 0.1, unknown: Some(name()) },
            TooFewSteps { steps: 9, error: 0.1, unknown: None },
            Unstable,
            NoiseNotConverged { change: 0.1 },
            NoiseJump,
            NoiseUndamped,
            NoOffset,
            TransmissionLines,
            Delay { instance: name() },
            Memory { instance: name() },
            Events,
            NoPassivePoint,
            NoSignal,
            NoSmallSignal,
            NoSecondTone,
            LoadHasSignal { name: name() },
            NoPort { name: name() },
            NoSupply { name: name() },
        ]
    }

    #[test]
    fn no_text_names_a_statement_of_a_netlist() {
        let mut texts = Vec::new();
        for failure in examples() {
            let text = failure.to_string();
            for word in ["`.", "osc=", "uic", "reltol", "portnum", "pwr", "`harmonics`"] {
                assert!(!text.contains(word), "{failure:?} says {word}: {text}");
            }
            assert_ne!(text, "there is no periodic steady state", "{failure:?} has no text");
            assert!(!texts.contains(&text), "{text}");
            texts.push(text);
        }
    }

    #[test]
    fn a_failure_is_an_error_that_can_be_matched() {
        let error =
            SimError::from(PeriodicFailure::Rounding { unknown: Some("a".into()), effect: 2.0 });
        assert!(
            error.to_string().starts_with("rounding errors decide `a`: they are worth about 2.0e0")
        );
        let SimError::Periodic { failure: PeriodicFailure::Rounding { unknown, .. }, .. } = error
        else {
            panic!("{error}")
        };
        assert_eq!(unknown.as_deref(), Some("a"));
    }

    #[test]
    fn the_words_for_a_netlist_go_first() {
        let error = SimError::Periodic {
            failure: PeriodicFailure::NoSource,
            advice: Some("name a node".to_owned()),
        };
        assert_eq!(error.to_string(), "name a node");
    }
}
