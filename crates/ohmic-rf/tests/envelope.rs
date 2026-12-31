//! Envelopes of modulated signals: against the sidebands of AM and FM, the response of a filter to a
//! step of the carrier, a power series, and a long transient analysis of an amplifier.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![allow(dead_code, reason = "each test uses a part of the common code")]

mod common;

use std::f64::consts::{PI, TAU};

use common::unknown;
use num_complex::Complex64;
use ohmic_base::{CancelToken, PeriodicFailure, SimError, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, Circuit, EnvelopeRequest};
use ohmic_results::{MemorySink, Run, Silent, Table, Warnings};
use ohmic_rf::balance::envelope::{Envelopes, solve};

fn compile(netlist: &str) -> (Circuit, EnvelopeRequest) {
    let loaded = ohmic_circuit::load("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let deck = loaded.deck.unwrap();
    let AnalysisSpec::Envelope(request) = &deck.analyses[0] else { panic!("no envelope") };
    (deck.circuit, request.clone())
}

fn follow(netlist: &str) -> SimResult<Envelopes> {
    let (circuit, request) = compile(netlist);
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    solve(&circuit, &request, &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel })
}

/// The envelope of the carrier in a signal such as `v(out)`.
fn carrier(netlist: &str, signal: &str) -> (Vec<f64>, Vec<Complex64>) {
    let (circuit, _) = compile(netlist);
    let found = follow(netlist).unwrap();
    let place = found.place([1, 0]).unwrap();
    let values = found.voltage(place, [unknown(&circuit, signal), 0]);
    (found.times, values)
}

fn tables(netlist: &str) -> Vec<Table> {
    let deck = ohmic_circuit::load("test.cir".into(), netlist.to_owned(), &[]).deck.unwrap();
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    ohmic_rf::run(&deck.circuit, &deck.analyses[0], &mut run).unwrap();
    sink.into_tables()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let names: Vec<&str> = table.info.variables.iter().map(|v| v.name.as_str()).collect();
    let at = names.iter().position(|own| *own == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name} in {names:?}"))]
}

fn value(table: &Table, name: &str) -> f64 {
    column(table, name)[0]
}

/// A tank of 1 kohm with a quality of 10, 1 % above the carrier of 100 MHz.
const TANK: &str = "R1 a 0 1k\nL1 a 0 157.579n\nC1 a 0 15.7579p\n";

fn tank(frequency: f64) -> Complex64 {
    let s = Complex64::new(0.0, TAU * frequency);
    1.0 / (1e-3 + s * 15.7579e-12 + 1.0 / (s * 157.579e-9))
}

/// Compares the lines of the spectrum of `v(a)` with the current of each times the impedance.
fn check_lines(source: &str, spacing: f64, lines: &[(i32, Complex64)], tolerance: f64) {
    // Two periods of the signal after two more, in which the tank has long settled.
    let netlist = format!(
        "sidebands\n{source}\n{TANK}.env tones=100meg nharms=1 env_step={} env_stop={} from={} \
         window=rect\n.end\n",
        1.0 / 64.0 / spacing,
        4.0 / spacing,
        2.0 / spacing
    );
    let tables = tables(&netlist);
    let spectrum = &tables[2];
    assert_eq!(spectrum.info.analysis, "envfft");
    let values: &[[f64; 2]] = column(spectrum, "v(a)").as_chunks().0;
    let frequencies: &[[f64; 2]] = spectrum.columns[0].as_chunks().0;
    let largest = lines.iter().map(|(_, line)| line.norm()).fold(0.0, f64::max) * 1e3;
    for (order, current) in lines {
        let frequency = 100e6 + f64::from(*order) * spacing;
        let near = |f: &[f64; 2]| (f[0] - frequency).abs() < 1e-3 * spacing;
        let [re, im] = values[frequencies.iter().position(near).unwrap()];
        let expected = current * tank(frequency);
        let error = (Complex64::new(re, im) - expected).norm() / largest;
        assert!(error < tolerance, "{order}: {re} {im} is not {expected}, off by {error:e}");
    }
}

/// `(1 + m sin a) sin c` has the sidebands `m/2 (cos(c - a) - cos(c + a))`.
#[test]
fn amplitude_modulation_has_two_sidebands() {
    let lines = [
        (0, Complex64::new(0.0, -1e-3)),
        (1, Complex64::new(-0.25e-3, 0.0)),
        (-1, Complex64::new(0.25e-3, 0.0)),
        (2, Complex64::ZERO),
        (-2, Complex64::ZERO),
    ];
    check_lines("I1 0 a am(0 1m 0.5m 1meg 100meg)", 1e6, &lines, 3e-4);
}

