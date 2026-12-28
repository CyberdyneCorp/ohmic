//! Transistors on an insulator: BSIMSOI 4 and BSIM3SOI.

use crate::transistor::{Transistor, assert_near};

/// What ngspice 47 gives.
struct Reference {
    nodes: &'static str,
    instance: &'static str,
    card: &'static str,
    temp: f64,
    /// Voltages of the terminals.
    at: &'static [f64],
    /// Currents into them.
    currents: &'static [f64],
    /// Capacitances from them to the gate.
    capacitances: &'static [f64],
}

const REFERENCES: &[Reference] = &[
    Reference {
        nodes: "d g s b",
        instance: "w=2u l=0.15u",
        card: "nmos level=10 vth0=0.4 tox=3n",
        temp: 27.0,
        at: &[1.0, 1.0, 0.0, 0.0],
        currents: &[5.239050e-04, 0.000000e+00, -5.239050e-04, 0.000000e+00],
        capacitances: &[-1.965325e-15, 5.142948e-15, -3.155944e-15, -2.167915e-17],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.15u ad=0.4p as=0.4p pd=4u ps=4u",
        card: "nmos level=58 vth0=0.4 tox=3n nch=5e17 tsi=50n tbox=100n rbody=10 alpha0=1e-8 agidl=1e-9 rdsmod=1",
        temp: 85.0,
        at: &[0.8, 0.9, 0.0, -1.0, 0.2],
        currents: &[3.026147e-07, 0.000000e+00, -3.026147e-07, 0.000000e+00, 3.172376e-16],
        capacitances: &[-9.144142e-16, 3.777204e-15, -1.041128e-15, 0.000000e+00, -1.821663e-15],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.15u nrb=2 nf=2",
        card: "pmos level=10 vth0=-0.4 tox=3n nch=5e17 tsi=50n tbox=100n rbody=10 rbsh=50 capmod=3 isdif=1e-6 isrec=1e-5 ndiode=1.1",
        temp: -40.0,
        at: &[-0.8, -0.9, 0.0, 0.0, -0.6],
        currents: &[-2.173198e-06, 0.000000e+00, 2.173199e-06, 0.000000e+00, -7.973587e-13],
        capacitances: &[-1.658771e-15, 4.703957e-15, -2.038262e-15, 0.000000e+00, -1.006924e-15],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.3u rgatemod=1",
        card: "nmos level=10 vth0=0.4 tox=2n rshg=5 igcmod=1 igbmod=1 mobmod=2 xpart=1",
        temp: 27.0,
        at: &[0.05, 1.2, 0.0, 0.0, 0.0],
        currents: &[1.203597e-04, 7.198825e-13, -1.203597e-04, 0.000000e+00, -7.198773e-13],
        capacitances: &[-7.362113e-15, 1.502373e-14, -7.505120e-15, 0.000000e+00, -1.564917e-16],
    },
    Reference {
        nodes: "d g s b",
        instance: "w=1u l=0.1u soimod=2",
        card: "nmos level=10 vth0=0.35 tox=2.5n tsi=20n tbox=80n vgstcvmod=2 xpart=0.5",
        temp: 27.0,
        at: &[1.0, 0.7, 0.0, 0.5],
        currents: &[2.246008e-04, 0.000000e+00, -2.246008e-04, 0.000000e+00],
        capacitances: &[-8.423493e-16, 1.684699e-15, -8.423493e-16, 0.000000e+00],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.2u soimod=1",
        card: "nmos level=10 vth0=0.35 tox=2.5n tsi=30n tbox=80n nch=3e17 fdmod=1",
        temp: 27.0,
        at: &[0.6, 0.8, 0.0, 1.0, 0.0],
        currents: &[1.340341e-04, 0.000000e+00, -1.340341e-04, 0.000000e+00, -6.003233e-19],
        capacitances: &[-6.863048e-16, 5.196829e-15, -2.980399e-15, 0.000000e+00, -1.530125e-15],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=3u l=0.13u",
        card: "nmos level=10 vth0=0.4 tox=3n shmod=1 rth0=0.05 wth0=1u",
        temp: 27.0,
        at: &[1.2, 1.0, 0.0, 0.0, 0.0],
        currents: &[9.610381e-04, 0.000000e+00, -9.610381e-04, 0.000000e+00, -8.063398e-18],
        capacitances: &[1.650161e-11, 7.880831e-15, -1.650863e-11, 9.394669e-20, -8.588198e-16],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=3u l=0.13u",
        card: "nmos level=10 vth0=0.4 tox=3n gidlmod=1 agidl=1e-9 rgidl=0.9 bgidl=1e9 rbody=10 fnoimod=0",
        temp: 27.0,
        at: &[1.2, -0.5, 0.0, 0.0, 0.0],
        currents: &[3.140653e-16, 0.000000e+00, -1.891269e-18, 0.000000e+00, -3.121741e-16],
        capacitances: &[-2.395056e-15, 6.693456e-15, -2.395056e-15, 0.000000e+00, -1.903344e-15],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.15u",
        card: "pmos level=10 vth0=-0.4 tox=3n nch=5e17 iiimod=1 alpha0=1e-8 mtrlmod=1 phig=4.2 rbody=10",
        temp: 60.0,
        at: &[-1.0, -0.8, 0.1, 0.0, 0.0],
        currents: &[-7.488802e-16, 0.000000e+00, 8.325475e-16, 0.000000e+00, -8.364563e-17],
        capacitances: &[-6.298265e-16, 2.123916e-15, -6.298265e-16, 0.000000e+00, -8.642634e-16],
    },
    Reference {
        nodes: "d g s b",
        instance: "w=2u l=0.15u",
        card: "nmos level=57 vth0=0.4 tox=3n nch=5e17 tsi=50n tbox=100n",
        temp: 27.0,
        at: &[1.0, 1.0, 0.0, 0.0],
        currents: &[1.925615e-08, 0.000000e+00, -1.925615e-08, 0.000000e+00],
        capacitances: &[-9.502854e-16, 1.989284e-15, -9.756944e-16, -6.330442e-17],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.15u ad=0.4p as=0.4p pd=4u ps=4u",
        card: "nmos level=57 vth0=0.4 tox=3n nch=5e17 tsi=50n tbox=100n rbody=10 alpha0=1e-8 beta0=0 beta1=0 beta2=0.05 agidl=1e-9 isdif=1e-6 isrec=1e-5",
        temp: 85.0,
        at: &[0.8, 0.9, 0.0, -1.0, 0.4],
        currents: &[7.804471e-06, 1.000000e-21, -7.804517e-06, 0.000000e+00, 4.585788e-11],
        capacitances: &[-1.695367e-15, 4.886479e-15, -2.129075e-15, 0.000000e+00, -1.062037e-15],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.3u nrb=2 m=2",
        card: "pmos level=57 vth0=-0.4 tox=3n nch=5e17 tsi=50n tbox=100n rbody=10 rbsh=50 capmod=3 igmod=1 ngate=1e20",
        temp: -40.0,
        at: &[-0.8, -1.2, 0.0, 0.0, 0.3],
        currents: &[-2.094649e-08, -2.674714e-13, 2.094649e-08, 0.000000e+00, 2.674714e-13],
        capacitances: &[-1.838216e-15, 8.315032e-15, -1.851542e-15, 0.000000e+00, -4.625274e-15],
    },
    Reference {
        nodes: "d g s b",
        instance: "w=2u l=0.25u",
        card: "nmos level=56 vth0=0.4 tox=3n nch=5e17 tsi=50n tbox=100n",
        temp: 27.0,
        at: &[1.0, 1.0, 0.0, 0.0],
        currents: &[7.332394e-06, 0.000000e+00, -7.332394e-06, 0.000000e+00],
        capacitances: &[-3.246669e-15, 6.748948e-15, -3.194125e-15, -3.081544e-16],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.15u ad=0 as=0 pd=0 ps=0",
        card: "nmos level=56 vth0=0.4 tox=3n nch=4e17 tsi=60n tbox=80n k2=0 dvbd0=0.5 vbsa=0.1 alpha0=1e-7 beta0=20 isbjt=1e-5 capmod=3",
        temp: 85.0,
        at: &[1.2, 0.7, 0.0, 0.0, 0.6],
        currents: &[2.081541e-04, -5.000000e-21, -2.081555e-04, 0.000000e+00, 1.439573e-09],
        capacitances: &[-2.226070e-15, 5.061238e-15, -2.425548e-15, 2.384355e-20, -4.096443e-16],
    },
    Reference {
        nodes: "d g s b p",
        instance: "w=2u l=0.3u",
        card: "pmos level=56 vth0=-0.4 tox=3n nch=5e17 tsi=50n tbox=100n rbody=10 rbsh=50 kb3=0.5 noimod=2",
        temp: -40.0,
        at: &[-0.8, -1.2, 0.1, 0.5, -0.4],
        currents: &[-1.332837e-04, -4.000000e-21, 1.332837e-04, 0.000000e+00, -3.508478e-16],
        capacitances: &[-3.915198e-15, 8.865438e-15, -3.723689e-15, 8.124180e-20, -1.226632e-15],
    },
    Reference {
        nodes: "d g s b",
        instance: "w=2u l=0.15u",
        card: "nmos level=55 vth0=0.4 tox=3n nch=4e17 tsi=40n tbox=80n k2=0 dvbd0=0.5 kb1=0.8",
        temp: 60.0,
        at: &[0.8, 0.6, 0.0, -1.0],
        currents: &[3.863884e-05, -2.000000e-21, -3.863884e-05, 0.000000e+00],
        capacitances: &[-1.846385e-15, 3.945802e-15, -2.099417e-15, -4.597458e-17],
    },
    Reference {
        nodes: "d g s b",
        instance: "w=2u l=0.3u m=2",
        card: "pmos level=55 vth0=-0.4 tox=3n nch=3e17 tsi=50n tbox=100n capmod=3 mobmod=2 xpart=1",
        temp: 27.0,
        at: &[-0.9, -1.1, 0.0, 0.3],
        currents: &[-3.481418e-04, -4.000000e-21, 3.481418e-04, 0.000000e+00],
        capacitances: &[-3.191518e-15, 1.419859e-14, -1.100707e-14, -1.189418e-16],
    },
];

