//! `[Diff Pin]`, `[Series Pin Mapping]` and the models that they name.

use ohmic_base::{Diagnostic, SourceId};
use ohmic_ibis::{Column, DOUBTFUL, File, INCOMPLETE, LEFT_OUT, read};

const CHIP: &str = include_str!("pairs.ibs");

fn parse(text: &str) -> (File, Vec<Diagnostic>) {
    read(text, SourceId(0))
}

/// The code, the line and the text of every message after a change.
fn changed(from: &str, to: &str) -> Vec<(&'static str, usize, String)> {
    assert!(CHIP.contains(from), "{from}");
    let text = CHIP.replacen(from, to, 1);
    let messages = parse(&text).1.into_iter();
    messages.map(|m| (m.code, m.span.line_column(&text).0, m.message)).collect()
}

#[test]
fn pairs_have_their_threshold_and_delays() {
    let (file, messages) = parse(CHIP);
    assert!(messages.is_empty(), "{messages:?}");
    let chip = file.component("Pairs").unwrap();
    let found: Vec<_> = chip.pairs.iter().map(|pair| (pair.threshold, pair.delays)).collect();
    let none = [0.0; 3];
    assert_eq!(found, [(0.2, [-5e-11, 0.0, -1e-10]), (0.15, none), (0.2, none), (0.1, none)]);
    // The first column has the pin that follows the signal, whatever its number.
    assert_eq!(chip.pair_of("5").unwrap().pins, ["6", "5"]);
    assert_eq!(chip.pair_of("7"), None);
    assert_eq!(file.model("IO").unwrap().difference, Some(0.3));
}

#[test]
fn a_resistor_between_two_pins_is_read() {
    let (file, _) = parse(CHIP);
    let chip = &file.components[0];
    let between = |pin: &str| chip.joints_in(chip.pair_of(pin).unwrap()).collect::<Vec<_>>();
    assert_eq!((between("1").len(), between("3").len(), between("5").len()), (0, 1, 1));
    let resistance = |column| file.resistance(between("3")[0], column);
    assert_eq!(resistance(Column::Minimum), Ok(90.0));
    assert_eq!(resistance(Column::Maximum), Ok(100.0));
    let more = file.resistance(&chip.joints[2], Column::Typical);
    assert_eq!(more, Err("the model `PARTS` has `[C Series]`".to_owned()));
}

#[test]
fn faults_of_a_pair_have_a_line_and_leave_the_file_usable() {
    let cases = [
        ("3      4             150mV", "3      14            150mV", 25, "has no pin `14`"),
        ("3      4             150mV", "3      3             150mV", 25, "`3` stands here twice"),
        ("3      4             150mV", "3      2             150mV", 25, "in another pair already"),
        (
            "3      4             150mV",
            "3      7             150mV",
            25,
            "the types `Input` and `Output` differ",
        ),
        (
            "3      4             150mV",
            "3      8             150mV",
            25,
            "`8` of this pair is `POWER`",
        ),
        ("3      4             150mV", "3      4             150mVx1", 25, "is no number"),
        ("T-            TRUE", "T-            R100", 27, "the type `Series` neither drives"),
        ("3      4             R100", "3      14            R100", 29, "has no pin `14`"),
        ("3      4             R100", "3      4             R99", 29, "no model or selector `R99`"),
        (
            "3      4             R100",
            "3      4             IN",
            29,
            "the type `Input`, not `Series`",
        ),
        ("100ohm      90ohm", "0           90ohm", 96, "`[R Series]` above zero"),
        ("Model_type       I/O\n", "Model_type       I/O_diff\n", 67, "no `[External Model]`"),
    ];
    for (from, to, line, text) in cases {
        let found = changed(from, to);
        let is_there =
            found.iter().any(|(c, l, m)| *c == INCOMPLETE && *l == line && m.contains(text));
        assert!(is_there, "{to}: {found:?}");
        assert!(found.iter().all(|(code, ..)| *code == INCOMPLETE), "{found:?}");
    }
}

#[test]
fn odd_lines_of_a_pair_are_told() {
    let line = "3      4             150mV   NA";
    for (to, code, text) in [
        ("3", LEFT_OUT, "this line is left out"),
        ("3 4 150mV", LEFT_OUT, "four or six columns"),
        ("3 4 150mV NA NA", LEFT_OUT, "four or six columns"),
        ("3 4 150 NA", DOUBTFUL, "is a unit"),
        ("3 4 150mV 1", DOUBTFUL, "is a unit"),
    ] {
        let found = changed(line, to);
        assert_eq!(found.len(), 1, "{to}: {found:?}");
        assert!(found[0].0 == code && found[0].1 == 25 && found[0].2.contains(text), "{found:?}");
    }
    let found = changed("7      8             PARTS", "7      8");
    assert!(found.len() == 1 && found[0].2.contains("this line is left out"), "{found:?}");
}

/// Drawings of large chips have many pairs, and their mistakes must hide nothing else.
#[test]
fn mistakes_of_many_pairs_leave_the_rest_of_the_file_usable() {
    let lines: String = (0..30).map(|n| format!("{n} 1{n} N/A NA\n")).collect();
    let text = CHIP.replace("[Series Pin Mapping]", &format!("{lines}[Series Pin Mapping]"));
    let text = text.replace("Model_type       Input\n", "");
    let (file, messages) = parse(&text);
    assert!(file.model("OUT").is_some());
    assert!(messages.iter().all(|one| one.code == INCOMPLETE), "{messages:?}");
    let told = |text: &str| messages.iter().filter(|one| one.message.contains(text)).count();
    assert_eq!((told("`N/A` is no number"), told("the model `IN` has no")), (30, 1));
}

#[test]
fn a_resistor_that_cannot_be_read_concerns_only_its_own_model() {
    for values in ["100ohm", "lots NA NA"] {
        let found = changed("100ohm      90ohm       NA", values);
        assert!(found.len() == 1 && found[0].0 == INCOMPLETE && found[0].1 == 99, "{found:?}");
    }
}

/// This part of a model was ignored before pairs were read, so files that worked must go on working.
#[test]
fn a_missing_threshold_of_a_pair_leaves_the_file_usable() {
    let difference = |to: &str| {
        let text = CHIP.replace("Vdiff_ac = 300mV", to);
        let (file, messages) = parse(&text);
        let messages: Vec<_> = messages.into_iter().map(|one| (one.code, one.message)).collect();
        (file.model("IO").unwrap().difference, messages)
    };
    assert_eq!(difference("Vdiff_ac = -250mV"), (Some(0.25), Vec::new()));
    assert_eq!(difference("Vdiff_ac = NA"), (None, Vec::new()));
    let text = "expected a number after `Vdiff_ac`; `vdiff` of `[Diff Pin]` counts instead";
    for to in ["Vdiff_ac =", "Vdiff_ac = high"] {
        assert_eq!(difference(to), (None, vec![(LEFT_OUT, text.to_owned())]), "{to}");
    }
}
