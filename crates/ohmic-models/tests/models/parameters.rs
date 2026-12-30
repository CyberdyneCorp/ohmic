//! Changing and reading parameters of built devices.

use ohmic_device::Options;

use crate::circuit::{Circuit, STATIC, Solution};
use crate::deck::Deck;

const DEVICES: &[(&str, &str, &str)] = &[
    ("r1", "r1 a b 2k tc1=1m", ""),
    ("c1", "c1 a b 1n", ""),
    ("l1", "l1 a b 1m", ""),
    ("g1", "g1 a b c 0 1m", ""),
    ("i1", "i1 a b 1m", ""),
    (
        "d1",
        "d1 a b dm",
        ".model dm d is=1e-13 rs=10 bv=5 isr=1e-10 cjo=1p tt=1n ikf=1m kf=1e-15 ibvl=1u nbvl=4",
    ),
    (
        "q1",
        "q1 a b c d qm",
        ".model qm npn rb=100 rbm=20 irb=10u rc=10 re=2 cje=1p cjc=1p cjs=1p iss=1e-15 tf=1n itf=1m xtf=2 ikf=1m rco=20 qco=1p vaf=20 ptf=20 kf=1e-15",
    ),
    (
        "q2",
        "q2 a b c d qv",
        ".model qv npn level=4 rcx=10 rci=30 vo=2 gamm=1e-12 rbx=20 rbi=50 re=2 rs=30 rbp=40 isp=1e-16 ibeip=1e-17 cje=1p cjc=1p cjep=1p cjcp=1p qco=0.1p tf=1n td=0.1n ikf=1m vef=20 kfn=1e-15 afn=1.2",
    ),
    (
        "j2",
        "j2 a b c jp",
        ".model jp njf level=2 rd=10 rs=5 cgs=1p cgd=1p cds=1p vst=0.05 lfgam=0.05 hfeta=0.02 taug=1u taud=1u delta=1 kf=1e-15",
    ),
    ("j1", "j1 a b c jm", ".model jm njf rd=10 rs=5 cgs=1p cgd=1p lambda=0.01 kf=1e-15"),
    (
        "m1",
        "m1 a b c d mm w=10u l=1u ad=10p as=10p ps=10u",
        ".model mm nmos vto=0.5 rd=10 rs=5 tox=20n cj=1m cjsw=1n gamma=0.4 cgso=1n kf=1e-26",
    ),
    (
        "m2",
        "m2 a b c mv",
        ".model mv vdmosn vto=0.4 kp=1m rd=10 rs=5 rg=3 rb=2 rds=1meg rq=20 vq=2 theta=0.1 cjo=1n tt=10n vp=0.2 kf=1e-26 af=1.2",
    ),
];

/// Sources with resistance at every node the devices use.
const BIAS: &str = "va a1 0 2 ac 1\nra a1 a 50\nvb b1 0 0.9\nrb b1 b 1k\nvc c1 0 0.05\nrc c1 c 10\nvd d1 0 -1\nrd d1 d 10\n";

fn build(line: &str, model: &str) -> (Circuit, Solution) {
    let circuit = Circuit::new(&format!("{BIAS}{line}\n{model}"));
    let at = circuit.try_solve(STATIC).unwrap_or_else(|| panic!("no solution for {line}"));
    (circuit, at)
}

