//! HiSIM2, level 68.

use crate::transistor::{Transistor, assert_near};

/// What ngspice 47 gives.
struct Reference {
    instance: &'static str,
    card: &'static str,
    temp: f64,
    /// Voltages of drain, gate, source and bulk.
    at: [f64; 4],
    /// Currents into them.
    currents: [f64; 4],
    /// Capacitances from them to the gate.
    capacitances: [f64; 4],
}

const REFERENCES: &[Reference] = &[
    Reference {
        instance: "l=1u w=10u",
        card: "nmos level=68",
        temp: 27.0,
        at: [1.0, 1.2, 0.0, 0.0],
        currents: [1.006470e-03, 0.000000e+00, -1.006470e-03, -1.000000e-20],
        capacitances: [-3.337288e-14, 8.695938e-14, -4.786262e-14, -5.723884e-15],
    },
    Reference {
        instance: "l=100n w=2u ad=0.4p as=0.4p pd=4u ps=4u",
        card: "nmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n vfbc=-0.9 clm2=1.4",
        temp: 85.0,
        at: [0.8, 0.9, 0.0, -0.5],
        currents: [9.198063e-04, 0.000000e+00, -9.198063e-04, -9.758529e-16],
        capacitances: [-1.799854e-15, 4.192248e-15, -2.284307e-15, -1.080869e-16],
    },
    Reference {
        instance: "l=60n w=1u nf=2 ad=0.4p as=0.4p pd=4u ps=4u",
        card: "pmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n vfbc=-0.9 cogidl=1 coisub=1 sub1=5",
        temp: -40.0,
        at: [-1.2, -0.6, 0.0, 0.3],
        currents: [-3.200607e-05, 0.000000e+00, 3.200607e-05, 3.457834e-14],
        capacitances: [-4.773418e-16, 1.297253e-15, -7.681076e-16, -5.180358e-17],
    },
    Reference {
        instance: "l=80n w=2u m=2",
        card: "nmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n corsrd=1 rs=1e-4 rd=2e-4 corecip=0 sc1=2 scp1=1.5",
        temp: 27.0,
        at: [1.0, 1.0, 0.0, -0.3],
        currents: [2.727849e-03, 0.000000e+00, -2.727849e-03, -3.200000e-20],
        // The differences of the charges of ngspice; its matrix has other values.
        capacitances: [-3.431991e-15, 7.440941e-15, -3.854607e-15, -1.543415e-16],
    },
    Reference {
        instance: "l=80n w=2u",
        card: "nmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n corsrd=2 rd=2e-4 rd21=0.9",
        temp: 27.0,
        at: [1.0, 1.0, 0.0, 0.0],
        currents: [1.434938e-03, 0.000000e+00, -1.434938e-03, -1.000000e-20],
        capacitances: [-1.728743e-15, 3.860602e-15, -2.065032e-15, -6.682720e-17],
    },
    Reference {
        instance: "l=80n w=2u nrd=1 nrs=2",
        card: "nmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n corsrd=-1 rs=1e-4 rd=2e-4 rsh=10 corbnet=1",
        temp: 125.0,
        at: [0.05, 1.2, 0.0, 0.0],
        currents: [1.684427e-04, 0.000000e+00, -1.684427e-04, -4.326229e-22],
        capacitances: [-1.940938e-15, 4.468632e-15, -2.506882e-15, -2.081180e-17],
    },
    Reference {
        instance: "l=100n w=0.3u sa=0.5u sb=0.6u",
        card: "nmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n coisti=1 coqovsm=2 muesti1=5e-8 muesti2=0.3 wfc=1e-13",
        temp: 27.0,
        at: [0.9, 0.3, 0.0, 0.0],
        currents: [9.951741e-06, 0.000000e+00, -9.951741e-06, -9.000000e-21],
        capacitances: [-1.846208e-16, 5.023588e-16, -2.841262e-16, -3.361183e-17],
    },
    Reference {
        instance: "l=100n w=2u",
        card: "nmos level=68 tox=1.6n nsubc=3e17 nsubp=1.5e18 lp=50n lpext=100n xld=10n lover=19n coiigs=1 coovlp=0 cgso=3e-10 cgbo=1e-11",
        temp: 27.0,
        at: [-0.9, 1.1, 0.0, -0.2],
        currents: [-4.058848e-03, 4.027449e-10, 4.058847e-03, 5.000000e-21],
        capacitances: [-2.635602e-15, 5.037999e-15, -2.363759e-15, -3.863789e-17],
    },
    Reference {
        instance: "l=1u w=2u",
        card: "nmos level=68 tox=6n codep=1",
        temp: 27.0,
        at: [1.0, 0.5, 0.0, -1.0],
        currents: [2.426939e-04, 0.000000e+00, -2.426939e-04, -3.000000e-20],
        capacitances: [-2.745106e-15, 5.861606e-15, -2.767641e-15, -3.488604e-16],
    },
    Reference {
        instance: "l=0.5u w=2u",
        card: "pmos level=68 tox=6n codep=1 corsrd=-1 rs=1e-4 rd=1e-4",
        temp: 85.0,
        at: [-1.0, 0.3, 0.0, 0.0],
        currents: [-2.154563e-04, 0.000000e+00, 2.154563e-04, 1.000000e-20],
        capacitances: [-1.079474e-15, 2.156129e-15, -1.060164e-15, -1.649019e-17],
    },
];