/// The sidebands of `sin(c + b sin a)` are the Bessel functions `J_n(b)` (Abramowitz and Stegun,
/// 9.1.42).
#[test]
fn frequency_modulation_has_the_sidebands_of_bessel() {
    let index = 2.0;
    let bessel = |order: i32| {
        let place = |k: i32| (f64::from(k) + 0.5) * PI / 200.0;
        let part = |k| (f64::from(order) * place(k) - index * place(k).sin()).cos();
        (0..200).map(part).sum::<f64>() / 200.0
    };
    let line = |order| (order, Complex64::new(0.0, -1e-3 * bessel(order)));
    let lines: Vec<_> = (-6..=6).map(line).collect();
    check_lines("I1 0 a sffm(0 1m 100meg 2 1meg)", 1e6, &lines, 1e-3);
}

/// A carrier that begins at once: the voltage of the tank is the steady one less a free oscillation,
/// both from the start with an empty tank. The part of the free oscillation that turns the other way is
/// `1 / (4 Q)` as large, and the steps leave it out.
#[test]
fn a_filter_answers_a_step_of_the_carrier() {
    let netlist = format!(
        "step\nVg g 0 pulse(0 1m 0.2u 1f 1f 1 2)\nB1 0 a i=v(g)*cos(2*pi*100meg*time)\n{TANK}\
         .env tones=100meg nharms=1 env_step=10n env_stop=1u\n.end\n"
    );
    let (times, found) = carrier(&netlist, "v(a)");
    let carrier = Complex64::new(0.0, TAU * 100e6);
    let (c, l, g) = (15.7579e-12, 157.579e-9, 1e-3);
    let middle: f64 = -0.5 * g / c;
    let turn = (1.0 / (l * c) - middle * middle).sqrt();
    let [near, far] = [turn, -turn].map(|turn| Complex64::new(middle, turn) - carrier);
    let steady = 1e-3 * tank(100e6);
    // From `x(0) = 0` and `x'(0) = i / c`.
    let slope = Complex64::new(1e-3 / c, 0.0);
    let first = (slope + steady * far) / (near - far);
    let other = -steady - first;
    assert!(other.norm() < 0.03 * steady.norm());
    for (time, found) in times.iter().zip(&found) {
        let after = time - 0.2e-6;
        if after < 1e-12 {
            assert!(found.norm() < 1e-12, "{time:e}: {found}");
            continue;
        }
        let expected = steady + first * (near * after).exp();
        let lost = other.norm() * (middle * after).exp();
        let error = (found - expected).norm();
        assert!(error < lost + 2e-3 * steady.norm(), "{time:e}: {found} is not {expected}");
    }
}

/// `y = g1 x + g3 x^3` makes `g1 X + 3/4 g3 |X|^2 X` of an envelope, and `g3 X^3 / 4` at the third
/// harmonic. The figures follow from these values.
#[test]
fn a_power_series_bends_the_envelope() {
    let netlist = "series
V1 in 0 vmrf(amp=0.8 freq=1g rate=20meg filter=rcos filcoef=0.3 bitstream=prbs7)
B1 0 out i=0.02*v(in)-0.006*v(in)^3
R1 out 0 50
.env tones=1g nharms=3 env_step=6.25n env_stop=12.7u out=out window=rect
.end
";
    let (circuit, _) = compile(netlist);
    let found = follow(netlist).unwrap();
    let at = |k, name| found.voltage(found.place([k, 0]).unwrap(), [unknown(&circuit, name), 0]);
    let [input, output, third] = [at(1, "v(in)"), at(1, "v(out)"), at(3, "v(out)")];
    assert_eq!(input.len(), 2033);
    for ((x, y), z) in input.iter().zip(&output).zip(&third) {
        let expected = 50.0 * (0.02 * x - 0.75 * 0.006 * x.norm_sqr() * x);
        assert!((y - expected).norm() < 1e-6, "{y} is not {expected}");
        assert!((z + 50.0 * 0.006 / 4.0 * x * x * x).norm() < 1e-6);
    }
    let tables = tables(netlist);
    let info = &tables[3];
    // One period of the pattern, without its first value again.
    let mean: f64 = output[..2032].iter().map(|y| 0.01 * y.norm_sqr()).sum::<f64>() / 2032.0;
    let peak = output.iter().map(|y| 0.01 * y.norm_sqr()).fold(0.0, f64::max);
    assert!((value(info, "papr") - 10.0 * (peak / mean).log10()).abs() < 1e-3);
    assert!(value(info, "pout") <= mean && value(info, "pout") > 0.98 * mean);
    // The best factor for the values at the middle of the symbols, behind the filter of a receiver, is
    // not part of this test: that the error is there and one of a few percent is.
    assert!((1.0..10.0).contains(&value(info, "evm")) && value(info, "acpr_upper") > -30.0);

    // Without the bend nothing is left of either error.
    let straight = netlist.replace("-0.006*v(in)^3", "");
    let tables = self::tables(&straight);
    let info = &tables[3];
    assert!(value(info, "evm") < 1e-3 && value(info, "acpr_upper") < -60.0);
    assert!((value(info, "gain") - 1.0).abs() < 1e-3 && value(info, "delay").abs() < 1e-10);
}

