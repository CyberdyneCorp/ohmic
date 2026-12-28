//! Which model a card gets, and what is said when there is none.

use crate::transistor::Transistor;

fn refusal(instance: &str, card: &str) -> String {
    Transistor::load(instance, card).err().expect("this must be refused")
}

#[test]
fn the_level_picks_the_model() {
    for kind in ["nmos", "pmos"] {
        for level in [8, 49, 14, 54, 10, 55, 56, 57, 58] {
            Transistor::load("w=1u l=1u", &format!("{kind} level={level}")).unwrap();
        }
    }
}

#[test]
fn a_wrong_level_or_version_says_what_there_is() {
    for (card, expected) in [
        (
            "nmos level=7",
            "use 1, 2, 3, 6, 9, 4 for BSIM1, 5 for BSIM2, 8 or 49 for BSIM3, 14 or 54 for BSIM4",
        ),
        (
            "nmos level=53",
            "use 1, 2, 3, 6, 9, 4 for BSIM1, 5 for BSIM2, 8 or 49 for BSIM3, 14 or 54 for BSIM4",
        ),
        ("nmos vth0=0.4", "a card without `level` is level 1, use 2, 3, 6, 9, 4 for BSIM1"),
        ("nmos level=8 version=3.4", "`version` = 3.4 is not supported; BSIM3 has 3.0 to 3.2.4"),
        ("nmos level=54 version=4.9.1", "`version` = 4.9.1 is not supported; BSIM4 has 4.0 to"),
    ] {
        let message = refusal("w=1u l=1u", card);
        assert!(message.contains(expected), "{card}\n{message}");
    }
}

#[test]
fn a_bad_instance_parameter_is_named() {
    for (instance, card, expected) in [
        ("nf=0.5", "nmos level=54", "`nf` = 0.5 must be from 1 to 100000"),
        ("rgatemod=7", "nmos level=54", "`rgatemod` = 7 is not supported"),
        ("nqsmod=2", "nmos level=8", "`nqsmod` = 2 is not supported"),
        ("ad=-1p", "pmos level=8", "`ad` = -0.000000000001 must be zero or more"),
        ("temp=50 dtemp=3", "pmos level=8", "either `temp` or `dtemp`"),
    ] {
        let message = refusal(instance, card);
        assert!(message.contains(expected), "{instance}\n{message}");
    }
}
