//! Versions 3.0 and 3.1 of BSIM3.

use crate::transistor::{Transistor, assert_near};

const BASE: &str = "level=8 tox=9n nch=2.1e17 xj=0.12u k1=0.58 k2=-0.012 k3=4 dvt0=2.4 \
    dvt1=0.5 nlx=0.12u u0=420 ua=1.1e-9 ub=1.6e-18 uc=2e-11 vsat=9.2e4 a0=0.9 ags=0.1 \
    keta=-0.03 voff=-0.09 nfactor=1.1 eta0=0.06 etab=-0.05 pclm=1.1 rdsw=900 prwb=-0.05 \
    prwg=0.01 cgso=0.25n cgdo=0.2n cgbo=0.1n cgsl=0.1n cgdl=0.08n lint=20n wint=30n \
    cj=0.8m cjsw=0.3n mj=0.4 js=1e-5";

const SIZE: &str = "w=5u l=0.4u";
const DIFFUSIONS: &str = "ad=3p as=4p pd=8u ps=9u";

/// What ngspice 47 gives.
struct Reference {
    instance: &'static str,
    /// Type and what the base lacks.
    card: &'static str,
    temp: f64,
    /// Voltages of drain, gate, source and bulk.
    at: &'static [f64],
    /// Currents into them.
    currents: &'static [f64],
    /// Capacitance from the gate to each.
    capacitances: &'static [f64],
}

const REFERENCES: &[Reference] = &[
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "nmos version=3.1",
        temp: 27.0,
        at: &[2.5, 2.5, 0.0, 0.0],
        currents: &[1.223497e-03, 0.000000e+00, -1.223497e-03, -3.005000e-17],
        capacitances: &[-3.569220e-15, 9.449279e-15, -4.873200e-15, -1.006859e-15],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u m=2",
        card: "nmos version=3.1 capmod=1 xpart=1 mobmod=2 alpha0=3e-6 beta0=18",
        temp: 27.0,
        at: &[3.3, 1.5, 0.0, -1.0],
        currents: &[8.750519e-04, 0.000000e+00, -8.438499e-04, -3.120195e-05],
        capacitances: &[-3.024141e-15, 1.816585e-14, -1.338478e-14, -1.756935e-15],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "nmos version=3.1 capmod=1 xpart=0.5 mobmod=3 uc=-0.04 ngate=5e19 pvag=0.4 pdiblcb=0.1 jsw=1e-10 nj=1.1 xti=2.5",
        temp: 100.0,
        at: &[0.4, 2.0, 0.1, 0.5],
        currents: &[2.684121e-04, 0.000000e+00, -2.688990e-04, 4.879005e-07],
        capacitances: &[-5.034931e-15, 1.051922e-14, -5.380731e-15, -1.035527e-16],
    },
    Reference {
        instance: "nrd=2",
        card: "nmos version=3.1 rsh=4 clc=0.2u cjswg=0.2n mjswg=0.2 pbswg=0.8 hdif=0.5u",
        temp: -40.0,
        at: &[-1.2, 1.8, 0.0, -1.5],
        currents: &[-1.680053e-03, 0.000000e+00, 1.680053e-03, -3.622040e-20],
        capacitances: &[-4.520034e-15, 9.809931e-15, -4.313704e-15, -9.761927e-16],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "pmos version=3.1 lvth0=-0.01 wu0=10 a1=0.02 a2=0.9 xpart=0.5",
        temp: 85.0,
        at: &[-1.0, -0.4, 0.0, 0.3],
        currents: &[-3.012627e-09, 0.000000e+00, 3.012408e-09, 2.186339e-13],
        capacitances: &[-1.590332e-15, 5.385350e-15, -2.139933e-15, -1.655086e-15],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "nmos version=3.0",
        temp: 27.0,
        at: &[2.5, 2.5, 0.0, 0.0],
        currents: &[1.223497e-03, 0.000000e+00, -1.223497e-03, -3.005000e-17],
        capacitances: &[-3.617233e-15, 9.490461e-15, -4.872818e-15, -1.000410e-15],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u m=2",
        card: "nmos version=3.0 capmod=2 xpart=1 mobmod=2 alpha0=3e-6 beta0=18",
        temp: 27.0,
        at: &[3.3, 1.5, 0.0, -1.0],
        currents: &[8.750668e-04, 0.000000e+00, -8.438649e-04, -3.120195e-05],
        capacitances: &[-3.029026e-15, 1.818662e-14, -1.338415e-14, -1.773444e-15],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "nmos version=3.0 capmod=2 xpart=0.5 mobmod=3 uc=-0.04 ngate=5e19 pvag=0.4 pdiblcb=0.1",
        temp: 100.0,
        at: &[0.4, 2.0, 0.1, 0.45],
        currents: &[2.665402e-04, 0.000000e+00, -2.665402e-04, 3.012082e-11],
        capacitances: &[-5.000994e-15, 1.048962e-14, -5.346821e-15, -1.417994e-16],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "nmos version=3.0 k2=0.1 a1=0.3 a2=0.5 dvt2=-0.3 lu0=-0.002",
        temp: -40.0,
        at: &[-1.2, 1.8, 0.0, -2.5],
        currents: &[-1.421266e-03, 0.000000e+00, 1.421266e-03, -7.007600e-17],
        capacitances: &[-4.661535e-15, 9.732827e-15, -4.437012e-15, -6.342806e-16],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "pmos version=3.0 cdscd=-2e-3 xpart=0.5",
        temp: 85.0,
        at: &[-1.5, -0.4, 0.0, 0.3],
        currents: &[-4.014343e-09, 0.000000e+00, 4.014343e-09, 7.004163e-17],
        capacitances: &[-1.540712e-15, 5.293923e-15, -2.144811e-15, -1.608400e-15],
    },
    Reference {
        instance: "ad=3p as=4p pd=8u ps=9u",
        card: "nmos version=3.0 ngate=2e18",
        temp: 27.0,
        at: &[1.0, 3.5, 0.0, 0.0],
        currents: &[9.631583e-04, 0.000000e+00, -9.631583e-04, -3.002000e-17],
        capacitances: &[-3.647694e-15, 9.512427e-15, -4.880494e-15, -9.842391e-16],
    },
];

