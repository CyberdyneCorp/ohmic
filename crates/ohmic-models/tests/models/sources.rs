//! Independent sources and the storage elements next to them.

use ohmic_device::{ElementKind, Waveform};

use crate::circuit::{Circuit, Moment, STATIC};
use crate::deck::Deck;

fn with_waveform(deck: &str, waveform: &Waveform, dc: Option<f64>) -> Circuit {
    let mut deck = Deck::parse(deck);
    for element in &mut deck.elements {
        if let ElementKind::VoltageSource(source) | ElementKind::CurrentSource(source) =
            &mut element.kind
        {
            (source.waveform, source.dc) = (Some(waveform.clone()), dc);
        }
    }
    Circuit::from_deck(deck, Default::default()).unwrap()
}

const RAMP: Waveform = Waveform::Pulse {
    v1: 1.0,
    v2: 3.0,
    td: 1.0,
    tr: 2.0,
    tf: 1.0,
    pw: 1.0,
    per: 10.0,
    np: f64::INFINITY,
};

fn value(circuit: &Circuit, moment: Moment) -> f64 {
    let at = circuit.try_solve(moment).unwrap();
    at.x[circuit.index("a")]
}

#[test]
fn waveforms_apply_only_in_transient_analysis() {
    let circuit = with_waveform("v1 a 0 0\nr1 a 0 1", &RAMP, Some(7.0));
    let at = |time| Moment { time, transient: true, ..STATIC };
    assert!((value(&circuit, STATIC) - 7.0).abs() < 1e-12);
    assert!((value(&circuit, at(0.0)) - 1.0).abs() < 1e-12);
    assert!((value(&circuit, at(2.0)) - 2.0).abs() < 1e-12);
    // Without a DC value, the waveform at time zero is the DC value.
    let circuit = with_waveform("v1 a 0 0\nr1 a 0 1", &RAMP, None);
    assert!((value(&circuit, Moment { time: 2.0, ..STATIC }) - 1.0).abs() < 1e-12);
}

#[test]
fn ramped_sources() {
    let circuit = with_waveform("i1 0 a 0 m=2\nr1 a 0 1", &RAMP, Some(3.0));
    let half = Moment { source_scale: 0.5, ..STATIC };
    assert!((value(&circuit, half) - 3.0).abs() < 1e-12);
    let half = Moment { source_scale: 0.5, transient: true, time: 2.0, ..STATIC };
    assert!((value(&circuit, half) - 2.0).abs() < 1e-12);
}

#[test]
fn breakpoints_reach_the_engine() {
    let circuit = with_waveform("v1 a 0 0\ni1 a 0 0", &RAMP, None);
    let next = |time| {
        circuit
            .devices
            .iter()
            .filter_map(|batch| batch.next_breakpoint(time))
            .fold(f64::INFINITY, f64::min)
    };
    assert_eq!([next(0.0), next(1.0), next(3.5), next(5.0)], [1.0, 3.0, 4.0, 11.0]);
}

#[test]
fn excitation_has_magnitude_and_phase() {
    let mut circuit = Circuit::new("v1 a 0 0 ac 2\nr1 a 0 1k\ni1 0 b 0 ac 3\nr2 b 0 10");
    assert!(circuit.set("v1", "acphase", 90.0).unwrap());
    let at = circuit.solve();
    let response = circuit.ac(&at, 1.0);
    let (a, b) = (response[circuit.index("a")], response[circuit.index("b")]);
    assert!((a.re.abs() < 1e-12) && (a.im - 2.0).abs() < 1e-12, "{a}");
    assert!((b.re - 30.0).abs() < 1e-9 && b.im.abs() < 1e-12, "{b}");
}

/// A resonant circuit has its peak where theory says.
#[test]
fn series_resonance() {
    let circuit = Circuit::new("v1 a 0 0 ac 1\nl1 a b 1u\nc1 b c 1n\nr1 c 0 5");
    let at = circuit.solve();
    let resonance = 1.0 / (std::f64::consts::TAU * (1e-6f64 * 1e-9).sqrt());
    let out = circuit.ac(&at, resonance)[circuit.index("c")];
    assert!((out.re - 1.0).abs() < 1e-9 && out.im.abs() < 1e-9, "{out}");
}

/// Perfectly coupled windings transform voltages by the ratio of turns, and the
/// coupling coefficient survives multipliers and temperature.
#[test]
fn coupling_follows_the_inductors() {
    let deck =
        "v1 a 0 0 ac 1\nr1 a p 1m\nl1 p 0 1m m=2 tc1=1m\nl2 s 0 4m tc1=3m\nk1 l1 l2 1\nr2 s 0 1meg";
    for (celsius, tc) in [(27.0, 0.0f64), (127.0, 100.0)] {
        let circuit = Circuit::at(deck, celsius);
        let at = circuit.solve();
        let out = circuit.ac(&at, 1e6)[circuit.index("s")].norm();
        let turns = (4.0 * (1.0 + 3e-3 * tc) / (0.5 * (1.0 + 1e-3 * tc))).sqrt();
        assert!((out / turns - 1.0).abs() < 1e-4, "{out} is not {turns}");
    }
}

#[test]
fn resistor_noise_is_nyquist() {
    let circuit = Circuit::at("r1 a 0 10k\nr2 a 0 10k noisy=0", 100.0);
    let at = circuit.solve();
    let expected = (4.0f64 * 1.380_649e-23 * 373.15 / 1e4).sqrt() * 5e3;
    assert!((circuit.noise(&at, 1e3, circuit.index("a")) / expected - 1.0).abs() < 1e-12);
}
