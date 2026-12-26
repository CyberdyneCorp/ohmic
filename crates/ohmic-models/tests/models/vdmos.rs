//! Behaviour of the power MOSFET beyond the comparison with ngspice.

use ohmic_device::Options;
use ohmic_models::build;

use crate::circuit::{Circuit, STATIC};
use crate::deck::Deck;

/// Value of an unknown with the drain source at `volts`.
fn at_drain(circuit: &mut Circuit, volts: f64, unknown: &str) -> f64 {
    circuit.set("vd", "dc", volts).unwrap();
    circuit.solve().x[circuit.index(unknown)]
}

/// Checks that a slow small signal at the drain moves `unknowns` as a change
/// of the operating point does.
fn small_signal_follows_the_operating_point(deck: &str, volts: f64, unknowns: &[&str]) {
    let mut circuit = Circuit::new(deck);
    let response = {
        circuit.set("vd", "dc", volts).unwrap();
        circuit.ac(&circuit.solve(), 1e-6)
    };
    let step = 1e-3;
    for unknown in unknowns {
        let [low, high] = [volts - step, volts + step].map(|v| at_drain(&mut circuit, v, unknown));
        let slope = (high - low) / (2.0 * step);
        let small_signal = response[circuit.index(unknown)].re;
        assert!((small_signal / slope - 1.0).abs() < 1e-4, "{unknown}: {small_signal} {slope}");
    }
}

/// The small signals of ngspice 47 leave out the slope of the quasi-saturation
/// resistance and have the heat with the wrong sign, so its operating points
/// are the reference: for the second deck they give 6.94138 K/V.
#[test]
fn small_signals_agree_with_operating_points() {
    small_signal_follows_the_operating_point(
        "vd d 0 2 ac 1\nvg g 0 8\nm1 d g 0 mm\n\
         .model mm vdmosn vto=3 kp=5 theta=0.05 rd=0.1 rq=0.5 vq=5",
        2.0,
        &["vd"],
    );
    let hot = "vd d 0 5 ac 1\nvg g 0 5\nm1 d g 0 tj tc mm thermal\nrc tc a 0.5\nva a 0 40\n\
               .model mm vdmosn vto=3.5 kp=6 lambda=0.01 rd=60m rs=18m tcvth=-6m rthjc=0.4 rthca=50";
    small_signal_follows_the_operating_point(hot, 5.0, &["vd", "tj", "tc"]);
    let mut circuit = Circuit::new(hot);
    let rise = at_drain(&mut circuit, 5.001, "tj") - at_drain(&mut circuit, 4.999, "tj");
    assert!((rise / 2e-3 / 6.941_380_55 - 1.0).abs() < 1e-5, "{rise}");
}

/// In reverse, `1 + lambda vds` must not make the channel a source of power.
#[test]
fn the_channel_never_generates_power() {
    let mut circuit =
        Circuit::new("vd d 0 0\nvg g 0 9\nm1 d g 0 mm\n.model mm vdmosn lambda=0.5 bv=100 rb=1");
    for volts in [-5.0, -2.5, -2.0, -1.0, 1.0, 5.0] {
        circuit.set("vd", "dc", volts).unwrap();
        let current = circuit.query(&circuit.solve(), "m1", "id").unwrap();
        assert!(current * volts >= 0.0, "{current} A at {volts} V");
    }
}

/// In thermal equilibrium the noise current between drain and source is that
/// of their conductance, whatever paths there are.
#[test]
fn leads_and_shunt_are_noisy() {
    let circuit = Circuit::new(
        "vd d 0 0 ac 1\nvg g 0 0\nrs d x 1\nm1 x g 0 mm\n\
         .model mm vdmosn is=1e-9 rb=20 rds=50 cjo=0 cgs=0 cgdmax=0 cgdmin=0",
    );
    let at = circuit.solve();
    let names: Vec<String> =
        circuit.noise_sources(&at).iter().map(|source| source.name.clone()).collect();
    assert!(names.iter().any(|name| name == "m1.thermal_rds"), "{names:?}");
    let ohms: f64 = 50.0 / 51.0;
    let expected = (4.0 * 1.380_649e-23 * 300.15 * ohms).sqrt();
    let actual = circuit.noise(&at, 1.0, circuit.index("x"));
    assert!((actual / expected - 1.0).abs() < 1e-4, "{actual} {expected}");
}

