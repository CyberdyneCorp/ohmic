//! HiSIM_HV, level 73.

use crate::checks::{
    Reference, assert_continuous, assert_finite, assert_multiplied, assert_references,
};
use crate::transistor::{Transistor, assert_near};

const REFERENCES: &[Reference] = &[
    Reference {
        instance: "l=2u w=20u",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17",
        temp: 27.0,
        at: &[10.0, 5.0, 0.0, 0.0],
        currents: &[5.605567e-03, 0.000000e+00, -5.605567e-03, 0.000000e+00],
        capacitances: &[-4.296747e-14, 9.578949e-14, -4.628756e-14, -6.534466e-15],
    },
    Reference {
        instance: "l=1u w=10u nf=2 ad=2p as=2p pd=5u ps=5u",
        card: "pmos level=73 version=2.20 xldld=0.1u tox=12n nsubc=1e17 rd=0.01 rdrcx=0.1 rdrqover=1e5 coisub=1 sub1=5 subld1=0.5 subld2=1e4",
        temp: 85.0,
        at: &[-15.0, -6.0, 0.0, 1.0],
        currents: &[-1.026329e-02, 0.000000e+00, 2.386723e-03, 7.876571e-03],
        capacitances: &[-5.980125e-15, 2.251981e-14, -1.174797e-14, -4.791712e-15],
    },
    Reference {
        instance: "l=1u w=10u nrd=1 nrs=2 m=2",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 rsh=10 cogidl=1 coiigs=1 coqovsm=2 xqy=1e-8 xqy1=1e-17",
        temp: -40.0,
        at: &[5.0, 3.0, 0.0, -1.0],
        currents: &[3.493486e-03, 1.296096e-10, -3.493486e-03, -9.189239e-12],
        capacitances: &[-7.301221e-14, 9.843972e-14, -2.216800e-14, -3.259503e-15],
    },
    Reference {
        instance: "l=1u w=10u nrd=1 nrs=2",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 cordrift=0 corsrd=1 rd=5e-3 rs=1e-3 rdvg11=0.2 rdvb=0.02 rsh=10",
        temp: 27.0,
        at: &[8.0, 4.0, 0.0, -0.5],
        currents: &[2.513708e-03, 0.000000e+00, -2.513708e-03, 0.000000e+00],
        capacitances: &[-1.835846e-14, 2.899177e-14, -8.617839e-15, -2.015470e-15],
    },
    Reference {
        instance: "l=1u w=10u",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 cordrift=0 corsrd=2 rd=5e-3 rd22=1e-3 rd24=1e-3 rd25=1",
        temp: 27.0,
        at: &[8.0, 4.0, 0.0, -0.5],
        currents: &[3.010715e-03, 0.000000e+00, -3.010715e-03, 0.000000e+00],
        capacitances: &[-9.837560e-15, 2.308977e-14, -1.169543e-14, -1.556781e-15],
    },
    Reference {
        instance: "l=0.8u w=10u",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 cordrift=0 rd=5e-3 rs=2e-3 cosym=1 scp1=2 sc1=1 clm1=0.5",
        temp: 27.0,
        at: &[-3.0, 4.0, 0.0, -4.0],
        currents: &[-2.533721e-03, 0.000000e+00, 2.533721e-03, 0.000000e+00],
        capacitances: &[-3.471649e-14, 7.803302e-14, -4.326405e-14, -5.248197e-17],
    },
    Reference {
        instance: "l=1u w=5u sa=1u sb=2u",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 coisti=1 muesti1=5e-8 muesti2=0.3 wfc=1e-13 coovlps=1 novers=1e17 wsti=1e-8",
        temp: 27.0,
        at: &[6.0, 1.0, 0.0, 0.0],
        currents: &[4.943878e-05, 0.000000e+00, -4.943878e-05, 0.000000e+00],
        capacitances: &[-4.737952e-15, 1.142963e-14, -5.425792e-15, -1.265882e-15],
    },
    Reference {
        instance: "l=2u w=10u",
        card: "nmos level=73 tox=12n xldld=0.1u codep=1 nsubc=5e16 lp=0",
        temp: 27.0,
        at: &[5.0, 1.0, 0.0, -1.0],
        currents: &[1.168299e-03, 0.000000e+00, -1.168299e-03, 0.000000e+00],
        capacitances: &[-1.660351e-14, 3.299779e-14, -1.363825e-14, -2.756031e-15],
    },
    Reference {
        instance: "l=1u w=10u",
        card: "pmos level=73 tox=12n xldld=0.1u codep=1 nsubc=5e16 lp=0 cordrift=0 rd=2e-3 corsrd=3",
        temp: 85.0,
        at: &[-6.0, -1.0, 0.0, 0.0],
        currents: &[-1.775468e-03, 0.000000e+00, 1.775468e-03, 0.000000e+00],
        capacitances: &[-9.303039e-15, 1.793945e-14, -6.984564e-15, -1.651844e-15],
    },
    Reference {
        instance: "l=2u w=50u",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 coselfheat=1 rth0=5e-3 cotemp=2",
        temp: 27.0,
        at: &[10.0, 8.0, 0.0, 0.0],
        currents: &[2.613053e-02, 0.000000e+00, -2.613053e-02, 0.000000e+00],
        capacitances: &[-1.590693e-13, 4.571187e-13, -2.973388e-13, -7.105351e-16],
    },
    Reference {
        instance: "l=2u w=20u",
        card: "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 cosubnode=1 nover=1e16 ddrift=2u",
        temp: 27.0,
        at: &[10.0, 8.0, 0.0, 0.0, -10.0],
        currents: &[5.319970e-03, 0.000000e+00, -5.319970e-03, 0.000000e+00, 0.000000e+00],
        capacitances: &[-2.023616e-14, 1.628516e-13, -1.415869e-13, -1.028571e-15, 0.000000e+00],
    },
];

