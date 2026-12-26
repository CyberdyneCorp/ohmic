//! BSIM3.

use crate::transistor::{Transistor, assert_near};

/// Parameters of the cards in these tests. The rest are defaults.
const BASE: &str = "tox=9n nch=2.1e17 xj=0.12u vth0=0.62 k1=0.58 k2=-0.012 k3=4 dvt0=2.4 \
    dvt1=0.5 nlx=0.12u u0=420 ua=1.1e-9 ub=1.6e-18 uc=2e-11 vsat=9.2e4 a0=0.9 ags=0.1 \
    keta=-0.03 voff=-0.09 nfactor=1.1 eta0=0.06 etab=-0.05 pclm=1.1 rdsw=900 prwb=-0.05 \
    prwg=0.01 cgso=0.25n cgdo=0.2n cgbo=0.1n cgsl=0.1n cgdl=0.08n lint=20n wint=30n \
    cj=0.8m cjsw=0.3n mj=0.4 rsh=4 js=1e-5";

/// What ngspice 47 gives.
struct Reference {
    card: &'static str,
    instance: &'static str,
    temp: f64,
    /// Voltages of drain, gate, source and bulk.
    at: [f64; 4],
    /// Currents into these terminals.
    currents: [f64; 4],
    /// Charges of gate, bulk and drain.
    charges: [f64; 3],
}

fn card(more: &str) -> String {
    let (kind, more) = more.split_once(' ').unwrap_or((more, ""));
    let sign = if kind == "pmos" { "vth0=-0.62" } else { "" };
    format!("{kind} level=8 {BASE} {sign} {more}")
}

