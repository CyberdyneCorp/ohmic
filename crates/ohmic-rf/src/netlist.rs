//! What failures say to the author of a netlist.
//!
//! The solvers do not know who asked. Here the statement is known, so a message can
//! name it, its settings and other statements that help.

use ohmic_base::{PeriodicFailure, PeriodicSize, SimError};
use ohmic_device::AnalysisSpec;

/// Adds to an error what the netlist with the statement `spec` should change.
pub(crate) fn advise(error: SimError, spec: &AnalysisSpec) -> SimError {
    match error {
        SimError::Periodic { failure, advice: None } => {
            let advice = advice(&failure, spec);
            SimError::Periodic { failure, advice }
        }
        other => other,
    }
}

/// The method that finds the steady state for a statement, by the name of its own
/// statement.
const fn method(spec: &AnalysisSpec) -> &'static str {
    match spec {
        AnalysisSpec::PeriodicSteadyState(_) | AnalysisSpec::PeriodicNoise(_) => "`.pss`",
        AnalysisSpec::Envelope(_) => "`.env`",
        _ => "`.hb`",
    }
}

/// The text for a netlist, where that of the failure itself does not do.
fn advice(failure: &PeriodicFailure, spec: &AnalysisSpec) -> Option<String> {
    let method = method(spec);
    Some(match failure {
        PeriodicFailure::NotConverged { iterations, trouble } => {
            format!("{method} did not converge in {iterations} iterations: {trouble}")
        }
        PeriodicFailure::TooFewSteps { steps, error, unknown } => {
            let unknown = unknown
                .as_ref()
                .map_or_else(|| "the period".to_owned(), |name| format!("`{name}`"));
            format!(
                "{method}: {steps} time steps per period leave an error of {error:.1e} in \
                 {unknown}, above `reltol`; the waveform may jump, or `reltol` may be too small"
            )
        }
        PeriodicFailure::TooLarge(PeriodicSize::Charges(count)) => format!(
            "{method} cannot shoot with {count} charges, because the matrix between the ends of \
             the period would take too much memory; use `.tran` until the circuit has settled"
        ),
        PeriodicFailure::Rounding { .. }
        | PeriodicFailure::DiesOut
        | PeriodicFailure::Conserved => format!("{method}: {failure}"),
        PeriodicFailure::Unstable
        | PeriodicFailure::NoiseJump
        | PeriodicFailure::NoiseNotConverged { .. }
        | PeriodicFailure::NoOffset => format!("`.pnoise`: {failure}"),
        PeriodicFailure::NoPassivePoint | PeriodicFailure::NoSupply { .. } => {
            format!("`.loadpull`: {failure}")
        }
        PeriodicFailure::SourceNotPeriodic { .. } => {
            format!("{failure}; `.env` takes signals that change slowly on a carrier")
        }
        PeriodicFailure::SignalTooFast { .. } => format!("`.env`: {failure}"),
        PeriodicFailure::Delay { instance } if matches!(spec, AnalysisSpec::Envelope(_)) => {
            format!("`.env` does not support `{instance}`, which has a delay; `.tran` does")
        }
        PeriodicFailure::NoPort { name } => {
            format!("`.loadpull`: `{name}` is not a voltage source with `portnum`")
        }
        PeriodicFailure::LoadHasSignal { .. } => {
            format!("`.loadpull`: {failure}; the port with the signal comes second")
        }
        PeriodicFailure::OtherOscillation { .. } => {
            failure.to_string().replace("or use shooting", "or use `.pss`")
        }
        PeriodicFailure::Memory { instance } => format!(
            "`.pss`, `.pnoise`, `.hb` and `.env` do not support `{instance}`, whose model remembers the \
             past, with events such as `cross` and `timer`, variables that keep their values, \
             `transition`, `slew`, `last_crossing` or an `absdelay` that changes; `.tran` does"
        ),
        _ => return sentence(failure, spec).map(str::to_owned),
    })
}