#[test]
fn parameters_without_effect_give_a_warning() {
    let ignored = |card: &str| {
        let deck = Deck::parse(&format!("m1 a b 0 mm\n.model mm vdmosn {card}"));
        let mut warnings = Vec::new();
        let mut layout = deck.layout;
        build(&deck.elements, &Options::default(), &mut layout, &mut warnings).unwrap();
        let mut names: Vec<_> = warnings.iter().map(|warning| warning.parameter.clone()).collect();
        names.sort();
        names
    };
    assert_eq!(
        ignored("ron=1m qpscale=2 rq=1 texp0=1 trd1=1m vds=100 qg=1n"),
        ["qg", "qpscale", "ron", "rq", "trd1", "vds"]
    );
    assert_eq!(ignored("vp=0.3 vq=3 texp1=0.2"), ["texp1", "vp", "vq"]);
    assert_eq!(ignored("rd=1 rq=1 texp1=0.2"), ["rq", "texp1"]);
    assert!(ignored("rd=1 rq=1 vq=3 texp1=0.2 tt=1n vp=0.3").is_empty());
}

/// ngspice 47 does so for `temp`, with the same values, and ignores `dtemp`.
#[test]
fn both_temperatures_of_an_instance_are_those_of_its_ambient() {
    for given in ["temp=47", "dtemp=20"] {
        let mut circuit = Circuit::new(&format!(
            "vd d 0 0\nvg g 0 3.7\nm1 d g 0 tj tc mm thermal {given}\n\
             .model mm vdmosn cthj=1m rthjc=1 rthca=20"
        ));
        for (volts, expected) in [(0.0, 47.0), (10.0, 373.0365)] {
            let celsius = at_drain(&mut circuit, volts, "tj");
            assert!((celsius - expected).abs() < 1e-3, "{celsius} with {given} at {volts} V");
        }
    }
}

#[test]
fn a_parameter_of_the_card_can_change() {
    let deck = |card: &str| format!("vd d 0 5\nvg g 0 5\nm1 d g 0 mm\n.model mm vdmosn {card}");
    let mut changed = Circuit::new(&deck("vto=3 rd=0.1 rq=0.2 vq=5"));
    for (name, value) in [(":vto", 3.5), (":rd", 0.2), (":rq", 0.0)] {
        assert!(changed.set("m1", name, value).unwrap(), "{name}");
    }
    let fresh = Circuit::new(&deck("vto=3.5 rd=0.2"));
    let [x, y] = [&changed, &fresh].map(|circuit| circuit.solve().x[circuit.index("vd")]);
    assert!((x / y - 1.0).abs() < 1e-9, "{x} {y}");
    assert!(changed.set("m1", ":rd", 0.0).is_err(), "its inner node cannot go away");
    assert!(!changed.set("m1", ":rs", 1.0).unwrap(), "the card does not give it");
}

/// With a fixed gate voltage this transistor is stable a little above the
/// ambient temperature and again after thermal runaway. Newton iteration must
/// not heat it to the second state. The values are those of ngspice 47.
#[test]
fn a_transistor_does_not_run_away_during_the_iteration() {
    let deck = |gate: f64| {
        format!(
            "vd d 0 50\nvg g 0 {gate}\nm1 d g 0 tj tc mm thermal\nrc tc a 1.4\nva a 0 25\n\
             .model mm vdmosn vto=4 kp=5.9 theta=0.015 ksubthres=0.27 rd=61m rs=18m \
             tcvth=-6.5m mu=-1.27 texp0=1.5 rthjc=0.4"
        )
    };
    for (gate, expected) in [(3.0, 25.1248485), (3.4, 25.2970809), (3.6, 25.8555298)] {
        let circuit = Circuit::new(&deck(gate));
        let celsius = circuit.solve().x[circuit.index("tj")];
        assert!((celsius - expected).abs() < 1e-5, "{celsius} at {gate} V");
    }
}

/// The junction temperature takes a large step only once the voltages of the
/// transistor have settled, and then one of 5 %.
#[test]
fn heat_waits_for_the_voltages() {
    let circuit = Circuit::new("m1 d g 0 tj tc mm thermal\n.model mm vdmosn");
    let mut x = vec![0.0; circuit.size()];
    x[circuit.index("tj")] = 27.0;
    let state = circuit.settle(&x, STATIC).unwrap();
    let warmth = |x: &[f64]| circuit.load(x, &state, STATIC).state[3];
    x[circuit.index("tj")] = 500.0;
    assert!((warmth(&x) - (300.15 * 1.05 - 273.15)).abs() < 1e-9);
    x[circuit.index("g")] = 2.0;
    assert_eq!(warmth(&x), 27.0);
    x[circuit.index("tj")] = 28.0;
    assert_eq!(warmth(&x), 28.0, "a small step is free");
}
