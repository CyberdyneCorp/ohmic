//! Tests of `.pnoise` against theory and against `.noise`.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::{PI, TAU};

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, Circuit};
use ohmic_results::{MemorySink, Observer, Progress, Run, Silent, Table};
use ohmic_rf::noise::{PeriodicNoise, solve};

const BOLTZMANN: f64 = 1.380_649e-23;
const CHARGE: f64 = 1.602_176_634e-19;
/// The temperature of `.options temp=27`.
const KELVIN: f64 = 300.15;

fn load(netlist: &str) -> (Circuit, Vec<AnalysisSpec>) {
    let text = format!("test\n{netlist}\n.end\n");
    let loaded = ohmic_circuit::load("test.cir".into(), text, &[]);
    let Some(deck) = loaded.deck else { panic!("{:?}", loaded.diagnostics) };
    (deck.circuit, deck.analyses)
}

fn found(netlist: &str) -> SimResult<PeriodicNoise> {
    let (circuit, analyses) = load(netlist);
    let AnalysisSpec::PeriodicNoise(request) = &analyses[0] else { panic!("not `.pnoise`") };
    let cancel = CancelToken::default();
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    solve(&circuit, request, &mut run)
}

fn error(netlist: &str) -> String {
    found(netlist).unwrap_err().to_string()
}

/// The tables of all analyses.
fn tables(netlist: &str) -> Vec<Table> {
    let (mut circuit, analyses) = load(netlist);
    let cancel = CancelToken::default();
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    for spec in &analyses {
        if ohmic_rf::handles(spec) {
            ohmic_rf::run(&circuit, spec, &mut run).unwrap();
        } else {
            ohmic_engine::run(&mut circuit, spec, &mut run).unwrap();
        }
    }
    sink.into_tables()
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
    &table.columns[at]
}

#[track_caller]
fn close(value: f64, expected: f64, relative: f64) {
    let error = (value / expected - 1.0).abs();
    assert!(error < relative, "{value:e} instead of {expected:e}, off by {error:e}");
}

/// Around a sine too small to move the bias, `.pnoise` is `.noise`: for flicker,
/// shot and thermal noise, for noise that appears at two places of a transistor
/// (`tnoimod=2`), near a harmonic and at frequencies far above the fundamental.
#[test]
fn a_circuit_that_does_not_change_has_the_noise_of_an_operating_point() {
    let bipolar = "Vin in 0 dc 0.75 sin(0.75 1n 1k)\nVcc vcc 0 5\nR1 in b 1k\nQ1 c b e qn\n\
         Rc vcc c 2k\nRe e 0 50\nC1 c 0 1n\n\
         .model qn npn(is=1e-15 bf=100 kf=1e-14 af=1 tf=1n cje=1p cjc=1p rb=20)\n";
    let field = "Vin in 0 dc 0.6 sin(0.6 1n 1k)\nVcc vcc 0 1.2\nR1 in b 1k\nM1 c b 0 0 mn w=10u l=1u\n\
         Rc vcc c 2k\nC1 c 0 1p\n\
         .model mn nmos level=14 version=4.8 tnoimod=2 fnoimod=1 toxe=2.2n vth0=0.3 ndep=1.8e18\n";
    for (circuit, top) in [(bipolar, "1meg"), (field, "10g")] {
        let tables = tables(&format!(
            "{circuit}.noise v(c) Vin dec 1 10 {top}\n.pnoise v(c) Vin dec 1 10 {top} fund=1k"
        ));
        let names: Vec<&str> = tables.iter().map(|table| table.info.analysis).collect();
        assert_eq!(names, ["noise", "integrated noise", "pnoise", "pnoiseinfo"]);
        for name in ["frequency", "onoise_spectrum", "inoise_spectrum"] {
            let pairs = column(&tables[2], name).iter().zip(column(&tables[0], name));
            pairs.for_each(|(value, expected)| close(*value, *expected, 1e-6));
        }
        for name in ["onoise_total", "inoise_total"] {
            let expected = column(&tables[1], name)[0];
            // `.noise` integrates each generator with its white and flicker part
            // together, and the points are far apart.
            close(column(&tables[3], name)[0], expected, 0.05);
        }
    }
    let near = |statement: &str| tables(&format!("{bipolar}{statement}")).remove(0);
    let plain = near(".noise v(c) Vin lin 1 3010 3010");
    let beside = near(".pnoise v(c) Vin lin 1 10 10 fund=1k harmonic=3");
    close(column(&beside, "onoise_spectrum")[0], column(&plain, "onoise_spectrum")[0], 1e-6);
    close(column(&beside, "inoise_spectrum")[0], column(&plain, "inoise_spectrum")[0], 1e-6);
}

