//! Behaviour of field-effect transistors beyond the comparison with ngspice.

use ohmic_device::{EvalContext, GateChargeModel, Options};

use crate::circuit::{Circuit, STATIC};
use crate::deck::Deck;

const EPS_OX: f64 = 3.9 * 8.854_187_812_8e-12;
const MOS: &str = "vd d 0 5\nvg g 0 3\nvb b 0 0\nm1 d g 0 b mn w=10u l=1u\n.model mn nmos vto=0.7 kp=50u phi=0.6 tox=10n";

const MESFET: &str =
    "vd d 0 5\nvg g 0 3\nz1 d g 0 mz\n.model mz nmf vto=-1.5 cgs=2p cgd=0.5p pb=0.8 lambda=0.05";

/// Transistors of the levels 2 to 6, one for each law of the channel and of the gate.
const UNIFIED: [&str; 6] = [
    "nmf level=2 vto=-1",
    "nmf level=3 vto=-1",
    "nmf level=4 vto=-1",
    "nhfet",
    "nhfet gatemod=1 a1=0.1 a2=0.2",
    "nhfet level=6 js=1e-3 n=2 cf=10f",
];

fn unified(model: &str) -> String {
    format!("vd d 0 1\nvg g 0 0.4\nz1 d g 0 mz l=1u w=20u\n.model mz {model}")
}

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

/// In a transient analysis every step adds the mean of the capacitances at its
/// ends times the change of voltage.
#[test]
fn gate_charge_adds_up_along_the_path() {
    let circuit = Circuit::new(MOS);
    let (gate, drain) = (circuit.index("g"), circuit.index("d"));
    let path = [(0.0, 5.0), (0.5, 4.0), (1.5, 2.0), (3.0, 0.5), (3.0, -0.5)];
    let mut x = vec![0.0; circuit.size()];
    (x[gate], x[drain]) = path[0];
    let mut accepted = circuit.settle(&x, STATIC).unwrap();
    let mut expected = circuit.load(&x, &accepted, STATIC).q[gate];
    for ends in path.windows(2) {
        let [from, to] = [capacitances(ends[0].0, ends[0].1), capacitances(ends[1].0, ends[1].1)];
        let (by_gate, by_drain) = (ends[1].0 - ends[0].0, ends[1].1 - ends[0].1);
        let steps = [by_gate, by_gate - by_drain, by_gate];
        expected += (0..3).map(|k| 0.5 * (from[k] + to[k]) * steps[k] * oxide()).sum::<f64>();
        (x[gate], x[drain]) = ends[1];
        let mut state = accepted.clone();
        let charge = loop {
            let cx = circuit.context(&x, &state, STATIC);
            let loads = circuit.evaluate(&EvalContext { accepted: Some(&accepted), ..cx });
            state = loads.state;
            if !loads.limited {
                break loads.q[gate];
            }
        };
        accepted = state;
        assert!((charge / expected - 1.0).abs() < 1e-9, "{charge:e} is not {expected:e}");
    }
}

/// The conserving model gives the charge at a bias to the last bit, however
/// the transistor got there, and the derivatives of exactly that charge.
#[test]
fn conserved_gate_charge_does_not_depend_on_the_path() {
    charge_has_no_memory(MOS, oxide());
    charge_has_no_memory(MESFET, 2e-12);
    for model in UNIFIED {
        charge_has_no_memory(&unified(model), 5e-14);
    }
    for level in [
        "level=2 nsub=1e16 xj=0.2u delta=1 nfs=1e11 ucrit=1e4 uexp=0.2",
        "level=3 nsub=1e16 xj=0.2u delta=1 nfs=1e11 theta=0.1 eta=0.02 vmax=1e5",
    ] {
        charge_has_no_memory(&format!("{MOS} {level}"), oxide());
    }
    let power = "level=6 nsub=1e16 kc=20u kv=1.2 nv=0.7 nc=1.3 gamma1=0.03 sigma=0.02";
    charge_has_no_memory(&MOS.replace("kp=50u", power), oxide());
}

