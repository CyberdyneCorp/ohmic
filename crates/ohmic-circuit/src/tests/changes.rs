//! Changes that a script makes.

use super::*;

const DECK: &str = "title\n.param r=1k\nV1 a 0 1\nD1 a 0 dm\n.model dm d is=1f\n.csparam s={r*2}\n\
                    .tran 1n 1u\n.print tran v(a)\n.control\nop ; first\n+ second\n.endc\n";

fn messages(changes: &Changes) -> Vec<String> {
    let loaded = load_changed("/nowhere/t.cir".into(), DECK.to_owned(), &[], changes);
    loaded.diagnostics.into_iter().map(|found| found.message).collect()
}

#[test]
fn statements_replace_the_analyses() {
    let changes = Changes {
        replace_analyses: true,
        statements: vec![".tran 1n 2u".to_owned()],
        ..Changes::default()
    };
    let loaded = load_changed("/nowhere/t.cir".into(), DECK.to_owned(), &[], &changes);
    let deck = loaded.deck.unwrap();
    assert_eq!(deck.analyses.len(), 1);
    assert!(format!("{:?}", deck.analyses[0]).contains("2e-6"), "{:?}", deck.analyses);
    assert_eq!(deck.parameters.get("s"), Some(&2000.0));
    assert!(loaded.shows_results);
}

#[test]
fn every_kind_of_analysis_is_replaced() {
    let written = [
        ".op",
        ".dc V1 0 1 1",
        ".tran 1n 1u",
        ".ac dec 1 1 10",
        ".noise v(b) V1 dec 1 1 10",
        ".tf v(b) V1",
        ".sens v(b)",
        ".pz a 0 b 0 vol pz",
        ".sp dec 1 1 10",
        ".disto dec 1 1 10",
        ".stb V1 dec 1 1 10",
        ".pss fund=1k",
        ".hb 1k",
        ".pnoise v(b) V1 dec 1 1 10 fund=1k",
        ".loadpull V2 polar 5 0 0.8 9 0 360 fund=1k",
    ];
    for statement in written {
        let text = format!("title\nV1 a 0 1\nR1 a b 1k\nR2 b 0 1k\n{statement}\n");
        let changes = Changes {
            replace_analyses: true,
            statements: vec![".tran 1n 2u".to_owned()],
            ..Changes::default()
        };
        let loaded = load_changed("/nowhere/t.cir".into(), text, &[], &changes);
        let deck = loaded.deck.unwrap_or_else(|| panic!("{statement}: {:?}", loaded.diagnostics));
        let names: Vec<&str> = deck.analyses.iter().map(|analysis| analysis.name()).collect();
        assert_eq!(names, ["tran"], "{statement}");
    }
}

#[test]
fn the_script_is_kept_line_by_line() {
    let loaded = load("/nowhere/t.cir".into(), DECK.to_owned(), &[]);
    let lines: Vec<&str> = loaded.script.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(lines, ["op ; first", "+ second"]);
}

#[test]
fn changes_that_find_nothing_are_errors() {
    let only_the_script = messages(&Changes::default());
    assert_eq!(only_the_script.len(), 1, "{only_the_script:?}");
    let models = vec![("other".to_owned(), "is".to_owned(), 1.0)];
    let found = messages(&Changes { models, ..Changes::default() });
    assert!(found.iter().any(|text| text.contains("`other`")), "{found:?}");
    let waveforms = vec![("v9".to_owned(), "pulse".to_owned(), vec![0.0, 1.0])];
    let found = messages(&Changes { waveforms, ..Changes::default() });
    assert!(found.iter().any(|text| text.contains("`v9`")), "{found:?}");
}
