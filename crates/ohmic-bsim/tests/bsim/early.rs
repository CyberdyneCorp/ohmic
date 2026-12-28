//! BSIM1 and BSIM2, `level` 4 and 5.

use crate::transistor::{Transistor, assert_near};

/// A card of BSIM1 with everything but a resistance of the diffusions.
const BSIM1: &str = "level=4 tox=0.03 vdd=5 vfb=-0.9 phi=0.75 k1=0.9 k2=0.05 eta=0.02 x2e=-0.001 x3e=0.001 \
    muz=520 x2mz=8 mus=540 x2ms=-10 x3ms=5 u0=0.05 x2u0=0.001 u1=0.1 lu1=0.3 x2u1=-0.01 \
    x3u1=0.005 n0=1.5 nb=0.1 nd=0.01 lvfb=-0.1 wk1=-0.2 cgdo=0.27n cgso=0.25n cgbo=0.14n \
    js=1e-5 cj=0.2m cjsw=0.2n pb=0.7 pbsw=0.8 mj=0.5 mjsw=0.33";

/// The same of BSIM2.
const BSIM2: &str = "level=5 tox=0.015 vbb=-3 vfb=-0.8 phi=0.8 k1=0.75 k2=-0.02 eta0=-0.02 etab=0.001 mu0=450 \
    mu0b=-5 mus0=780 lmus0=25 musb=20 mu20=0.9 mu2b=0.07 mu2g=0.18 mu30=40 mu3g=-10 mu40=1.5 \
    mu4g=-0.4 ua0=0.1 uab=-0.005 ub0=0.01 u10=0.3 u1b=0.05 u1d=-0.3 n0=0.9 nb=0.5 nd=0.005 \
    vof0=1.4 vofb=0.6 vofd=0.1 ai0=35 aib=-15 bi0=36 bib=-2 vghigh=0.23 vglow=-0.1 cgdo=0.1n \
    cgso=0.12n cgbo=0.03n js=5e-5 cj=0.2m cjsw=0.1n pb=0.7 pbsw=0.8 mj=0.5 mjsw=0.33";

const SIZE: &str = "w=20u l=2u ad=60p as=50p pd=30u ps=40u";

/// What ngspice 47 gives.
struct Reference {
    instance: &'static str,
    kind: &'static str,
    card: &'static str,
    more: &'static str,
    temp: f64,
    /// Voltages of drain, gate, source and bulk.
    at: &'static [f64],
    /// Currents into them.
    currents: &'static [f64],
    /// Capacitances from them to the gate.
    capacitances: &'static [f64],
}