fn failure(netlist: &str) -> PeriodicFailure {
    match follow(netlist) {
        Err(SimError::Periodic { failure, .. }) => failure,
        other => panic!("{other:?}"),
    }
}

/// The amplitude of the carrier around a time: the mean over four periods with a raised cosine, which
/// leaves nothing of the other harmonics, even while they change.
fn demodulate(times: &[f64], values: &[f64], middle: f64, frequency: f64) -> Complex64 {
    const PARTS: usize = 800;
    let place = |part: usize| (part as f64 + 0.5) / PARTS as f64 - 0.5;
    let part = |part: usize| {
        let time = middle + 4.0 * place(part) / frequency;
        let next = times.partition_point(|&other| other < time);
        let share = (time - times[next - 1]) / (times[next] - times[next - 1]);
        let value = values[next - 1] + share * (values[next] - values[next - 1]);
        let weight = 1.0 + (TAU * place(part)).cos();
        2.0 * weight * value * Complex64::cis(-TAU * (frequency * time).fract())
    };
    (0..PARTS).map(part).sum::<Complex64>() / PARTS as f64
}

const AMPLIFIER: &str = "amplifier
V1 in 0 vmrf(amp=1.4 freq=1g mod=qpsk filter=rcos filcoef=0.35 rate=40meg bitstream=prbs7)
Rs in s 50
Cin s x 100p
Lb x bias 100n
Vbb bias 0 0.78
Rb x b 5
Q1 c b 0 power
.model power npn(is=5e-16 bf=120 vaf=60 rb=3 rc=1 re=0.3 cje=1.5p cjc=0.6p
+ tf=8p itf=0.3 xtf=2 ikf=0.3 tr=20p)
Lc vcc c 100n
Vcc vcc 0 5
Cout c m 100p
Lm m out 4.6n
Cm out 0 3.18p
Rl out 0 50
";

/// A bipolar amplifier in compression, with 20 periods of the carrier for each symbol: the output of a
/// transient analysis with 200 steps for each period has the same envelope.
#[test]
fn an_amplifier_agrees_with_a_long_transient_analysis() {
    let end = ".env tones=1g nharms=14 env_step=3n env_stop=0.33u out=out\n.end\n";
    let (times, found) = carrier(&format!("{AMPLIFIER}{end}"), "v(out)");
    let netlist = format!("{AMPLIFIER}.tran 5p 0.33u 0 5p\n.options reltol=1e-5\n.end\n");
    let deck = ohmic_circuit::load("test.cir".into(), netlist, &[]).deck.unwrap();
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    ohmic_engine::run(&deck.circuit, &deck.analyses[0], &mut run).unwrap();
    let table = sink.into_tables().remove(0);
    let (clock, output) = (column(&table, "time"), column(&table, "v(out)"));
    let largest = found.iter().map(|value| value.norm()).fold(0.0, f64::max);
    let mut worst = 0.0;
    // Both start in another way, which takes about 0.1 us to die out.
    for (time, found) in
        times.iter().zip(&found).filter(|(time, _)| (0.1e-6..0.32e-6).contains(*time))
    {
        let expected = demodulate(clock, output, *time, 1e9);
        worst = f64::max(worst, (found - expected).norm() / largest);
    }
    assert!(worst < 3e-3, "{worst:e}");
}

