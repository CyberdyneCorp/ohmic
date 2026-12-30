//! Tests of steady states, oscillators and noise with transmission lines, against
//! formulas, `.noise` and transient analyses.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::TAU;

use ohmic_base::{CancelToken, Lack, PeriodicFailure, SimError, SimResult, SimWarning};
use ohmic_results::{MemorySink, Observer, Run, Table};

const BOLTZMANN: f64 = 1.380_649e-23;
/// The temperature of `.options temp=27`.
const KELVIN: f64 = 300.15;

#[derive(Default)]
struct Notes(Vec<SimWarning>);

impl Observer for Notes {
    fn warning(&mut self, warning: &SimWarning) {
        self.0.push(warning.clone());
    }
}

fn run(netlist: &str) -> SimResult<(Vec<Table>, Vec<SimWarning>)> {
    let text = format!("test\n{netlist}\n.end\n");
    let loaded = ohmic_circuit::load("test.cir".into(), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut deck = loaded.deck.unwrap();
    let (cancel, mut sink, mut notes) =
        (CancelToken::default(), MemorySink::default(), Notes::default());
    let mut run = Run { sink: &mut sink, observer: &mut notes, cancel: &cancel };
    for spec in &deck.analyses {
        if ohmic_rf::handles(spec) {
            ohmic_rf::run(&deck.circuit, spec, &mut run)?;
        } else {
            ohmic_engine::run(&mut deck.circuit, spec, &mut run)?;
        }
    }
    Ok((sink.into_tables(), notes.0))
}

fn column<'a>(tables: &'a [Table], table: &str, name: &str) -> &'a [f64] {
    let table = tables.iter().find(|found| found.info.analysis == table).unwrap();
    let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
    &table.columns[at]
}

#[track_caller]
fn close(value: f64, expected: f64, relative: f64) {
    let error = (value / expected - 1.0).abs();
    assert!(error < relative, "{value:e} instead of {expected:e}, off by {error:e}");
}

/// A shorted line of 0.2 ns with 2 pF, 50 ohms and a source of energy across its other end.
/// `excess` is by how much this source gives more than the resistor takes, in siemens.
fn stub(excess: f64) -> String {
    let (gain, cubic) = (0.02 + excess, 0.5 * excess);
    format!(
        "T1 a 0 0 0 z0=50 td=0.2n\nC1 a 0 2p\nR1 a 0 50\n\
         B1 a 0 i=-{gain:e}*v(a)+{cubic:e}*v(a)^3\n"
    )
}

/// The frequency at which `w C = cot(w T) / Z`.
fn resonance() -> f64 {
    let excess = |frequency: f64| {
        let omega = TAU * frequency;
        omega * 2e-12 - 0.02 / (omega * 0.2e-9).tan()
    };
    let (mut low, mut high) = (1e8, 1.2e9);
    for _ in 0..100 {
        let middle = f64::midpoint(low, high);
        if excess(middle) > 0.0 { high = middle } else { low = middle }
    }
    low
}

#[test]
fn a_line_is_a_resonator_of_an_oscillator() {
    let netlist = format!("{}.hb 0.7g 6 osc=a", stub(1e-4));
    let (tables, warnings) = run(&netlist).unwrap();
    let [SimWarning::Balance { unknown, lack: Lack::Lines }] = &warnings[..] else {
        panic!("{warnings:?}")
    };
    assert_eq!(unknown, "a");
    close(column(&tables, "hberror", "frequency")[0], resonance(), 1e-6);
    // The cubic term balances the excess: 3/4 cubic A^2 = excess. The table has pairs.
    close(column(&tables, "hb", "v(a)")[2], (8.0_f64 / 3.0).sqrt(), 1e-5);
}

