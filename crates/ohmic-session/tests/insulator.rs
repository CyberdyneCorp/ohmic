//! Operating points of transistors on an insulator.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, Session};

/// The steps from body to drain are limited where the drain acts as the source.
/// Rounding in that difference is far more than the voltage of the source here,
/// and must not count as a step that is still to come.
#[test]
fn a_reversed_transistor_settles_next_to_ground() {
    for level in [10, 55, 56, 57] {
        let current = |source: &str| {
            let deck = format!(
                "reversed\nm1 d g s e p m l=0.25u w=10u\n.model m nmos level={level}\n\
                 vd d 0 -0.77\nvg g 0 1\nvs s 0 {source}\nve e 0 0\nvp p 0 0\n.op\n.end\n"
            );
            let (session, loaded) = Session::parse("deck.cir".into(), deck, &[]);
            let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
            let cancel = CancelToken::default();
            let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
            let outcome = points.remove(0).analyses.remove(0);
            assert!(outcome.error.is_none(), "level {level}, {source}: {:?}", outcome.error);
            let table = &outcome.tables[0];
            let column = table.info.variables.iter().position(|v| v.name == "i(vd)").unwrap();
            table.columns[column][0]
        };
        let expected = current("0");
        for source in ["1e-6", "-1e-9"] {
            let found = current(source);
            assert!((found / expected - 1.0).abs() < 1e-4, "level {level}: {found:e}");
        }
    }
}
