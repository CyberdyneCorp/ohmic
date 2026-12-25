//! Behaviour of field-effect transistors beyond the comparison with ngspice.

use crate::circuit::{Circuit, STATIC};

const EPS_OX: f64 = 3.9 * 8.854_187_812_8e-12;
const MOS: &str = "vd d 0 5\nvg g 0 3\nvb b 0 0\nm1 d g 0 b mn w=10u l=1u\n.model mn nmos vto=0.7 kp=50u phi=0.6 tox=10n lambda=0";

/// Oxide capacitance of the transistor above.
fn oxide() -> f64 {
    EPS_OX / 10e-9 * 10e-6 * 1e-6
}

fn capacitances(gate: f64, drain: f64) -> [f64; 3] {
    let mut circuit = Circuit::new(MOS);
    circuit.set("vg", "dc", gate).unwrap();
    circuit.set("vd", "dc", drain).unwrap();
    let at = circuit.solve();
    ["cgs", "cgd", "cgb"].map(|name| circuit.query(&at, "m1", name).unwrap() / oxide())
}

fn close(actual: [f64; 3], expected: [f64; 3], tolerance: f64) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < tolerance, "{actual} is not {expected}");
    }
}

#[test]
fn gate_capacitances_in_each_region() {
    close(capacitances(-2.0, 0.0), [0.0, 0.0, 1.0], 1e-9);
    close(capacitances(0.4, 0.0), [0.0, 0.0, 0.5], 1e-9);
    close(capacitances(3.0, 5.0), [2.0 / 3.0, 0.0, 0.0], 1e-9);
    close(capacitances(3.0, 0.0), [0.5, 0.5, 0.0], 1e-9);
}

/// The gate charge in the linear region is the integral over the channel,
/// which holds whatever the split between source and drain.
#[test]
fn channel_charge_is_the_integral_over_the_channel() {
    let circuit = Circuit::new(MOS);
    let node = |name| circuit.index(name);
    let charge = |gate: f64, drain: f64| {
        let mut x = vec![0.0; circuit.size()];
        x[node("g")] = gate;
        x[node("d")] = drain;
        let state = circuit.settle(&x, STATIC).unwrap();
        circuit.load(&x, &state, STATIC).q[node("g")] / oxide()
    };
    for (gate, drain) in [(3.0, 0.0), (3.0, 0.5), (3.0, 1.5), (2.0, 1.0), (4.0, -1.0)] {
        // phi / 4 is the constant shift of the drive in inversion.
        let (a, b) = (gate - 0.7 + 0.15, gate - drain - 0.7 + 0.15);
        let expected = 2.0 / 3.0 * (a * a + a * b + b * b) / (a + b);
        assert!((charge(gate, drain) - expected).abs() < 1e-12);
    }
}

/// Driving a closed path of bias must return every charge to where it was, to
/// the last bit: this is what the original Meyer model does not do.
#[test]
fn charge_does_not_depend_on_the_path() {
    let circuit = Circuit::new(MOS);
    let charges = |start: f64| {
        let mut x = vec![0.0; circuit.size()];
        let mut state = circuit.settle(&vec![start; circuit.size()], STATIC).unwrap();
        x[circuit.index("g")] = 1.4;
        x[circuit.index("d")] = 0.6;
        loop {
            let loads = circuit.load(&x, &state, STATIC);
            state = loads.state;
            if !loads.limited {
                return loads.q;
            }
        }
    };
    assert_eq!(charges(-4.0), charges(4.0));
}

/// Published derivation of threshold, body effect and surface potential from
/// the doping, evaluated by hand for `tox = 20 nm` and `nsub = 1e16 cm⁻³`.
#[test]
fn parameters_follow_from_the_process() {
    let deck = "vd d 0 5\nvg g 0 3\nm1 d g 0 0 mn\n.model mn nmos tox=20n nsub=1e16";
    let circuit = Circuit::new(deck);
    let at = circuit.solve();
    let vt: f64 = 1.380_649e-23 / 1.602_176_634e-19 * 300.15;
    let phi = 2.0 * vt * (1e16f64 / 1.45e10).ln();
    let cox = EPS_OX / 20e-9;
    let gamma = (2.0f64 * 11.7 * 8.854_187_812_8e-12 * 1.602_176_634e-19 * 1e22).sqrt() / cox;
    let gap = 1.16 - 7.02e-4 * 300.15 * 300.15 / (300.15 + 1108.0);
    // An n+ gate over p silicon: the flat-band voltage is minus half the gap and the Fermi level.
    let threshold = -gap / 2.0 - phi / 2.0 + phi + gamma * phi.sqrt();
    let von = circuit.query(&at, "m1", "von").unwrap();
    assert!((von - threshold).abs() < 1e-9, "{von} is not {threshold}");
    let saturation = 0.5 * 600e-4 * cox * (3.0 - threshold) * (3.0 - threshold);
    let current = circuit.query(&at, "m1", "id").unwrap();
    assert!((current / saturation - 1.0).abs() < 1e-6, "{current} is not {saturation}");
}

/// Exchanging drain and source changes the sign of the current and nothing else.
#[test]
fn drain_and_source_are_interchangeable() {
    let models = "\n.model mn nmos vto=0.7 gamma=0.4 lambda=0.02 tox=20n\n.model jn njf vto=-2 lambda=0.02 b=0.7";
    let current = |device: &str| {
        let circuit = Circuit::new(&format!("vd d 0 1.2\nvg g 0 0.3\nvb b 0 -1\n{device}{models}"));
        circuit.solve().x[circuit.index("vd")]
    };
    // The bulk current differs, but it is far below these.
    let ratio = current("m1 d g 0 b mn m=3") / current("m1 0 g d b mn m=3");
    assert!((ratio - 1.0).abs() < 1e-9);
    assert!((current("j1 d g 0 jn") / current("j1 0 g d jn") - 1.0).abs() < 1e-9);
}
