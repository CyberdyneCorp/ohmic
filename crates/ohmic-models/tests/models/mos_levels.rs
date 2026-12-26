//! MOS levels 2 and 3 beyond the comparison with ngspice.

use ohmic_device::Options;
use ohmic_models::build;

use crate::circuit::Circuit;
use crate::deck::Deck;

/// Cards that use every correction, without and with a limited drift velocity.
const CARDS: [&str; 5] = [
    "level=2 vto=0.7 nsub=1e16 tox=30n ucrit=1e4 uexp=0.2 delta=1 xj=0.3u nfs=2e11",
    "level=2 vto=0.7 nsub=1e16 tox=30n ucrit=1e4 uexp=0.2 delta=1 xj=0.3u vmax=5e4",
    "level=3 vto=0.7 nsub=1e16 tox=30n theta=0.1 eta=0.05 kappa=0.5 delta=1 xj=0.3u nfs=2e11",
    "level=3 vto=0.7 nsub=1e16 tox=30n theta=0.1 eta=0.05 kappa=0.5 delta=1 xj=0.3u vmax=5e4",
    "level=6 vto=0.7 nsub=1e16 tox=30n kv=1.2 nv=0.7 nc=1.3 gamma1=0.03 sigma=0.02 lambda=0.05",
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

/// In forward bias of the bulk a channel of level 2 fades in below its
/// threshold, where a current from zero to that of the threshold would be a jump.
#[test]
fn level_2_turns_on_without_a_jump_in_forward_bias() {
    for card in ["", "vmax=2e4", "vmax=1e5", "nsub=2e16 xj=0.8u delta=2"] {
        let mut circuit = transistor(&format!("level=2 vto=1 kp=20u gamma=1 phi=0.7 {card}"));
        for bulk in [0.2, 0.4, 0.6, 0.8] {
            let mut last = 0.0;
            for k in 0..1000 {
                let point = [0.2 + f64::from(k) * 1e-3, 3.0, bulk];
                // The drain junction leaks less than this.
                let current = at(&mut circuit, point, "id") + 1e-10;
                assert!(current > 0.0 && (current - last).abs() < 2e-7, "{card} at {point:?}");
                last = current;
            }
            assert!(last > 1e-5, "{card}");
        }
    }
}

/// `lambda` times the drain voltage may exceed one. ngspice lets the current
/// fall to a fraction where the rest of the channel gets shorter than the
/// depletion layers; the published equation goes on without a jump.
#[test]
fn a_channel_that_is_nearly_pinched_off_keeps_its_current() {
    let mut circuit = transistor("level=2 vto=1 kp=20u lambda=0.2");
    let beta = 20e-6 * 10.0;
    let saturated = 0.5 * beta * 0.25;
    // Without `nsub` at least 0.25 um of the 2 um stay.
    let least = 0.125;
    for (drain, left) in [(4.0f64, 0.2), (4.374, 0.1252), (4.376, 0.1248), (6.0, -0.2)] {
        let left = if left > least { left } else { least * least / (2.0 * least - left) };
        let current = at(&mut circuit, [1.5, drain, 0.0], "id");
        assert!((current * left / saturated - 1.0).abs() < 1e-6, "{drain}: {current:e}");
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
    assert_eq!(ignored("level=9 lambda=1 ucrit=1 theta=0.1"), ["lambda", "ucrit"]);
    assert_eq!(ignored("level=6 lambda=0.1 nvth=0.5 ps=0"), ["nvth", "ps"]);
    assert!(ignored("level=1 lambda=1").is_empty());
}

#[test]
fn parameters_that_need_another_one_are_ignored_with_a_reason() {
    let ignored = |element: &str, card: &str| {
        let deck = Deck::parse(&format!("{element} x\n.model x {card}"));
        let (mut warnings, mut layout) = (Vec::new(), deck.layout);
        build(&deck.elements, &Options::default(), &mut layout, &mut warnings).unwrap();
        warnings.iter().map(|warning| warning.parameter.clone()).collect::<Vec<_>>()
    };
    assert_eq!(ignored("q1 a b 0", "npn vo=1 cn=2"), ["vo", "cn"]);
    assert_eq!(ignored("q1 a b 0", "npn rco=1 vo=1 cn=2"), ["cn"]);
    assert!(ignored("q1 a b 0", "npn rco=1 qco=1p quasimod=1 cn=2").is_empty());
    assert_eq!(ignored("d1 a 0", "d ibvl=1u tbv2=1u tikf=1m nbvl=2"), ["ibvl", "tbv2", "tikf"]);
    assert_eq!(ignored("d1 a 0", "d bv=9 nbvl=2"), ["nbvl"]);
    // At 127 °C this `tikf` would leave a knee below zero, if there were a knee.
    assert_eq!(ignored("d1 a 0 x temp=127\nd2 a 0", "d tikf=-1"), ["tikf"]);
    assert_eq!(ignored("q1 a b 0", "npn level=4 vbbe=3 ebbe=2e-5"), ["ebbe"]);
    assert!(ignored("d1 a 0", "d bv=9 ibvl=1u nbvl=2 tbv2=1u ikf=1 tikf=1m").is_empty());
}

/// With these exponents the law of level 6 is that of level 1, apart from
/// `lambda`, which both apply below saturation, too.
#[test]
fn level_6_contains_the_square_law() {
    let common = "vto=0.7 gamma=0.5 phi=0.7 lambda=0.04 tox=30n";
    let mut square = transistor(&format!("level=1 kp=50u {common}"));
    let mut power = transistor(&format!("level=6 kc=25u nc=2 kv=1 nv=1 {common}"));
    for bias in [[2.0, 3.0, -1.0], [2.0, 0.4, 0.0], [3.0, -0.8, -1.0], [0.5, 3.0, 0.0]] {
        for name in ["id", "von", "vdsat", "gm", "gds", "gmbs", "cgs", "cgd", "cgb"] {
            let [square, power] = [&mut square, &mut power].map(|circuit| at(circuit, bias, name));
            assert!((square - power).abs() <= 1e-9 * square.abs(), "{name} at {bias:?}");
        }
    }
}

/// The equations of level 9 are those of level 3.
#[test]
fn level_9_is_level_3() {
    let common = "vto=0.7 nsub=1e16 tox=30n theta=0.1 eta=0.05 kappa=0.5 delta=1 xj=0.3u vmax=5e4";
    let mut third = transistor(&format!("level=3 {common}"));
    let mut ninth = transistor(&format!("level=9 {common}"));
    for bias in [[2.0, 3.0, -1.0], [2.0, 0.4, 0.0], [3.0, -0.8, -1.0]] {
        assert_eq!(at(&mut third, bias, "id"), at(&mut ninth, bias, "id"));
    }
}

/// The parameters that power transistors have in PSpice stand for parts that
/// can also be drawn: three resistors, and diodes in place of the junctions.
#[test]
fn a_power_transistor_is_its_equivalent_circuit() {
    let sources = "vd d 0 -0.9\nvg g 0 4\nvb b 0 0.2\n";
    let card = "level=3 vto=2 kp=20u tox=100n cbd=0 rs=0.1 rd=0.2";
    let whole = Circuit::new(&format!(
        "{sources}m1 d g 0 b mm w=1m l=2u m=2\n\
         .model mm nmos {card} rg=14 rb=5 rds=400 n=1.5 tt=0.3u is=1e-10"
    ));
    let parts = Circuit::new(&format!(
        "{sources}rg g gi 7\nrb b bi 2.5\nrd d di 0.1\nrs 0 si 0.05\nrds di si 200\n\
         m1 di gi si bi mm w=1m l=2u m=2\nd1 bi di dd\nd2 bi si dd\n\
         .model mm nmos level=3 vto=2 kp=20u tox=100n is=1e-30\n.model dd d is=2e-10 n=1.5 tt=0.3u"
    ));
    let (one, other) = (whole.solve(), parts.solve());
    for source in ["vd", "vg", "vb"] {
        let (a, b) = (one.x[whole.index(source)], other.x[parts.index(source)]);
        assert!((a - b).abs() < 1e-9 * b.abs() + 1e-11, "{source}: {a:e} is not {b:e}");
    }
    let capacitance = whole.query(&one, "m1", "cbd").unwrap();
    let conductance = whole.query(&one, "m1", "gbd").unwrap();
    assert!(conductance > 1e-3);
    assert!((capacitance / (0.3e-6 * conductance) - 1.0).abs() < 1e-6);
}

/// `wd` takes its share from both sides of the channel at every level.
#[test]
fn lateral_diffusion_narrows_the_channel() {
    for level in 1..=3 {
        let current = |size: &str, extra: &str| {
            let circuit = Circuit::new(&format!(
                "vd d 0 2\nvg g 0 3\nm1 d g 0 0 mm l=2u {size}\n\
                 .model mm nmos level={level} vto=1 tox=50n {extra}"
            ));
            circuit.query(&circuit.solve(), "m1", "id").unwrap()
        };
        let ratio = current("w=10u", "wd=1u") / current("w=8u", "");
        assert!((ratio - 1.0).abs() < 1e-9, "level {level}: {ratio}");
    }
}

/// `jssw` and `pbsw` count for the edges of the junctions.
#[test]
fn the_sidewall_has_its_own_junction() {
    let at = |extra: &str, name: &str| {
        let deck = format!(
            "vd d 0 2\nm1 d 0 0 0 mm ad=10p as=10p pd=20u ps=20u\n\
             .model mm nmos level=3 vto=1 js=1e-2 cjsw=1n {extra}"
        );
        let circuit = Circuit::new(&deck);
        circuit.query(&circuit.solve(), "m1", name).unwrap()
    };
    // 1e-2 A/m² over 10 µm², and 1e-8 A/m along 20 µm.
    let leak = |extra: &str| -at(extra, "ibd") - 2e-12;
    assert!((leak("") / 1e-13 - 1.0).abs() < 1e-3, "{:e}", leak(""));
    assert!((leak("jssw=1e-8") / 3e-13 - 1.0).abs() < 1e-3);
    let edge = 1e-9 * 20e-6 * (1.0 + 2.0 / 0.4f64).powf(-0.33);
    assert!((at("pbsw=0.4", "cbd") / edge - 1.0).abs() < 1e-6);
}