/// The parts of the elements add up to the whole.
#[test]
fn elements_share_the_noise() {
    let table = tables(
        "Vin in 0 sin(0 1 1k)\nR1 in a 1k\nD1 a 0 dm\nC1 a 0 10n\nR2 a b 1k\nR3 b 0 1k\n\
         .model dm d(is=1e-14 rs=10 kf=1e-15)\n.pnoise v(b) lin 3 100 900 fund=1k",
    )
    .remove(0);
    let names: Vec<&str> =
        table.info.variables.iter().map(|variable| variable.name.as_str()).collect();
    assert_eq!(names[..2], ["frequency", "onoise_spectrum"]);
    let mut elements = names[2..].to_vec();
    elements.sort_unstable();
    assert_eq!(elements, ["onoise_d1", "onoise_r1", "onoise_r2", "onoise_r3"]);
    for row in 0..3 {
        let sum: f64 = names[2..].iter().map(|name| column(&table, name)[row].powi(2)).sum();
        close(sum.sqrt(), column(&table, "onoise_spectrum")[row], 1e-9);
    }
}

/// The noise of a switched capacitor holds the value it had when the switch
/// opened. Its density follows from the correlation `k T / C e^(-t / R C)`, where
/// only the time counts during which the switch is closed.
#[test]
fn a_switched_capacitor_samples_the_noise_of_the_switch() {
    let (period, held, corner) = (1e-3, 0.5e-3, 1e6);
    let expected = |frequency: f64| {
        let turn = Complex64::new(0.0, TAU * frequency);
        let decay = (turn + corner).inv();
        let hold = (-turn * held).exp();
        let opened = (1.0 - hold) / turn + hold * decay;
        let closed = decay * (period - held) + (opened - decay) * decay;
        let open = held / turn + (decay - turn.inv()) * (1.0 - hold) / turn;
        4.0 * BOLTZMANN * KELVIN / 1e-9 / period * (closed + open).re
    };
    let found = found(
        "Vc clk 0 pulse(0 1 0 1n 1n 0.499999m 1m)\nVin in 0 0\nS1 in out clk 0 sw\nC1 out 0 1n\n\
         .model sw sw(vt=0.5 vh=0 ron=1k roff=1e14)\n\
         .pnoise v(out) lin 6 130 9130 fund=1k",
    )
    .unwrap();
    for (&frequency, &density) in found.frequencies.iter().zip(&found.output) {
        close(density, expected(frequency), 1e-3);
    }
}

/// White noise through a filter, times a sine: `(A / 2)^2` of the density at both
/// distances from the fundamental. A signal takes the same way.
#[test]
fn a_mixer_folds_both_sidebands() {
    let found = found(
        "V1 in 0 0\nR1 in a 1k\nC1 a 0 1n\nVlo lo 0 sin(0 3 1meg)\nB1 out 0 v=v(a)*v(lo)\n\
         .pnoise v(out) V1 lin 4 10k 610k fund=1meg input=-1",
    )
    .unwrap();
    let filter = |frequency: f64| 1.0 / (1.0 + (TAU * frequency * 1e-6).powi(2));
    let gain = found.gain.unwrap();
    for (at, &frequency) in found.frequencies.iter().enumerate() {
        let sidebands = filter(frequency + 1e6) + filter(frequency - 1e6);
        close(found.output[at], 2.25 * 4.0 * BOLTZMANN * KELVIN * 1e3 * sidebands, 1e-4);
        close(gain[at], 2.25 * filter(frequency - 1e6), 1e-4);
    }
}

