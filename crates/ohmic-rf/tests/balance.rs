//! Harmonic balance against formulas and settled transient analyses.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use std::f64::consts::TAU;

use common::{Harmonic, case, cases, unknown};
use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, BalanceRequest, Circuit};
use ohmic_results::{MemorySink, Observer, Progress, Run, Silent, Table};
use ohmic_rf::balance::{Balanced, solve};

/// The largest error of any stored harmonic, relative to the largest amplitude.
/// The settings are those of the `.hb` statements in the netlists.
const ALLOWED: [(&str, f64); 13] = [
    ("rc_filter", 1e-12),
    ("rlc_filter", 1e-12),
    ("square_rc", 1e-12),
    ("two_tone_filter", 1e-12),
    ("multiplier", 1e-12),
    ("van_der_pol", 1e-6),
    ("rectifier", 2e-5),
    ("clipper", 3e-4),
    ("mos_amplifier", 1e-4),
    ("bipolar_amplifier", 1e-6),
    ("diode_mixer", 1e-4),
    ("lc_oscillator", 2e-3),
    ("ring_oscillator", 1e-4),
];

fn load(netlist: &str) -> (Circuit, BalanceRequest) {
    let loaded = ohmic_circuit::load("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let deck = loaded.deck.unwrap();
    let request = deck.analyses.into_iter().find_map(|spec| match spec {
        AnalysisSpec::HarmonicBalance(request) => Some(request),
        _ => None,
    });
    (deck.circuit, request.unwrap())
}

fn request(name: &str) -> (Circuit, BalanceRequest) {
    let case = case(name);
    let Some(AnalysisSpec::HarmonicBalance(request)) = case.balance() else {
        panic!("{name} has no `.hb`")
    };
    (case.compile().0, request)
}

fn find(circuit: &Circuit, request: &BalanceRequest) -> SimResult<Balanced> {
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    solve(circuit, request, &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel })
}

/// The same with another number of harmonics of the only tone.
fn with_harmonics(circuit: &Circuit, request: &BalanceRequest, harmonics: u32) -> Balanced {
    let mut request = request.clone();
    request.tones[0].harmonics = harmonics;
    find(circuit, &request).unwrap()
}

fn error_of(netlist: &str) -> String {
    let (circuit, request) = load(netlist);
    find(&circuit, &request).unwrap_err().to_string()
}

/// The largest difference of the amplitudes that both have, for one unknown.
fn difference(a: &Balanced, b: &Balanced, unknown: usize) -> f64 {
    let pairs = a.spectrum.amplitudes.iter().zip(&b.spectrum.amplitudes);
    pairs.map(|(a, b)| (a[unknown] - b[unknown]).norm()).fold(0.0, f64::max)
}

#[test]
fn every_circuit_has_its_known_answer() {
    assert_eq!(cases().len(), ALLOWED.len());
    for (name, allowed) in ALLOWED {
        let case = case(name);
        let tables = case.run(&case.balance().unwrap()).unwrap();
        let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
        let expected: &[&str] = if case.frequencies.len() == 2 {
            &["hb", "hberror"]
        } else {
            &["hb", "hbtime", "hberror"]
        };
        assert_eq!(names, expected, "{name}");
        case.check_table(&tables[0], allowed);
    }
}

/// The frequency of an oscillator is found much more exactly than it is given.
#[test]
fn oscillators_find_their_frequency() {
    for (name, allowed) in
        [("van_der_pol", 1e-9), ("lc_oscillator", 5e-5), ("ring_oscillator", 1e-5)]
    {
        let (circuit, request) = request(name);
        let found = find(&circuit, &request).unwrap().spectrum.frequencies[1];
        let error = found / case(name).frequencies[0] - 1.0;
        assert!(error.abs() < allowed, "{name}: {error:e}");
    }
}