const SIZE: &str = "w=2u l=0.1u ad=0.4p as=0.5p pd=4u ps=5u";

/// What a card has in the checks that need no reference.
const BASE: &str = "tox=1.6n nsubc=3e17 lover=19n rsh=20 cjswg=1e-10 cgbo=1e-11 sub1=5";

/// Cards with each of the switches, and parameters of the element.
const VARIANTS: &[(&str, &str)] = &[
    ("nmos level=68 vfbc=-0.9", ""),
    ("pmos level=68 vfbc=-0.9 coiigs=1 cogidl=1 coisub=1 ibpc1=1e4", ""),
    ("nmos level=68 vfbc=-0.9 corecip=0 coqy=1 xqy=1e-8 xqy1=1e-17 pgd1=0.01", ""),
    ("nmos level=68 vfbc=-0.9 corsrd=1 rs=1e-4 rd=2e-4 coddlt=0 ndep=0.9", "nrd=1 nrs=2"),
    ("pmos level=68 vfbc=-0.9 corsrd=2 rd=2e-4 qme1=4e-11 qme2=0.3", ""),
    ("nmos level=68 vfbc=-0.9 corsrd=-1 rs=1e-4 rd=2e-4", "corg=1 corbnet=1 nf=2"),
    ("nmos level=68 vfbc=-0.9 conqs=1 coqovsm=0 coadov=0", ""),
    ("pmos level=68 vfbc=-0.9 coisti=1 coqovsm=2 wsti=1e-8 bb=1.5", "sa=0.5u sb=1u"),
    ("nmos level=68 vfbc=-0.9 coovlp=0 cgso=3e-10 cgdo=2e-10", ""),
    ("nmos level=68 codep=1 tox=6n nsubc=5e16", ""),
    ("pmos level=68 codep=1 tox=6n nsubc=5e16 conqs=1 corsrd=-1 rs=1e-4", ""),
];

fn load((card, instance): &(&str, &str)) -> Transistor {
    // A card may give a value of the base itself.
    let given = |word: &&str| !card.contains(&format!(" {}=", word.split('=').next().unwrap()));
    let base: Vec<&str> = BASE.split(' ').filter(given).collect();
    Transistor::load(&format!("{SIZE} {instance}"), &format!("{card} {}", base.join(" "))).unwrap()
}

#[test]
fn currents_and_capacitances_are_those_of_ngspice() {
    for Reference { instance, card, temp, at, currents, capacitances } in REFERENCES {
        let more = format!(".temp {temp}\n.options gmin=1e-20");
        let transistor = Transistor::with(instance, card, &more).unwrap();
        let (_, loads) = transistor.solve(*at);
        for (terminal, expected) in currents.iter().enumerate() {
            let what = format!("current into terminal {terminal} of {card}");
            assert_near(&what, loads.f[terminal + 1], *expected, 2e-6, 1e-17);
        }
        let omega = 2.0 * std::f64::consts::PI * 1e6;
        let response = transistor.admittance(*at, 2, omega);
        let largest = capacitances.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
        for (terminal, expected) in capacitances.iter().enumerate() {
            let what = format!("capacitance of terminal {terminal} of {card}");
            assert_near(&what, response[terminal][1] / omega, *expected, 2e-6, 1e-6 * largest);
        }
    }
}

