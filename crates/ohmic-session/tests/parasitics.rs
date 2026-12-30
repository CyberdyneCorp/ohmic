//! Simulations with the parasitics of a file: Elmore delays by hand, and the same net written
//! as a netlist, in SPEF and in DSPF.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{AnalysisOutcome, BatchSettings, LoadContext, NetlistFiles, Session};

/// A net with two branches: 100 Ohm to a node with 10 fF, from there 200 Ohm to a pin with 20 fF
/// and 300 Ohm to one with 30 fF, and 4 fF between that pin and the net `b`.
const SPEF: &str = "*SPEF \"IEEE 1481-1998\"\n*DIVIDER /\n*DELIMITER :\n*C_UNIT 1 PF\n\
    *R_UNIT 1 KOHM\n*NAME_MAP\n*1 a\n*2 b\n\
    *D_NET *1 0.064\n*CONN\n*I xd:z O\n*I x1:i I\n*I x2:i I\n*CAP\n1 *1:1 0.01\n2 x1:i 0.02\n\
    3 x2:i 0.03\n4 x2:i *2:1 0.004\n*RES\n1 xd:z *1:1 0.1\n2 *1:1 x1:i 0.2\n3 *1:1 x2:i 0.3\n\
    *END\n\
    *D_NET *2 0.009\n*CONN\n*I xe:z O\n*I x3:i I\n*CAP\n1 *2:1 0.005\n2 *2:1 x2:i 0.004\n*RES\n\
    1 xe:z *2:1 0.05\n2 *2:1 x3:i 0.07\n*END\n";

const DSPF: &str = "*|DSPF 1.3\n*|DIVIDER /\n*|DELIMITER :\n*|NET a 64f\n*|I (xd:z xd z O 0)\n\
    *|I (x1:i x1 i I 0)\n*|I (x2:i x2 i I 0)\n*|S (a:1)\nR1 xd:z a:1 100\nR2 a:1 x1:i 200\n\
    R3 a:1 x2:i 300\nC1 a:1 0 10f\nC2 x1:i 0 20f\nC3 x2:i 0 30f\n*|NET b 9f\n\
    *|I (xe:z xe z O 0)\n*|I (x3:i x3 i I 0)\n*|S (b:1)\nR4 xe:z b:1 50\nR5 b:1 x3:i 70\n\
    C4 b:1 0 5f\nC5 b:1 x2:i 4f\n";

const SCHEMATIC: &str = "Xd a drive\nXe b hold\nX1 a load\nX2 a load\nX3 b load\n\
    .parasitics net\n";

const FLAT: &str = "Xd a drive\nXe b hold\nX1 p1 load\nX2 p2 load\nX3 p3 load\nR1 a a1 100\n\
    R2 a1 p1 200\nR3 a1 p2 300\nC1 a1 0 10f\nC2 p1 0 20f\nC3 p2 0 30f\nC4 p2 b1 4f\n\
    R4 b b1 50\nR5 b1 p3 70\nC5 b1 0 5f\n";

const CELLS: &str = ".subckt drive z\nV1 z 0 pwl(0 0 1f 1)\n.ends\n.subckt hold z\nR1 z 0 1k\n\
    .ends\n.subckt load i\nC1 i 0 1f\nM1 0 i 0 0 n w=1u l=1u\n.ends\n\
    .model n nmos level=1 vto=0.5 tox=10n cgso=0.1n cgdo=0.1n\n";

#[derive(Debug)]
struct Files(String);

impl NetlistFiles for Files {
    fn locate(&self, path: &Path) -> Result<PathBuf> {
        let is_known = path.file_name().is_some_and(|name| name == "net");
        is_known.then(|| path.to_owned()).ok_or_else(|| Error::from(ErrorKind::NotFound))
    }

    fn read(&self, _: &Path) -> Result<Vec<u8>> {
        Ok(self.0.clone().into_bytes())
    }
}

fn run(netlist: &str, file: &str) -> AnalysisOutcome {
    let files = Arc::new(Files(file.to_owned()));
    let context = LoadContext { files, ..LoadContext::default() };
    let deck = format!("title\n{netlist}\n.end\n");
    let (session, loaded) = Session::parse_in("deck.cir".into(), deck, &[], context);
    assert!(loaded.diagnostics.is_empty(), "{:#?}", loaded.diagnostics);
    let cancel = CancelToken::default();
    let mut point = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap().remove(0);
    let outcome = point.analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    outcome
}

fn column<'a>(outcome: &'a AnalysisOutcome, name: &str) -> &'a [f64] {
    let table = &outcome.tables[0];
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name}"))]
}

fn value_at(outcome: &AnalysisOutcome, name: &str, time: f64) -> f64 {
    let (times, values) = (&outcome.tables[0].columns[0], column(outcome, name));
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
    values[after - 1] + (values[after] - values[after - 1]) * share
}

/// The area between a step of 1 V and the voltage of a node that follows it.
fn elmore(outcome: &AnalysisOutcome, name: &str) -> f64 {
    let (times, values) = (&outcome.tables[0].columns[0], column(outcome, name));
    let area = |k: usize| (times[k] - times[k - 1]) * (1.0 - (values[k] + values[k - 1]) / 2.0);
    (1..times.len()).map(area).sum()
}