/// What a card has in the checks that need no reference.
const BASE: &str = "tox=3n nch=5e17 tsi=50n tbox=100n alpha0=1e-8 agidl=1e-9 bgidl=1e9 rsh=20 \
    isdif=1e-6 isrec=1e-5 cjswg=1e-10 cgsl=50p cgdl=60p dvtp0=1e-7 rth0=0.05 wth0=1u rbody=100";

/// Cards with each of the switches. The number is that of the terminals.
const VARIANTS: &[(usize, &str, &str)] = &[
    (4, "nmos level=10 vth0=0.4", ""),
    (4, "pmos level=10 vth0=-0.4 igcmod=1 igbmod=1", "soimod=0"),
    (5, "nmos level=10 vth0=0.4 igcmod=1 igbmod=1 shmod=1", "agbcp2=1e-14 nseg=2"),
    (5, "pmos level=10 vth0=-0.4 rdsmod=1 mobmod=2 capmod=3", "nbc=1 nf=2 agbcp=1e-14"),
    (5, "nmos level=10 vth0=0.4 iiimod=1 gidlmod=1 mobmod=3 vgstcvmod=0", "soimod=1"),
    (5, "nmos level=10 vth0=0.4 fdmod=1 mobmod=4 vgstcvmod=2 xpart=1", "soimod=1"),
    (4, "nmos level=10 vth0=0.4 mtrlmod=1 xpart=0.5", "soimod=2"),
    (5, "nmos level=10 vth0=0.4 rshg=5 rbsh=50", "rgatemod=1 rbodymod=1"),
    (5, "pmos level=10 vth0=-0.4 rshg=5 xrcrg1=5", "rgatemod=2"),
    (6, "nmos level=10 vth0=0.4 rshg=5 cgeo=1e-11", "rgatemod=3"),
    (7, "nmos level=10 vth0=0.4 shmod=1", ""),
    (5, "nmos level=57 vth0=0.4 shmod=1 capmod=3", "nseg=2"),
    (5, "pmos level=57 vth0=-0.4 igmod=1 rbsh=50", "nbc=1 nrb=1"),
    (4, "nmos level=57 vth0=0.4", ""),
    (4, "nmos level=56 vth0=0.4 capmod=2", ""),
    (5, "nmos level=56 vth0=0.4 shmod=1 capmod=3", ""),
    (5, "pmos level=56 vth0=-0.4 rbsh=50 dvbd0=0.5", "nrb=1"),
    (4, "nmos level=55 vth0=0.4 shmod=1 xpart=1", ""),
    (4, "pmos level=55 vth0=-0.4 capmod=3", ""),
];

