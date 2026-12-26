//! Tests of the shared circuits themselves: a settled transient analysis has to
//! give their answers.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{Case, Harmonic, Settled, case, cases, settle};
use ohmic_results::{Quantity, Table, TableInfo, Variable};

/// What to print for the nonlinear circuits: signals and highest harmonic.
const STORED: [(&str, &[&str], u32); 8] = [
    ("rectifier", &["v(out)", "i(v1)"], 8),
    ("clipper", &["v(out)", "i(v1)"], 9),
    ("mos_amplifier", &["v(out)", "i(vdd)"], 8),
    ("bipolar_amplifier", &["v(c)", "v(e)"], 8),
    ("diode_mixer", &["v(out)"], 31),
    ("lc_oscillator", &["v(a)", "v(s)"], 8),
    ("ring_oscillator", &["v(a)", "i(vdd)"], 8),
    ("van_der_pol", &["v(v)"], 5),
];

/// The common period of the two tones of the diode mixer, and its time to settle.
fn common_period(name: &str) -> Option<(f64, f64)> {
    (name == "diode_mixer").then_some((1e6, 3e-6))
}

fn settled(case: &Case, signals: &[&str], steps: u32, highest: u32) -> Settled {
    // A period of the mixer has ten of the first tone.
    let steps = if case.name == "diode_mixer" { 10 * steps } else { steps };
    settle(case, signals, steps, highest, common_period(case.name))
}

#[test]
fn settled_transients_agree() {
    for case in cases().iter().filter(|case| case.shooting().is_some()) {
        let signals: Vec<&str> = case.signals.iter().map(|(name, _)| *name).collect();
        let found = settled(case, &signals, 1000, 8);
        let shift = (found.frequency / case.frequencies[0] - 1.0).abs();
        assert!(shift < 2e-4, "{}: {} Hz", case.name, found.frequency);
        for (signal, amplitudes) in signals.iter().zip(&found.signals) {
            let harmonics = (0..).zip(amplitudes);
            let harmonics: Vec<Harmonic> =
                harmonics.map(|(k, &amplitude)| Harmonic { product: [k, 0], amplitude }).collect();
            case.check(signal, &harmonics, 1e-3);
        }
    }
}

/// The mixer settles to the period of 1 MHz that its two tones share.
#[test]
fn the_products_of_the_mixer_are_harmonics_of_the_common_frequency() {
    let case = case("diode_mixer");
    let found = settled(&case, &["v(out)"], 200, 31);
    let harmonics = case.signals[0].1.iter().map(|harmonic| {
        let [a, b] = harmonic.product;
        Harmonic { amplitude: found.signals[0][(10 * a + 11 * b) as usize], ..*harmonic }
    });
    case.check("v(out)", &harmonics.collect::<Vec<_>>(), 1e-3);
}

/// A table with the answer of a case, scaled by `factor`.
fn answer(case: &Case, factor: f64) -> Table {
    let pairs = |value: &Harmonic| [value.amplitude.re * factor, value.amplitude.im * factor];
    let variable = |name: &str, quantity| Variable { name: name.to_owned(), quantity };
    let mut variables = vec![variable("frequency", Quantity::Frequency)];
    let products = &case.signals[0].1;
    let mut columns: Vec<Vec<f64>> =
        vec![products.iter().flat_map(|value| [case.frequency(value.product), 0.0]).collect()];
    for (signal, harmonics) in &case.signals {
        variables.push(variable(signal, Quantity::Voltage));
        columns.push(harmonics.iter().flat_map(pairs).collect());
    }
    Table {
        info: TableInfo { analysis: "hb", title: String::new(), complex: true, variables },
        columns,
        complete: true,
    }
}

#[test]
fn the_check_accepts_the_answers() {
    for case in cases() {
        case.check_table(&answer(&case, 1.0), 1e-9);
    }
}

#[test]
#[should_panic(expected = "of the largest")]
fn the_check_finds_a_wrong_amplitude() {
    let case = case("multiplier");
    case.check_table(&answer(&case, 1.01), 1e-3);
}

/// Goes away with the first method; the other one keeps its half.
#[test]
fn methods_that_do_not_exist_yet_say_so() {
    let case = case("rc_filter");
    let error = |spec| case.run(&spec).err().unwrap().to_string();
    assert!(error(case.shooting().unwrap()).contains("`.pss` is not supported yet"));
    assert!(error(case.balance().unwrap()).contains("`.hb` is not supported yet"));
}

#[test]
#[ignore = "prints the contents of tests/common/references.rs"]
#[allow(clippy::print_stdout, reason = "the output is the purpose")]
fn print_references() {
    for (name, signals, highest) in STORED {
        let case = case(name);
        let [coarse, fine] = [2000, 4000].map(|steps| settled(&case, signals, steps, highest));
        let mut uncertainty = (coarse.frequency / fine.frequency - 1.0).abs();
        for (coarse, fine) in coarse.signals.iter().zip(&fine.signals) {
            let largest = fine[1..].iter().map(|value| value.norm()).fold(0.0, f64::max);
            let errors = coarse.iter().zip(fine).map(|(a, b)| (a - b).norm() / largest);
            uncertainty = errors.fold(uncertainty, f64::max);
        }
        println!("pub const {}: Stored = Stored {{", name.to_uppercase());
        println!("    frequency: {:?},", fine.frequency);
        println!("    uncertainty: {uncertainty:.1e},\n    signals: &[");
        for (signal, values) in signals.iter().zip(&fine.signals) {
            println!("        (\"{signal}\", &[");
            values.iter().for_each(|v| println!("            ({:.8e}, {:.8e}),", v.re, v.im));
            println!("        ]),");
        }
        println!("    ],\n}};\n");
    }
}