/// `scale` is a capacitance of the size of those of the device.
fn charge_has_no_memory(deck: &str, scale: f64) {
    let options = Options { gate_charge: GateChargeModel::Conserving, ..Options::default() };
    let circuit = Circuit::from_deck(Deck::parse(deck), options).unwrap();
    let (gate, drain) = (circuit.index("g"), circuit.index("d"));
    let load = |vg: f64, vd: f64, start: f64| {
        let mut x = vec![0.0; circuit.size()];
        (x[gate], x[drain]) = (vg, vd);
        let mut state = circuit.settle(&vec![start; circuit.size()], STATIC).unwrap();
        let accepted = state.clone();
        loop {
            let cx = circuit.context(&x, &state, STATIC);
            let loads = circuit.evaluate(&EvalContext { accepted: Some(&accepted), ..cx });
            state.clone_from(&loads.state);
            if !loads.limited {
                return loads;
            }
        }
    };
    for (vg, vd) in [(-1.0, 0.0), (0.5, 0.2), (1.4, 0.3), (1.4, -0.3), (3.0, 5.0)] {
        assert_eq!(load(vg, vd, -4.0).q, load(vg, vd, 4.0).q);
        let step = 1e-5;
        let (low, high) = (load(vg, vd - step, 0.0), load(vg, vd + step, 0.0));
        for row in [gate, drain] {
            let estimate = (high.q[row] - low.q[row]) / (2.0 * step);
            let exact = load(vg, vd, 0.0).c[row][drain];
            assert!(
                (exact - estimate).abs() < 1e-5 * scale,
                "{deck}: {exact:e} is not {estimate:e}, {vg} {vd} {row}"
            );
        }
    }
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

/// By default a MESFET follows a path as in SPICE, but only the shares of
/// drain and source depend on it. The whole gate charge returns.
#[test]
fn the_gate_charge_of_a_mesfet_returns() {
    let circuit = Circuit::new(MESFET);
    let (gate, drain) = (circuit.index("g"), circuit.index("d"));
    let mut x = vec![0.0; circuit.size()];
    (x[gate], x[drain]) = (-3.0, 0.0);
    let mut accepted = circuit.settle(&x, STATIC).unwrap();
    let start = circuit.load(&x, &accepted, STATIC).q;
    for (vg, vd) in [(-3.0, 5.0), (0.2, 5.0), (0.2, 0.0), (-3.0, 0.0)] {
        (x[gate], x[drain]) = (vg, vd);
        let mut state = accepted.clone();
        let loads = loop {
            let cx = circuit.context(&x, &state, STATIC);
            let loads = circuit.evaluate(&EvalContext { accepted: Some(&accepted), ..cx });
            state.clone_from(&loads.state);
            if !loads.limited {
                break loads;
            }
        };
        accepted = state;
        if (vg, vd) == (-3.0, 0.0) {
            assert!((loads.q[gate] - start[gate]).abs() < 1e-9 * 2e-12);
            assert!((loads.q[drain] - start[drain]).abs() > 0.05 * 2e-12);
        }
    }
}

/// Exchanging drain and source changes the sign of the current and nothing else.
#[test]
fn drain_and_source_are_interchangeable() {
    let models = "\n.model mn nmos vto=0.7 gamma=0.4 lambda=0.02 tox=20n\n.model jn njf vto=-2 lambda=0.02 b=0.7\n.model zn nmf";
    let current = |device: &str| {
        let circuit = Circuit::new(&format!("vd d 0 1.2\nvg g 0 0.3\nvb b 0 -1\n{device}{models}"));
        circuit.solve().x[circuit.index("vd")]
    };
    // The bulk current differs, but it is far below these.
    let ratio = current("m1 d g 0 b mn m=3") / current("m1 0 g d b mn m=3");
    assert!((ratio - 1.0).abs() < 1e-9);
    assert!((current("j1 d g 0 jn") / current("j1 0 g d jn") - 1.0).abs() < 1e-9);
    assert!((current("z1 d g 0 zn") / current("z1 0 g d zn") - 1.0).abs() < 1e-9);
}

/// In ngspice the source of an HFET stays the source when it conducts backwards.
#[test]
fn the_ends_of_hfets_and_physical_mesfets_are_interchangeable() {
    for model in UNIFIED {
        let current = |ends: &str| {
            let deck = unified(model).replace("z1 d g 0", ends);
            let circuit = Circuit::new(&deck);
            circuit.solve().x[circuit.index("vd")]
        };
        let ratio = current("z1 d g 0") / current("z1 0 g d");
        assert!((ratio - 1.0).abs() < 1e-9, "{model}: {ratio}");
    }
}

/// A p-channel transistor is the mirror of an n-channel one, which `pmf` is not in ngspice.
#[test]
fn p_channel_transistors_mirror_n_channel_ones() {
    for (n, p) in [
        ("nmf level=2 ks=0.1 vsg=0.3", "pmf level=2 ks=0.1 vsg=-0.3"),
        (
            "nhfet level=6 vt0=0.2 mu=0.1 vs=1e5 eta=1.3 delta=3",
            "phfet level=6 vt0=-0.2 mu=0.1 vs=1e5 eta=1.3 delta=3",
        ),
    ] {
        let current = |deck: String| {
            let circuit = Circuit::new(&deck);
            circuit.solve().x[circuit.index("vd")]
        };
        let forward = current(unified(n));
        let mirrored =
            current(unified(p).replace("vd d 0 1", "vd d 0 -1").replace("g 0 0.4", "g 0 -0.4"));
        assert!((forward / mirrored + 1.0).abs() < 1e-9, "{n}: {forward} {mirrored}");
    }
}

/// Traps follow a slow signal only: `lambda` becomes `lambdahf` between the frequencies
/// `flo ± delfo`, and with it the output conductance, but not the operating point.
#[test]
fn traps_change_the_output_conductance_with_the_frequency() {
    let model = "nmf level=2 vto=-1 sigma0=0 lambda=0.05 lambdahf=0.2 flo=1meg delfo=100k";
    let conductance = |model: &str, frequency: f64| {
        let circuit = Circuit::new(&unified(model).replace("vd d 0 1", "vd d 0 1 ac 1"));
        let at = circuit.solve();
        -circuit.ac(&at, frequency)[circuit.index("vd")].re
    };
    let fixed =
        |lambda: &str| conductance(&format!("nmf level=2 vto=-1 sigma0=0 lambda={lambda}"), 1.0);
    assert!((conductance(model, 1.0) / fixed("0.05") - 1.0).abs() < 1e-6);
    assert!((conductance(model, 1e8) / fixed("0.2") - 1.0).abs() < 1e-6);
    // Without `tf` the frequencies are `e` times higher.
    let middle = conductance(model, 1e6 * std::f64::consts::E);
    assert!((2.0 * middle / (fixed("0.05") + fixed("0.2")) - 1.0).abs() < 1e-6);
}

/// The channel of a transistor of Parker and Skellern does not know which of its
/// ends is called the drain. In ngspice the fast feedback depends on it.
#[test]
fn a_parker_transistor_is_symmetrical() {
    let circuit = Circuit::new(
        "vd d 0 3 ac 1\nvg g 0 -0.6\nvx x 0 3 ac 1\nj1 d g 0 jm\nj2 0 g x jm\n\
         .model jm njf level=2 vst=0.05 lfgam=0.02 hfgam=0.08 hfeta=0.05 hfe1=0.02 taug=1u taud=2u delta=9",
    );
    let at = circuit.solve();
    for frequency in [1e3, 1.6e5, 1e9] {
        let response = circuit.ac(&at, frequency);
        let [forward, reverse] = ["vd", "vx"].map(|name| response[circuit.index(name)]);
        assert!((forward - reverse).norm() < 1e-9 * forward.norm(), "{forward} {reverse}");
    }
}