const SIZE: &str = "w=20u l=1u ad=4p as=5p pd=9u ps=8u";

/// What a card has in the checks that need no reference.
const BASE: &str = "xldld=0.1u tox=12n nsubc=1e17 cgbo=1e-11 sub1=5";

/// Cards with each of the switches, and parameters of the element.
const VARIANTS: &[(&str, &str)] = &[
    ("nmos level=73", ""),
    ("pmos level=73 coiigs=1 cogidl=1 coisub=1 ibpc1=1e4 subld1=0.5 subld2=1e4", ""),
    ("nmos level=73 xqy=1e-8 xqy1=1e-16 pgd1=0.01 rdrcx=0.1 rdrqover=1e5 qovadd=1e-7", ""),
    ("nmos level=73 cordrift=0 corsrd=1 rd=5e-3 rs=1e-3 rdvg11=0.2 rdvb=0.02 rsh=10", "nrd=1"),
    ("pmos level=73 cordrift=0 corsrd=2 rd=5e-3 rd22=1e-3 rd24=1e-3 rd25=1", ""),
    ("nmos level=73 cordrift=0 cosym=1 rd=5e-3 rs=2e-3 cotemp=1", ""),
    ("nmos level=73 rsh=10 rshg=10 coqovsm=0 coadov=0", "corg=1 corbnet=1 nf=2 nrs=2"),
    ("nmos level=73 conqs=1 coddlt=0", ""),
    ("pmos level=73 coisti=1 coqovsm=2 wsti=1e-8 bb=1.5 rdrbb=2", "sa=0.5u sb=1u"),
    ("nmos level=73 coovlp=0 cgso=3e-10 cgdo=2e-10 cvdsover=0.2 codfm=1", "nsubcdfm=2e17"),
    ("nmos level=73 codep=1 nsubc=5e16 lp=0", ""),
    ("pmos level=73 codep=1 nsubc=5e16 lp=0 conqs=1 cordrift=0 rd=2e-3", ""),
    ("nmos level=73 coselfheat=1 rth0=1e-3 powrat=0.8 rthtemp1=1e-5", ""),
    ("pmos level=73 coselfheat=1 rth0=1e-3 cotemp=3 cordrift=0 rd=5e-3", ""),
];