/// The same for failures without data.
fn sentence(failure: &PeriodicFailure, spec: &AnalysisSpec) -> Option<&'static str> {
    let is_noise = matches!(spec, AnalysisSpec::PeriodicNoise(_));
    let is_balance = method(spec) == "`.hb`";
    let is_envelope = matches!(spec, AnalysisSpec::Envelope(_));
    let is_small = matches!(spec, AnalysisSpec::PeriodicAc(_) | AnalysisSpec::PeriodicTransfer(_));
    Some(match failure {
        PeriodicFailure::NoSource if is_small => {
            "no source changes with time, so the circuit is at rest; `.ac` finds the small signals \
             then"
        }
        PeriodicFailure::NoSmallSignal => {
            "`.pac`: no source has a small signal; add `ac 1` to one, or use `.pxf`, which needs none"
        }
        PeriodicFailure::TooLarge(PeriodicSize::Products) if is_small => {
            "`.pac` and `.pxf`: there are too many products or frequencies for this circuit; ask for fewer \
             `harmonics`, a lower `order` or fewer points"
        }
        PeriodicFailure::NoSource if is_envelope => {
            "`.env`: no source follows the frequency after `tones=`, so there is no carrier"
        }
        PeriodicFailure::TransmissionLines if is_envelope => {
            "`.env` does not support transmission lines, whose delay it cannot follow; use a ladder \
             of inductors and capacitors, or `.tran`"
        }
        PeriodicFailure::NoSource if is_noise => {
            "`.pnoise`: the circuit oscillates by itself; name a node where that shows with `osc=` \
             to get its phase noise"
        }
        PeriodicFailure::NoSource => {
            "no source changes with time; to find an oscillation, name a node where it shows with \
             `osc=` of `.hb`"
        }
        PeriodicFailure::SourceChanges if is_noise => {
            "`.pnoise`: `osc=` is for circuits that oscillate by themselves, but a source changes \
             with time here"
        }
        PeriodicFailure::SourceChanges => {
            "`osc=` is for circuits that oscillate by themselves, but a source changes with time \
             here"
        }
        PeriodicFailure::NoOscillation if is_balance => {
            "no amplitude was found at which the circuit oscillates by itself; check the bias, the \
             frequency and the node after `osc=`"
        }
        PeriodicFailure::NoOscillation => {
            "`.pss`: no source changes with time, and the quantity observed does not oscillate at \
             the end of the settling time. An operating point is a state of rest: start the \
             oscillation with a pulse or with `uic` and initial values, settle for longer, or \
             observe another node"
        }
        PeriodicFailure::EvenHarmonics => {
            "the node after `osc=` repeats twice in each period of the circuit, so it shows only \
             even harmonics; name a node where the fundamental shows"
        }
        PeriodicFailure::Events => {
            "`.pss`, `.pnoise`, `.hb` and `.env` do not support digital parts, bridges and code \
             models that remember the past: `astate`, `delay`, `int` with limits, `memristor`, `oneshot`, \
             `seegen`, `square` and `triangle`; `.tran` does"
        }
        PeriodicFailure::TooLarge(PeriodicSize::Products) => {
            "`.pnoise`: there are too many products for this circuit; ask for fewer \
             `harmonics` or a lower `order`"
        }
        PeriodicFailure::NoSecondTone => {
            "`.loadpull`: nothing in the circuit follows the second tone `f2`; name the source \
             port after the load, which sends it, or add a source with this frequency"
        }
        PeriodicFailure::NoSignal => {
            "`.loadpull`: the source port has no signal at the frequency given; add `pwr` and \
             `freq`, or `sin(...)`"
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use ohmic_device::{BalanceRequest, PeriodicRequest, Probe};

    use super::*;

    fn told(failure: PeriodicFailure, spec: &AnalysisSpec) -> String {
        advise(failure.into(), spec).to_string()
    }

    /// Failures that need a large or unlucky circuit. The others are in `tests/failures.rs`.
    #[test]
    fn rare_failures_name_what_the_netlist_can_change() {
        let balance = AnalysisSpec::HarmonicBalance(BalanceRequest {
            tones: Vec::new(),
            order: 0,
            points: None,
            iterations: 1,
            oscillator: None,
        });
        let shooting = AnalysisSpec::PeriodicSteadyState(PeriodicRequest {
            frequency: 1.0,
            settle: 0.0,
            observed: Probe::Voltage([ohmic_base::Unknown::GROUND; 2]),
            points: 1,
            harmonics: 1,
            iterations: 1,
            tolerance: 1.0,
            uic: false,
        });
        let other = PeriodicFailure::OtherOscillation { found: [1.0, 2.0], followed: None };
        for (failure, spec, expected) in [
            (other, &balance, "it does not go on; ask for more harmonics, or use `.pss`"),
            (
                PeriodicFailure::TooFewSteps { steps: 9, error: 0.5, unknown: None },
                &shooting,
                "`.pss`: 9 time steps per period leave an error of 5.0e-1 in the period, above \
                 `reltol`; the waveform may jump, or `reltol` may be too small",
            ),
            (
                PeriodicFailure::TooLarge(PeriodicSize::Charges(9)),
                &shooting,
                "`.pss` cannot shoot with 9 charges, because the matrix between the ends of the \
                 period would take too much memory; use `.tran` until the circuit has settled",
            ),
            (
                PeriodicFailure::TooLarge(PeriodicSize::Equations),
                &balance,
                "the equations of harmonic balance are too many to solve directly, and iteration \
                 does not converge; ask for fewer harmonics",
            ),
            (
                PeriodicFailure::Rounding { unknown: None, effect: 3.0 },
                &shooting,
                "`.pss`: rounding errors decide the frequency: they are worth about 3.0e0 times \
                 its tolerance. Something holds it too weakly next to the large currents or \
                 charges around it; a resistance to ground helps",
            ),
            (
                PeriodicFailure::NoOffset,
                &shooting,
                "`.pnoise`: at the offset zero there is only the oscillation itself",
            ),
            (
                PeriodicFailure::NoiseNotConverged { change: 0.021 },
                &shooting,
                "`.pnoise`: the noise still changes by 2.1 % when the time steps are halved; more \
                 points may help",
            ),
        ] {
            let text = told(failure, spec);
            assert!(text.ends_with(expected), "{text}");
        }
    }
}