/// `m=3` must equal three devices side by side: static, small-signal and noise.
#[test]
fn multiplier_means_parallel_devices() {
    // Parallel inductors have no unique operating point; the coupling test covers them.
    for (name, line, model) in DEVICES.iter().filter(|(name, ..)| *name != "l1") {
        let letter = &name[..1];
        let copies: Vec<String> =
            (1..=3).map(|copy| line.replacen(name, &format!("{letter}{copy}"), 1)).collect();
        let (one, at_one) = build(&format!("{line} m=3"), model);
        let (three, at_three) = build(&copies.join("\n"), model);
        for node in ["a", "b", "c", "d"] {
            let (x, y) = (at_one.x[one.index(node)], at_three.x[three.index(node)]);
            assert!((x - y).abs() < 1e-9 * (1.0 + x.abs()), "{name} {node}: {x} {y}");
            let (x, y) = (one.ac(&at_one, 1e7), three.ac(&at_three, 1e7));
            let (x, y) = (x[one.index(node)], y[three.index(node)]);
            assert!((x - y).norm() < 1e-9, "{name} {node}: {x} {y}");
            for frequency in [1.0, 1e6] {
                let x = one.noise(&at_one, frequency, one.index(node));
                let y = three.noise(&at_three, frequency, three.index(node));
                assert!((x - y).abs() <= 1e-7 * x, "{name} {node}: noise {x} {y}");
            }
        }
    }
}

/// Setting a parameter must equal building with it.
#[test]
fn setting_equals_building() {
    let changes: &[(&str, &[(&str, f64)])] = &[
        ("r1", &[("r", 5e3), ("m", 2.0), ("tc1", 2e-3), ("temp", 80.0), ("scale", 2.0)]),
        ("c1", &[("c", 2e-9), ("m", 2.0), ("tc2", 1e-4)]),
        ("l1", &[("l", 2e-3), ("m", 2.0)]),
        ("g1", &[("m", 2.0)]),
        ("d1", &[("area", 2.0), ("m", 2.0), ("temp", 80.0), ("dtemp", 30.0), ("pj", 2.0)]),
        ("q1", &[("area", 2.0), ("areab", 2.0), ("areac", 2.0), ("m", 2.0), ("temp", 80.0)]),
        ("q2", &[("area", 2.0), ("m", 2.0), ("temp", 80.0), ("dtemp", 30.0)]),
        ("j1", &[("area", 2.0), ("m", 2.0), ("temp", 80.0)]),
        ("j2", &[("area", 2.0), ("m", 2.0), ("temp", 80.0)]),
        (
            "m1",
            &[("w", 2e-5), ("l", 2e-6), ("ad", 2e-11), ("ps", 2e-5), ("m", 2.0), ("temp", 80.0)],
        ),
        ("m2", &[("m", 2.0), ("temp", 80.0), ("dtemp", 30.0)]),
    ];
    for (name, settings) in changes {
        let (_, line, model) = DEVICES.iter().find(|(known, ..)| known == name).unwrap();
        for (parameter, value) in *settings {
            let (mut changed, _) = build(line, model);
            assert!(changed.set(name, parameter, *value).unwrap(), "{name} {parameter}");
            let kept: Vec<&str> = line
                .split_whitespace()
                .filter(|word| !word.starts_with(&format!("{parameter}=")))
                .collect();
            let written = match *parameter {
                "r" | "c" | "l" if *name != "m1" => format!("{} {value}", kept[..3].join(" ")),
                _ => format!("{} {parameter}={value}", kept.join(" ")),
            };
            // `r1` keeps its temperature coefficient when only the value is replaced.
            let written = if *parameter == "r" { written + " tc1=1m" } else { written };
            let (fresh, at_fresh) = build(&written, model);
            let at = changed.solve();
            let (x, y) = (changed.ac(&at, 1e7), fresh.ac(&at_fresh, 1e7));
            for index in 1..x.len() {
                assert!((at.x[index] - at_fresh.x[index]).abs() < 1e-9, "{name} {parameter}");
                assert!((x[index] - y[index]).norm() < 1e-9, "{name} {parameter}");
            }
            let read = changed.query(&at, name, parameter);
            assert!(*parameter == "dtemp" || read.is_none_or(|v| (v - value).abs() < 1e-9 * value));
        }
    }
}

