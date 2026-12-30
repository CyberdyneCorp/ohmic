//! Pairs of differential pins after IBIS files.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

const FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../ohmic-ibis/tests");

/// The table of the only analysis, and the warnings.
fn run_with_remarks(body: &str) -> (Table, Vec<String>) {
    let text = format!("test\n{body}\n.end\n");
    let (session, loaded) = Session::parse(PathBuf::from(FOLDER).join("test.cir"), text, &[]);
    let mut session = session.unwrap_or_else(|| panic!("{:#?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    session
        .run(&analysis, &mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel })
        .unwrap();
    let remarks = loaded.diagnostics.into_iter().map(|one| one.message).collect();
    (sink.into_tables().remove(0), remarks)
}

fn run(body: &str) -> Table {
    let (table, remarks) = run_with_remarks(body);
    assert!(remarks.is_empty(), "{remarks:#?}");
    table
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[at.unwrap_or_else(|| panic!("no {name}"))]
}

fn value(table: &Table, name: &str, time: f64) -> f64 {
    let (times, values) = (&table.columns[0], column(table, name));
    let after = times.partition_point(|known| *known < time).clamp(1, times.len() - 1);
    let share = (time - times[after - 1]) / (times[after] - times[after - 1]);
    values[after - 1] + (values[after] - values[after - 1]) * share.clamp(0.0, 1.0)
}

fn last(table: &Table, name: &str) -> f64 {
    *column(table, name).last().unwrap()
}

/// The largest difference between two runs.
fn difference(a: &Table, b: &Table, name: &str) -> f64 {
    let end = a.columns[0].last().unwrap();
    let times = (0..=4000).map(|step| end * f64::from(step) / 4000.0);
    times.map(|time| (value(a, name, time) - value(b, name, time)).abs()).fold(0.0, f64::max)
}

/// When a voltage passes a level for the first time.
fn passes(table: &Table, name: &str, level: f64) -> f64 {
    let (times, values) = (&table.columns[0], column(table, name));
    let at = values.windows(2).position(|pair| (pair[0] < level) != (pair[1] < level)).unwrap();
    times[at] + (level - values[at]) / (values[at + 1] - values[at]) * (times[at + 1] - times[at])
}

/// Two lines with 100 ohms between their ends.
const LINES: &str = "T1 p 0 a 0 z0=50 td=0.7n\nT2 n 0 b 0 z0=50 td=0.7n\nR1 a b 100\n\
                     C1 a 0 0.5p\nC2 b 0 0.5p\n.tran 10p 8n 0 10p";

#[test]
fn a_pair_is_two_buffers_with_opposite_inputs_and_a_delay() {
    // The first pin is early in this file: the second one waits.
    for (corner, wait) in [("typ", 50), ("min", 0), ("max", 100), ("slow", 100), ("fast", 0)] {
        let pair = run(&format!(
            "B1 vdd 0 p n in file=pairs.ibs pair=1 typ={corner}\n\
             V1 in 0 pulse(0 1 1n 1p 1p 3n 6n)\n{LINES}"
        ));
        let singles = run(&format!(
            "B1 vdd 0 p in file=pairs.ibs pin=1 typ={corner}\n\
             B2 vdd 0 n not file=pairs.ibs pin=2 typ={corner}\n\
             V1 in 0 pulse(0 1 1n 1p 1p 3n 6n)\nV2 not 0 pulse(1 0 {}p 1p 1p 3n 6n)\n{LINES}",
            1000 + wait
        ));
        for name in ["v(p)", "v(n)", "v(a)", "v(b)"] {
            let miss = difference(&pair, &singles, name);
            assert!(miss < 2e-3, "{corner} {name}: {miss} V");
        }
        assert!(column(&pair, "v(a)").iter().any(|v| *v > 1.3), "{corner}");
    }
}

#[test]
fn the_first_pin_waits_if_its_delay_is_above_zero() {
    let text = std::fs::read_to_string(PathBuf::from(FOLDER).join("pairs.ibs")).unwrap();
    let folder = std::env::temp_dir().join(format!("ohmic-pairs-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("late.ibs");
    std::fs::write(&path, text.replace("NA      -50ps ", "NA      0.4ns ")).unwrap();
    let table = run(&format!(
        "B1 vdd 0 p n in file=\"{}\" pair=1\nV1 in 0 pwl(0 0 1n 0 1.001n 1)\n\
         R1 p n 100\n.tran 10p 3n 0 10p",
        path.display()
    ));
    std::fs::remove_dir_all(&folder).unwrap();
    // Both ends rest at the same distance from half the supply.
    let late = passes(&table, "v(p)", 1.25) - passes(&table, "v(n)", 1.25);
    assert!(late > 0.1e-9 && late < 0.5e-9, "{late}");
    // Until the first pin moves, the points are far apart.
    assert!(table.columns[0].len() < 400, "{}", table.columns[0].len());
}

#[test]
fn a_receiver_of_a_pair_compares_the_difference() {
    // `vdiff` is 150 mV. The common voltage does not matter.
    for common in [-0.3, 1.2, 2.0] {
        let table = run(&format!(
            "B1 vdd 0 p n level file=pairs.ibs pair=3\nVc c 0 {common}\n\
             E1 p c d 0 0.5\nE2 n c d 0 -0.5\nV1 d 0 pwl(0 -1 20n 1 40n -1)\n.tran 10p 40n 0 0.1n"
        ));
        let at = passes(&table, "v(level)", 0.5);
        // The resistor and the inductance of the package delay the die by 40 ps.
        assert!((at - 11.54e-9).abs() < 6e-11, "{common}: {at}");
        // On the way down it holds until the difference is as far below zero.
        assert!((value(&table, "v(level)", 31.4e-9) - 1.0).abs() < 1e-6);
        assert!(value(&table, "v(level)", 31.6e-9).abs() < 1e-6);
    }
}

#[test]
fn a_resistor_of_the_chip_lies_between_the_dies() {
    // R_pkg is 0.1 ohm on both sides, and the resistor 100 ohms, or 90 in its second column.
    for (corner, ohms) in [("typ", 100.2), ("min", 90.2)] {
        let table = run(&format!(
            "B1 vdd 0 p n level file=pairs.ibs pair=3 typ={corner}\nV1 p 0 1.5\nV2 n 0 1\n.op"
        ));
        let current = -last(&table, "i(v1)");
        assert!((0.5 / current - ohms).abs() < 0.01, "{corner}: {}", 0.5 / current);
        assert!((last(&table, "v(level)") - 1.0).abs() < 1e-6);
    }
}

#[test]
fn a_pair_that_drives_and_listens_can_be_switched_off() {
    // `6` follows the input and `5` inverts, and the chip has 100 ohms between them.
    let table = run_with_remarks(
        "B1 vdd 0 p n in en level file=pairs.ibs pair=6\nV1 in 0 1\n\
         V2 en 0 pwl(0 1 1n 1 1.01n 0)\nR1 p c 1k\nR2 n c 1k\nV3 c 0 1.2\n.tran 10p 6n",
    )
    .0;
    assert!(value(&table, "v(p)", 0.9e-9) - value(&table, "v(n)", 0.9e-9) > 1.0);
    assert!((value(&table, "v(level)", 0.9e-9) - 1.0).abs() < 1e-6);
    assert!((last(&table, "v(p)") - 1.2).abs() < 0.05);
    let off = run_with_remarks(
        "B1 vdd 0 p n level file=pairs.ibs pair=6 drive=off\nV1 p 0 1\nV2 n 0 1.5\n.op",
    );
    assert!(last(&off.0, "v(level)").abs() < 1e-6);
    // The threshold comes from `Vdiff_ac`, and the rest of that part has a warning.
    assert!(off.1.iter().any(|text| text.contains("[Receiver Thresholds]")), "{:?}", off.1);
}

#[test]
fn a_pair_works_in_every_basic_analysis() {
    let dc = run("B1 vdd 0 p n in file=pairs.ibs pair=1\nV1 in 0 0\nR1 p n 100\n.dc V1 0 1 0.1");
    let (p, n) = (column(&dc, "v(p)"), column(&dc, "v(n)"));
    assert!((0..=5).all(|at| p[at] < 1.0 && n[at] > 1.5));
    assert!((6..11).all(|at| p[at] > 1.5 && n[at] < 1.0));
    // Two dies of 1 pF, two packages of 1 pF, and 100 ohms between them.
    let ac = run("B1 vdd 0 p n level file=pairs.ibs pair=3\nV1 p x 0.3 ac 1\nV2 x n 0\n\
                  R1 x 0 1meg\n.ac lin 1 100meg 100meg");
    let current = column(&ac, "i(v1)");
    // The real part of the first value is the conductance.
    assert!((current[0].abs() - 0.01).abs() < 2e-4, "{current:?}");
}

#[test]
fn copies_share_the_resistor_and_the_work() {
    let body = |copies: u8, load: u8| {
        format!(
            ".subckt chip p n i v\nB1 v 0 p n i file=pairs.ibs pair=1\n.ends\n\
             X1 p n in vdd chip m={copies}\nR1 p n {load}\nC1 p 0 {copies}p\n\
             V1 in 0 pulse(0 1 1n 10p 10p 2n 4n)\n.tran 10p 4n 0 10p"
        )
    };
    let miss = difference(&run(&body(2, 50)), &run(&body(1, 100)), "v(p)");
    assert!(miss < 5e-3, "{miss} V");
}