/// Flicker noise times a square wave between 1 and -1, whose odd harmonics are
/// `2 / (pi k)`: what a chopper amplifier does to it.
#[test]
fn a_chopper_moves_flicker_noise_to_the_odd_harmonics() {
    let netlist = |out: &str| {
        format!(
            "I1 0 a 1m\nD1 a 0 dm\nVs s 0 pulse(-1 1 0 1n 1n 0.499999m 1m)\n\
             B1 out 0 v=v(a)*v(s)\n.model dm d(is=1e-14 kf=1e-12)\n\
             .pnoise v({out}) lin 3 50 950 fund=1k"
        )
    };
    let chopped = found(&netlist("out")).unwrap();
    // The voltage of the diode itself is steady.
    let plain = found(&netlist("a")).unwrap();
    let place = |frequency: f64| frequency.recip();
    let [first, last] = [plain.output[0], plain.output[2]];
    let flicker = (first - last) / (place(50.0) - place(950.0));
    let white = first - flicker * place(50.0);
    for (&frequency, &density) in chopped.frequencies.iter().zip(&chopped.output) {
        let shares = (0..20_000).map(|n| f64::from(2 * n + 1)).map(|k| {
            let around = place((frequency + k * 1e3).abs()) + place((frequency - k * 1e3).abs());
            (2.0 / (PI * k)).powi(2) * around
        });
        close(density, white + flicker * shares.sum::<f64>(), 1e-3);
    }
}

/// The shot noise of a diode follows its current. Behind a voltage source, its
/// density is that of the mean of the current.
#[test]
fn shot_noise_follows_the_current() {
    let diode = "V1 a 0 sin(0.6 0.1 1meg)\nD1 a b dm\nR1 b 0 1u\n.model dm d(is=1e-14)\n";
    let table = tables(&format!("{diode}.pnoise v(b) lin 1 1k 1k fund=1meg")).remove(0);
    let steady = tables(&format!("{diode}.pss 1meg 0 a 200 4"));
    let mean = column(&steady[1], "v(b)")[0].abs() / 1e-6;
    let expected = (2.0 * CHARGE * mean).sqrt() * 1e-6;
    close(column(&table, "onoise_d1")[0], expected, 1e-3);
}

const TANK: &str = "L1 a 0 1u\nC1 a 0 1n ic=1\nR1 a 0 1k\nB1 a 0 i=-2m*v(a)+1m*v(a)^3\n";

/// The phase of a nearly sinusoidal oscillator with the amplitude `V` moves so
/// that `L = k T / (R C^2 V^2 (2 pi f)^2)`: half of the noise current is in step
/// with the zero crossings.
#[test]
fn a_tuned_circuit_has_the_phase_noise_of_theory() {
    let found =
        found(&format!("{TANK}.pnoise v(a) dec 1 1 1meg fund=5meg settle=20u osc=a uic")).unwrap();
    let phase = found.phase.unwrap();
    close(phase.amplitude, 2.0 / 3.0_f64.sqrt(), 1e-3);
    let swing = 1e-9 * phase.amplitude;
    let white = BOLTZMANN * KELVIN / 1e3 / (swing * swing);
    for (&offset, &value) in found.frequencies.iter().zip(&phase.relative) {
        close(value, white / (TAU * offset).powi(2), 3e-3);
    }
    // Mean square of the shift in time, from that of the phase.
    let carrier = TAU * found.fundamental;
    close(phase.diffusion, white / (carrier * carrier), 3e-3);
    close(phase.linewidth(found.fundamental), white / TAU, 3e-3);
}

#[test]
fn what_does_not_fit_is_refused() {
    let driven = "V1 a 0 sin(0 1 1k)\nR1 a b 1k\nC1 b 0 1u\n";
    for (netlist, part) in [
        (format!("{TANK}.pnoise v(a) dec 1 1 1k fund=5meg settle=20u uic"), "no source changes"),
        (format!("{driven}.pnoise v(b) dec 1 1 1k fund=1k osc=b"), "a source changes"),
        (format!("{driven}.pnoise v(b,b) dec 1 1 1k fund=1k"), "itself"),
        (
            "I1 0 a sin(0 1m 1k)\nC1 a 0 1u\n.pnoise v(a) dec 1 1 1k fund=1k".to_owned(),
            "some charge or flux stays",
        ),
    ] {
        let message = error(&netlist);
        assert!(message.contains(part), "{message}");
    }
}

