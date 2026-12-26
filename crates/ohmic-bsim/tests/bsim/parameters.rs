//! Quantities of a transistor by name, and changes of its parameters.

use crate::transistor::{Transistor, assert_near};

const BSIM3: &str = "nmos level=8 alpha0=1e-5 beta0=20 vth0=0.6";
const BSIM4: &str = "nmos level=54 alpha0=1e-6 beta0=10 vth0=0.4 toxe=2n";

#[test]
fn quantities_are_those_of_ngspice() {
    // The current, also into the bulk, and the first conductance by ngspice 47.
    for (instance, card, drain, gate, [id, isub, gm]) in [
        ("w=10u l=1u ad=1p", BSIM3, 5.0, 3.0, [1.068099e-3, 3.235050e-4, 7.366286e-4]),
        ("w=10u l=1u ad=1p", BSIM3, -5.0, -2.0, [2.907406e-4, 1.922253e-4, 2.660301e-4]),
        ("w=2u l=0.1u ad=1p", BSIM4, 1.0, 1.0, [8.544031e-4, 7.493739e-9, 2.024626e-3]),
        ("w=2u l=0.1u ad=1p", BSIM4, -0.5, 0.5, [7.533260e-4, 3.097773e-18, 1.702982e-3]),
    ] {
        let transistor = Transistor::load(instance, card).unwrap();
        let value = |name: &str| transistor.query([drain, gate, 0.0, 0.0], name);
        for (name, expected) in [("id", id), ("isub", isub), ("gm", gm)] {
            assert_near(name, value(name).unwrap(), expected, 1e-6, 0.0);
        }
        for (name, expected) in [("ad", 1e-12), ("ps", 0.0), ("nrd", 1.0), ("icvds", 0.0)] {
            assert_eq!(value(name), Some(expected), "{name} of {card}");
        }
        assert_eq!(value("ig"), None);
    }
}

#[test]
fn a_changed_parameter_is_like_one_in_the_netlist() {
    let at = [0.7, 0.9, 0.0, -0.2];
    for (base, card, names) in [
        (
            "nrs=2",
            format!("{BSIM3} rsh=30"),
            &["w", "l", "m", "ad", "nrd", "delvto", "mulu0", "temp"][..],
        ),
        (
            "sb=1u nrd=1",
            format!("{BSIM4} rsh=30 kvth0=5n rgatemod=1 rshg=5"),
            &["w", "l", "nf", "ad", "nrd", "delvt0", "sa", "xgw", "temp"],
        ),
    ] {
        for name in names {
            let value = match *name {
                "ad" => 2e-12,
                "delvto" | "delvt0" => 0.05,
                "nf" | "m" | "nrd" | "mulu0" => 3.0,
                "temp" => 80.0,
                _ => 0.3e-6,
            };
            let mut changed = Transistor::load(base, &card).unwrap();
            assert!(changed.set(name, value), "{name}");
            let fresh = Transistor::load(&format!("{base} {name}={value}"), &card).unwrap();
            let ((_, changed), (_, fresh)) = (changed.solve(at), fresh.solve(at));
            assert_eq!((changed.f, changed.q), (fresh.f, fresh.q), "{name} of {card}");
        }
    }
}
