//! Netlists as Magic and KLayout write them for a layout. The layout, a chain of five
//! inverters, is our own, and so are the models. The delays are those of ngspice 47.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, LoadContext, NetlistFiles, Session};

#[derive(Debug)]
struct Files;

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        Ok(path.to_owned())
    }

    fn read(&self, identity: &Path) -> Result<Vec<u8>> {
        let text = match identity.to_str() {
            Some("models.spice") => include_str!("extracted/models.spice"),
            Some("magic_c.spice") => include_str!("extracted/magic_c.spice"),
            Some("magic_rc.spice") => include_str!("extracted/magic_rc.spice"),
            Some("klayout.spice") => include_str!("extracted/klayout.spice"),
            _ => return Err(Error::from(ErrorKind::NotFound)),
        };
        Ok(text.as_bytes().to_vec())
    }
}

/// The delays of the chain in picoseconds when its input rises and falls.
fn delays(file: &str, instance: &str, output: &str) -> [f64; 2] {
    let deck = format!(
        "chain\n.include models.spice\n.include {file}\n{instance}\n\
         Vdd vdd 0 1.8\nVin in 0 pulse(0 1.8 0.1n 20p 20p 1n 2n)\nCl {output} 0 2f\n.tran 0.2p 2n\n\
         .meas tran d1 trig v(in) val=0.9 rise=1 targ v({output}) val=0.9 fall=1\n\
         .meas tran d2 trig v(in) val=0.9 fall=1 targ v({output}) val=0.9 rise=1\n.end\n"
    );
    let context = LoadContext { files: Arc::new(Files), ..LoadContext::default() };
    let (session, loaded) = Session::parse_in("deck.cir".into(), deck, &[], context);
    assert!(loaded.diagnostics.is_empty(), "{:#?}", loaded.diagnostics);
    let cancel = CancelToken::default();
    let point = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    let outcome = &point.analyses[0];
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    let delay = |name: &str| {
        let found = outcome.measurements.iter().find(|measured| measured.name == name).unwrap();
        found.value.clone().unwrap() * 1e12
    };
    [delay("d1"), delay("d2")]
}

#[track_caller]
fn assert_near(found: [f64; 2], expected: [f64; 2]) {
    let is_near = |index: usize| (found[index] - expected[index]).abs() < 0.03;
    assert!(is_near(0) && is_near(1), "{found:?} is not {expected:?}");
}

#[test]
fn a_chain_from_magic_with_capacitors_runs() {
    // Sizes are in micrometres, which the models have to say.
    let instance = ".option scale=1u\nX1 in out 0 vdd chain";
    assert_near(delays("magic_c.spice", instance, "out"), [82.2591, 88.3532]);
}

#[test]
fn a_chain_from_magic_with_resistors_runs() {
    // The supply is a net without a port, reached at one of its inner nodes.
    let instance = ".option scale=1u\nX1 in out 0 vdd 0 chain\nV3 x1.VPWR.n2 vdd 0";
    assert_near(delays("magic_rc.spice", instance, "out"), [58.7147, 65.8209]);
}

#[test]
fn a_chain_from_klayout_runs() {
    let models = "X1 vdd 0 chain\nR3 in x1.\\$3 1m";
    assert_near(delays("klayout.spice", models, "x1.\\$2"), [58.4966, 63.7389]);
}

/// Extracted resistors without capacitors at their nodes join without an error.
#[test]
fn a_reduction_keeps_the_delays_of_an_extracted_chain() {
    let instance = ".option scale=1u rcfreq=50g rcerror=0.02\nX1 in out 0 vdd 0 chain\n\
                    V3 x1.VPWR.n2 vdd 0";
    assert_near(delays("magic_rc.spice", instance, "out"), [58.7147, 65.8209]);
    let instance = ".option scale=1u rcfreq=50g rcerror=0.02\nX1 in out 0 vdd chain";
    assert_near(delays("magic_c.spice", instance, "out"), [82.2591, 88.3532]);
}