const REFERENCES: &[Reference] = &[
    Reference {
        card: "nmos ",
        instance: "w=5u l=0.4u nrd=2 nrs=1",
        temp: 27.0,
        at: [2.5, 2.5, 0.0, 0.0],
        currents: [1.218006421e-03, 0.000000000e+00, -1.218006419e-03, -2.506844889e-12],
        charges: [1.823570908e-14, -5.006080707e-15, -3.168208028e-15],
    },
    Reference {
        card: "nmos capmod=2 xpart=1 mobmod=2 alpha0=1e-7 beta0=22",
        instance: "w=5u l=0.4u m=2",
        temp: 27.0,
        at: [3.3, 1.5, 0.0, -1.0],
        currents: [8.717126833e-04, 0.000000000e+00, -8.714682834e-04, -2.443998708e-07],
        charges: [1.896387564e-14, -1.184653327e-14, 5.665998089e-15],
    },
    Reference {
        card: "nmos capmod=1 xpart=0.5 mobmod=3 uc=-0.04 ngate=5e19 pvag=0.4 pdiblcb=0.1",
        instance: "w=2u l=1u ad=2p pd=6u",
        temp: 100.0,
        at: [0.4, 2.0, 0.1, -0.5],
        currents: [3.611493249e-05, 0.000000000e+00, -3.611493064e-05, -1.850706314e-12],
        charges: [1.476013629e-14, -8.360221388e-15, -1.617210477e-15],
    },
    Reference {
        card: "nmos capmod=0 a1=0.05 a2=0.8 dwg=-5n dwb=4n b0=0.1u b1=0.05u",
        instance: "w=2u l=0.3u",
        temp: 27.0,
        at: [1.5, 1.2, 0.0, 0.0],
        currents: [1.359615143e-04, 0.000000000e+00, -1.359615128e-04, -1.510208075e-12],
        charges: [2.965785447e-15, -1.307775581e-15, -2.534600912e-16],
    },
    Reference {
        card: "nmos capmod=0 xpart=1 dvt0w=0.3 k3b=1 cit=1e-4 cdscb=1e-4 cdscd=1e-4",
        instance: "w=1u l=0.3u",
        temp: 27.0,
        at: [1.0, 0.4, 0.0, -0.2],
        currents: [3.335197923e-09, 0.000000000e+00, -3.333777922e-09, -1.419995617e-12],
        charges: [5.291065798e-16, -5.636796229e-16, 1.601191238e-16],
    },
    Reference {
        card: "nmos prt=100 kt1l=1n tpb=1m tcj=0.5m",
        instance: "w=5u l=0.4u as=3p ps=8u",
        temp: -40.0,
        at: [-1.2, 1.8, 0.0, -1.5],
        currents: [-1.700393777e-03, 0.000000000e+00, 1.700393779e-03, -1.809999998e-12],
        charges: [2.491610639e-14, -1.163715753e-14, -1.123610575e-14],
    },
    Reference {
        card: "pmos ",
        instance: "w=5u l=0.4u",
        temp: 27.0,
        at: [-2.5, -2.0, 0.0, 0.5],
        currents: [-7.584592095e-04, 0.000000000e+00, 7.584592060e-04, 3.520000000e-12],
        charges: [-1.390257818e-14, 5.182973420e-15, 1.283436686e-15],
    },
    Reference {
        card: "pmos capmod=2 lvth0=-0.01 wu0=10 pvth0=0.002 a1=-0.02 a2=0.9",
        instance: "w=5u l=0.4u delvto=0.03 mulu0=0.9",
        temp: 85.0,
        at: [-1.0, -2.5, 0.0, 0.0],
        currents: [-7.879960220e-04, 0.000000000e+00, 7.879960210e-04, 1.010970889e-12],
        charges: [-2.228219505e-14, 5.438573764e-15, 6.298960250e-15],
    },
    Reference {
        card: "pmos capmod=1",
        instance: "w=5u l=0.4u ad=3p pd=8u",
        temp: 27.0,
        at: [0.6, 1.0, 0.0, 0.2],
        currents: [1.565922392e-10, 0.000000000e+00, -2.101032320e-13, -1.563821450e-10],
        charges: [2.191923261e-15, -1.671024317e-15, 1.390710136e-15],
    },
    Reference {
        card: "nmos version=3.2.4 lmlt=0.9 moin=0.5 nqsmod=0",
        instance: "w=5u l=0.4u",
        temp: 27.0,
        at: [1.8, 1.1, 0.0, -0.3],
        currents: [1.738593783e-04, 0.000000000e+00, -1.738593759e-04, -2.419999911e-12],
        charges: [5.970792677e-15, -3.606343999e-15, 6.822201421e-16],
    },
    Reference {
        card: "nmos version=3.2.2 capmod=2 xpart=0.5 ijth=0.01",
        instance: "w=5u l=0.4u ad=5p as=5p",
        temp: 60.0,
        at: [0.0, 1.0, 0.0, 0.7],
        currents: [-2.525676189e-04, 0.000000000e+00, -2.525676189e-04, 5.051352378e-04],
        charges: [9.969414599e-15, 3.668395096e-15, -6.646150789e-15],
    },
    Reference {
        card: "nmos acm=1 ld=0.05u ldif=0.1u rd=2000 rs=3000 rdc=2 rsc=3",
        instance: "w=5u l=0.4u nrd=2",
        temp: 27.0,
        at: [0.6, 1.5, 0.0, -1.0],
        currents: [2.343220350e-04, 0.000000000e+00, -2.343219324e-04, -1.026053894e-10],
        charges: [1.275515822e-14, -8.620038294e-09, 5.116000886e-09],
    },
    Reference {
        card: "nmos acm=2 hdif=0.5u ldif=0.1u rd=2000 rs=3000 wmlt=0.9 xw=0.1u",
        instance: "w=5u l=0.4u",
        temp: 27.0,
        at: [0.6, 1.5, 0.0, -1.0],
        currents: [2.438418604e-04, 0.000000000e+00, -2.438418578e-04, -2.605383710e-12],
        charges: [1.304130807e-14, -1.993528555e-14, 5.895766995e-15],
    },
    Reference {
        card: "pmos acm=3 hdif=0.5u rdc=5",
        instance: "w=5u l=0.4u geo=1 as=4p",
        temp: 27.0,
        at: [-1.5, -2.0, 0.0, 1.0],
        currents: [-6.454734753e-04, 0.000000000e+00, 6.454734718e-04, 3.496837633e-12],
        charges: [-1.582338341e-14, 1.894754613e-14, -4.404047990e-15],
    },
    Reference {
        card: "pmos acm=12 calcacm=1 hdif=0.5u version=3.2",
        instance: "w=5u l=0.4u pd=3u",
        temp: 27.0,
        at: [-1.5, -2.0, 0.0, 1.0],
        currents: [-6.456879377e-04, 0.000000000e+00, 6.456879342e-04, 3.500100000e-12],
        charges: [-1.581737101e-14, 2.161166061e-14, -6.386311391e-15],
    },
    Reference {
        card: "pmos acm=13 hdif=0.5u",
        instance: "w=5u l=0.4u pd=30u",
        temp: 27.0,
        at: [-1.5, -2.0, 0.0, 1.0],
        currents: [-6.456879377e-04, 0.000000000e+00, 6.456879342e-04, 3.500100000e-12],
        charges: [-1.581774971e-14, 2.342145538e-14, -1.481146661e-14],
    },
    // The edge at the gate is as long as the effective width for the current.
    Reference {
        card: "nmos dwc=0.4u cjswg=0.6n pbswg=0.7 mjswg=0.2",
        instance: "w=5u l=0.4u ad=3p as=2p pd=8u ps=7u",
        temp: 27.0,
        at: [1.5, 1.0, 0.0, -1.0],
        currents: [3.869317467e-05, 0.000000000e+00, -3.869317117e-05, -3.500050000e-12],
        charges: [5.900646616e-15, -2.125101774e-14, 1.291202283e-14],
    },
    Reference {
        card: "pmos dwc=0.4u cjswg=0.6n version=3.2.4",
        instance: "w=5u l=0.4u ad=3p as=2p pd=8u ps=7u",
        temp: 27.0,
        at: [-1.5, -1.0, 0.0, 1.0],
        currents: [-3.869317467e-05, 0.000000000e+00, 3.869317117e-05, 3.500050000e-12],
        charges: [-5.899897787e-15, 2.084684766e-14, -1.257423133e-14],
    },
    Reference {
        card: "nmos vtho=0.5 lvtho=0.02",
        instance: "w=5u l=0.4u",
        temp: 27.0,
        at: [1.5, 1.0, 0.0, -1.0],
        currents: [6.347320087e-05, 0.000000000e+00, -6.347319735e-05, -3.520000000e-12],
        charges: [7.230053455e-15, -4.986620361e-15, 4.549705071e-16],
    },
];