/// With a cubic conductance of `-a + b v^2`, the amplitude is `sqrt(4 a / 3 b)`
/// and the frequency that of the resonance, up to terms in `1 / Q^2`. The quality
/// is 10000, so that a transient analysis would have to run for 10^5 periods.
#[test]
fn an_oscillator_of_high_quality_is_found() {
    let (circuit, request) = load(
        "High quality\nC1 v 0 1n\nL1 v 0 1u\nR1 v 0 316.2k\n\
         B1 v 0 i=-6.3251106894370655e-6*v(v)+7.906388361796332e-7*v(v)^3\n.hb 5meg 9 osc=v\n.end\n",
    );
    let found = find(&circuit, &request).unwrap().spectrum;
    let resonance = 1.0 / (TAU * (1e-9_f64 * 1e-6).sqrt());
    assert!((found.frequencies[1] / resonance - 1.0).abs() < 1e-8);
    let conductance: f64 = 6.3251106894370655e-6 - 1.0 / 316.2e3;
    let amplitude = (4.0 * conductance / 3.0 / 7.906388361796332e-7).sqrt();
    let v = unknown(&circuit, "v(v)");
    let error = found.amplitudes[1][v].norm() / amplitude - 1.0;
    assert!(error.abs() < 1e-7, "{error:e}");
}

/// For a smooth circuit every harmonic more divides the error by a factor.
#[test]
fn the_error_falls_exponentially_with_the_harmonics() {
    let (circuit, request) = request("van_der_pol");
    let v = unknown(&circuit, "v(v)");
    let fine = with_harmonics(&circuit, &request, 30);
    let errors = [3, 5, 7, 9].map(|harmonics| {
        let mut found = with_harmonics(&circuit, &request, harmonics);
        let mut fine = fine.clone();
        let observed = request.oscillator.unwrap();
        found.spectrum.align(observed);
        fine.spectrum.align(observed);
        difference(&found, &fine, v)
    });
    for pair in errors.windows(2) {
        assert!(pair[1] < 0.02 * pair[0], "{errors:?}");
    }
    assert!(errors[3] < 1e-9, "{errors:?}");
}

/// The estimates tell the size of the true errors, which twice and four times
/// the harmonics show.
#[test]
fn estimated_errors_are_of_the_size_of_true_ones() {
    for (name, harmonics) in [("rectifier", 10), ("rectifier", 20), ("mos_amplifier", 20)] {
        let (circuit, request) = request(name);
        let found = with_harmonics(&circuit, &request, harmonics);
        let fine = with_harmonics(&circuit, &request, 8 * harmonics);
        let points = &fine.orbit.as_ref().unwrap().points;
        let (mut truncated, mut omitted) = (0.0, 0.0);
        for k in 1..circuit.topology.unknowns.len() {
            let values = || points.iter().map(|point| point.x[k]);
            let swing = values().fold(f64::MIN, f64::max) - values().fold(f64::MAX, f64::min);
            // Below the tolerances nothing counts.
            let scale = 0.5 * swing + 1e-3;
            truncated = f64::max(truncated, difference(&found, &fine, k) / scale);
            let rest = fine.spectrum.amplitudes[harmonics as usize + 1..].iter();
            omitted = rest.map(|row| row[k].norm() / scale).fold(omitted, f64::max);
        }
        let accuracy = found.accuracy.unwrap();
        for (estimate, truth) in [(&accuracy.truncation, truncated), (&accuracy.omitted, omitted)] {
            let ratio = estimate.value / truth;
            assert!((0.3..5.0).contains(&ratio), "{name}, {harmonics}: {estimate:?}, {truth:e}");
        }
    }
}

/// More times than the default take away the aliasing that is reported.
#[test]
fn aliasing_is_noticed() {
    let (circuit, mut request) = request("clipper");
    request.tones[0].harmonics = 10;
    let mut aliasing = |points: u32| {
        request.points = Some(points);
        find(&circuit, &request).unwrap().accuracy.unwrap().aliasing.value
    };
    let (coarse, fine) = (aliasing(21), aliasing(128));
    assert!(coarse > 1e-3 && fine < 1e-2 * coarse, "{coarse:e} {fine:e}");
}