const REFERENCES: &[Reference] = &[
    Reference {
        instance: "",
        kind: "nmos",
        card: BSIM1,
        more: "",
        temp: 27.0,
        at: &[3.0, 2.5, 0.0, -1.0],
        currents: &[5.571445e-04, 0.000000e+00, -5.571445e-04, -1.933121e-13],
        capacitances: &[-1.767733e-14, 4.425843e-14, -2.341600e-14, -3.165095e-15],
    },
    Reference {
        instance: "",
        kind: "nmos",
        card: BSIM1,
        more: "xpart=1",
        temp: 27.0,
        at: &[0.4, 3.0, 0.0, -0.5],
        currents: &[4.166621e-04, 0.000000e+00, -4.166621e-04, -5.412740e-14],
        capacitances: &[-2.803991e-14, 5.651815e-14, -2.814670e-14, -3.315403e-16],
    },
    Reference {
        instance: "m=2",
        kind: "pmos",
        card: BSIM1,
        more: "",
        temp: 100.0,
        at: &[-4.0, -0.1, 0.0, 1.0],
        currents: &[-4.122142e-13, 0.000000e+00, -5.173493e-14, 4.639491e-13],
        capacitances: &[-1.080000e-14, 4.868906e-14, -1.000000e-14, -2.788906e-14],
    },
    Reference {
        instance: "",
        kind: "nmos",
        card: BSIM1,
        more: "rsh=40",
        temp: 27.0,
        at: &[1.0, -2.0, 0.0, -0.5],
        currents: &[5.799874e-14, 0.000000e+00, 1.933121e-14, -7.732486e-14],
        capacitances: &[-5.400000e-15, 5.672000e-14, -5.000000e-15, -4.632000e-14],
    },
    Reference {
        instance: "nrd=2 nrs=0",
        kind: "nmos",
        card: BSIM1,
        more: "rsh=40",
        temp: 27.0,
        at: &[6.0, 4.0, 0.0, -2.0],
        currents: &[1.608379e-03, 0.000000e+00, -1.608379e-03, -3.816496e-13],
        capacitances: &[-1.844261e-14, 4.433236e-14, -2.346450e-14, -2.425248e-15],
    },
    Reference {
        instance: "",
        kind: "nmos",
        card: BSIM2,
        more: "",
        temp: 27.0,
        at: &[3.0, 2.5, 0.0, -1.0],
        currents: &[9.751319e-04, 0.000000e+00, -9.751319e-04, -5.606050e-13],
        capacitances: &[-2.655467e-14, 6.584667e-14, -3.923200e-14, -6.000000e-17],
    },
    Reference {
        instance: "",
        kind: "nmos",
        card: BSIM2,
        more: "",
        temp: 27.0,
        at: &[0.3, 3.0, 0.0, -0.5],
        currents: &[5.240612e-04, 0.000000e+00, -5.240612e-04, -1.411178e-13],
        capacitances: &[-4.730295e-14, 9.536718e-14, -4.800423e-14, -6.000000e-17],
    },
    Reference {
        instance: "m=2",
        kind: "pmos",
        card: BSIM2,
        more: "temp=85",
        temp: 27.0,
        at: &[-4.0, -0.2, 0.0, 1.0],
        currents: &[-1.160786e-12, 0.000000e+00, -1.923985e-13, 1.353185e-12],
        capacitances: &[-4.000000e-15, 2.737085e-14, -4.800000e-15, -1.857085e-14],
    },
    Reference {
        instance: "",
        kind: "nmos",
        card: BSIM2,
        more: "rsh=40",
        temp: 27.0,
        at: &[2.0, 0.45, 0.0, -0.5],
        currents: &[5.580654e-12, 0.000000e+00, -5.242356e-12, -3.382961e-13],
        capacitances: &[-2.000000e-15, 8.616731e-15, -2.400000e-15, -4.216731e-15],
    },
    Reference {
        instance: "nrd=2 nrs=0",
        kind: "nmos",
        card: BSIM2,
        more: "rsh=40",
        temp: 27.0,
        at: &[8.0, 3.0, 0.0, -2.0],
        currents: &[1.414117e-03, 0.000000e+00, -1.414117e-03, -1.340063e-12],
        capacitances: &[-2.698583e-14, 6.614602e-14, -3.966372e-14, 5.035389e-16],
    },
];

fn load(instance: &str, card: &str) -> Transistor {
    Transistor::load(&format!("{SIZE} {instance}"), card).unwrap()
}

/// Cards of both models and polarities.
fn variants() -> Vec<String> {
    let one = ["nmos", "pmos"].map(|kind| format!("{kind} {BSIM1}"));
    let two = ["nmos", "pmos"].map(|kind| format!("{kind} {BSIM2} rsh=30"));
    let mut list = [one, two].concat();
    list.push(format!("nmos {BSIM1} xpart=1 rsh=30"));
    list.push(format!("nmos {BSIM2} n0=0"));
    list
}