/// The noise with the warnings about it.
fn with_warnings(netlist: &str) -> (SimResult<PeriodicNoise>, Vec<SimWarning>) {
    struct Log(Vec<SimWarning>);
    impl Observer for Log {
        fn progress(&mut self, _progress: &Progress) {}
        fn warning(&mut self, warning: &SimWarning) {
            self.0.push(warning.clone());
        }
    }
    let (circuit, analyses) = load(netlist);
    let AnalysisSpec::PeriodicNoise(request) = &analyses[0] else { panic!("not `.pnoise`") };
    let cancel = CancelToken::default();
    let (mut sink, mut log) = (MemorySink::default(), Log(Vec::new()));
    let mut run = Run { sink: &mut sink, observer: &mut log, cancel: &cancel };
    let found = solve(&circuit, request, &mut run);
    (found, log.0)
}

/// Flicker noise is a slow change of a resistance. An alternating current turns
/// it into noise beside the harmonic, with a quarter of the density that a direct
/// current of the same peak gives, and into none at low frequencies.
#[test]
fn flicker_noise_turns_with_the_current() {
    let resistor = "I1 0 a sin(0 1m 1meg)\nR1 a 0 rm 1k\n.model rm r(kf=1e-10 af=2)\n";
    let thermal = 4.0 * BOLTZMANN * KELVIN * 1e3;
    let flicker = 1e-10 * 1e-6 * 1e6;
    let low = found(&format!("{resistor}.pnoise v(a) lin 1 10 10 fund=1meg")).unwrap();
    close(low.output[0], thermal + 2.0 * flicker / 4.0 / 1e6, 1e-3);
    let beside = found(&format!("{resistor}.pnoise v(a) lin 1 10 10 fund=1meg harmonic=1"));
    close(beside.unwrap().output[0], thermal + flicker / 4.0 / 10.0, 1e-3);
}

/// The same for the channels of transistors, whose drain and source change roles.
#[test]
fn flicker_noise_of_a_channel_turns_with_the_current() {
    for device in [
        "M1 a g 0 b nm w=10u l=1u\n.model nm nmos(vto=0.7 kp=100u kf=1e-22 tox=20n)",
        "M1 a g 0 b nm w=10u l=1u\n.model nm nmos(level=8 version=3.3 noimod=2)",
        "M1 a g 0 b nm w=10u l=1u\n.model nm nmos(level=14 version=4.8 fnoimod=1)",
        "M1 a g 0 b nm w=10u l=1u\n.model nm nmos(level=2 vto=0.7 kp=100u kf=1e-22 tox=20n)",
        "M1 a g 0 b nm w=10u l=1u\n.model nm nmos(level=3 vto=0.7 kp=100u kf=1e-22 tox=20n)",
        "J1 a 0 0 nj\n.model nj njf(vto=-2 beta=1m kf=1e-13)",
        "Z1 a 0 0 nz\n.model nz nmf(vto=-2 beta=1m kf=1e-13)",
    ] {
        let found = found(&format!(
            "I1 0 a sin(0 5u 1meg)\nVg g 0 3\nVb b 0 -1\nRg g 0 1k\nRb b 0 1k\n{device}\n\
             .pnoise v(a) lin 2 10 10010 fund=1meg"
        ))
        .unwrap();
        let steady = tables(&format!(
            "I1 0 a 5u\nVg g 0 3\nVb b 0 -1\nRg g 0 1k\nRb b 0 1k\nVn n 0 0\n{device}\n\
             .noise v(a) Vn lin 2 10 10010"
        ));
        let steady = column(&steady[0], "onoise_spectrum");
        // With a direct current, there is flicker noise.
        assert!(steady[0] > 1.5 * steady[1], "{device}: {steady:?}");
        // The channel is not quite the same in both directions.
        close(found.output[0], found.output[1], 0.06);
    }
}

/// A slow ramp with the noise `k T / C` crosses the threshold of a comparator,
/// which adds a pulse of the height 1 and the width `noise / slope` at each of
/// two edges. Here the edges take 1e-4 of the period and have no charge, so that
/// the steady state does not need steps within them.
#[test]
fn noise_shifts_the_edges_of_a_comparator() {
    let netlist = |output: &str| {
        format!(
            "V1 s 0 pulse(-1 1 0 0.5m 0.499999m 1n 1m)\nR1 s a 1meg\nC1 a 0 1p\n\
             B1 out 0 v={output}\n.pnoise v(out) lin 1 10 10 fund=1k"
        )
    };
    let (found, warnings) = with_warnings(&netlist("0.5+0.5*tanh((v(a)-0.2)*1e5)"));
    let shift = BOLTZMANN * KELVIN / 1e-12 / 4000.0_f64.powi(2);
    close(found.unwrap().output[0], 2.0 * 1e3 * 2.0 * shift, 5e-3);
    assert_eq!(warnings, []);
    // The derivative of a jump is zero before and after it.
    let (_, warnings) = with_warnings(&netlist("if(v(a)>0.2,1,0)"));
    assert_eq!(warnings, [SimWarning::Jump { unknown: "out".to_owned() }]);
}