fn load((card, instance): &(&str, &str)) -> Transistor {
    // A card may give a value of the base itself.
    let given = |word: &&str| !card.contains(&format!(" {}=", word.split('=').next().unwrap()));
    let base: Vec<&str> = BASE.split(' ').filter(given).collect();
    Transistor::load(&format!("{SIZE} {instance}"), &format!("{card} {}", base.join(" "))).unwrap()
}

#[test]
fn currents_and_capacitances_are_those_of_ngspice() {
    assert_references("d g s b e", REFERENCES);
}

#[test]
fn matrices_are_the_derivatives_of_currents_and_charges() {
    for variant in VARIANTS {
        let mut transistor = load(variant);
        // Currents of milliamperes are the small difference of larger terms.
        transistor.rounding = 1e-17;
        transistor.check(30);
    }
}

/// The formula for the thickness of the layer divides by a voltage that is nearly zero
/// here, and its slope was the rounding error of that: 12 pF in place of 22 fF.
#[test]
fn the_capacitance_of_an_empty_channel_is_no_rounding_error() {
    let card = "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 qme1=5e-12";
    let transistor = Transistor::load("w=3.2u l=2u", card).unwrap();
    for step in 0..200 {
        let (_, loads) = transistor.solve([14.6, -5.0 + 1e-2 * f64::from(step), -0.1, -2.0]);
        let farads = loads.c[2][2];
        assert!((5e-15..1e-13).contains(&farads), "{farads:e} F at step {step}");
    }
}

#[test]
fn everything_stays_finite_at_extreme_bias() {
    for variant in VARIANTS {
        assert_finite(&load(variant), &[-200.0, -20.0, 20.0, 200.0], &format!("{variant:?}"));
    }
}

#[test]
fn a_multiplier_is_like_transistors_in_parallel() {
    for (card, instance) in VARIANTS {
        let one = load(&(card, instance));
        let many = load(&(card, &format!("{instance} m=3")));
        // The temperature and the unknowns of delayed charges do not grow in number.
        if !card.contains("coselfheat") && !card.contains("conqs") {
            assert_multiplied(&one, &many, 3.0);
        }
    }
}

/// Nothing may jump where a formula takes over from another one: at the start of
/// inversion, at the flat bands and at zero drain voltage. Only the charge of `xqy1`
/// changes ends there, which is tiny in these cards.
#[test]
fn currents_and_charges_are_continuous() {
    for variant in VARIANTS {
        assert_continuous(&load(variant), &[1.5, 2.0], 5.0, &format!("{variant:?}"));
    }
}

/// The flicker noise follows the whole current: after the resistance in the formula for
/// it, and with those of the edge at the isolation and of `gdsleak`.
#[test]
fn flicker_noise_is_that_of_ngspice() {
    // Noise of the drain current at 10 Hz in A/sqrt(Hz), by ngspice 47.
    for (more, expected) in [
        ("rs=5e-3 corsrd=2", 4.303_023_7e-5),
        ("coisti=1 wsti=1e-6 vthsti=-1", 4.408_357_8e-5),
        ("gdsleak=1e-4", 9.608_235_2e-5),
        ("xwdc=1u", 4.404_618_1e-5),
    ] {
        let card = "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 cordrift=0 coflick=1 nfalp=1e-16";
        let transistor = Transistor::load("w=20u l=1u", &format!("{card} {more}")).unwrap();
        let sources = transistor.noise([5.0, 5.0, 0.0, 0.0]);
        let density: f64 =
            sources.iter().map(|source| source.flicker / 10_f64.powf(source.exponent)).sum();
        assert_near(&format!("noise with {more}"), density.sqrt(), expected, 2e-6, 0.0);
    }
}