/// In-phase and quadrature envelopes from tables, on a carrier that an expression makes.
#[test]
fn a_modulator_takes_its_envelopes_from_tables() {
    let (times, found) = carrier(
        "tables
Vi i 0 pwl(0 0 0.2u 1 0.6u -0.5 1u 0.25)
Vq q 0 pwl(0 0 0.3u 0.5 1u -1)
B1 out 0 v=v(i)*cos(2*pi*1g*time)-v(q)*sin(2*pi*1g*time)
R1 out 0 50
.env tones=1g nharms=1 env_step=25n env_stop=1u out=out
.end
",
        "v(out)",
    );
    let line = |points: &[[f64; 2]], time: f64| {
        let next = points.iter().position(|point| point[0] >= time).unwrap().max(1);
        let ([t0, v0], [t1, v1]) = (points[next - 1], points[next]);
        v0 + (time - t0) / (t1 - t0) * (v1 - v0)
    };
    for (&time, found) in times.iter().zip(&found) {
        let in_phase = line(&[[0.0, 0.0], [0.2, 1.0], [0.6, -0.5], [1.0, 0.25]], time * 1e6);
        let quadrature = line(&[[0.0, 0.0], [0.3, 0.5], [1.0, -1.0]], time * 1e6);
        let expected = Complex64::new(in_phase, quadrature);
        assert!((found - expected).norm() < 1e-8, "{time}: {found} is not {expected}");
    }
}

/// Two carriers: a signal at 1 GHz times a sine at 0.9 GHz lies at 0.1 GHz with half its size, a
/// quarter of a period later.
#[test]
fn a_mixer_moves_a_signal_to_another_frequency() {
    let netlist = "mixer
Vrf rf 0 vmrf(amp=0.1 freq=1g mod=bpsk filter=cos filcoef=0.5 rate=5meg bitstream=100b)
Vlo lo 0 sin(0 1 0.9g)
B1 0 if i=0.02*v(rf)*v(lo)
R1 if 0 50
.env tones=1g 0.9g nharms=1 1 intmodmax=2 env_step=25n env_stop=1u harmonic=1 harmonic2=-1 out=if
.end
";
    let (circuit, request) = compile(netlist);
    let found = follow(netlist).unwrap();
    let [low, input] = [([1, -1], "v(if)"), ([1, 0], "v(rf)")].map(|(product, name)| {
        found.voltage(found.place(product).unwrap(), [unknown(&circuit, name), 0])
    });
    assert_eq!(request.product, [1, -1]);
    // The amplitude of a sine is `-j`, and the difference has its conjugate.
    let factor = Complex64::new(0.0, 0.5);
    for (low, input) in low.iter().zip(&input) {
        assert!((low - factor * input).norm() < 1e-7, "{low} is not {}", factor * input);
    }
}

/// With the oscillator above the signal the difference has a mirrored spectrum, which is no error of the
/// symbols.
#[test]
fn a_mirrored_signal_keeps_its_symbols() {
    for (oscillator, product) in
        [("0.9g", "harmonic=1 harmonic2=-1"), ("1.1g", "harmonic=-1 harmonic2=1")]
    {
        let tables = tables(&format!(
            "mirror
Vrf rf 0 vmrf(amp=0.1 freq=1g filter=cos filcoef=0.5 rate=10meg bitstream=prbs7)
Vlo lo 0 sin(0 1 {oscillator})
B1 0 if i=0.02*v(rf)*v(lo)
R1 if 0 50
.env tones=1g {oscillator} nharms=1 1 intmodmax=2 env_step=25n env_stop=3u {product} out=if
.end
"
        ));
        assert!((value(&tables[3], "gain") - 0.5).abs() < 1e-6, "{oscillator}");
        assert!(value(&tables[3], "evm") < 1e-3, "{oscillator}: {}", value(&tables[3], "evm"));
    }
}

/// The first step has 100 periods of the carrier of `B1`, so that it is seen at the same phase again
/// and again. The size and the carrier are in one expression, which no step can follow.
#[test]
fn a_carrier_does_not_hide_behind_a_long_step() {
    let found = failure(
        "hidden
V1 b 0 sin(0 1 1g)
R1 b 0 50
B1 a 0 v=exp(-time/100u)*cos(2*pi*1g*time)
R2 a 0 50
.env tones=1g nharms=2 env_step=6.4u env_stop=128u
.end
",
    );
    assert!(matches!(found, PeriodicFailure::SignalTooFast { .. }), "{found:?}");
}

