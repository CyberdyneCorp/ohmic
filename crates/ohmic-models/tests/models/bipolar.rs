//! Behaviour of the bipolar transistor beyond the comparison with ngspice.

use num_complex::Complex64;

use ohmic_device::Options;

use crate::circuit::Circuit;
use crate::deck::Deck;

const TRANSISTOR: &str = "vb b 0 0.7 ac 1\nvc c 0 2\nq1 c b 0 qm\n";

/// The transconductance falls and turns as a second-order Bessel filter:
/// `1 / (1 + s + s²/3)` with `s = jω ptf tf`.
#[test]
fn excess_phase_is_a_bessel_delay() {
    let model = ".model qm npn is=1e-15 tf=1n";
    let plain = Circuit::new(&format!("{TRANSISTOR}{model}"));
    let late = Circuit::new(&format!("{TRANSISTOR}{model} ptf=60"));
    let (at_plain, at_late) = (plain.solve(), late.solve());
    let current = |circuit: &Circuit, at, f| circuit.ac(at, f)[circuit.index("vc")];
    let direct = plain.solve().x[plain.index("vc")];
    assert!((late.solve().x[late.index("vc")] / direct - 1.0).abs() < 1e-9);
    for frequency in [1e6, 1e8, 5e8] {
        let s = Complex64::i() * std::f64::consts::TAU * frequency * 60f64.to_radians() * 1e-9;
        let filter = 1.0 / (1.0 + s + s * s / 3.0);
        let ratio = current(&late, &at_late, frequency) / current(&plain, &at_plain, frequency);
        assert!((ratio - filter).norm() < 1e-6, "{ratio} is not {filter} at {frequency}");
    }
    // At the frequency 1 / (2 π tf), the phase is ptf to within the Bessel error.
    let ratio = current(&late, &at_late, 1.0 / (std::f64::consts::TAU * 1e-9))
        / current(&plain, &at_plain, 1.0 / (std::f64::consts::TAU * 1e-9));
    assert!((ratio.arg().to_degrees() + 60.0).abs() < 1.5, "{}", ratio.arg().to_degrees());
}

/// The base resistance changes with bias, and the matrix knows it. Compare the
/// low-frequency base conductance with the slope of the static curve.
#[test]
fn small_signal_base_current_is_the_slope_of_the_static_one() {
    for model in ["rb=500 rbm=50 irb=20u", "rb=500 rbm=50 ikf=1m"] {
        let deck = format!("{TRANSISTOR}.model qm npn is=1e-15 bf=50 {model}");
        let at = |volts: f64| {
            let mut circuit = Circuit::new(&deck);
            circuit.set("vb", "dc", volts).unwrap();
            let solution = circuit.solve();
            let small = circuit.ac(&solution, 0.0)[circuit.index("vb")].re;
            (solution.x[circuit.index("vb")], small)
        };
        let step = 1e-4;
        let slope = (at(0.85 + step).0 - at(0.85 - step).0) / (2.0 * step);
        assert!((at(0.85).1 / slope - 1.0).abs() < 1e-5, "{} is not {slope}", at(0.85).1);
    }
}

/// Collector current at `[vc, vb]` of a transistor with quasi-saturation.
fn saturated(instance: &str, model: &str, [vc, vb]: [f64; 2], celsius: f64) -> f64 {
    let deck = format!(
        "vb b 0 {vb}\nvc c 0 {vc}\nq1 c b 0 qm {instance}\n\
         .model qm npn is=1e-15 xti=0 eg=1e-9 rco=50 {model}"
    );
    let options = Options { temperature: celsius + 273.15, ..Options::default() };
    let circuit = Circuit::from_deck(Deck::parse(&deck), options).unwrap();
    circuit.solve().x[circuit.index("vc")]
}

/// The epitaxial layer grows with the area, like the rest, and only slows the
/// collector where the junction is close to forward bias.
#[test]
fn quasi_saturation_scales_with_the_area() {
    for bias in [[0.1, 0.78], [0.0, 0.7], [3.0, 0.85]] {
        let large = saturated("area=3", "", bias, 27.0);
        let several = saturated("m=3", "", bias, 27.0);
        assert!((large / several - 1.0).abs() < 1e-6, "{large} is not {several} at {bias:?}");
    }
    let [slow, fast] = ["", "rco=1u"].map(|model| saturated("", model, [0.2, 0.8], 27.0));
    assert!(slow.abs() < 0.5 * fast.abs(), "{slow} and {fast}");
}

/// The reported power is all that enters where there are no series resistances.
#[test]
fn the_epitaxial_layer_counts_in_the_power() {
    for (kind, sign) in [("npn", 1.0), ("pnp", -1.0)] {
        let circuit = Circuit::new(&format!(
            "vb b 0 {}\nvc c 0 {}\nq1 c b 0 qm m=2\n.model qm {kind} is=1e-15 rco=50 gamma=1n",
            0.8 * sign,
            2.0 * sign
        ));
        let at = circuit.solve();
        let given = |source: &str, volts: f64| -at.x[circuit.index(source)] * volts * sign;
        let power = circuit.query(&at, "q1", "p").unwrap();
        assert!((power / (given("vb", 0.8) + given("vc", 2.0)) - 1.0).abs() < 1e-6, "{power}");
    }
}