/// The charge of `xqy1` belongs to the end that acts as the drain, so it changes ends at
/// zero drain voltage. A smooth way between them would give the drain a negative
/// capacitance there, with which no transient gets past.
#[test]
fn the_charge_at_the_drain_edge_leaves_no_negative_capacitance() {
    let card = "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 xqy1=1e-13";
    let transistor = Transistor::load("w=20u l=1u", card).unwrap();
    for drain in [-50e-3, -20e-3, -1e-3, 1e-3, 20e-3, 50e-3] {
        let response = transistor.response(&[drain, 3.0, 0.0, 0.0], 1, 1.0);
        assert!(response[0][1] > 1e-14, "{:e} F at {drain} V", response[0][1]);
    }
}

#[test]
fn source_and_drain_of_a_symmetric_transistor_can_change_places() {
    let card = "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 cosym=1 cordrift=0 rd=5e-3 rs=5e-3 \
                nover=1e17 lover=0.1u loverld=0.1u lovers=0.1u vfbover=0 coovlps=1";
    let transistor = Transistor::load("w=20u l=1u", card).unwrap();
    let (_, ahead) = transistor.solve([5.0, 4.0, 0.5, -1.0]);
    let (_, back) = transistor.solve([0.5, 4.0, 5.0, -1.0]);
    for (here, there) in [(1, 3), (2, 2), (3, 1), (4, 4)] {
        assert_near("current", ahead.f[here], back.f[there], 1e-9, 1e-20);
        assert_near("charge", ahead.q[here], back.q[there], 1e-9, 1e-24);
    }
}

/// The heat is the power by the thermal resistance, and the node may be a terminal.
#[test]
fn a_transistor_heats_itself() {
    let card = "nmos level=73 xldld=0.1u tox=12n nsubc=1e17 coselfheat=1 rth0=0.1";
    let hidden = Transistor::load("w=50u l=2u", card).unwrap();
    let shown = Transistor::between("d g s b t", "w=50u l=2u", card, "").unwrap();
    let still = Transistor::load("w=50u l=2u", &card.replace("rth0=0.1", "rth0=0")).unwrap();
    let (at, cold) = ([20.0, 8.0, 0.0, 0.0], still.solve([20.0, 8.0, 0.0, 0.0]).1);
    let (x, hot) = hidden.solve(at);
    let rise = x[hidden.size() - 1];
    assert!(rise > 5.0, "{rise} K");
    assert!(hot.f[1] < 0.98 * cold.f[1], "{} A and {} A", hot.f[1], cold.f[1]);
    let (_, held) = shown.settle(&[20.0, 8.0, 0.0, 0.0, rise]);
    assert_near("current", held.f[1], hot.f[1], 1e-9, 0.0);
    assert!(held.f[5].abs() < 1e-9 * hot.f[1] * 20.0, "no power is left: {}", held.f[5]);
}

#[test]
fn the_nodes_after_the_fourth_need_their_switches() {
    let of = |nodes: &str, card: &str| {
        let card = format!("nmos level=73 xldld=0.1u tox=12n nsubc=1e17 {card}");
        Transistor::between(nodes, "w=20u l=1u", &card, "")
    };
    let heats = "coselfheat=1 rth0=1e-3";
    assert!(of("d g s b", heats).is_ok());
    assert!(of("d g s b t", heats).is_ok());
    assert!(of("d g s b e", "cosubnode=1").is_ok());
    assert!(of("d g s b e t", &format!("{heats} cosubnode=1")).is_ok());
    for (nodes, card, expected) in [
        ("d g s b t", "", "a node for the temperature needs"),
        ("d g s b e t", heats, "`cosubnode` = 1"),
        ("d g s b e t", "cosubnode=1", "a node for the temperature needs"),
    ] {
        let message = of(nodes, card).err().expect("this must be refused");
        assert!(message.contains(expected), "{nodes} {card}: {message}");
    }
}