#[test]
fn a_poor_result_has_a_warning() {
    let (circuit, request) = request("rectifier");
    let warning =
        |harmonics| with_harmonics(&circuit, &request, harmonics).accuracy.unwrap().warning();
    assert!(warning(5).unwrap().to_string().contains("ask for more harmonics"));
    assert_eq!(warning(60), None);
}

/// `order` cuts the box of products down to a diamond.
#[test]
fn products_of_two_tones_are_kept_by_box_or_diamond() {
    let netlist = |order| {
        format!(
            "Mixer\nV1 a 0 sin(0 1 1k)\nV2 b 0 sin(0 1 1.7321k)\nB1 0 c i=1m*v(a)*v(b)\n\
             R1 c 0 1k\n.hb 1k 3 f2=1.7321k harmonics2=2 {order}\n.end\n"
        )
    };
    for (order, highest) in [("order=5", 5), ("order=3", 3)] {
        let (circuit, request) = load(&netlist(order));
        let found = find(&circuit, &request).unwrap();
        let count = (0..=3_i32)
            .flat_map(|a| (-2..=2_i32).map(move |b| (a, b)))
            .filter(|(a, b)| a.abs() + b.abs() <= highest && (*a > 0 || *b >= 0))
            .count();
        assert_eq!(found.spectrum.products.len(), count, "{order}");
        assert!(found.orbit.is_none());
        let c = unknown(&circuit, "v(c)");
        for (product, row) in found.spectrum.products.iter().zip(&found.spectrum.amplitudes) {
            // sin a sin b = (cos(a - b) - cos(a + b)) / 2
            let expected = match product {
                [1, 1] => -0.5,
                [-1, 1] | [1, -1] => 0.5,
                _ => 0.0,
            };
            assert!((row[c] - expected).norm() < 1e-12, "{product:?}: {}", row[c]);
        }
    }
}

/// The waveforms are the sum of the harmonics, in the time of the netlist.
#[test]
fn waveforms_agree_with_the_spectrum() {
    let case = case("clipper");
    let tables = case.run(&case.balance().unwrap()).unwrap();
    let column = |table: &Table, name: &str| {
        let at = table.info.variables.iter().position(|v| v.name == name).unwrap();
        table.columns[at].clone()
    };
    let (times, values) = (column(&tables[1], "time"), column(&tables[1], "v(out)"));
    let (frequencies, amplitudes) = (tables[0].scale().unwrap(), column(&tables[0], "v(out)"));
    for (time, value) in times.iter().zip(&values) {
        let terms = frequencies.iter().zip(amplitudes.as_chunks::<2>().0);
        let sum: f64 = terms
            .map(|(f, [re, im])| {
                let (sin, cos) = (TAU * f * time).sin_cos();
                re * cos - im * sin
            })
            .sum();
        assert!((sum - value).abs() < 1e-9, "{time:e}: {sum} {value}");
    }
}

/// A chain of gates with a gain far above what Newton's method follows from rest.
#[test]
fn a_chain_of_inverters_converges() {
    let mut netlist = String::from(
        "Chain\n.options moscharge=conserving\n.model n nmos(level=1 vto=0.5 kp=200u lambda=0.05)\n\
         .model p pmos(level=1 vto=-0.5 kp=100u lambda=0.05)\nVdd vdd 0 1.8\n\
         Vin n0 0 sin(0.9 0.9 100meg)\n",
    );
    for k in 0..10 {
        netlist += &format!(
            "Mn{k} n{next} n{k} 0 0 n w=2u l=0.2u\nMp{k} n{next} n{k} vdd vdd p w=4u l=0.2u\n\
             C{k} n{next} 0 5f\n",
            next = k + 1
        );
    }
    let (circuit, request) = load(&(netlist + ".hb 100meg 40\n.end\n"));
    let found = find(&circuit, &request).unwrap();
    let last = unknown(&circuit, "v(n10)");
    // A square wave between the supplies has 2 / pi of them.
    let fundamental = found.spectrum.amplitudes[1][last].norm();
    assert!((fundamental - 1.8 * 2.0 / std::f64::consts::PI).abs() < 0.03, "{fundamental}");
}

