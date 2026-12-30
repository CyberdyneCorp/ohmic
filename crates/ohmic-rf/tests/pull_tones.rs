//! Load-pull with two tones, and tuners from files: against products calculated by
//! hand, a transient analysis over an exact number of periods, and loads of elements.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![allow(dead_code, reason = "each test uses a part of the common code")]

mod common;

use std::f64::consts::TAU;
use std::fmt::Write;
use std::path::PathBuf;

use common::{Case, settle};
use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};
use ohmic_device::{AnalysisSpec, UnknownKind};
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_rf::balance::pull::{Figures, Goal, Pulled, solve};

fn pull_in(folder: &str, netlist: &str) -> SimResult<Pulled> {
    let loaded =
        ohmic_circuit::load(PathBuf::from(folder).join("test.cir"), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let deck = loaded.deck.unwrap();
    let AnalysisSpec::LoadPull(request) = &deck.analyses[0] else { panic!("no load-pull") };
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    solve(
        &deck.circuit,
        request,
        &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel },
    )
}

fn pull(netlist: &str) -> Pulled {
    pull_in("", netlist).unwrap()
}

fn tables(netlist: &str) -> Vec<Table> {
    let deck = ohmic_circuit::load("test.cir".into(), netlist.to_owned(), &[]).deck.unwrap();
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    ohmic_rf::run(&deck.circuit, &deck.analyses[0], &mut run).unwrap();
    sink.into_tables()
}

fn impedance(reflection: Complex64) -> Complex64 {
    50.0 * (1.0 + reflection) / (1.0 - reflection)
}

fn close(value: f64, expected: f64, tolerance: f64) {
    let error = (value - expected).abs();
    assert!(error <= tolerance * expected.abs(), "{value:e} is not {expected:e}");
}

/// The mean power of a current in an impedance.
fn power(current: f64, load: Complex64) -> f64 {
    0.5 * current * current * load.re
}

fn products(figures: &Figures) -> ([f64; 2], &[[f64; 2]]) {
    let found = figures.intermodulation.as_ref().unwrap();
    (found.tones, &found.products)
}

/// The products of `g1 v + g3 v^3 + g5 v^5` for two sines of the amplitude `a` follow
/// from the binomial theorem (S. A. Maas, "Nonlinear Microwave and RF Circuits", 2nd ed.,
/// 2003, section 4.1): those next to the tones do not depend on the load, but their
/// power does.
#[test]
fn the_products_of_a_power_series_are_those_of_the_formula() {
    let (g1, g3, g5) = (0.02, -0.004, 0.001);
    let deck = format!(
        "power series
V1 in 0 portnum 1 z0 50 pwr 10m freq 1g
Rin in 0 50
B1 0 out i={g1}*v(in)+({g3})*v(in)**3+{g5}*v(in)**5
Vdd d 0 5
Rd d 0 50
Vl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 3 0 0.6 4 0 270 fund=1g f2=1.01g harmonics=5 search=0"
    );
    let found = pull(&deck);
    // Each tone has 5 mW to give.
    close(found.available.unwrap(), 10e-3, 1e-9);
    let a = (2.0_f64 * 50.0 * 5e-3).sqrt();
    let tone = g1 * a + 9.0 / 4.0 * g3 * a.powi(3) + 25.0 / 4.0 * g5 * a.powi(5);
    let third = 3.0 / 4.0 * g3 * a.powi(3) + 25.0 / 8.0 * g5 * a.powi(5);
    let fifth = 5.0 / 8.0 * g5 * a.powi(5);
    assert_eq!(found.points.len(), 9);
    for (_, reading) in &found.points {
        let load = impedance(reading.reflection);
        let figures = &reading.figures;
        let (tones, products) = products(figures);
        close(tones[0], power(tone, load), 1e-7);
        close(tones[1], power(tone, load), 1e-7);
        close(figures.output, 2.0 * power(tone, load), 1e-7);
        close(figures.input.unwrap(), 10e-3, 1e-7);
        for (pair, current) in products.iter().zip([third, fifth]) {
            pair.iter().for_each(|&found| close(found, power(current, load), 1e-6));
        }
        let ratio = (tone / third).powi(2);
        close(figures.value(Goal::ThirdOrder).unwrap(), ratio, 1e-6);
        let found = figures.intermodulation.as_ref().unwrap();
        close(found.intercept().unwrap(), power(tone, load) * ratio.sqrt(), 1e-6);
    }
}