/// Another one than for the other transistors.
#[test]
fn the_default_length_is_two_micrometres() {
    let current = |instance: &str| {
        let transistor = Transistor::load(instance, "nmos level=73 xldld=0.1u").unwrap();
        transistor.solve([2.0, 2.0, 0.0, 0.0]).1.f[1]
    };
    assert_near("current", current(""), current("w=5u l=2u"), 1e-12, 0.0);
}

#[test]
fn what_cannot_work_is_an_error() {
    for (instance, card, expected) in [
        ("w=1u l=1u", "version=1.24", "the terms of the older releases"),
        ("w=1u l=1u", "coqovsm=3", "`coqovsm` = 3 is not supported"),
        ("w=1u l=1u nsubcdfm=1", "codfm=1", "the doping for this size is too low"),
        ("w=1u l=1u", "tox=0", "`tox` must be greater than zero"),
        ("w=1u l=1u", "pbswd=0", "the junctions must be greater than zero"),
        ("w=1u l=1u xx=3", "", "xx"),
    ] {
        let message = Transistor::load(instance, &format!("nmos level=73 xldld=0.1u {card}")).err();
        let message = message.expect("this must be refused");
        assert!(message.contains(expected), "{card}: {message}");
    }
}

#[test]
fn only_parameters_without_an_effect_give_a_warning() {
    let warnings = |instance: &str, card: &str| {
        let card = format!("nmos level=73 xldld=0.1u {card}");
        Transistor::warnings(&format!("{SIZE} {instance}"), &card)
    };
    assert_eq!(warnings("", "nsubc=1e17 cogidl=1 gidl1=2 rdrcx=0.1"), Vec::<String>::new());
    assert_eq!(warnings("", "coselfheat=1 rth0=0.1 cth0=1e-7"), Vec::<String>::new());
    assert_eq!(warnings("coselfheat=1", "rth0=0.1 cth0=1e-7"), Vec::<String>::new());
    assert_eq!(warnings("", "pzadd0=0.02"), Vec::<String>::new());
    // It shortens the gate to nothing, which takes the resistance away.
    assert_eq!(warnings("xgl=1", "corg=1 rshg=1"), Vec::<String>::new());
    assert_eq!(warnings("", "cordrift=0 coadov=0 rd=1e-3 loverld=2e-6"), Vec::<String>::new());
    assert_eq!(warnings("", "cordrift=0 rd=1e-3 rd22=-1 rsh=10"), Vec::<String>::new());
    for (instance, card, name) in [
        ("", "scp22=0.1", "`scp22`"),
        ("", "rth0=0.1", "`coselfheat` = 1"),
        ("", "rd=1e-3", "`rd`"),
        ("", "nonsense=3", "nonsense"),
        ("subld1=1", "", "`subld1`"),
        ("nsubcdfm=2e17", "", "`codfm` = 1"),
        ("", "ldrift=3u", "no such parameter"),
        ("", "rdrmue=500 cordrift=0", "`cordrift` = 1"),
        ("", "cordrift=0 rsh=10", "`rd` or `rs` above zero"),
        ("", "cordrift=0 rd=1e-3 corsrd=1 rd22=-1", "`corsrd` = 2 or 3"),
        ("", "novers=1e17", "`coovlps` = 1"),
        ("", "coovlp=0 cvdsover=0.2", "`coovlp` = 1 or"),
        ("", "codep=1 clm2=1 ndep=0.5", "`clm2`, `ndep`"),
        ("", "nsubsub=1e16", "a node for the substrate"),
        ("", "nover=0", "`nover` = 0 leaves out"),
        ("", "rdrcx=2", "it is set to 1"),
        ("", "xpdv=1e8 coisub=1", "it is set to 10000000"),
    ] {
        let found = warnings(instance, card);
        assert!(found.len() == 1 && found[0].contains(name), "{instance} {card}: {found:?}");
    }
}
