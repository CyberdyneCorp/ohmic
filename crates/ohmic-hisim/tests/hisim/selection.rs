//! Which model a card gets, and what is said when there is none.

use crate::transistor::Transistor;

#[test]
fn the_version_picks_the_model_or_is_an_error() {
    for kind in ["nmos", "pmos"] {
        for version in ["", "version=2.8", "version=2.80", "version=280", "version=2.8.0"] {
            Transistor::load("w=1u l=1u", &format!("{kind} level=68 {version}")).unwrap();
        }
    }
    for version in ["2.7.0", "2.9", "1"] {
        let card = format!("nmos level=68 version={version}");
        let message = Transistor::load("w=1u l=1u", &card).err().expect("this must be refused");
        assert!(message.contains("2.8.0"), "{version}: {message}");
    }
}

#[test]
fn the_high_voltage_model_has_one_release() {
    for kind in ["nmos", "pmos"] {
        for version in ["", "version=2.2", "version=2.20", "version=2.2.0"] {
            let card = format!("{kind} level=73 xldld=0.1u {version}");
            Transistor::load("w=1u l=1u", &card).unwrap();
        }
    }
    for version in ["1.2.4", "1.24", "2.1.0", "3"] {
        let card = format!("nmos level=73 version={version}");
        let message = Transistor::load("w=1u l=1u", &card).err().expect("this must be refused");
        assert!(message.contains("2.2.0"), "{version}: {message}");
    }
}