/// The load at the difference and at the second harmonics makes products of the third
/// order, too, where the output acts back: `k v v(out)` mixes the products of `g2 v^2`
/// down again. They differ below and above the tones once these loads are reactive.
#[test]
fn loads_far_from_the_tones_change_the_third_order() {
    let (g1, g2, k) = (0.02, 0.002, 1e-5);
    let a = (2.0_f64 * 50.0 * 5e-3).sqrt();
    let polar = |size: f64, degrees: f64| Complex64::from_polar(size, f64::to_radians(degrees));
    for (difference, second) in [([0.0, 0.0], [0.0, 0.0]), ([0.7, 60.0], [0.5, -100.0])] {
        let deck = format!(
            "reaction of the output
V1 in 0 portnum 1 z0 50 pwr 10m freq 1g
Rin in 0 50
B1 0 out i={g1}*v(in)+{g2}*v(in)**2+{k}*v(in)*v(out)
Vl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 1 0.3 0.3 1 40 40 fund=1g f2=1.01g harmonics=4 search=0
+ gamma0=({},{}) gamma2=({},{})",
            difference[0], difference[1], second[0], second[1]
        );
        let found = pull(&deck);
        let load = impedance(polar(0.3, 40.0));
        // `k v v(out)` with the tones themselves in `v(out)` adds to `g2 v^2`.
        let square = a * a * impedance(polar(difference[0], difference[1]));
        let at_difference = (g2 + k * g1 * load.re) * square;
        let square = 0.5 * a * a * impedance(polar(second[0], second[1]));
        let at_second = (g2 + k * g1 * load) * square;
        let below = 0.5 * k * a * (at_difference.conj() + at_second);
        let above = 0.5 * k * a * (at_difference + at_second);
        let (_, products) = products(&found.points[0].1.figures);
        // What the formula leaves out has another factor `k a |Z|`.
        close(products[0][0], power(below.norm(), load), 1e-3);
        close(products[0][1], power(above.norm(), load), 1e-3);
        let is_reactive = difference[0] > 0.0;
        assert_eq!((products[0][0] / products[0][1] - 1.0).abs() > 0.1, is_reactive);
    }
}

const BIPOLAR: &str = "C1 in b 100p
Lb b bb 100n
Vbb bb 0 0.78
Vcc vcc 0 5
Lc vcc c 100n
C2 c out 100p
Q1 c b 0 qn
.model qn npn(is=5e-16 bf=120 vaf=60 rb=3 rc=1 re=0.3 cje=1.5p cjc=0.6p tf=8p itf=0.3
+ xtf=2 ikf=0.3 tr=1n)
";

/// Tones of 1 and 1.1 GHz repeat together after 10 ns.
#[test]
fn a_bipolar_amplifier_agrees_with_a_transient_analysis() {
    let deck = format!(
        "bipolar\n{BIPOLAR}V1 in 0 portnum 1 z0 50 pwr 0.2m freq 1g\nVl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 1 0 0 1 0 0 fund=1g f2=1.1g harmonics=10 search=0"
    );
    let found = pull(&deck);
    let (tones, products) = products(&found.points[0].1.figures);

    // The amplitude of the port behind its impedance, for a peak power of 0.2 mW.
    let second = (4.0_f64 * 50.0 * 0.2e-3).sqrt();
    let deck = format!(
        "bipolar\n{BIPOLAR}V1 in t portnum 1 z0 50 pwr 0.2m freq 1g\nV2 t 0 sin(0 {second} 1.1g)
Rl out 0 50\n.end\n"
    );
    let case = Case::unknown("two tones", deck);
    let settled = settle(&case, &["v(out)"], 4000, 13, Some((100e6, 200e-9)));
    let power = |k: usize| settled.signals[0][k].norm_sqr() / 100.0;
    for (found, expected, tolerance) in [
        (tones, [power(10), power(11)], 1.5e-4),
        (products[0], [power(9), power(12)], 2e-3),
        (products[1], [power(8), power(13)], 1e-2),
    ] {
        close(found[0], expected[0], tolerance);
        close(found[1], expected[1], tolerance);
    }
}