const NODES: [&str; 4] = ["d g s b", "d g s b p", "d g s b p x", "d g s b p x t"];

fn load((terminals, card, instance): &(usize, &str, &str)) -> Transistor {
    let instance = format!("w=2u l=0.15u ad=0.4p as=0.5p pd=4u ps=5u {instance}");
    let card = format!("{card} {BASE}");
    Transistor::between(NODES[terminals - 4], &instance, &card, "").unwrap()
}

#[test]
fn currents_and_capacitances_are_those_of_ngspice() {
    for Reference { nodes, instance, card, temp, at, currents, capacitances } in REFERENCES {
        let more = format!(".temp {temp}\n.options gmin=1e-20");
        let transistor = Transistor::between(nodes, instance, card, &more).unwrap();
        let (_, loads) = transistor.settle(at);
        for (terminal, expected) in currents.iter().enumerate() {
            let what = format!("current into terminal {terminal} of {card}");
            assert_near(&what, loads.f[terminal + 1], *expected, 5e-6, 1e-17);
        }
        let omega = 2.0 * std::f64::consts::PI * 1e5;
        let response = transistor.response(at, 2, omega);
        let largest = capacitances.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
        for (terminal, expected) in capacitances.iter().enumerate() {
            let what = format!("capacitance of terminal {terminal} of {card}");
            assert_near(&what, response[terminal][1] / omega, *expected, 2e-5, 1e-6 * largest);
        }
    }
}