/// With `quasimod=1` the parameters move with the temperature as published.
#[test]
fn quasi_saturation_follows_the_temperature() {
    let (hot, cold) = (400.15f64, 300.15f64);
    let ratio = hot / cold;
    let growth = 1.206 / 8.617_333_262e-5 * (1.0 / cold - 1.0 / hot);
    let written = format!(
        "rco={:e} vo={:e} gamma={:e}",
        50.0 * ratio.powf(2.42),
        2.0 * ratio.powf(2.42 - 0.87),
        1e-12 * ratio.powi(3) * growth.exp(),
    );
    let bias = [0.1, 0.9];
    let moved = saturated("", "vo=2 gamma=1e-12 quasimod=1", bias, 127.0);
    let expected = saturated("", &written, bias, 127.0);
    assert!((moved / expected - 1.0).abs() < 1e-6, "{moved} is not {expected}");
    let fixed = saturated("", "vo=2 gamma=1e-12", bias, 127.0);
    assert!((fixed / expected - 1.0).abs() > 1e-2, "{fixed} is {expected}");
}

/// `rbm=0` lets the base resistance fall to nothing at high currents. At low
/// ones `rb` is still there.
#[test]
fn a_least_base_resistance_of_zero_keeps_the_base_resistance() {
    let currents = |model: &str| {
        let deck =
            format!("vb b 0 0.85\nvc c 0 2\nq1 c b 0 qm\n.model qm npn is=1e-15 bf=50 {model}");
        let circuit = Circuit::new(&deck);
        let at = circuit.solve();
        [at.x[circuit.index("vb")], at.x[circuit.index("vc")]]
    };
    let same = |a: &str, b: &str| {
        for (a_value, b_value) in currents(a).into_iter().zip(currents(b)) {
            assert!((a_value / b_value - 1.0).abs() < 1e-4, "{a}: {a_value}, {b}: {b_value}");
        }
    };
    // Without high-level injection the resistance does not depend on `rbm`.
    same("rb=500 rbm=0", "rb=500");
    for law in ["ikf=1m", "irb=20u", "irb=1e-20"] {
        same(&format!("rb=500 rbm=0 {law}"), &format!("rb=500 rbm=1m {law}"));
    }
}

/// Terminal currents reported by `query` are those of the sources.
#[test]
fn reported_currents_are_terminal_currents() {
    for (kind, sign, subs) in
        [("npn", 1.0, 1), ("npn", 1.0, -1), ("pnp", -1.0, 1), ("pnp", -1.0, -1)]
    {
        // The substrate junction conducts, so its current must be counted.
        let substrate = if subs == 1 { 1.0 } else { -1.0 } * sign;
        let deck = format!(
            "vc c 0 {}\nvb b 0 {}\nve e 0 0\nvs s 0 {}\nq1 c b e s qm m=2\n.model qm {kind} is=1e-15 iss=1e-15 subs={subs}",
            0.1 * sign,
            0.7 * sign,
            (if subs == 1 { 0.1 } else { 0.7 }) * sign + 0.6 * substrate,
        );
        let circuit = Circuit::new(&deck);
        let at = circuit.solve();
        for (name, source) in [("ic", "vc"), ("ib", "vb"), ("ie", "ve"), ("isub", "vs")] {
            let reported = circuit.query(&at, "q1", name).unwrap();
            let actual = -at.x[circuit.index(source)];
            assert!(actual.abs() > 1e-9, "{name} must be worth comparing");
            assert!(
                (reported / actual - 1.0).abs() < 1e-9,
                "{kind} {subs} {name}: {reported} {actual}"
            );
        }
    }
}

/// VBIC in saturation, where its parasitic transistor feeds the substrate.
#[test]
fn reported_currents_of_vbic_are_terminal_currents() {
    for (kind, sign) in [("npn", 1.0), ("pnp", -1.0)] {
        let circuit = Circuit::new(&format!(
            "vc c 0 {}\nvb b 0 {}\nve e 0 0\nvs s 0 {}\nq1 c b e s qm m=2\n\
             .model qm {kind} level=4 is=1e-16 rci=50 rbi=80 rbp=40 rs=20 isp=1e-15 ibcip=1e-17",
            0.05 * sign,
            0.8 * sign,
            -sign
        ));
        let at = circuit.solve();
        for (name, source) in [("ic", "vc"), ("ib", "vb"), ("ie", "ve"), ("is", "vs")] {
            let reported = circuit.query(&at, "q1", name).unwrap();
            let actual = -at.x[circuit.index(source)];
            assert!(actual.abs() > 1e-9, "{name} must be worth comparing");
            assert!((reported / actual - 1.0).abs() < 1e-9, "{kind} {name}: {reported} {actual}");
        }
    }
}