/// The S-parameters of a resistor and a coil at every multiple of 0.1 GHz up to `highest`,
/// for 75 ohms.
fn tuner_file(name: &str, (resistance, inductance): (f64, f64), highest: u32) -> String {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let mut text = "! a tuner\n# MHz S RI R 75\n".to_owned();
    for step in 1..=highest {
        let frequency = 100.0 * f64::from(step);
        let load = Complex64::new(resistance, TAU * 1e6 * frequency * inductance);
        let value = (load - 75.0) / (load + 75.0);
        writeln!(text, "{frequency} {:e} {:e}", value.re, value.im).unwrap();
    }
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), text).unwrap();
    folder.to_string_lossy().into_owned()
}

/// The powers in a load of elements at both tones and at the products next to them.
fn with_elements((resistance, inductance): (f64, f64)) -> Vec<f64> {
    let second = (4.0_f64 * 50.0 * 0.2e-3).sqrt();
    let deck = format!(
        "elements\n{BIPOLAR}V1 in t portnum 1 z0 50 pwr 0.2m freq 1g\nV2 t 0 sin(0 {second} 1.1g)
Rl out x {resistance}\nLl x 0 {inductance}\n.hb 1g 6 f2=1.1g"
    );
    let deck = ohmic_circuit::load("test.cir".into(), deck, &[]).deck.unwrap();
    let AnalysisSpec::HarmonicBalance(request) = &deck.analyses[0] else { panic!() };
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let spectrum = ohmic_rf::balance::solve(&deck.circuit, request, &mut run).unwrap().spectrum;
    let unknowns = &deck.circuit.topology.unknowns;
    let coil = unknowns.iter().position(|u| u.kind == UnknownKind::Current && u.name == "ll");
    let power = |product: [i32; 2]| {
        let at = spectrum.products.iter().position(|&own| own == product).unwrap();
        0.5 * resistance * spectrum.amplitudes[at][coil.unwrap()].norm_sqr()
    };
    [[1, 0], [0, 1], [2, -1], [-1, 2]].map(power).to_vec()
}