#[test]
fn matrices_are_the_derivatives_of_currents_and_charges() {
    for variant in VARIANTS {
        // The body of BSIMFD is at ground, to which the heat goes as well.
        let is_open = variant.1.contains("level=55") && variant.1.contains("shmod=1");
        load(variant).check_with(30, !is_open);
    }
}

#[test]
fn everything_stays_finite_at_extreme_bias() {
    for variant in VARIANTS {
        let transistor = load(variant);
        for volts in [-100.0, -10.0, 10.0, 100.0] {
            for node in 1..transistor.size() {
                let mut x = vec![0.0; transistor.size()];
                x[node] = volts;
                let loads = transistor.at(&x);
                let matrices = loads.g.iter().chain(&loads.c).flatten();
                let mut all = loads.f.iter().chain(&loads.q).chain(matrices);
                assert!(all.all(|value| value.is_finite()), "{variant:?} at {x:?}");
            }
        }
    }
}

#[test]
fn a_multiplier_is_like_transistors_in_parallel() {
    for (terminals, card, instance) in VARIANTS {
        let one = load(&(*terminals, card, instance));
        let three = load(&(*terminals, card, &format!("{instance} m=3")));
        let x: Vec<f64> = (0..one.size()).map(|at| [0.0, 0.7, 0.9, 0.1, -0.3][at % 5]).collect();
        let (one, three) = (one.at(&x), three.at(&x));
        for node in 1..x.len() {
            assert_near("current", three.f[node], 3.0 * one.f[node], 1e-9, 1e-20);
            assert_near("charge", three.q[node], 3.0 * one.q[node], 1e-9, 1e-26);
        }
    }
}