#[test]
fn currents_and_capacitances_are_those_of_ngspice() {
    for Reference { instance, kind, card, more, temp, at, currents, capacitances } in REFERENCES {
        let card = format!("{kind} {card} {more}");
        let rest = format!(".temp {temp}\n.options gmin=1e-20");
        let transistor = Transistor::with(&format!("{SIZE} {instance}"), &card, &rest).unwrap();
        let (_, loads) = transistor.settle(at);
        for (terminal, expected) in currents.iter().enumerate() {
            let what = format!("current into terminal {terminal} of {card}");
            assert_near(&what, loads.f[terminal + 1], *expected, 5e-6, 2e-17);
        }
        let omega = 2.0 * std::f64::consts::PI * 1e5;
        let response = transistor.response(at, 2, omega);
        let largest = capacitances.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
        for (terminal, expected) in capacitances.iter().enumerate() {
            let what = format!("capacitance of terminal {terminal} of {card}");
            assert_near(&what, response[terminal][1] / omega, *expected, 1e-4, 1e-4 * largest);
        }
    }
}

#[test]
fn matrices_are_the_derivatives_of_currents_and_charges() {
    variants().iter().for_each(|card| load("", card).check(100));
}

#[test]
fn everything_stays_finite_at_extreme_bias() {
    for card in variants() {
        let transistor = load("", &card);
        for volts in [-100.0, -10.0, 0.0, 10.0, 100.0] {
            for node in 1..transistor.size() {
                let mut x = vec![0.0; transistor.size()];
                x[node] = volts;
                let loads = transistor.at(&x);
                let matrices = loads.g.iter().chain(&loads.c).flatten();
                let mut all = loads.f.iter().chain(&loads.q).chain(matrices);
                assert!(all.all(|value| value.is_finite()), "{card} at {x:?}");
            }
        }
    }
}

/// Drain and source may trade places at any bias.
#[test]
fn drain_and_source_are_alike() {
    for card in variants() {
        let transistor = load("as=60p ps=30u", &format!("{card} cgso=0.1n cgdo=0.1n"));
        let (_, there) = transistor.solve([0.8, 1.7, -0.3, -0.9]);
        let (_, back) = transistor.solve([-0.3, 1.7, 0.8, -0.9]);
        for (from, to) in [(1, 3), (2, 2), (3, 1), (4, 4)] {
            assert_near("current", back.f[to], there.f[from], 1e-9, 1e-20);
            assert_near("charge", back.q[to], there.q[from], 1e-9, 1e-26);
        }
    }
}

/// Nothing jumps with a reverse voltage at the bulk. The charges of both models
/// do with a forward one.
#[test]
fn currents_and_charges_are_continuous() {
    const STEP: f64 = 2e-3;
    for card in variants() {
        let transistor = load("", &card);
        let polarity = if card.starts_with("pmos") { -1.0 } else { 1.0 };
        for moved in 0..2 {
            let at = |step: i32| {
                let mut terminals = [0.6, 0.9, 0.0, -2.5];
                terminals[moved] = f64::from(step) * STEP;
                transistor.solve(terminals.map(|volts| polarity * volts)).1
            };
            let mut before = at(-1000);
            for step in -999..1500 {
                let here = at(step);
                for row in 1..5 {
                    for (what, old, new, size) in [
                        ("current", before.f[row], here.f[row], 1e-3),
                        ("charge", before.q[row], here.q[row], 5e-14),
                    ] {
                        let jump = (new - old).abs();
                        assert!(jump < 1e-2 * size, "{what} {row} of {card}: {jump:e} at {step}");
                    }
                }
                before = here;
            }
        }
    }
}

/// A gate at rest has a transistor that conducts well and has no voltage.
#[test]
fn a_channel_without_voltage_has_no_current() {
    for card in [BSIM1, BSIM2] {
        let transistor = load("", &format!("nmos {card}"));
        let current = |vds: f64| transistor.solve([vds, 5.0, 0.0, 0.0]).1.f[1];
        for vds in [1e-9, 1e-6] {
            assert_near("resistance", current(vds) / vds, current(1e-4) / 1e-4, 1e-2, 0.0);
            assert_near("symmetry", current(-vds), -current(vds), 1e-4, 1e-17);
        }
    }
}