#[test]
fn the_statement_has_to_fit_the_circuit() {
    let tank = "Tank\nC1 v 0 1n\nL1 v 0 1u\nR1 v 0 1k\n";
    let message = error_of(&format!("{tank}.hb 5meg 5\n.end\n"));
    assert!(message.contains("no source changes with time"), "{message}");
    let message = error_of(&format!("{tank}I1 0 v sin(0 1m 5meg)\n.hb 5meg 5 osc=v\n.end\n"));
    assert!(message.contains("a source changes with time"), "{message}");
    // Nothing keeps this one going. The state of rest is not an oscillation.
    let (circuit, request) = load(&format!("{tank}.hb 5meg 5 osc=v\n.end\n"));
    assert!(find(&circuit, &request).is_err());
}

#[test]
fn failures_leave_no_table() {
    let (circuit, mut request) = request("rectifier");
    request.iterations = 1;
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let spec = AnalysisSpec::HarmonicBalance(request.clone());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    let error = ohmic_rf::run(&circuit, &spec, &mut run).unwrap_err();
    assert!(matches!(error, SimError::NoConvergence { .. }), "{error}");
    assert!(sink.into_tables().is_empty());
}

/// Cancels as soon as the method itself reports progress.
struct Impatient<'a> {
    cancel: &'a CancelToken,
}

impl Observer for Impatient<'_> {
    fn progress(&mut self, _: &Progress) {
        self.cancel.cancel();
    }

    fn warning(&mut self, _: &SimWarning) {}
}

#[test]
fn the_method_can_be_cancelled() {
    let (circuit, request) = request("rectifier");
    let cancel = CancelToken::default();
    let mut sink = MemorySink::default();
    let mut observer = Impatient { cancel: &cancel };
    let mut run = Run { sink: &mut sink, observer: &mut observer, cancel: &cancel };
    let result = ohmic_rf::run(&circuit, &AnalysisSpec::HarmonicBalance(request), &mut run);
    assert!(matches!(result, Err(SimError::Cancelled)), "{result:?}");
    assert!(sink.into_tables().is_empty());
}

/// Checks with a tolerance fail for wrong values, so they are worth something.
#[test]
fn one_harmonic_is_not_enough_for_a_rectifier() {
    let (circuit, request) = request("rectifier");
    let found = with_harmonics(&circuit, &request, 1);
    let case = case("rectifier");
    let out = unknown(&circuit, "v(out)");
    let expected = case.signals[0].1[1].amplitude;
    let found = Harmonic { product: [1, 0], amplitude: found.spectrum.amplitudes[1][out] };
    assert!((found.amplitude - expected).norm() > 1e-2 * expected.norm());
}

/// Keeps the warnings.
#[derive(Default)]
struct Warned(Vec<String>);

impl Observer for Warned {
    fn progress(&mut self, _: &Progress) {}

    fn warning(&mut self, warning: &SimWarning) {
        self.0.push(warning.to_string());
    }
}

/// The result with its warnings.
fn warned(netlist: &str) -> (Circuit, SimResult<Balanced>, Vec<String>) {
    let (circuit, request) = load(netlist);
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut observer = Warned::default();
    let run = &mut Run { sink: &mut sink, observer: &mut observer, cancel: &cancel };
    let found = solve(&circuit, &request, run);
    (circuit, found, observer.0)
}