/// Nothing may jump where a formula takes over from another one.
#[test]
fn currents_and_charges_are_continuous() {
    const STEP: f64 = 4e-3;
    for variant in VARIANTS {
        let transistor = load(variant);
        for moved in 1..5 {
            let at = |step: i32| {
                let mut x = vec![0.0; transistor.size()];
                (x[1], x[2]) = (0.6, 0.7);
                x[moved] = f64::from(step) * STEP;
                transistor.at(&x)
            };
            let mut before = at(-500);
            for step in -499..500 {
                let here = at(step);
                for row in 1..transistor.size() {
                    for (what, values, slopes) in [
                        ("current", [&before.f, &here.f], [&before.g, &here.g]),
                        ("charge", [&before.q, &here.q], [&before.c, &here.c]),
                    ] {
                        let jump = (values[1][row] - values[0][row]).abs();
                        let slope = slopes.map(|matrix| matrix[row][moved].abs());
                        let size = values[1].iter().fold(0.0, |most: f64, v| most.max(v.abs()));
                        let allowed = 3.0 * STEP * slope[0].max(slope[1]) + 1e-3 * size;
                        assert!(jump <= allowed, "{what} {row} of {variant:?}: {jump:e} at {step}");
                    }
                }
                before = here;
            }
        }
    }
}

/// Where the effect of a body in strong forward bias changes its formula, the charge
/// of level 57 jumped by 0.04 %, and no time step of a transient was short enough.
#[test]
fn a_floating_body_can_get_into_strong_forward_bias() {
    const STEP: f64 = 1e-5;
    let transistor = load(&(4, "nmos level=57 vth0=0.4 keta=-0.03", ""));
    // Behind ground and the four pins are the inner drain and source, and the body.
    let at = |step: i32| {
        let body = 0.84 + f64::from(step) * STEP;
        transistor.at(&[0.0, 0.3, 2.5, 0.0, 0.0, 0.3, 0.0, body])
    };
    let mut before = at(0);
    let mut steepest: f64 = 0.0;
    for step in 1..500 {
        let here = at(step);
        let jump = (here.q[7] - before.q[7]).abs();
        let slope = here.c[7][7].abs().max(before.c[7][7].abs());
        assert!(jump <= 1.01 * STEP * slope, "{jump:e} at {step}");
        steepest = steepest.max(slope / at(0).c[7][7].abs());
        before = here;
    }
    assert!(steepest > 10.0, "the place was not met: {steepest}");
}

#[test]
fn the_nodes_are_those_that_the_card_needs() {
    // Ground, the terminals and what lies inside.
    for (nodes, instance, card, size) in [
        ("d g s b", "", "", 6),
        ("d g s b", "soimod=2", "", 5),
        ("d g s b p", "", "", 7),
        ("d g s b p", "", "rbody=0 rbsh=0", 6),
        ("d g s b p x", "", "", 7),
        ("d g s b p x t", "", "shmod=1 rth0=0.1", 8),
        ("d g s b p", "", "shmod=1 rth0=0.1", 8),
        ("d g s b t", "tnodeout", "shmod=1 rth0=0.1", 7),
        ("d g s b p t", "tnodeout", "shmod=1 rth0=0.1", 8),
    ] {
        let card = format!("nmos level=10 rbody=10 {card}");
        let transistor = Transistor::between(nodes, instance, &card, "").unwrap();
        assert_eq!(transistor.size(), size, "{nodes}, {instance}, {card}");
    }
}

#[test]
fn a_wrong_number_of_nodes_is_an_error() {
    for nodes in ["d g s", "d g s b p x t u"] {
        assert!(Transistor::between(nodes, "", "nmos level=10", "").is_err(), "{nodes}");
    }
    // Only these models have more than four.
    assert!(Transistor::between("d g s b p", "", "nmos level=54", "").is_err());
}

/// The rise of the temperature is the power times the thermal resistance, which is
/// `rth0` over the width.
#[test]
fn a_transistor_heats_itself() {
    let card = "nmos level=10 vth0=0.4 tox=3n shmod=1 rth0=0";
    let between =
        |instance: &str| Transistor::between("d g s b p x t", instance, card, "").unwrap();
    let hot = between("w=3u l=0.2u rth0=0.15");
    let (x, loads) = hot.settle(&[1.2, 1.2, 0.0, 0.0, 0.0, 0.0, 0.0]);
    // The outer node of the temperature is held at zero: all heat goes out there.
    assert_eq!(x[7], 0.0);
    let power = -loads.f[7];
    assert_near("power", power, 1.2 * loads.f[1], 1e-6, 0.0);
    let warm = hot.at(&[0.0, 1.2, 1.2, 0.0, 0.0, 0.0, 0.0, 5e4 * power]);
    assert!(warm.f[1] < 0.95 * loads.f[1]);
    assert!((warm.f[7] - (power - 1.2 * warm.f[1])).abs() < 1e-3 * power, "{:e}", warm.f[7]);
}

