//! What the `.alter` blocks of HSPICE make of a netlist.

use super::files::Folder;
use super::*;

/// The statements after the first `count` blocks, and the codes that reading
/// them gave.
fn altered(folder: &Folder, main: &str, count: usize) -> (Vec<String>, Vec<&'static str>) {
    let mut reports = Reports::default();
    let context = LoadContext { dialect: Some(Dialect::Hspice), ..LoadContext::default() };
    let text = format!("title\n{main}\n");
    let mut sources =
        source::read(folder.path().join("main.sp"), text.into(), &[], &[], &context, &mut reports);
    sources.alter(count);
    let cards = sources.cards().map(|card| card.text().to_owned()).collect();
    (cards, reports.finish().iter().map(|found| found.code).collect())
}

const LIBRARY: &str = ".lib slow\n.model n r=1\nR9 x 0 9\n.endl\n.lib fast\n.model n r=2\n.endl\n";

#[test]
fn blocks_replace_what_has_the_same_name_and_add_the_rest() {
    let folder = Folder::new(&[]);
    let main = "R1 a 0 1\n.model m r\n.tran 1n 2n\n.subckt s a\nR1 a 0 5\n.ends\nC1 a 0 1p\n\
                .meas tran x max v(a)\n\
                .alter first\nr1 a 0 2\nR2 a 0 3\n.model M r r=2\n.param k=1\n\
                .alter\n.TRAN 1n 3n\n.ac dec 1 1 2\n.macro S a\nR1 a 0 6\n.eom\n.measure x min v(a)";
    let (base, codes) = altered(&folder, main, 0);
    assert_eq!(base.len(), 8);
    assert!(codes.is_empty(), "{codes:?}");
    let first = [
        "r1 a 0 2",
        ".model M r r=2",
        ".tran 1n 2n",
        ".subckt s a",
        "R1 a 0 5",
        ".ends",
        "C1 a 0 1p",
        ".meas tran x max v(a)",
        "R2 a 0 3",
        ".param k=1",
    ];
    assert_eq!(altered(&folder, main, 1).0, first);
    // The second block changes what the first one left.
    let second = [
        "r1 a 0 2",
        ".model M r r=2",
        ".TRAN 1n 3n",
        ".macro S a",
        "R1 a 0 6",
        ".eom",
        "C1 a 0 1p",
        ".measure x min v(a)",
        "R2 a 0 3",
        ".param k=1",
        ".ac dec 1 1 2",
    ];
    assert_eq!(altered(&folder, main, 2).0, second);
}

#[test]
fn a_library_can_be_exchanged() {
    let folder = Folder::new(&[("parts.lib", LIBRARY)]);
    let main = "R1 a 0 n\n.lib 'parts.lib' slow\n.alter\n.del lib 'parts.lib' SLOW\n\
                .lib 'parts.lib' fast\n.alter\n.del lib 'parts.lib' fast\n.lib 'parts.lib' slow";
    let slow = ["R1 a 0 n", ".model n r=1", "R9 x 0 9"];
    assert_eq!(altered(&folder, main, 0), (slow.map(str::to_owned).to_vec(), vec![]));
    assert_eq!(altered(&folder, main, 1).0, ["R1 a 0 n", ".model n r=2"]);
    assert_eq!(altered(&folder, main, 2).0, slow);
}

#[test]
fn mistakes_in_blocks_are_reported() {
    let folder = Folder::new(&[("parts.lib", LIBRARY), ("part.inc", ".alter\nR3 a 0 1\n")]);
    for (text, codes) in [
        (".del lib 'parts.lib' slow", &["E0703"][..]),
        (".alter\n.del lib 'parts.lib' slow", &["W0701"]),
        (".alter\n.del lib 'parts.lib'", &["E0703"]),
        (".alter\n.del model m x", &["E0703"]),
        (".alter\n.del lib 'other.lib' slow", &["E0401"]),
        (".alter\n.print v(a)", &["E0703"]),
        (".include part.inc", &["E0703"]),
    ] {
        assert_eq!(altered(&folder, &format!("R1 a 0 1\n{text}"), 0).1, codes, "{text}");
    }
}

#[test]
fn later_values_win_without_a_warning() {
    let text = "t\n.param r=1 f(x)=x\nR1 a 0 'f(r)'\nC1 a 0 1p\n.ic v(a)=1\n.nodeset v(a)=1\n\
                .tran 1n 2n\n.alter 'hot side'\n.param r=2 f(x)='x*x'\n.ic v(a)=3\n.nodeset v(a)=4\n\
                .temp 50\n";
    let context = LoadContext { dialect: Some(Dialect::Hspice), ..LoadContext::default() };
    let load = |alteration| {
        let changes = Changes { alteration, ..Changes::default() };
        let loaded = load_in("/nowhere/t.sp".into(), text.to_owned(), &[], &changes, &context);
        assert!(loaded.diagnostics.is_empty(), "{:#?}", loaded.diagnostics);
        loaded.deck.unwrap()
    };
    let deck = load(1);
    assert_eq!(deck.alterations, ["hot side"]);
    assert_eq!((deck.parameters["r"], deck.parameters["temper"]), (2.0, 50.0));
    let voltages = |pins: &[(Unknown, f64)]| pins.iter().map(|pin| pin.1).collect::<Vec<_>>();
    assert_eq!(voltages(&deck.circuit.initial_conditions), [3.0]);
    assert_eq!(voltages(&deck.circuit.nodesets), [4.0]);
    assert_eq!(voltages(&load(0).circuit.initial_conditions), [1.0]);
}