/// Pulses of half a microsecond between times that are 2.5 us apart.
#[test]
fn a_pulse_between_two_points_in_time_has_its_harmonics() {
    let (circuit, found, warnings) =
        warned("Pulse\nV1 in 0 pulse(0 1 2.3u 10n 10n 0.5u 100u)\nR1 in 0 1k\n.hb 10k 10\n.end\n");
    let found = found.unwrap().spectrum;
    let v = unknown(&circuit, "v(in)");
    assert!((found.amplitudes[0][v].re - 5.1e-3).abs() < 1e-15);
    for (k, row) in found.amplitudes.iter().enumerate().skip(1) {
        let sinc = |width: f64| {
            let angle = TAU / 2.0 * k as f64 * width / 1e-4;
            angle.sin() / angle
        };
        let middle = 2.3e-6 + 0.26e-6;
        let size = 2.0 * 5.1e-3 * sinc(0.51e-6) * sinc(1e-8);
        let expected = num_complex::Complex64::from_polar(size, -TAU * k as f64 * middle / 1e-4);
        assert!((row[v] - expected).norm() < 1e-12, "{k}: {} {expected}", row[v]);
    }
    assert!(warnings.iter().any(|text| text.contains("source that acts on `v1`")), "{warnings:?}");
}

/// A switch that such a pulse closes, where ten harmonics cannot show it, and a
/// smooth but narrow pulse, which has no corners.
#[test]
fn a_source_that_the_harmonics_cannot_follow_has_a_warning() {
    let gate = "Sampler\nV1 in 0 10\nV2 g 0 pulse(0 5 0 10n 10n 0.5u 100u)\nS1 in out g 0 sw\n\
                .model sw sw(vt=2.5 vh=0.5 ron=100 roff=100meg)\nC1 out 0 10n\nR1 out 0 100k\n\
                .hb 10k 10\n.end\n";
    let smooth = "Smooth\nB1 g 0 v=exp(200*(cos(6.283185307179586*1k*time)-1))\nR1 g 0 1k\n\
                  .hb 1k 5\n.end\n";
    for netlist in [gate, smooth] {
        let (_, found, warnings) = warned(netlist);
        assert!(found.is_ok());
        assert!(warnings.iter().any(|text| text.contains("than 90 %")), "{warnings:?}");
    }
    for name in ["rectifier", "square_rc", "diode_mixer", "van_der_pol", "lc_oscillator"] {
        let (circuit, request) = request(name);
        let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
        let mut observer = Warned::default();
        let run = &mut Run { sink: &mut sink, observer: &mut observer, cancel: &cancel };
        solve(&circuit, &request, run).unwrap();
        assert!(observer.0.is_empty(), "{name}: {:?}", observer.0);
    }
}

/// Sources that begin after many periods.
#[test]
fn delayed_sources_are_waited_for() {
    let sum = "Two\nV1 a 0 sin(0 1 1k 10m)\nV2 b 0 sin(0 1 1k 10m)\nR1 a c 1k\nR2 b c 1k\n\
               C1 c 0 0.1u\n.hb 1k 3\n.end\n";
    let (circuit, found, warnings) = warned(sum);
    let size = found.unwrap().spectrum.amplitudes[1][unknown(&circuit, "v(c)")].norm();
    let expected = 1.0 / (1.0 + (TAU * 1e3 * 0.1e-6 * 500.0_f64).powi(2)).sqrt();
    assert!((size / expected - 1.0).abs() < 1e-9, "{size}");
    assert!(warnings.is_empty(), "{warnings:?}");

    let first = "V1 a 0 sin(0 1 1k)\nR1 a b 1k\n";
    let late = format!("One late\n{first}V2 b 0 pulse(0 5 5m 1u 1u 0.4m 1m)\n.hb 1k 100\n.end\n");
    let (circuit, found, _) = warned(&late);
    let mean = found.unwrap().spectrum.amplitudes[0][unknown(&circuit, "v(b)")].re;
    assert!((mean - 5.0 * 0.401).abs() < 1e-9, "{mean}");

    let tones = "Tones\nV1 a 0 sin(0 1 1k)\nV2 c a sin(0 1 1.337k 50m)\nR1 c d 1k\nD1 d 0 dm\n\
                 .model dm d(is=1e-14)\n.hb 1k 3 f2=1.337k\n.end\n";
    let (circuit, found, _) = warned(tones);
    let found = found.unwrap().spectrum;
    let at = found.products.iter().position(|product| *product == [0, 1]).unwrap();
    assert!(found.amplitudes[at][unknown(&circuit, "v(c)")].norm() > 0.99);
}