/// ngspice 47 takes the number of a memory cell for the current and the
/// transconductance here, so these follow the formulas of its manual.
#[test]
fn noise_has_the_size_of_the_formulas() {
    let at = [3.0, 2.0, 0.0, -1.0];
    for card in [BSIM1, BSIM2] {
        let transistor = load("m=2", &format!("nmos {card} rsh=40 kf=1e-26 af=1.1"));
        let value = |name: &str| transistor.query(at, name).unwrap();
        let sources = transistor.noise(at);
        let density = |name: &str| {
            let source = sources.iter().find(|source| source.name.contains(name)).unwrap();
            source.white + source.flicker
        };
        let thermal = 4.0 * 1.380_649e-23 * 300.15;
        assert_near("channel", density("channel"), thermal * 2.0 / 3.0 * value("gm"), 1e-5, 0.0);
        assert_near("drain", density("rd"), thermal * 2.0 / 40.0, 1e-5, 0.0);
        let thickness = if card == BSIM1 { 0.03 } else { 0.015 };
        let oxide = 3.453e-13 / (thickness * 1e-4);
        let area = 20e-6 * 2e-6 * oxide * oxide;
        let expected = 2.0 * 1e-26 * (value("id") / 2.0).powf(1.1) / area;
        assert_near("flicker", density("flicker"), expected, 1e-5, 0.0);
    }
}

#[test]
fn what_has_no_effect_is_told() {
    let has = |instance: &str, card: &str, expected: &str| {
        let warnings = Transistor::warnings(instance, card);
        assert!(warnings.iter().any(|text| text.contains(expected)), "{warnings:?}");
    };
    assert!(Transistor::warnings("w=1u l=1u", &format!("nmos {BSIM1}")).is_empty());
    assert!(Transistor::warnings("w=1u l=1u", &format!("nmos {BSIM2}")).is_empty());
    has("w=1u l=1u", &format!("nmos {BSIM1} wdf=1"), "`wdf` has no effect");
    has("w=1u l=1u", &format!("nmos {BSIM1} tnom=1"), "`tnom` has no effect");
    has("w=1u l=1u", &format!("nmos {BSIM2} xpart=1"), "`xpart` has no effect");
    has("w=1u l=1u", &format!("nmos {BSIM1} version=1.2.3"), "`version` has no effect");
    has("w=1u l=1u", "nmos level=5 tox=0.02", "`vbb` is not negative");
    has("w=1u l=1u temp=80", &format!("nmos {BSIM1}"), "`temp` only changes the thermal noise");
}

#[test]
fn what_cannot_work_is_an_error() {
    for (instance, card, expected) in [
        ("", "nmos level=4", "`tox` is missing"),
        ("", "nmos level=4 tox=0.03 dl=6", "the effective length"),
        ("", "nmos level=5 tox=0.03 dw=6", "the effective width"),
        ("", "nmos level=5 tox=0.03 phi=-1", "`phi` is -1 V"),
        ("delvto=1", "nmos level=5 tox=0.03", "delvto"),
        ("ad=-1p", "nmos level=5 tox=0.03", "`ad`"),
    ] {
        let error = Transistor::load(instance, card).err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn a_changed_parameter_is_like_one_in_the_netlist() {
    let at = [1.5, 1.8, 0.0, -0.7];
    for card in [BSIM1, BSIM2] {
        let card = format!("nmos {card} rsh=30");
        for (name, value) in [("w", 3e-5), ("l", 4e-6), ("m", 2.0), ("nrd", 3.0), ("ad", 1e-11)] {
            let mut changed = load("nrs=2", &card);
            assert!(changed.set(name, value), "{name}");
            let fresh = load(&format!("nrs=2 {name}={value}"), &card);
            let ((_, changed), (_, fresh)) = (changed.solve(at), fresh.solve(at));
            assert_eq!((changed.f, changed.q), (fresh.f, fresh.q), "{name}");
        }
        let mut changed = load("", &card);
        assert!(!changed.set("delvto", 0.1));
        assert!(changed.set(":vfb", -0.7));
        let fresh = load("", &format!("{card} vfb=-0.7"));
        assert_eq!(changed.solve(at).1.f, fresh.solve(at).1.f);
    }
}
