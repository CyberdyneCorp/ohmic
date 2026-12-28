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