#[test]
fn delays_are_those_of_elmore() {
    // The loads are empty here, and `b` is held at zero.
    let cells = ".subckt drive z\nV1 z 0 pwl(0 0 1f 1)\n.ends\n.subckt hold z\nV1 z 0 0\n.ends\n\
                 .subckt load i\nR1 i 0 1g\n.ends\n";
    let options = ".option reltol=1e-5\n.tran 0.02p 400p 0 0.05p";
    // The capacitor between the nets ends 50 Ohm from a fixed voltage. Its charge flows there
    // and back, so that it counts in full.
    let first = 100.0 * 64e-15 + 200.0 * 20e-15;
    let second = 100.0 * 64e-15 + 300.0 * 34e-15;
    for file in [SPEF, DSPF] {
        let outcome = run(&format!("{SCHEMATIC}{cells}{options}"), file);
        for (name, by_hand) in [("v(x1:i)", first), ("v(x2:i)", second)] {
            let found = elmore(&outcome, name);
            assert!((found / by_hand - 1.0).abs() < 2e-3, "{name}: {found:e}, {by_hand:e}");
        }
    }
}

#[test]
fn a_flat_netlist_and_both_formats_agree() {
    let rest = format!("{CELLS}.option reltol=1e-6\n.tran 0.1p 100p 0 0.1p");
    let flat = run(&format!("{FLAT}{rest}"), "");
    for file in [SPEF, DSPF] {
        let laid = run(&format!("{SCHEMATIC}{rest}"), file);
        for (own, other) in [("v(p1)", "v(x1:i)"), ("v(p2)", "v(x2:i)"), ("v(p3)", "v(x3:i)")] {
            for step in 1..100 {
                let time = f64::from(step) * 1e-12;
                let (a, b) = (value_at(&flat, own, time), value_at(&laid, other, time));
                assert!((a - b).abs() < 1e-7, "{own} at {time:e}: {a} and {b}");
            }
        }
    }
}

/// A comb of two lines with couplings, between a driver and three loads.
fn comb(pieces: usize) -> String {
    let mut text = String::new();
    for line in ["p", "q"] {
        for index in 0..pieces {
            let to = index + 1;
            text +=
                &format!("R{line}{to} {line}{index} {line}{to} 8\nC{line}{to} {line}{to} 0 0.2f\n");
        }
    }
    for index in (1..=pieces).step_by(3) {
        text += &format!("Cx{index} p{index} q{index} 0.15f\n");
    }
    text
}

/// The voltage of a node over the frequencies, as pairs.
fn phasors(outcome: &AnalysisOutcome, name: &str) -> Vec<(f64, f64)> {
    column(outcome, name).chunks(2).map(|pair| (pair[0], pair[1])).collect()
}

#[test]
fn a_reduced_circuit_gives_nearly_the_same_results() {
    let cells = "V1 p0 0 dc 0 ac 1 pulse(0 1 10p 20p 20p 200p)\nRq q0 0 50 tc1=0\n\
                 M1 0 p60 0 0 n w=2u l=1u\nM2 0 q60 0 0 n w=2u l=1u\n\
                 .model n nmos level=1 vto=0.5 tox=10n cgso=0.1n cgdo=0.1n\n";
    for error in ["0.02", "0.1"] {
        let option = format!(".option rcfreq=20g rcerror={error}");
        let ac = format!("{cells}{}.ac dec 5 1meg 20g", comb(60));
        let (full, less) = (run(&ac, ""), run(&format!("{ac}\n{option}"), ""));
        let limit: f64 = error.parse().unwrap();
        for name in ["v(p60)", "v(q60)"] {
            for (a, b) in phasors(&full, name).iter().zip(phasors(&less, name)) {
                let difference = (a.0 - b.0).hypot(a.1 - b.1);
                assert!(difference < limit, "{name}: {a:?} {b:?}");
            }
        }
        let tran = format!("{cells}{}.tran 0.5p 400p 0 0.5p", comb(60));
        let (full, less) = (run(&tran, ""), run(&format!("{tran}\n{option}"), ""));
        assert!(less.tables[0].columns.len() < full.tables[0].columns.len() / 2);
        for name in ["v(p60)", "v(q60)"] {
            for step in 1..400 {
                let time = f64::from(step) * 1e-12;
                let (a, b) = (value_at(&full, name, time), value_at(&less, name, time));
                assert!((a - b).abs() < limit, "{name} at {time:e}: {a} and {b}");
            }
        }
    }
}

/// The parts of a file are reduced as well, and the pins stay.
#[test]
fn a_laid_file_can_be_reduced() {
    let rest = format!("{CELLS}.option reltol=1e-5\n.tran 0.1p 100p 0 0.1p");
    let full = run(&format!("{SCHEMATIC}{rest}"), SPEF);
    let less = run(&format!("{SCHEMATIC}{rest}\n.option rcfreq=2g"), SPEF);
    assert!(less.tables[0].columns.len() < full.tables[0].columns.len());
    for name in ["v(x1:i)", "v(x2:i)", "v(x3:i)"] {
        for step in 1..100 {
            let time = f64::from(step) * 1e-12;
            let (a, b) = (value_at(&full, name, time), value_at(&less, name, time));
            assert!((a - b).abs() < 0.05, "{name} at {time:e}: {a} and {b}");
        }
    }
}
