//! Compares the models with reference values computed by ngspice.
//!
//! Each file in `decks` is an ngspice deck. A comment line starting with `*?`
//! asks for values, and the `*=` line after it holds the answer of ngspice
//! (version 47 development source, no XSPICE). To reproduce one: apply the
//! settings before the colon with `alter <source> dc = <value>` and
//! `.options temp=<value>`, use `reltol=1e-8 abstol=1e-17 vntol=1e-12`, then run
//! `op`, `ac lin 1 <f> <f>` or `noise <output> <source> lin 1 <f> <f>` and print
//! the expression (`onoise_spectrum` for noise).

use crate::circuit::{Circuit, Solution};

/// Physical constants differ in the seventh digit between the simulators, and
/// an exponential of forty thermal voltages makes 2e-5 of that.
const TOLERANCE: f64 = 3e-5;
/// ngspice uses the constants that the VBIC documents print, whose `k/q` is
/// 1.9e-6 larger. An exponential of forty thermal voltages makes 8e-5 of that.
const VBIC_TOLERANCE: f64 = 9e-5;
/// Differences below these are noise of the reference: amperes, volts and siemens.
const FLOOR: f64 = 2e-14;

/// What to run for one request.
#[derive(Clone, Copy, Debug)]
enum Analysis {
    Static,
    SmallSignal(f64),
    Noise(f64),
}

fn probe(circuit: &Circuit, at: &Solution, analysis: Analysis, text: &str) -> f64 {
    let inner = |prefix: &str| text.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(')'));
    if let Some((instance, name)) = text
        .strip_prefix('@')
        .and_then(|rest| rest.strip_suffix(']'))
        .and_then(|t| t.split_once('['))
    {
        return circuit.query(at, instance, name).unwrap_or_else(|| panic!("no value {text}"));
    }
    let unknown = |text: &str| {
        let name = text.trim_start_matches("v(").trim_start_matches("i(").trim_end_matches(')');
        circuit.index(name)
    };
    match analysis {
        Analysis::Static => at.x[unknown(text)],
        Analysis::Noise(frequency) => circuit.noise(at, frequency, unknown(text)),
        Analysis::SmallSignal(frequency) => {
            let response = circuit.ac(at, frequency);
            match (inner("re("), inner("im(")) {
                (Some(what), _) => response[unknown(what)].re,
                (_, Some(what)) => response[unknown(what)].im,
                _ => panic!("ask for the real or imaginary part of {text}"),
            }
        }
    }
}

/// Runs every request of a deck and compares it.
fn compare(deck: &str, tolerance: f64) {
    let mut lines = deck.lines();
    let (mut worst, mut failures) = (0.0f64, Vec::new());
    while let Some(line) = lines.next() {
        let Some(request) = line.strip_prefix("*?") else { continue };
        let (settings, probes) = request.split_once(" : ").unwrap();
        let expected = lines.next().and_then(|line| line.strip_prefix("*=")).unwrap();
        let mut analysis = Analysis::Static;
        let mut celsius = 27.0;
        let mut sources = Vec::new();
        for setting in settings.split_whitespace() {
            let (name, value) = setting.split_once('=').unwrap();
            let value: f64 = value.parse().unwrap();
            match name {
                "temp" => celsius = value,
                "ac" => analysis = Analysis::SmallSignal(value),
                "noise" => analysis = Analysis::Noise(value),
                source => sources.push((source, value)),
            }
        }
        let mut circuit = Circuit::at(deck, celsius);
        for (source, value) in sources {
            assert!(circuit.set(source, "dc", value).unwrap(), "no source {source}");
        }
        let at = circuit.solve();
        let expected: Vec<f64> = expected.split_whitespace().map(|v| v.parse().unwrap()).collect();
        let probes: Vec<&str> = probes.split_whitespace().collect();
        assert_eq!(probes.len(), expected.len(), "{line}");
        for (text, expected) in probes.into_iter().zip(expected) {
            let actual = probe(&circuit, &at, analysis, text);
            let floor = if matches!(analysis, Analysis::Noise(_)) { 0.0 } else { FLOOR };
            let error = ((actual - expected).abs() - floor).max(0.0) / expected.abs().max(1e-30);
            worst = worst.max(error);
            if error.is_nan() || error > tolerance {
                failures.push(format!(
                    "{settings}: {text} = {actual:.7e}, ngspice {expected:.7e} ({error:.1e})"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    assert!(worst > 0.0, "the deck compared nothing");
}

macro_rules! references {
    ($($name:ident: $tolerance:expr,)*) => {
        $(
            #[test]
            fn $name() {
                compare(include_str!(concat!("decks/", stringify!($name), ".cir")), $tolerance);
            }
        )*
    };
}

references! {
    resistor: TOLERANCE,
    storage: TOLERANCE,
    controlled: TOLERANCE,
    diode: TOLERANCE,
    diode_side: TOLERANCE,
    npn: TOLERANCE,
    npn_charge: TOLERANCE,
    npn_quasi: TOLERANCE,
    npn_laws: TOLERANCE,
    pnp: TOLERANCE,
    jfet: TOLERANCE,
    parker: TOLERANCE,
    parker_p: TOLERANCE,
    mesfet: TOLERANCE,
    mesfet_noise: TOLERANCE,
    mos: TOLERANCE,
    mos_charge: TOLERANCE,
    mos_junction: TOLERANCE,
    mos_level2: TOLERANCE,
    mos_level2_forward: TOLERANCE,
    mos_level3: TOLERANCE,
    mos_level6: TOLERANCE,
    mos_level9: TOLERANCE,
    mos_level_noise: TOLERANCE,
    vdmos: TOLERANCE,
    vdmos_charge: TOLERANCE,
    vdmos_heat: TOLERANCE,
    vdmos_noise: TOLERANCE,
    vbic: VBIC_TOLERANCE,
    vbic_pnp: VBIC_TOLERANCE,
    vbic_phase: VBIC_TOLERANCE,
    vbic_noise: VBIC_TOLERANCE,
    vbic_heat: VBIC_TOLERANCE,
    noise: TOLERANCE,
    noise_laws: TOLERANCE,
}