#[test]
fn currents_and_charges_are_those_of_ngspice() {
    for reference in REFERENCES {
        let temp = format!(".temp {}", reference.temp);
        let transistor =
            Transistor::with(reference.instance, &card(reference.card), &temp).unwrap();
        let (_, loads) = transistor.solve(reference.at);
        let name = |what: &str| format!("{what} of `{}`", reference.card);
        for (node, expected) in reference.currents.into_iter().enumerate() {
            let what = name(&format!("current {node}"));
            assert_near(&what, loads.f[node + 1], expected, 1e-7, 1e-14);
        }
        // The drain's charge lies on the node behind its resistance.
        let found = [loads.q[2], loads.q[4], loads.q[1] + loads.q[5]];
        for (what, (found, expected)) in
            ["gate", "bulk", "drain"].iter().zip(found.into_iter().zip(reference.charges))
        {
            assert_near(&name(what), found, expected, 1e-7, 1e-22);
        }
    }
}

/// ngspice divides its drift term by a left-over number in place of the square
/// of the length, so it was given `elm` times what corrects that.
#[test]
fn a_channel_that_fills_slowly_follows_as_in_ngspice() {
    let card = "nmos level=8 version=3.3.0 tox=9n vth0=0.6 k1=0.5 k2=0 capmod=2 cgso=0.2n \
        cgdo=0.2n cj=0 cjsw=0 dlc=0";
    // The currents into drain, gate and source by the gate voltage, at 200 MHz.
    let references = [
        (
            "nqsmod=1",
            2.0,
            [
                [2.427014469e-04, -6.711832590e-05],
                [1.789808167e-05, 1.659629112e-04],
                [-2.605995285e-04, -9.884458533e-05],
            ],
        ),
        (
            "nqsmod=1",
            -1.0,
            [
                [-1.894274472e-04, -1.297125141e-04],
                [1.142269619e-05, 2.317742154e-04],
                [1.780047510e-04, -1.020617013e-04],
            ],
        ),
        (
            "acnqsmod=1",
            2.0,
            [
                [2.395648503e-04, -9.495251418e-05],
                [1.789808167e-05, 1.811314272e-04],
                [-2.574629319e-04, -7.101039706e-05],
            ],
        ),
        (
            "acnqsmod=1",
            -1.0,
            [
                [-1.883367069e-04, -1.082619853e-04],
                [1.142269619e-05, 2.363346317e-04],
                [1.769140107e-04, -1.235122300e-04],
            ],
        ),
    ];
    for (option, drain, expected) in references {
        // The option of the element overrides that of the card.
        let size = format!("w=10u l=5u {option}");
        let transistor = Transistor::load(&size, &format!("{card} nqsmod=0 acnqsmod=0")).unwrap();
        let found =
            transistor.admittance([drain, 2.0, 0.0, -1.0], 2, std::f64::consts::TAU * 200e6);
        for (terminal, (found, expected)) in found.iter().zip(expected).enumerate() {
            for part in 0..2 {
                let what = format!("{option} at {drain} V, terminal {terminal}, part {part}");
                assert_near(&what, found[part], expected[part], 1e-8, 1e-13);
            }
        }
    }
}

#[test]
fn doubtful_values_and_unknown_parameters_are_told() {
    let text = "title\nM1 d g s 0 n w=2u l=0.4u\nM2 d g s 0 n w=2u l=0.4u\n\
        .model n nmos level=8 paramchk=1 a2=1.5 rdsw=-3 tlev=1\n";
    let path = std::path::PathBuf::from("/nowhere/test.cir");
    let loaded = ohmic_circuit::load(path, text.to_owned(), &[]);
    assert!(loaded.deck.is_some());
    let messages: Vec<_> = loaded.diagnostics.iter().map(|d| d.message.as_str()).collect();
    for expected in ["`a2` = 1.5 is above 1", "`rdsw` = -3 is negative", "`tlev`"] {
        let count = messages.iter().filter(|message| message.contains(expected)).count();
        assert_eq!(count, 1, "{expected}: {messages:?}");
    }
}

