//! Small signals around a steady state: against formulas of an ideal mixer, `.ac` for a circuit at
//! rest, `.pnoise`, which finds its gain by shooting, and small tones in a transient analysis.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::CancelToken;
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_results::{MemorySink, Run, Silent, Table};

fn compile(netlist: &str) -> (Circuit, Vec<AnalysisSpec>) {
    let text = format!("test\n{netlist}\n.end\n");
    let loaded = ohmic_circuit::load("test.cir".into(), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let deck = loaded.deck.unwrap();
    (deck.circuit, deck.analyses)
}

/// The tables of the only analysis of a netlist.
fn tables(netlist: &str) -> Vec<Table> {
    let (mut circuit, analyses) = compile(netlist);
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    if ohmic_rf::handles(&analyses[0]) {
        ohmic_rf::run(&circuit, &analyses[0], &mut run).unwrap();
    } else {
        ohmic_engine::run(&mut circuit, &analyses[0], &mut run).unwrap();
    }
    sink.into_tables()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let mut variables = table.info.variables.iter();
    let at = variables.position(|variable| variable.name == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name}"))]
}

/// The complex values of a column.
fn phasors(table: &Table, name: &str) -> Vec<Complex64> {
    let pairs = column(table, name).as_chunks::<2>().0;
    pairs.iter().map(|&[re, im]| Complex64::new(re, im)).collect()
}

fn assert_same(found: &[Complex64], expected: &[Complex64], allowed: f64, name: &str) {
    assert_eq!(found.len(), expected.len());
    let size = expected.iter().map(|value| value.norm()).fold(0.0, f64::max);
    for (found, expected) in found.iter().zip(expected) {
        let error = (found - expected).norm();
        assert!(error <= allowed * size, "{name}: {found} is not {expected}, {error:e}");
    }
}

/// A pole at the input and a product with `2 sin(w (t - 13 ns))`. A signal beside the fundamental
/// comes out beside zero with half the size of the pump, and with its phase.
#[test]
fn an_ideal_mixer_follows_its_formula() {
    let circuit = "V1 in 0 ac 1\nR1 in a 1k\nC1 a 0 100p\nVlo lo 0 sin(0 2 10meg 13n)\n\
                   B1 out 0 v=v(a)*v(lo)\nR2 out 0 1k\n";
    let sweep = "dec 3 1k 1meg fund=10meg harmonics=2";
    let pole = |f: f64| 1.0 / Complex64::new(1.0, TAU * f * 1e3 * 100e-12);
    let turn = TAU * 10e6 * 13e-9;
    // From above the fundamental, with `e^(-j w t)` of the pump, and from below it.
    for (input, side) in [(1, 1.0), (-1, -1.0)] {
        let pump = Complex64::new(0.0, side) * Complex64::cis(side * turn);
        let response = tables(&format!("{circuit}.pac {sweep} input={input}"));
        let transfer = tables(&format!("{circuit}.pxf v(out) {sweep} input={input}"));
        let names = |tables: &[Table]| tables.iter().map(|t| t.info.analysis).collect::<Vec<_>>();
        assert_eq!(names(&response), ["pac", "pacharm", "pacinfo"]);
        assert_eq!(names(&transfer), ["pxf", "pxfharm", "pxfinfo"]);
        let offsets = phasors(&response[0], "frequency");
        let expected: Vec<Complex64> =
            offsets.iter().map(|f| pump * pole(f.re + side * 10e6)).collect();
        assert_same(&phasors(&response[0], "v(out)"), &expected, 1e-9, "pac");
        assert_same(&phasors(&transfer[0], "tf_v1"), &expected, 1e-9, "pxf");
        // The error is known, and there is none.
        assert!(column(&response[2], "error")[0] < 1e-9 && column(&transfer[2], "error")[0] < 1e-9);
    }
    // Every product has rows of its own: those at -20, -10, 0, 10 and 20 MHz.
    let all = &tables(&format!("{circuit}.pac {sweep} input=1"))[1];
    let count = all.rows() / 5;
    let places = phasors(all, "sweep(frequency)");
    let found: Vec<f64> = places.iter().step_by(count).map(|f| f.re / 1e6).collect();
    assert_eq!(found, [-20.0, -10.0, 0.0, 10.0, 20.0]);
    let out = phasors(all, "v(out)");
    assert!(
        out[count].norm() < 1e-12 && (out[4 * count].norm() - out[2 * count].norm()).abs() < 1e-12
    );
}

const AMPLIFIER: &str = "Rb vcc b 100k\nR1 in s 1k\nC1 s b 10n\nQ1 c b e fast\n\
    .model fast npn(is=1f bf=100 vaf=50 rb=50 cje=1p cjc=0.5p tf=0.3n)\n\
    Rc vcc c 1k\nRe e 0 100\nCe e 0 1n\nT1 c 0 d 0 z0=75 td=2n\nRd d 0 1k\n";

/// The only source that changes is apart, so the amplifier is at rest: `.ac` knows it.
#[test]
fn a_circuit_at_rest_has_the_response_of_ac() {
    let rest = "Vlo lo 0 sin(0 1 10meg)\nR9 lo 0 1k\n";
    let sweep = "dec 2 1k 100meg";
    let circuit = |input: &str, supply: &str| {
        format!(".options reltol=1e-9\nVin in 0 {input}\nVcc vcc 0 5 {supply}\n{AMPLIFIER}{rest}")
    };
    let steady = "fund=10meg harmonics=3";
    let transfer = &tables(&format!("{}.pxf v(d) {sweep} {steady}", circuit("0", "")))[0];
    for (source, input, supply) in [("tf_vin", "ac 1", ""), ("tf_vcc", "0", "ac 1")] {
        let circuit = circuit(input, supply);
        let expected = &tables(&format!("{circuit}.ac {sweep}"))[0];
        let found = &tables(&format!("{circuit}.pac {sweep} {steady}"))[0];
        for name in ["v(d)", "v(e)", "v(b)", "i(vcc)"] {
            assert_same(&phasors(found, name), &phasors(expected, name), 1e-7, name);
        }
        assert_same(&phasors(transfer, source), &phasors(expected, "v(d)"), 1e-7, source);
    }
}

/// A diode that a pump switches, with a bias and charges.
const MIXER: &str = "R1 in a 50\nVlo lo 0 sin(0 0.5 10meg)\nR2 lo a 100\nVb b 0 0.3 RIPPLE\nR3 b a 1k\n\
    D1 a out dm\n.model dm d(is=10n n=1.05 cjo=20p tt=1n rs=5)\nR4 out 0 200\nC4 out 0 50p\n";

/// The gain of `.pnoise` comes from the transposed equations of shooting.
#[test]
fn the_gain_is_that_of_the_noise_analysis() {
    let mixer = MIXER.replace("RIPPLE", "");
    let sweep = "dec 1 10k 1meg fund=10meg";
    let circuit = format!("Vin in 0 0\n{mixer}");
    let shot = &tables(&format!(
        "{circuit}.options reltol=1e-5\n.pnoise v(out) Vin {sweep} points=800 input=1"
    ))[0];
    let gain = column(shot, "onoise_spectrum").iter().zip(column(shot, "inoise_spectrum"));
    let found = &tables(&format!("{circuit}.pxf v(out) {sweep} harmonics=20 input=1"))[0];
    for (found, (output, input)) in phasors(found, "tf_vin").iter().zip(gain) {
        let expected = output / input;
        assert!((found.norm() / expected - 1.0).abs() < 1e-3, "{} not {expected}", found.norm());
    }
}

/// The amplitudes of a signal that repeats after 1 us at whole multiples of 1 MHz.
fn amplitude(table: &Table, name: &str, multiple: i32) -> Complex64 {
    const PERIOD: f64 = 1e-6;
    let (times, values) = (column(table, "time"), column(table, name));
    let start = times[times.len() - 1] - PERIOD;
    let first = times.partition_point(|&time| time <= start);
    let share = (start - times[first - 1]) / (times[first] - times[first - 1]);
    let before = values[first - 1] + share * (values[first] - values[first - 1]);
    let own = times[first..].iter().copied().zip(values[first..].iter().copied());
    let points: Vec<(f64, f64)> = std::iter::once((start, before)).chain(own).collect();
    let turned = |(time, value): (f64, f64)| {
        value * Complex64::cis(-TAU * f64::from(multiple) * (time / PERIOD).fract())
    };
    let piece =
        |pair: &[(f64, f64)]| (pair[1].0 - pair[0].0) * 0.5 * (turned(pair[0]) + turned(pair[1]));
    2.0 * points.windows(2).map(piece).sum::<Complex64>() / PERIOD
}

/// A tone of 0.2 mV in a transient analysis, at the input 1 MHz above the pump and on the bias at 1 MHz.
#[test]
fn small_tones_in_a_transient_analysis_get_as_far() {
    const SIZE: f64 = 2e-4;
    let steady = "lin 1 1meg 1meg fund=10meg harmonics=20";
    let transient = ".options reltol=1e-6 vntol=1e-9 abstol=1e-14\n.tran 0.1n 4u 2.9u 0.1n";
    for (is_input, input, tone) in
        [(true, 1, "sin(0 0.2m 11meg)"), (false, 0, "sin(0.3 0.2m 1meg)")]
    {
        let circuit = |signal: &str, ripple: &str| {
            let mixer = MIXER.replace("Vb b 0 0.3 RIPPLE", &format!("Vb b 0 {ripple}"));
            format!("Vin in 0 {signal}\n{mixer}")
        };
        let (small, large) = if is_input {
            (circuit("ac 1", "0.3"), circuit(tone, "0.3"))
        } else {
            (circuit("0", "0.3 ac 1"), circuit("0", tone))
        };
        let settled = &tables(&format!("{large}{transient}"))[0];
        // At 1 MHz, and at 11 and 9 MHz, of which the latter is the image of -9 MHz.
        for (harmonic, multiple) in [(0, 1), (1, 11), (-1, -9)] {
            let table =
                &tables(&format!("{small}.pac {steady} input={input} harmonic={harmonic}"))[0];
            // The tone is a sine, `-j` as an amplitude.
            let found = phasors(table, "v(out)")[0] * Complex64::new(0.0, -SIZE);
            let expected = amplitude(settled, "v(out)", multiple);
            let error = (found - expected).norm() / expected.norm();
            assert!(error < 2e-3, "{input}, {harmonic}: {found} is not {expected}, {error:e}");
        }
    }
}

/// With a second tone, a multiplier brings a signal beside `f1 + f2` down to the offset.
#[test]
fn two_tones_convert_in_two_steps() {
    let circuit = "V1 in 0 ac 1\nV2 a 0 sin(0 1 10meg)\nV3 b 0 sin(0 1 7meg)\n\
                   B1 out 0 v=v(in)*v(a)*v(b)\nR1 out 0 1k\n";
    let steady = "lin 1 1k 1k fund=10meg f2=7meg harmonics=2 order=3 input=1 input2=1";
    // `sin a sin b` has `(cos(a - b) - cos(a + b)) / 2`, so `e^(-j (a + b))` counts -1/4.
    let expected = [Complex64::new(-0.25, 0.0)];
    let response = &tables(&format!("{circuit}.pac {steady}"))[0];
    assert_same(&phasors(response, "v(out)"), &expected, 1e-9, "pac");
    let transfer = &tables(&format!("{circuit}.pxf v(out) {steady}"))[0];
    assert_same(&phasors(transfer, "tf_v1"), &expected, 1e-9, "pxf");
}