#[test]
fn values_the_engine_relies_on() {
    let deck = "v1 a 0 3\ni1 a 0 2m\nr1 a 0 1k tc1=1m temp=127 m=2";
    let mut circuit = Circuit::new(deck);
    let at = circuit.solve();
    let query = |name, what| circuit.query(&at, name, what).unwrap();
    assert_eq!((query("v1", "dc"), query("i1", "dc")), (3.0, 2e-3));
    // `r` reads back as written, so that a sweep can restore it.
    assert_eq!(query("r1", "r"), 1e3);
    assert!((query("r1", "i") - 3.0 / (1100.0 / 2.0)).abs() < 1e-12);
    assert!((query("v1", "i") + 3.0 / 550.0 + 2e-3).abs() < 1e-12);
    assert!((query("v1", "p") + query("r1", "p") + query("i1", "p")).abs() < 1e-12);
    assert_eq!(circuit.query(&at, "r1", "nonsense"), None);
    assert!(circuit.set("v1", "dc", -1.0).unwrap());
    assert!((circuit.solve().x[circuit.index("a")] + 1.0).abs() < 1e-12);
    assert!(!circuit.set("r1", "nonsense", 1.0).unwrap());
    assert!(!circuit.set("nobody", "r", 1.0).unwrap());
}

/// A refused value leaves the device as it was.
#[test]
fn refused_values_change_nothing() {
    for (name, parameter, value) in [
        ("r1", "r", 0.0),
        ("r1", "r", f64::NAN),
        ("r1", "temp", -300.0),
        ("c1", "m", 0.0),
        ("d1", "area", -1.0),
        ("d1", "temp", -300.0),
        ("q1", "m", 0.0),
        ("j1", "area", 0.0),
        ("m1", "l", 0.0),
        ("m1", "temp", 3000.0),
    ] {
        let (_, line, model) = DEVICES.iter().find(|(known, ..)| *known == name).unwrap();
        let (mut circuit, before) = build(line, model);
        let error = circuit.set(name, parameter, value).unwrap_err().to_string();
        assert!(error.contains(name), "{error}");
        let after = circuit.solve();
        assert_eq!(before.x, after.x, "{name} {parameter}");
    }
}

/// A new global temperature reaches every device that has none of its own.
#[test]
fn global_temperature() {
    for (name, line, model) in DEVICES {
        let deck = |extra: &str| format!("{BIAS}{line}{extra}\n{model}");
        let mut changed = Circuit::new(&deck(""));
        changed.options.temperature = 358.15;
        for batch in &mut changed.devices {
            batch.set_temperature(&changed.options).unwrap();
        }
        let (built, at) = (Circuit::at(&deck(""), 85.0), changed.solve());
        assert_eq!(at.x, built.solve().x, "{name}");
        if matches!(*name, "d1" | "q1" | "j1" | "m1" | "r1") {
            let own = Circuit::at(&deck(" temp=85"), 10.0);
            assert_eq!(at.x, own.solve().x, "{name}");
            let offset = Circuit::at(&deck(" dtemp=75"), 10.0);
            for (x, y) in at.x.iter().zip(offset.solve().x) {
                assert!((x - y).abs() < 1e-9, "{name}: {x} {y}");
            }
        }
    }
}

/// Foundry cards write these zeros and constants, which change nothing.
#[test]
fn parameters_that_do_nothing_at_these_values_are_taken() {
    let current = |element: &str, model: &str| {
        let circuit = Circuit::new(&format!("v1 a 0 0.6\n{element}\n.model xm {model}"));
        circuit.try_solve(STATIC).unwrap().x[circuit.index("v1")]
    };
    let same = |element: &str, model: &str, extra: &str| {
        assert_eq!(current(element, model), current(element, &format!("{model} {extra}")));
    };
    same("d1 a 0 xm", "d level=3", "lm=0 lp=0 wm=0 wp=0 xm=0 xp=0 xw=0 xom=10k xoi=10k scalm=1u");
    same("q1 a a 0 xm", "npn is=1e-15", "ibc=0 gap1=0 gap2=0 dcap=2");
    same("q1 a a 0 xm", "npn is=1e-15", "ibe=0");
}