#[test]
fn an_oscillator_with_a_line_agrees_with_a_transient_analysis() {
    let start = stub(2e-3).replace("0 2p\n", "0 2p ic=1.6\n");
    let netlist = format!("{start}.pss 1g 0 a 64 10\n.tran 2p 200n 0 2p uic");
    let (tables, warnings) = run(&netlist).unwrap();
    assert!(warnings.contains(&SimWarning::NotShooting));
    let (time, value) = (column(&tables, "tran", "time"), column(&tables, "tran", "v(a)"));
    let mut rises = Vec::new();
    for (time, value) in time.windows(2).zip(value.windows(2)) {
        if value[0] < 0.0 && value[1] >= 0.0 {
            rises.push(time[0] - value[0] * (time[1] - time[0]) / (value[1] - value[0]));
        }
    }
    let period = (rises[rises.len() - 1] - rises[rises.len() - 51]) / 50.0;
    // This is 1.8e-4 above the resonance, because of the harmonics.
    let frequency = column(&tables, "pssinfo", "frequency")[0];
    close(frequency * period, 1.0, 1e-5);
    assert!(frequency > 1.0001 * resonance());
    assert_eq!(column(&tables, "pssinfo", "stable")[0], 0.5);
    assert_eq!(column(&tables, "pssfreq", "v(a)").len(), 20);
}

/// The noise current of the resistor turns the phase by `i sin(w t) / (C A)`. The line stores as much
/// as a capacitor of `T / (Z sin^2(w T))`, half of which is electric.
#[test]
fn a_line_sets_the_phase_noise_of_an_oscillator() {
    let netlist = format!("{}.pnoise v(a) dec 1 1k 100k fund=1g harmonics=6 osc=a", stub(1e-4));
    let (tables, _) = run(&netlist).unwrap();
    let omega = TAU * resonance();
    let stored = 0.5 * (2e-12 + 0.2e-9 * 0.02 / (omega * 0.2e-9).sin().powi(2));
    let amplitude = (8.0_f64 / 3.0).sqrt();
    let current = 4.0 * BOLTZMANN * KELVIN / 50.0;
    let diffusion = current / (4.0 * (stored * amplitude * omega).powi(2));
    close(column(&tables, "pnoiseinfo", "diffusion")[0], diffusion, 2e-4);
    let noise = column(&tables, "pnoise", "phase_noise");
    let expected = 10.0 * (resonance().powi(2) * diffusion / 1e6).log10();
    assert!((noise[0] - expected).abs() < 1e-3, "{noise:?} {expected}");
    assert!(noise[2] - noise[0] + 40.0 < 1e-3);
}

/// Without lines there are two methods, which share neither equations nor the steady state.
#[test]
fn phase_noise_of_both_methods_agrees() {
    let tank = "L1 a 0 1u\nC1 a 0 1n ic=1\nR1 a 0 1k\nR2 a b 2k\nD1 b 0 d\nD2 0 b d\n\
                .model d d(is=1e-12 cjo=1p kf=3e-13 af=1)\nB1 a 0 i=-1.3m*v(a)\n";
    let statement = ".pnoise v(a) dec 1 100 1meg fund=5meg osc=a";
    let (balance, _) = run(&format!("{tank}{statement} harmonics=50")).unwrap();
    let (shooting, _) = run(&format!("{tank}{statement} settle=5u points=1000 uic")).unwrap();
    let noise = [&balance, &shooting].map(|tables| column(tables, "pnoise", "phase_noise"));
    for (a, b) in noise[0].iter().zip(noise[1]) {
        assert!((a - b).abs() < 0.02, "{noise:?}");
    }
    // Flicker noise falls by 30 dB per decade.
    assert!(noise[0][1] - noise[0][0] < -21.0, "{noise:?}");
    for name in ["frequency", "amplitude", "diffusion"] {
        let [a, b] = [&balance, &shooting].map(|tables| column(tables, "pnoiseinfo", name)[0]);
        close(a, b, 5e-4);
    }
    let [a, b] = [&balance, &shooting].map(|tables| column(tables, "pnoiseinfo", "limit")[0]);
    assert_eq!(a, b);
}