#[test]
fn a_value_that_one_size_makes_doubtful_is_told() {
    let text = "title\nM1 d g s 0 n w=2u l=10u\nM2 d g s 0 n w=2u l=0.4u\n\
        .model n nmos level=8 paramchk=1 a2=0.9 la2=0.1 pb=0.05 js=-1\n";
    let path = std::path::PathBuf::from("/nowhere/test.cir");
    let loaded = ohmic_circuit::load(path, text.to_owned(), &[]);
    let messages: Vec<_> = loaded.diagnostics.iter().map(|d| d.message.as_str()).collect();
    for expected in ["`a2` = 1.15", "`pb` = 0.05 is out of range", "`js` = -1 is out of range"] {
        let count = messages.iter().filter(|message| message.contains(expected)).count();
        assert_eq!(count, 1, "{expected}: {messages:?}");
    }
}

/// With `acm`, a junction whose size and densities give no current has the
/// saturation current of 10 fA, as one without a size.
#[test]
fn a_junction_always_conducts() {
    let conducts = |more: &str, current: f64| {
        let transistor =
            Transistor::load("w=5u l=0.5u", &format!("nmos level=8 tox=7.6n {more}")).unwrap();
        let (_, loads) = transistor.solve([0.0, 0.0, 0.0, 0.6]);
        for end in [1, 3] {
            assert_near(more, loads.f[end], -current, 1e-6, 0.0);
        }
    };
    for version in ["3.2.4", "3.3.0"] {
        for more in ["acm=0", "acm=2", "acm=3", "acm=12", "acm=12 calcacm=1", "acm=13"] {
            conducts(&format!("version={version} {more}"), 1.187_974_25e-4);
        }
        for more in ["acm=1 js=0", "acm=11 js=0", "acm=2 js=0"] {
            conducts(&format!("version={version} {more}"), 1.187_974_25e-4);
        }
        conducts(&format!("version={version} acm=2 hdif=0.1u"), 1.187_974_84e-6);
        conducts(&format!("version={version} acm=3 jsw=1p"), 5.939_931_21e-8);
    }
}

#[test]
fn an_option_without_equations_is_refused() {
    for (more, expected) in [
        ("acm=10", "`acm` = 10 is not supported"),
        ("mobmod=4", "`mobmod` = 4 is not supported"),
        ("capmod=4", "`capmod` = 4 is not supported"),
        ("version=3.2.4 noimod=5", "`noimod` = 5 is not supported"),
        ("dvt1=-1", "`dvt1` = -1 for this size and temperature must be zero or more"),
        ("lint=0.3u", "the effective channel length is"),
    ] {
        let message = Transistor::load("w=2u l=0.4u", &card(&format!("nmos {more}"))).err();
        let message = message.expect("this must be refused");
        assert!(message.contains(expected), "{more}\n{message}");
    }
}

#[test]
fn matrices_are_the_derivatives() {
    let options = [
        "",
        "capmod=0",
        "capmod=0 xpart=0.5",
        "capmod=1 xpart=1 mobmod=2 rdsw=0",
        "capmod=2 xpart=0.5 mobmod=3 uc=-0.05 ngate=1e20",
        "capmod=2 a1=0.1 a2=0.8 dwg=-10n dwb=5n b0=1u b1=0.1u alpha0=1e-6 beta0=20 pvag=0.5",
        "a1=-0.1 a2=0.9 dvt0w=0.2 cdscd=1e-3 cdscb=1e-3 pdiblcb=0.3 delta=0.03 ijth=0",
        "version=3.2 moin=2",
        "nqsmod=1",
        "nqsmod=1 capmod=2 xpart=1",
        "acnqsmod=1 capmod=2",
        "capmod=1 pscbe2=0 k1=0.5 k2=0.02 xpart=-1",
    ];
    for kind in ["nmos", "pmos"] {
        for options in options {
            let card = card(&format!("{kind} {options}"));
            let size = "w=2u l=0.4u ad=2p as=3p pd=6u ps=7u m=2";
            Transistor::load(size, &card).unwrap().check(60);
        }
    }
}

#[test]
fn everything_is_finite_at_extreme_bias() {
    for options in
        ["", "capmod=0", "capmod=1", "capmod=2 ngate=1e20", "ijth=0 nqsmod=1", "version=3.2 acm=3"]
    {
        let card = card(&format!("nmos rsh=0 {options}"));
        let transistor = Transistor::load("w=2u l=0.4u ad=2p", &card).unwrap();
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
