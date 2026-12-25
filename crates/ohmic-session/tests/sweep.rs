//! `.dc` sweeps of a circuit with two states.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent};
use ohmic_session::Session;

const SCHMITT_TRIGGER: &str = "Schmitt trigger
vcc vcc 0 5
vin in 0 0
rb in b1 1k
q1 c1 b1 e n
q2 c2 b2 e n
rc1 vcc c1 4.7k
rc2 vcc c2 1k
r1 c1 b2 4.7k
r2 b2 0 10k
re e 0 470
.model n npn(is=1e-15 bf=100)
";

/// The input voltage at which the output jumps, from the last point before it.
fn threshold(from: f64, to: f64, step: f64) -> f64 {
    let text = format!("{SCHMITT_TRIGGER}.dc vin {from} {to} {step}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    let table = sink.into_tables().remove(0);
    let output = table.info.variables.iter().position(|v| v.name == "v(c2)").unwrap();
    let output = &table.columns[output];
    let change = |at: usize| (output[at + 1] - output[at]).abs();
    let jump = (0..output.len() - 1).max_by(|&a, &b| change(a).total_cmp(&change(b))).unwrap();
    assert!(change(jump) > 0.5, "no jump: {}", change(jump));
    table.columns[0][jump]
}

#[test]
fn continuing_the_curve_does_not_make_a_circuit_switch_early() {
    // Each point is guessed from those before it. A guess past the jump would
    // move the threshold by more than the step.
    let up = [0.05, 0.001, 0.0001].map(|step| threshold(0.0, 4.0, step));
    let down = [0.05, 0.001, 0.0001].map(|step| threshold(4.0, 0.0, -step));
    for [coarse, fine, finest] in [up, down] {
        assert!((coarse - finest).abs() < 0.0502 && (fine - finest).abs() < 0.00102);
    }
    assert!(up[2] > down[2] + 0.1, "no hysteresis: {} and {}", up[2], down[2]);
}