fn card(more: &str) -> String {
    let (kind, more) = more.split_once(' ').unwrap_or((more, ""));
    let threshold = if kind == "pmos" { -0.62 } else { 0.62 };
    format!("{kind} {BASE} vth0={threshold} {more}")
}

#[test]
fn currents_and_capacitances_are_those_of_ngspice() {
    for Reference { instance, card: more, temp, at, currents, capacitances } in REFERENCES {
        let rest = format!(".temp {temp}\n.options gmin=1e-20");
        let instance = format!("{SIZE} {instance}");
        let transistor = Transistor::with(&instance, &card(more), &rest).unwrap();
        let (_, loads) = transistor.settle(at);
        for (terminal, expected) in currents.iter().enumerate() {
            let what = format!("current into terminal {terminal} of {more}");
            assert_near(&what, loads.f[terminal + 1], *expected, 1e-5, 2e-19);
        }
        let omega = 2.0 * std::f64::consts::PI * 1e5;
        let response = transistor.response(at, 2, omega);
        let largest = capacitances.iter().fold(0.0, |most: f64, value| most.max(value.abs()));
        for (terminal, expected) in capacitances.iter().enumerate() {
            let what = format!("capacitance of terminal {terminal} of {more}");
            assert_near(&what, response[terminal][1] / omega, *expected, 1e-4, 1e-4 * largest);
        }
    }
}

const VARIANTS: [&str; 8] = [
    "version=3.1",
    "version=3.1 capmod=0 xpart=1",
    "version=3.1 capmod=1 xpart=0.5 mobmod=2 alpha0=1e-6 beta0=20 rsh=30",
    "version=3.1 nqsmod=1",
    "version=3.0",
    "version=3.0 capmod=2 xpart=1 alpha0=1e-6 beta0=20 ngate=2e18 rsh=30",
    "version=3.0 mobmod=3 uc=-0.05 a1=0.3 a2=0.5 dwg=-10n dwb=5n b0=1u b1=0.1u k2=0.1",
    "version=3.0 dvt0w=0.2 cdscd=-1e-3 cdscb=1e-3 pdiblcb=0.3 pvag=0.5 keta=0.4",
];