#[test]
fn a_matched_line_only_delays_a_steady_state() {
    // A quarter of a period: the sine at the far end is a negative cosine at half the voltage.
    let line = "V1 in 0 sin(0 2 100meg)\nR1 in a 50\nT1 a 0 b 0 z0=50 td=2.5n\nR2 b 0 50\n";
    let (tables, warnings) = run(&format!("{line}.pss 100meg 1u b 64 4")).unwrap();
    assert_eq!(warnings, [SimWarning::NotShooting]);
    let fundamental = &column(&tables, "pssfreq", "v(b)")[2..4];
    assert!((fundamental[0] + 1.0).abs() < 1e-9 && fundamental[1].abs() < 1e-9);
    let (time, value) = (column(&tables, "pss", "time"), column(&tables, "pss", "v(b)"));
    for (time, value) in time.iter().zip(value) {
        assert!((value + (TAU * 1e8 * time).cos()).abs() < 1e-9);
    }
}

#[test]
fn the_noise_of_a_line_at_rest_is_that_of_noise() {
    let line = "V1 in 0 dc 0 ac 1 sin(0 1m 1g)\nR1 in a 50\nO1 a 0 b 0 lossy\nR2 b 0 75\n\
                .model lossy ltra(r=20 l=250n c=100p len=0.3)\n";
    for (periodic, plain) in [
        ("lin 3 100meg 900meg fund=1g harmonics=2", "lin 3 100meg 900meg"),
        ("lin 3 100meg 900meg fund=1g harmonic=1", "lin 3 1.1g 1.9g"),
        ("lin 3 100meg 900meg fund=1g f2=1.3g harmonics=2 harmonic2=1", "lin 3 1.4g 2.2g"),
    ] {
        let statements = format!("{line}.pnoise v(b) V1 {periodic}\n.noise v(b) V1 {plain}");
        let (tables, _) = run(&statements).unwrap();
        for name in ["onoise_spectrum", "inoise_spectrum"] {
            let own = column(&tables, "pnoise", name);
            for (own, plain) in own.iter().zip(column(&tables, "noise", name)) {
                close(*own, *plain, 1e-9);
            }
        }
        let own = column(&tables, "pnoise", "onoise_o1")[0];
        assert!(own > 0.2 * column(&tables, "pnoise", "onoise_spectrum")[0]);
    }
}

/// A multiplier moves the noise from 1 GHz +- f to f. A shorted stub of a quarter of a wave at 1 GHz
/// lets it pass, and one of half a wave shorts it.
#[test]
fn a_stub_filters_the_noise_that_is_mixed_down() {
    let mixer = |delay: &str| {
        format!(
            "V1 in 0 0\nR1 in a 50\nT1 a 0 0 0 z0=50 td={delay}\nVlo lo 0 sin(0 2 1g)\n\
             B1 out 0 v=v(a)*v(lo)\nR2 out 0 1\n\
             .pnoise v(out) V1 lin 1 1k 1k fund=1g harmonics=3 input=1"
        )
    };
    let (open, _) = run(&mixer("0.25n")).unwrap();
    let density = 4.0 * BOLTZMANN * KELVIN * 50.0;
    // Both sidebands of 1 GHz, each with half the amplitude of the sine.
    close(column(&open, "pnoise", "onoise_r1")[0].powi(2), 2.0 * density, 1e-6);
    close(column(&open, "pnoise", "inoise_spectrum")[0].powi(2), 2.0 * density, 1e-6);
    let (shorted, _) = run(&mixer("0.5n")).unwrap();
    assert!(column(&shorted, "pnoise", "onoise_r1")[0].powi(2) < 1e-9 * density);
}

#[test]
fn a_line_without_a_source_of_energy_does_not_oscillate() {
    let rests = "V1 a 0 1\nT1 a 0 b 0 z0=50 td=1n\nR1 b 0 50\n";
    for statement in [".pss 1k 0 b 64 4", ".hb 1k 3 osc=b", ".pnoise v(b) lin 1 1 1 fund=1k osc=b"]
    {
        let error = run(&format!("{rests}{statement}")).unwrap_err();
        let SimError::Periodic { failure, .. } = error else { panic!("{error:?}") };
        assert_eq!(failure, PeriodicFailure::NoOscillation, "{statement}");
    }
}
