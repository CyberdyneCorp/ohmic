//! The phase of an oscillator against the full equations for small signals.

use ohmic_base::CancelToken;
use ohmic_device::AnalysisSpec;
use ohmic_results::{MemorySink, Silent};

use super::*;

/// An oscillator far from a sine and not symmetric. The diode makes shot and
/// flicker noise in a part of the period.
const OSCILLATOR: &str = "oscillator\nL1 a 0 1u\nC1 a 0 1n ic=1\nR1 a 0 100\n\
     B1 a 0 i=-30m*v(a)+4m*v(a)^2+10m*v(a)^3\nD1 a k dm\nR2 k 0 500\nC2 k 0 200p\n\
     .model dm d(is=1e-14 kf=1e-11)\n\
     .pnoise v(a) dec 1 500 5k fund=5meg settle=20u points=500 osc=a uic\n.end\n";

/// Close to a harmonic nearly all noise is noise of the phase. What the equations
/// for noise in a driven circuit give there, which know nothing of a phase, has to
/// be the same.
#[test]
fn phase_noise_is_what_the_linear_equations_give_close_to_a_harmonic() {
    let deck = ohmic_circuit::load("test.cir".into(), OSCILLATOR.to_owned(), &[]).deck.unwrap();
    let AnalysisSpec::PeriodicNoise(request) = &deck.analyses[0] else { panic!() };
    let cancel = CancelToken::default();
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let found = solve(&deck.circuit, request, &mut run).unwrap();
    let (steady, cycle) = shooting::find(&deck.circuit, &request.steady, &mut run).unwrap();
    let fundamental = steady.orbit.frequency;
    let count = deck.circuit.topology.unknowns.len() - 1;
    let mut output = vec![Complex64::ZERO; count];
    output[request.output[0].index() - 1] = Complex64::ONE;
    let task = Task { output, input: None, request, fundamental };
    let mut levels = Levels::new(&cycle, task, 1e-3, &cancel).unwrap();
    let slowest = slowest(&found.frequencies, [fundamental]);
    for (&offset, &expected) in found.frequencies.iter().zip(&found.output) {
        let folding = Folding { output: fundamental + offset, fundamental, harmonic: 1, slowest };
        let density: f64 = levels.response(&folding).unwrap().parts.iter().sum();
        let error = (density / expected - 1.0).abs();
        assert!(error < 1e-2, "{density:e} and {expected:e} at {offset} Hz: {error:e}");
    }
}