/// A signal at 0.99 times the carrier is neither; without a carrier there is nothing to follow.
#[test]
fn sources_beside_the_carrier_are_refused() {
    let deck = |source: &str| {
        format!(
            "wrong\n{source}\n{TANK}.env tones=100meg nharms=1 env_step=50n env_stop=1u\n.end\n"
        )
    };
    for source in ["I1 0 a sin(0 1m 99meg)", "B1 0 a i=1m*cos(6.3e5*time)*cos(6.2831853e8*time)"] {
        let both = format!("{source}\nI2 0 a sin(0 1m 100meg)");
        let found = failure(&deck(&both));
        assert!(matches!(found, PeriodicFailure::SignalTooFast { .. }), "{source}: {found:?}");
    }
    assert_eq!(failure(&deck("I1 0 a sin(0 1m 1meg)")), PeriodicFailure::NoSource);
}

/// Whether there is a warning that the results are too far apart, and the mean power.
fn is_coarse(source: &str, step: &str) -> (bool, f64) {
    is_coarse_until("20u", source, step)
}

fn is_coarse_until(stop: &str, source: &str, step: &str) -> (bool, f64) {
    let netlist = format!(
        "coarse\n{source}\nR1 a 0 50\n.env tones=1g nharms=1 env_step={step} env_stop={stop} out=a \
         window=rect\n.end\n"
    );
    let (circuit, request) = compile(&netlist);
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut heard = Warnings::default();
    let mut run = Run { sink: &mut sink, observer: &mut heard, cancel: &cancel };
    ohmic_rf::run(&circuit, &AnalysisSpec::Envelope(request), &mut run).unwrap();
    let coarse = |found: &SimWarning| matches!(found, SimWarning::CoarseEnvelope { .. });
    (heard.0.iter().any(coarse), value(&sink.into_tables()[3], "pout"))
}

/// Between results two periods of the signal apart, all of it is lost: a carrier with 5 mW seems to
/// have none.
#[test]
fn results_too_far_apart_for_the_signal_give_a_warning() {
    let both_sidebands = "V1 a 0 am(0 0 1 1meg 1g)";
    for step in ["0.1u", "0.25u", "0.4u"] {
        let (coarse, power) = is_coarse(both_sidebands, step);
        assert!(!coarse && (power / 5e-3 - 1.0).abs() < 1e-3, "{step}: {power}");
    }
    for step in ["0.5u", "0.7u", "1u", "1.3u", "2u"] {
        assert!(is_coarse(both_sidebands, step).0, "{step}");
    }
    assert!(is_coarse("V1 a 0 am(0 1 0.05 1meg 1g)", "2u").0);
    // With two results in each period the power depends on the phase of the signal.
    let slow = |phase: u32| {
        format!(
            "Vm m 0 sin(0 1 1meg 0 0 {phase})\nVk k 0 1\nB1 a 0 v=(v(k)+v(m))*cos(2*pi*1g*time)"
        )
    };
    for phase in [31, 40, 45, 59] {
        let (coarse, power) = is_coarse(&slow(phase), "0.5u");
        assert!(coarse, "{phase}: {power}");
        assert!(!is_coarse(&slow(phase), "0.45u").0, "{phase}");
    }
    // Three results on a slow wave go up and down once, which is no such signal.
    let slow = "Vm m 0 sin(0 1 0.25meg)\nB1 a 0 v=(10+v(m))*cos(2*pi*1g*time)";
    assert!(!is_coarse_until("2u", slow, "1u").0);
    // A burst that no result shows.
    let burst = "Vg g 0 pulse(0 1 5.1u 1n 1n 50n 1)\nB1 a 0 v=v(g)*cos(2*pi*1g*time)";
    assert!(is_coarse(burst, "0.5u").0);
}

/// A signal that jumps now and then is not fast.
#[test]
fn a_jump_between_two_results_gives_no_warning() {
    for start in ["0.02u", "7.3u"] {
        let gate =
            format!("Vg g 0 pulse(0 1 {start} 1n 1n 5u 10u)\nB1 a 0 v=v(g)*cos(2*pi*1g*time)");
        assert!(!is_coarse(&gate, "0.5u").0, "{start}");
    }
    let bits = "V1 a 0 vmrf(amp=1 freq=1g mod=qpsk rate=1meg bitstream=prbs7)";
    assert!(!is_coarse(bits, "0.25u").0);
}