#[test]
fn matrices_are_the_derivatives() {
    for kind in ["nmos", "pmos"] {
        for options in VARIANTS {
            let card = card(&format!("{kind} {options}"));
            let size = format!("{SIZE} {DIFFUSIONS} m=2");
            Transistor::load(&size, &card).unwrap().check(60);
        }
    }
}

#[test]
fn everything_is_finite_at_extreme_bias() {
    for options in VARIANTS {
        let transistor =
            Transistor::load(&format!("{SIZE} {DIFFUSIONS}"), &card(&format!("nmos {options}")))
                .unwrap();
        for case in 0..625 {
            let volts = |digit: u32| [-10.0, -1.0, 0.0, 1.0, 10.0][case / 5usize.pow(digit) % 5];
            let mut x = vec![0.0; transistor.size()];
            x[1..5].copy_from_slice(&[volts(0), volts(1), volts(2), volts(3)]);
            let loads = transistor.at(&x);
            let rows = loads.g.iter().chain(&loads.c).chain([&loads.f, &loads.q]);
            assert!(rows.flatten().all(|value| value.is_finite()), "`{options}` at {x:?}");
        }
    }
}

/// The densities follow the formulas of the manual. ngspice adds 273.15 K to
/// the temperature of 3.0 twice with `noimod=2`.
#[test]
fn thermal_noise_has_the_size_of_the_formulas() {
    let at = [2.0, 1.8, 0.0, -0.5];
    let kt = 4.0 * 1.380_649e-23 * 300.15;
    for (version, counts_bulk) in [("3.0", false), ("3.1", true)] {
        let noise = |law: u8| {
            let card = card(&format!("nmos version={version} noimod={law} alpha0=0 capmod=2"));
            let transistor = Transistor::load(&format!("{SIZE} m=2"), &card).unwrap();
            let sources = transistor.noise(at);
            let channel = sources.iter().find(|source| source.name.contains("channel")).unwrap();
            let value = |name: &str| transistor.query(at, name).unwrap();
            let bulk = if counts_bulk { value("gmbs") } else { 0.0 };
            (channel.white, value("gm") + value("gds") + bulk)
        };
        let (first, conductance) = noise(1);
        assert_near("noimod=1", first, kt * 2.0 / 3.0 * conductance, 1e-5, 0.0);
        let (second, _) = noise(2);
        // What the charge gives is of the same size.
        assert!((0.5..2.0).contains(&(second / first)), "{version}: {second:e} {first:e}");
    }
}

/// A card may have parameters of later versions, which are told and not used.
#[test]
fn parameters_of_later_versions_are_told() {
    let at = [1.5, 1.2, 0.0, -0.3];
    let current = |more: &str| {
        let transistor = Transistor::load(SIZE, &card(&format!("nmos {more}"))).unwrap();
        transistor.solve(at).1.f
    };
    for (version, name, value) in [
        ("3.1", "toxm", "5n"),
        ("3.1", "vfb", "-0.7"),
        ("3.1", "lvfb", "-0.1"),
        ("3.1", "xl", "50n"),
        ("3.1", "ijth", "0"),
        ("3.0", "alpha1", "1"),
        ("3.0", "vfbcv", "-0.9"),
        ("3.0", "nj", "2"),
    ] {
        let more = format!("version={version} {name}={value}");
        let warnings = Transistor::warnings(SIZE, &card(&format!("nmos {more}")));
        let expected = format!("`{name}` has no effect");
        assert!(warnings.iter().any(|text| text.contains(&expected)), "{more}: {warnings:?}");
        assert_eq!(warnings.len(), 1, "{more}: {warnings:?}");
        assert_eq!(current(&more), current(&format!("version={version}")), "{more}");
    }
}

#[test]
fn laws_of_later_versions_are_errors() {
    for (options, expected) in [
        ("version=3.1 capmod=3", "`capmod`"),
        ("version=3.0 capmod=0", "`capmod`"),
        ("version=3.0 noimod=4", "`noimod`"),
        ("version=3.1 noimod=5", "`noimod`"),
    ] {
        let error = Transistor::load(SIZE, &card(&format!("nmos {options}"))).err().unwrap();
        assert!(error.contains(expected), "{options}: {error}");
    }
}
