//! MOS levels 2 and 3 beyond the comparison with ngspice.

use ohmic_device::Options;
use ohmic_models::build;

use crate::circuit::Circuit;
use crate::deck::Deck;

/// Cards that use every correction, without and with a limited drift velocity.
const CARDS: [&str; 4] = [
    "level=2 vto=0.7 nsub=1e16 tox=30n ucrit=1e4 uexp=0.2 delta=1 xj=0.3u nfs=2e11",
    "level=2 vto=0.7 nsub=1e16 tox=30n ucrit=1e4 uexp=0.2 delta=1 xj=0.3u vmax=5e4",
    "level=3 vto=0.7 nsub=1e16 tox=30n theta=0.1 eta=0.05 kappa=0.5 delta=1 xj=0.3u nfs=2e11",
    "level=3 vto=0.7 nsub=1e16 tox=30n theta=0.1 eta=0.05 kappa=0.5 delta=1 xj=0.3u vmax=5e4",
];

fn transistor(card: &str) -> Circuit {
    Circuit::new(&format!(
        "vd d 0 0\nvg g 0 0\nvb b 0 0\nm1 d g 0 b mm w=20u l=2u\n.model mm nmos {card}"
    ))
}

/// One quantity of the transistor at `[vg, vd, vb]`.
fn at(circuit: &mut Circuit, bias: [f64; 3], name: &str) -> f64 {
    for (source, volts) in ["vg", "vd", "vb"].into_iter().zip(bias) {
        circuit.set(source, "dc", volts).unwrap();
    }
    let solution = circuit.solve();
    circuit.query(&solution, "m1", name).unwrap()
}

/// Between two neighbouring points of a fine sweep the current moves by no
/// more than the conductances allow, also where the equations change.
#[test]
fn currents_do_not_jump() {
    const STEP: f64 = 2e-3;
    for card in CARDS {
        let mut circuit = transistor(card);
        let mut sweep = |bias: &dyn Fn(f64) -> [f64; 3], from: f64| {
            let mut last: Option<f64> = None;
            for k in 0..1500 {
                let point = bias(from + f64::from(k) * STEP);
                let current = at(&mut circuit, point, "id");
                if let Some(last) = last {
                    // No conductance of this size reaches 2 mS here.
                    assert!((current - last).abs() < 2e-3 * STEP, "{card} at {point:?}");
                }
                last = Some(current);
            }
        };
        sweep(&|v| [v, 2.0, -1.0], 0.0);
        sweep(&|v| [2.0, v, -1.0], -0.5);
        sweep(&|v| [2.0, 2.0, v], -2.7);
    }
}

/// The output conductance has no jump at the edge of saturation when the
/// channel is not limited by the drift velocity.
#[test]
fn output_conductance_is_continuous_at_saturation() {
    for card in [CARDS[0], CARDS[2]] {
        let mut circuit = transistor(card);
        let edge = at(&mut circuit, [2.0, 3.0, -1.0], "vdsat");
        let [below, above] =
            [-1e-6, 1e-6].map(|by| at(&mut circuit, [2.0, edge + by, -1.0], "gds"));
        assert!((below / above - 1.0).abs() < 1e-3, "{card}: {below:e} and {above:e}");
    }
}

/// The equation for the drift velocity holds without a body effect, and it has
/// no solution below threshold, where there is no channel. ngspice leaves the
/// first case without a limit and finds a current in the second.
#[test]
fn drift_velocity_limits_level_2_everywhere() {
    let mut circuit = transistor("level=2 vto=0.8 kp=50u uo=464 vmax=5e4");
    let saturation = at(&mut circuit, [3.0, 5.0, 0.0], "vdsat");
    let (drive, critical) = (2.2, 5e4 * 2e-6 / 464e-4);
    let (integral, charge) =
        ((drive - 0.5 * saturation) * saturation, critical * (drive - saturation));
    assert!((integral / charge - 1.0).abs() < 1e-9, "{saturation}");
    let mut circuit = transistor("level=2 vto=0.8 kp=50u uo=464 gamma=0.6 vmax=5e4");
    assert!(at(&mut circuit, [0.5, 3.0, -1.0], "id").abs() < 1e-11);
}

#[test]
fn parameters_of_other_levels_are_ignored_with_a_reason() {
    let ignored = |card: &str| {
        let deck = Deck::parse(&format!("m1 d g 0 b mm\n.model mm nmos {card}"));
        let mut warnings = Vec::new();
        let mut layout = deck.layout;
        build(&deck.elements, &Options::default(), &mut layout, &mut warnings).unwrap();
        let mut names: Vec<_> = warnings.iter().map(|warning| warning.parameter.clone()).collect();
        names.sort();
        names
    };
    assert_eq!(
        ignored("level=2 eta=1 theta=1 kappa=1 ucrit=1 utra=1"),
        ["eta", "kappa", "theta", "utra"]
    );
    assert_eq!(
        ignored("level=3 eta=1 lambda=1 ucrit=1 uexp=0 neff=1"),
        ["lambda", "neff", "ucrit", "uexp"]
    );
    assert!(ignored("level=1 lambda=1").is_empty());
}