#[test]
fn what_has_no_effect_or_is_unknown_is_told() {
    let warnings = Transistor::warnings("w=1u l=1u", "nmos level=10 tox=3n rth0=0.1 nonsense=1");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("nonsense"), "{warnings:?}");
    for (instance, card) in [("wrong=1", ""), ("soimod=4", ""), ("", "capmod=1"), ("", "mobmod=9")]
    {
        let card = format!("nmos level=10 {card}");
        assert!(Transistor::load(instance, &card).is_err(), "{instance} {card}");
    }
    assert!(Transistor::warnings("debug=1", "nmos level=57")[0].contains("debug"));
    assert!(Transistor::warnings("icvps=1", "nmos level=57")[0].contains("`icvps` has no effect"));
    for card in ["nmos level=57 mobmod=4", "nmos level=57 noimod=5", "nmos level=57 shmod=2"] {
        assert!(Transistor::load("", card).is_err(), "{card}");
    }
}

/// A release such as 2.2.3 is no number, and neither is the text of a rating.
#[test]
fn cards_name_their_release_and_ratings() {
    for (level, release, other) in
        [(58, "4.4.0", "4.1"), (57, "2.2.3", "2.0.1"), (56, "2.1.1", "2.0"), (55, "2.1", "3.0")]
    {
        let load = |version: &str| {
            let card = format!("nmos level={level} version={version} vgs_max=x");
            let warnings = Transistor::warnings("w=1u l=1u", &card);
            assert!(warnings.iter().any(|text| text.contains("ratings")), "{warnings:?}");
            warnings
        };
        assert_eq!(load(release).len(), 1);
        assert!(load(other)[0].contains(&format!("`version` = {other} has no effect")));
    }
}

/// `vbsa` can lift a thin film so far that no charge depletes it, of which the original
/// takes a root all the same.
#[test]
fn a_lifted_film_has_finite_charges() {
    for capmod in [2, 3] {
        let card = format!("nmos level=56 tsi=25n vbsa=0.2 capmod={capmod}");
        let transistor = Transistor::between("d g s b", "w=1u l=1u", &card, "").unwrap();
        let (_, loads) = transistor.settle(&[1.0, 1.0, 0.0, 0.0]);
        let matrix = loads.c.iter().flatten();
        assert!(loads.q.iter().chain(matrix).all(|value| value.is_finite()), "{:?}", loads.q);
    }
}

#[test]
fn a_changed_parameter_is_like_one_in_the_netlist() {
    let at = [0.7, 0.9, 0.0, -0.2, 0.1];
    let load = |instance: &str, card: &str| Transistor::between("d g s b p", instance, card, "");
    let card = "nmos level=10 vth0=0.4 tox=3n rsh=30 shmod=1 rth0=0.1 rbody=10";
    for (name, value) in [
        ("w", 3e-6),
        ("l", 0.4e-6),
        ("m", 2.0),
        ("nf", 2.0),
        ("nrd", 3.0),
        ("delvto", 0.05),
        ("sa", 1e-6),
        ("rth0", 0.2),
        ("nbc", 1.0),
        ("temp", 80.0),
    ] {
        let mut changed = load("nrd=1 sb=1u", card).unwrap();
        assert!(changed.set(name, value), "{name}");
        let base = if name == "nrd" { "sb=1u" } else { "nrd=1 sb=1u" };
        let fresh = load(&format!("{base} {name}={value}"), card).unwrap();
        let ((_, changed), (_, fresh)) = (changed.settle(&at), fresh.settle(&at));
        assert_eq!((changed.f, changed.q), (fresh.f, fresh.q), "{name}");
    }
}
