//! The test models give the same results as the devices of Ohmic.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{column, deck, distance, run};

/// Every analysis, on a circuit with all test models. The first text has
/// compiled models, the second one the devices of Ohmic. The tolerance makes
/// where Newton's iteration stops matter less than the limit of the test.
const ANALYSES: &str = "\
.options reltol=1e-6
V1 in 0 dc 1 ac 1 sin(1 3 1meg)
.op
.dc V1 -0.5 5 0.25
.ac dec 5 1k 1g
.tran 5n 2u
.noise v(a) V1 dec 5 1 1meg
";
const COMPILED: &str = "\
.model rmod va_resistor r=2k tc1=1e-3
.model dmod va_diode is=1e-14 n=1.1 rs=5 cj0=2p vj=0.8 tt=1n kf=1e-15
.model cmod va_capacitor
.model lmod va_inductor
N1 in b rmod m=2
N2 b a lmod l=10u
N3 a 0 dmod m=3
N4 a 0 cmod c=10p
";
const BUILT_IN: &str = "\
.model rmod r tc1=1e-3
.model dmod d is=1e-14 n=1.1 rs=5 cjo=2p vj=0.8 m=0.5 tt=1n kf=1e-15
R1 in b rmod 2k m=2
L2 b a 10u
D3 a 0 dmod m=3
C4 a 0 10p
";

#[test]
fn every_analysis_agrees_with_the_built_in_devices() {
    let expected = run(&format!("test\n{BUILT_IN}{ANALYSES}.end\n"));
    for minor in [3, 4] {
        let actual = run(&deck(minor, &format!("{COMPILED}{ANALYSES}")));
        assert_eq!(actual.len(), expected.len());
        for (actual, expected) in actual.iter().zip(&expected) {
            let analysis = expected.info.analysis;
            let names: &[&str] = if analysis.starts_with("noise") {
                &["onoise_spectrum", "inoise_spectrum"]
            } else {
                &["v(a)", "v(b)", "i(v1)"]
            };
            for name in names {
                if !expected.info.variables.iter().any(|variable| variable.name == *name) {
                    continue;
                }
                let error = distance(column(actual, name), column(expected, name));
                assert!(error < 1e-9, "0.{minor} {analysis} {name}: {error:e}");
            }
        }
    }
}

/// The interface does not tell that the current of flicker noise has turned. An
/// alternating current this small sees the diode as a resistance.
#[test]
fn flicker_noise_turns_with_the_current() {
    let body = |device: &str| {
        format!(
            "I1 0 a sin(0 0.1u 1meg)\n{device} is=1e-6 kf=1e-9\n\
             .pnoise v(a) lin 2 10 10010 fund=1meg"
        )
    };
    let expected = run(&format!("test\n{}\n.end\n", body("D1 a 0 dm\n.model dm d")));
    for minor in [3, 4] {
        let actual = run(&deck(minor, &body("N1 a 0 dm\n.model dm va_diode")));
        let spectra = [&actual, &expected].map(|tables| column(&tables[0], "onoise_spectrum"));
        let error = distance(spectra[0], spectra[1]);
        assert!(error < 1e-6, "0.{minor}: {error:e} {spectra:?}");
    }
}