#[test]
fn matrices_are_the_derivatives_of_currents_and_charges() {
    for variant in VARIANTS {
        let mut transistor = load(variant);
        if variant.0.contains("codep=1") {
            // The electrons in a depleted layer are the small difference of its widths.
            transistor.rounding = 1e-18;
        }
        transistor.check(30);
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
    for (card, instance) in VARIANTS {
        let one = load(&(card, instance));
        let three = load(&(card, &format!("{instance} m=3")));
        let x: Vec<f64> = (0..one.size()).map(|at| [0.0, 0.7, 0.9, 0.1, -0.3][at % 5]).collect();
        let (one, three) = (one.at(&x), three.at(&x));
        for node in 1..x.len() {
            assert_near("current", three.f[node], 3.0 * one.f[node], 1e-9, 1e-20);
            assert_near("charge", three.q[node], 3.0 * one.q[node], 1e-9, 1e-26);
        }
    }
}

#[test]
fn source_and_drain_can_change_places() {
    let transistor = Transistor::load("w=2u l=0.1u", "nmos level=68 vfbc=-0.9 coiigs=1").unwrap();
    let (_, ahead) = transistor.solve([0.6, 0.9, 0.1, -0.2]);
    let (_, back) = transistor.solve([0.1, 0.9, 0.6, -0.2]);
    for (here, there) in [(1, 3), (2, 2), (3, 1), (4, 4)] {
        assert_near("current", ahead.f[here], back.f[there], 1e-12, 1e-24);
        assert_near("charge", ahead.q[here], back.q[there], 1e-12, 1e-26);
    }
}

/// Nothing may jump where a formula takes over from another one: at the start of
/// inversion, at the flat bands and at zero drain voltage.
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

/// In weak inversion the rise of the potential along the channel is far below the
/// rounding errors of the potentials: the current must still be smooth.
#[test]
fn the_current_has_all_digits_in_weak_inversion() {
    let card = "nmos level=68 vfbc=-0.9";
    let transistor = Transistor::with("w=2u l=1u", card, ".options gmin=1e-20").unwrap();
    let mut before: Option<f64> = None;
    for step in 0..400 {
        let gate = -0.1 + 1e-3 * f64::from(step);
        let (_, loads) = transistor.solve([1.0, gate, 0.0, 0.0]);
        let [current, slope] = [loads.f[1], loads.g[1][2]];
        let growth = slope / current;
        // The logarithm of the current is nearly straight from step to step.
        if let Some(before) = before.replace(growth) {
            assert!((growth / before - 1.0).abs() < 2e-2, "{before} and {growth} at {gate}");
        }
    }
}

/// The current of the delayed charges at rest is zero, so that a transistor with
/// `conqs` has the operating point of the one without.
#[test]
fn a_delayed_charge_changes_nothing_at_rest() {
    let at = [0.8, 0.9, 0.0, -0.2];
    let of = |more: &str| {
        let card = format!("nmos level=68 vfbc=-0.9 {more}");
        Transistor::load("w=2u l=1u", &card).unwrap()
    };
    let ([fast, slow], omega) = ([of(""), of("conqs=1")], 2.0 * std::f64::consts::PI);
    let currents = [&fast, &slow].map(|transistor| transistor.solve(at).1.f);
    for (here, there) in currents[0][1..5].iter().zip(&currents[1][1..5]) {
        assert_near("current", *there, *here, 1e-9, 1e-20);
    }
    let gate = |transistor: &Transistor, hertz: f64| {
        transistor.admittance(at, 2, omega * hertz)[1][1] / omega / hertz
    };
    assert_near("slow", gate(&slow, 1e3), gate(&fast, 1e3), 1e-6, 0.0);
    assert!(gate(&slow, 1e13) < 0.7 * gate(&fast, 1e13), "the channel must lag behind");
}

#[test]
fn what_cannot_work_is_an_error() {
    for (instance, card, expected) in [
        ("w=1u l=1u", "codep=1 corsrd=1", "`corsrd` = 1 is not possible with `codep` = 1"),
        ("w=1u l=1u", "coqovsm=3", "`coqovsm` = 3 is not supported"),
        ("w=1u l=1u", "tox=0", "`tox` must be greater than zero"),
        ("w=1u l=1u", "vgsmin=5", "`vgsmin` must be negative"),
        ("w=1u l=0.1u", "bb=1.5 muephl=-0.5", "the phonon mobility for this size is zero or less"),
        ("w=1u l=1u xx=3", "", "xx"),
    ] {
        let message = Transistor::load(instance, &format!("nmos level=68 {card}")).err();
        let message = message.expect("this must be refused");
        assert!(message.contains(expected), "{card}: {message}");
    }
}

#[test]
fn only_parameters_without_an_effect_give_a_warning() {
    let warnings = |card: &str| Transistor::warnings(SIZE, &format!("nmos level=68 {card}"));
    assert_eq!(warnings("vfbc=-0.9 nsubc=3e17 cogidl=1 gidl1=2"), Vec::<String>::new());
    for (card, name) in [
        ("bs2=1", "`bs2`"),
        ("coqy=1", "`coqy`"),
        ("coign=1", "`coign`"),
        ("nonsense=3", "nonsense"),
    ] {
        let found = warnings(card);
        assert!(found.len() == 1 && found[0].contains(name), "{card}: {found:?}");
    }
}