/// The amplitude of a crystal takes thousands of periods to come back. Its phase
/// noise is `k T R / (L I 2 pi f)^2`, with the peak `I` of the current.
#[test]
fn a_slow_amplitude_is_not_taken_for_the_phase() {
    let found = found(
        "Lm a x 10.132m ic=10m\nCm x y 25f\nRm y 0 20\n\
         B1 a 0 v=-40*i(B1)+0.26666667meg*i(B1)^3\n\
         .pnoise v(y) lin 1 10 10 fund=10meg settle=0.3u osc=y uic",
    )
    .unwrap();
    let swing = 10.132e-3 * 10e-3 * TAU * 10.0;
    close(found.phase.unwrap().relative[0], BOLTZMANN * KELVIN * 20.0 / swing.powi(2), 5e-3);
}

/// A resistor behind the oscillator adds noise that the phase knows nothing of.
#[test]
fn a_warning_tells_where_the_phase_is_not_all() {
    let netlist = |resistance: &str| {
        format!(
            "{TANK}E1 b 0 a 0 1\nR2 b c {resistance}\n\
             .pnoise v(c) dec 1 100 100k fund=5meg settle=20u osc=a uic"
        )
    };
    let (found, warnings) = with_warnings(&netlist("10k"));
    // 4 k T R2 = 1.66e-16, and 5.25e-14 V²/Hz of phase noise at 1 kHz.
    assert_eq!(found.unwrap().phase.unwrap().limit.round(), 1e3);
    assert_eq!(warnings, [SimWarning::BesidePhase]);
    let (found, warnings) = with_warnings(&netlist("1").replace("100k", "10k"));
    assert_eq!(found.unwrap().phase.unwrap().limit.round(), 1e4);
    assert_eq!(warnings, []);
}

/// Flicker noise of the diode makes a line of more than 1 kHz.
#[test]
fn offsets_within_the_line_give_a_warning() {
    let oscillator = "L1 a 0 1u\nC1 a 0 1n ic=1\nR1 a 0 100\n\
         B1 a 0 i=-30m*v(a)+4m*v(a)^2+10m*v(a)^3\nD1 a k dm\nR2 k 0 500\nC2 k 0 200p\n";
    for (strength, warnings) in [("1e-11", vec![]), ("1e-2", vec![SimWarning::WideLine])] {
        let (found, given) = with_warnings(&format!(
            "{oscillator}.model dm d(is=1e-14 kf={strength})\n\
             .pnoise v(a) lin 1 1k 1k fund=5meg settle=20u osc=a uic"
        ));
        assert!(found.is_ok(), "{found:?}");
        assert_eq!(given, warnings, "{strength}");
    }
}

/// What decides when this oscillator switches has no derivative. The search for the
/// period does not know this either, so it finds the period in some of these
/// circuits only. None of them may give a result.
#[test]
fn an_oscillator_that_jumps_is_refused() {
    let refusal = |capacitance: f64| {
        let (found, _) = with_warnings(&format!(
            "V1 vdd 0 5\nR1 vdd c 10k\nC1 c 0 {capacitance}n ic=0\n\
             B1 s 0 v=if(v(c)>5*(2-v(q))/3,1,0)\nR2 s q 100\nC2 q 0 10n ic=0\n\
             S1 c low q 0 sw\nR3 low 0 1k\n.model sw vswitch(ron=5 roff=10meg von=0.7 voff=0.3)\n\
             .pnoise v(c) lin 1 10 10 fund=5k settle=0.9m osc=c uic"
        ));
        found.unwrap_err().to_string()
    };
    let is_told = (0..16).any(|step| {
        let message = refusal(10.0 + 0.01 * f64::from(step));
        let is_told = message.contains("something jumps");
        assert!(is_told || message.contains("did not converge"), "{message}");
        is_told
    });
    assert!(is_told);
}