/// The parameters of a diode that PSpice has and ngspice ignores.
#[test]
fn breakdown_and_knee_follow_their_published_equations() {
    const VT: f64 = 8.617_333_262e-5 * 400.15;
    let current = |volts: f64, model: &str| {
        let deck = format!(
            "v1 a 0 {volts}\nd1 a 0 xm area=2\n.model xm d is=1e-30 xti=0 eg=1e-9 tnom=27 {model}"
        );
        let options = Options { gmin: 0.0, temperature: 400.15, ..Options::default() };
        let circuit = Circuit::from_deck(Deck::parse(&deck), options).unwrap();
        -circuit.try_solve(STATIC).unwrap().x[circuit.index("v1")]
    };
    let close = |found: f64, wanted: f64| {
        assert!((found / wanted - 1.0).abs() < 1e-5, "{found} is not {wanted}");
    };
    // The slow exponential before the breakdown, and the breakdown itself.
    let slow = "bv=10 ibv=1m ibvl=1u nbvl=5";
    let before = |volts: f64| -2.0 * 1e-6 * (-(volts + 10.0) / (5.0 * VT)).exp();
    close(current(-9.0, slow), before(-9.0));
    close(current(-10.05, slow), before(-10.05) - 2e-3 * (0.05 / VT).exp());
    // With `tbv2` the voltage is 10 (1 + 1e-6 100²) = 10.1.
    close(current(-10.1, "bv=10 ibv=1m tbv2=1u"), -2e-3);
    // Far above a knee the current is the root of it, which `tikf` doubles.
    let ratio = current(3.0, "ikf=1p tikf=10m") / current(3.0, "ikf=1p");
    close(ratio, 2f64.sqrt());
}

#[test]
fn a_breakdown_without_a_current_starts_at_that_of_the_diode() {
    let deck = "v1 a 0 -10.9\nd1 a 0 dm\n.model dm d is=1e-14 bv=10 ibv=0";
    let circuit = Circuit::new(deck);
    let current = circuit.try_solve(STATIC).unwrap().x[circuit.index("v1")];
    // Of ngspice 47.
    assert!((current / 12.93552 - 1.0).abs() < 1e-4, "{current}");
}

/// The current of a reverse diode at 1 V, and its susceptance at 1 rad/s.
fn diode(size: &str, level: u32) -> [f64; 2] {
    let model = format!(".model dm d level={level} is=1e-7 jsw=1e-13 cj=1m cjsw=0.2n");
    let circuit = Circuit::new(&format!("v1 a 0 -1 ac 1\nd1 a 0 dm {size}\n{model}"));
    let at = circuit.try_solve(STATIC).unwrap();
    let branch = circuit.index("v1");
    [at.x[branch], circuit.ac(&at, 0.5 / std::f64::consts::PI)[branch].im]
}

/// As in ngspice, width and length count at level 3, and only together.
#[test]
fn width_and_length_size_a_diode_of_level_3() {
    let sized = diode("area=12p pj=14u", 1);
    assert_eq!(diode("w=3u l=4u", 3), sized);
    assert_eq!(diode("w=3u l=4u area=2 pj=1", 3), sized);
    assert_eq!(diode("area=12p pj=14u", 3), sized);
    assert_eq!(diode("w=3u area=12p pj=14u", 3), sized);
    assert_eq!(diode("w=3u l=4u area=12p pj=14u", 1), sized);
    assert_eq!(diode("w=3u l=4u", 1), diode("", 1));
}

#[test]
fn a_model_can_silence_a_resistor() {
    let noise = |element: &str, model: &str| {
        let deck = format!("v1 a 0 1\nr1 a b 1k {element}\nr2 b 0 1k noisy=0\n.model rm r {model}");
        let circuit = Circuit::new(&deck);
        let at = circuit.try_solve(STATIC).unwrap();
        circuit.noise(&at, 1.0, circuit.index("b"))
    };
    let full = noise("rm", "tc1=0");
    assert!(full > 0.0);
    assert_eq!(noise("rm", "noise=1"), full);
    assert_eq!(noise("rm", "noise=0"), 0.0);
    assert_eq!(noise("rm noise=0", "noise=1"), 0.0);
}