/// Positions of a tuner, whose files say everything about the load.
#[test]
fn a_measured_tuner_is_a_load_of_elements() {
    let loads = [(60.0, 3e-9), (25.0, 1e-9)];
    let folder = tuner_file("First.s1p", loads[0], 120);
    tuner_file("second.s1p", loads[1], 120);
    let deck = format!(
        "tuner\n{BIPOLAR}V1 in 0 portnum 1 z0 50 pwr 0.2m freq 1g\nVl out 0 portnum 2 z0 50
.loadpull Vl V1 files=(first.s1p,\"second.s1p\") fund=1g f2=1.1g harmonics=6"
    );
    let found = pull_in(&folder, &deck).unwrap();
    assert_eq!((found.size, found.points.len()), (2, 2));
    for ((number, reading), load) in found.points.iter().zip(loads) {
        let (tones, products) = products(&reading.figures);
        let found = [tones, products[0]].concat();
        for (found, expected) in found.iter().zip(with_elements(load)) {
            close(*found, expected, 1e-6);
        }
        assert!(reading.reflection.norm() < 0.6, "{number}");
    }
    assert!(found.optima.iter().all(|best| !best.is_at_edge));
}

/// On a grid the file counts for all products but those next to the tones.
#[test]
fn a_file_says_what_the_load_is_away_from_the_tones() {
    let load = (60.0, 3e-9);
    let folder = tuner_file("grid.s1p", load, 120);
    let near = |frequency: f64| {
        let load = Complex64::new(load.0, TAU * frequency * load.1);
        (load - 50.0) / (load + 50.0)
    };
    let statement = |tuner: &str, place: Complex64| {
        format!(
            "tuner\n{BIPOLAR}V1 in 0 portnum 1 z0 50 pwr 0.2m freq 1g\nVl out 0 portnum 2 z0 50
.loadpull Vl V1 rect 1 {0} {0} 1 {1} {1} fund=1g harmonics=6 {tuner} search=0",
            place.re, place.im
        )
    };
    let with_file = pull_in(&folder, &statement("tuner=grid.s1p", near(1e9))).unwrap();
    let fixed: String = (2..=6)
        .map(|k| {
            let value = near(1e9 * f64::from(k));
            format!("gamma{k}=({},{}) ", value.norm(), value.arg().to_degrees())
        })
        .collect();
    let by_hand = pull(&statement(&fixed, near(1e9)));
    let output = |found: &Pulled| found.points[0].1.figures.output;
    close(output(&with_file), output(&by_hand), 1e-9);
    let without = pull(&statement("", near(1e9)));
    assert!((output(&without) / output(&by_hand) - 1.0).abs() > 1e-3);
}

#[test]
fn the_tables_have_the_products_of_two_tones() {
    let deck = "cubic
V1 in 0 portnum 1 z0 50 pwr 10m freq 1g
Rin in 0 50
B1 0 out i=0.02*v(in)-0.002*v(in)**3
Vl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 2 0 0.5 4 0 270 fund=1g f2=0.99g level2=-6 harmonics=2 order=3";
    let [points, best] = tables(deck).try_into().unwrap();
    let names: Vec<&str> = points.info.variables.iter().map(|v| v.name.as_str()).collect();
    let added = ["plow_dbm", "phigh_dbm", "im3low_dbm", "im3high_dbm", "im3", "oip3_dbm", "error"];
    assert!(names.ends_with(&added), "{names:?}");
    let column = |table: &Table, name: &str| {
        let at = table.info.variables.iter().position(|variable| variable.name == name);
        table.columns[at.unwrap_or_else(|| panic!("no column {name}"))].clone()
    };
    let at = |name: &str| column(&points, name)[0];
    // The lower tone is the second, 6 dB below the first but for the compression.
    assert!((at("phigh_dbm") - at("plow_dbm") - 6.0).abs() < 0.5);
    // `2 f1 - f2` has the stronger tone twice and lies above.
    assert!((at("im3high_dbm") - at("im3low_dbm") - 6.0).abs() < 0.05);
    let mean = 5.0 * (10f64.powf(at("plow_dbm") / 10.0) + 10f64.powf(at("phigh_dbm") / 10.0));
    let mean = 10.0 * (mean / 10.0).log10();
    assert!((at("im3") - (at("im3high_dbm") - mean)).abs() < 1e-9);
    assert!((at("oip3_dbm") - (mean - 0.5 * at("im3"))).abs() < 1e-9);
    close(column(&best, "frequency2")[0], 0.99e9, 1e-12);
    let least = column(&points, "im3").into_iter().fold(f64::INFINITY, f64::min);
    assert!(column(&best, "im3_min")[0] <= least + 1e-5);
}

/// Without a source port the second tone comes from the circuit.
#[test]
fn a_second_tone_needs_a_source() {
    let deck = |second: &str| {
        format!(
            "sources of the circuit\nI1 0 out sin(0 10m 1g)\n{second}Vl out 0 portnum 2 z0 50
.loadpull Vl polar 1 0 0 1 0 0 fund=1g f2=1.1g harmonics=3"
        )
    };
    let error = pull_in("", &deck("")).unwrap_err().to_string();
    assert!(error.contains("nothing in the circuit follows the second tone"), "{error}");
    let found = pull(&deck("I2 0 out sin(0 5m 1.1g)\n"));
    let (tones, _) = products(&found.points[0].1.figures);
    close(tones[0], 0.5 * 1e-4 * 50.0, 1e-9);
    close(tones[1], 0.5 * 25e-6 * 50.0, 1e-9);
}