/// A supply that is switched off later deserves a warning, the next kick of an
/// oscillator does not.
#[test]
fn a_source_that_changes_later_has_a_warning() {
    let netlist = |supply: &str| {
        format!("Later\nV1 a 0 sin(0 1 1k)\nR1 a b 1k\nI1 0 b {supply}\n.hb 1k 3\n.end\n")
    };
    let warnings = warned(&netlist("pulse(0 1m 0 1u 1u 50m 1)")).2;
    assert!(warnings.len() == 1 && warnings[0].contains("`b` changes again"), "{warnings:?}");
    let warnings = warned(&netlist("pulse(0 1m 0 1u 1u 10u 50m)")).2;
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A Schmitt trigger with an RC delay runs at 4.59 kHz. With too few harmonics
/// the equations have solutions at 5.2 kHz, 6.2 kHz and 10.8 kHz as well.
#[test]
fn solutions_that_are_no_oscillation_are_refused() {
    let netlist = |output: &str, statement: &str| {
        format!(
            "Schmitt trigger\nB1 o 0 v=5*tanh(50*(0.5*v(o1)-v(c)))\n{output}\nR1 o1 c 10k\n\
             C1 c 0 10n\n.ic v(c)=1\n{statement}\n.end\n"
        )
    };
    let slow = "R2 o o1 100\nC2 o1 0 10n";
    let fast = "R2 o o1 10\nC2 o1 0 1n";
    for (output, statement, true_frequency) in [
        (slow, ".hb 4.7k 120 osc=c", "4.59"),
        (slow, ".hb 4.6k 120 osc=c", "4.59"),
        (slow, ".hb 4.598k 120 osc=c", "4.59"),
        (fast, ".hb 4.5k 100 osc=c", "4.7"),
    ] {
        let message = error_of(&netlist(output, statement));
        let expected = format!("goes over to {true_frequency}");
        assert!(message.contains(&expected), "{statement}: {message}");
    }
}

/// The van der Pol oscillator with a period of 34.7 s.
#[test]
fn a_stiff_oscillator_needs_enough_harmonics() {
    let netlist = |mu: u32, statement: &str| {
        format!(
            "Van der Pol\nC1 a 0 1\nL1 a 0 1\nB1 a 0 i={mu}*(v(a)^3/3-v(a))\n\
             I1 0 a pulse(0 1 0 0.1 0.1 1 1e9)\n{statement}\n.end\n"
        )
    };
    assert!(error_of(&netlist(20, ".hb 0.02883 20 osc=a")).contains("goes over to 2.88"));
    let (_, found, warnings) = warned(&netlist(5, ".hb 0.0861 10 osc=a"));
    assert!(found.is_ok());
    assert!(warnings.iter().any(|text| text.contains("another frequency")), "{warnings:?}");
    let (_, found, warnings) = warned(&netlist(20, ".hb 0.02883 200 osc=a"));
    let frequency = found.unwrap().spectrum.frequencies[1];
    assert!((frequency / 0.02883 - 1.0).abs() < 2e-3, "{frequency}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_node_with_only_even_harmonics_is_named() {
    let text = include_str!("../../../examples/periodic/tuned_oscillator.cir");
    let circuit: Vec<&str> = text.lines().filter(|line| !line.starts_with('.')).collect();
    let models: Vec<&str> = text.lines().filter(|line| line.starts_with(".model")).collect();
    let netlist =
        format!("{}\n{}\n.hb 11.2meg 60 osc=e\n.end\n", circuit.join("\n"), models.join("\n"));
    let message = error_of(&netlist);
    assert!(message.contains("only even harmonics"), "{message}");
}
