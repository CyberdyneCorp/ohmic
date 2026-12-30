//! Files of the standard, and damaged ones.

use ohmic_base::{Diagnostic, Severity, SourceId};
use ohmic_ibis::{
    Behaviour, Choice, Column, Corner, DOUBTFUL, File, INCOMPLETE, LEFT_OUT, MALFORMED, Model,
    TOO_LARGE, read,
};
use proptest::prelude::*;

const CHIP: &str = include_str!("chip.ibs");

fn parse(text: &str) -> (File, Vec<Diagnostic>) {
    read(text, SourceId(0))
}

/// The code, the line and the text of every message.
fn messages(text: &str) -> Vec<(&'static str, usize, String)> {
    let messages = parse(text).1.into_iter();
    messages.map(|m| (m.code, m.span.line_column(text).0, m.message)).collect()
}

/// The one message about the chip after a change of its text.
fn changed(from: &str, to: &str) -> (&'static str, usize, String) {
    assert!(CHIP.contains(from), "{from}");
    let base = messages(CHIP);
    let mut found = messages(&CHIP.replacen(from, to, 1));
    found.retain(|(code, _, message)| !base.iter().any(|(c, _, m)| c == code && m == message));
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

#[test]
fn a_component_has_its_pins_and_their_packages() {
    let (file, messages) = parse(CHIP);
    assert!(messages.iter().all(|m| m.severity == Severity::Warning), "{messages:?}");
    let chip = file.component("Chip 1").unwrap();
    assert_eq!((chip.manufacturer.as_str(), chip.pins.len()), ("Test House", 4));
    let own = chip.package_of(chip.pin("2").unwrap(), Column::Maximum);
    assert_eq!(own, [0.1, 3e-9, 3e-12]);
    let common = chip.package_of(chip.pin("1").unwrap(), Column::Maximum);
    assert_eq!(common, [0.2, 6e-9, 3e-12]);
    assert!(chip.pin("4").unwrap().is_reserved());
    let pair = chip.pair_of("3").unwrap();
    assert_eq!((pair.pins.clone(), pair.threshold), (["2".to_owned(), "3".to_owned()], 0.15));
    assert_eq!(pair.delays, [1e-9, 0.0, 1e-9]);
    let selector = file.selector("SEL").unwrap();
    assert_eq!(selector.choices[1], ("OUT2".to_owned(), "the weak one".to_owned()));
}

#[test]
fn a_model_has_its_values_and_tables() {
    let (file, _) = parse(CHIP);
    let input = file.model("IN").unwrap();
    assert!(input.kind.listens() && !input.kind.drives());
    assert_eq!(input.thresholds[0].unwrap().at(Column::Minimum), 0.7);
    assert_eq!(input.thresholds[1].unwrap().at(Column::Minimum), 2.0);
    assert_eq!(input.transit[1].unwrap().typical, 1e-9);
    assert_eq!(input.reference(Model::POWER_CLAMP, Column::Maximum), Some(3.6));
    let output = file.model("OUT").unwrap();
    assert!(output.is_inverting && output.is_enabled_low && output.kind.has_enable());
    assert!(output.is_capacitance_by_corner);
    assert_eq!(output.capacitance.unwrap().at(Column::Minimum), 6e-12);
    let pullup = output.tables[Model::PULLUP].as_ref().unwrap().points(Column::Typical);
    assert_eq!(pullup, [(-3.3, 0.1), (0.0, 0.0), (1.0, -0.05), (6.6, -0.06)]);
    let pulldown = output.tables[Model::PULLDOWN].as_ref().unwrap().points(Column::Minimum);
    assert_eq!(pulldown.len(), 4, "the row with NA has no point");
    let ramp = output.ramp.unwrap();
    assert_eq!(ramp.load, 75.0);
    assert!((ramp.rise.unwrap().at(Column::Maximum) - 2.4e9).abs() < 1.0);
    assert_eq!(output.rising[0].capacitance, 1e-12);
    assert_eq!(output.falling[0].voltage.at(Column::Minimum), 3.0);
    assert!(output.falling[0].is_left_out() && !output.rising[0].is_left_out());
}

#[test]
fn what_is_not_used_is_noted_where_it_is() {
    let (file, _) = parse(CHIP);
    let keywords = |parts: &[ohmic_ibis::LeftOut]| {
        parts.iter().map(|part| part.keyword.clone()).collect::<Vec<_>>()
    };
    assert_eq!(keywords(&file.components[0].left_out), ["Pin Mapping"]);
    assert_eq!(keywords(&file.model("OUT").unwrap().left_out), ["Add Submodel"]);
    assert_eq!(keywords(&file.left_out), ["Submodel"]);
    let (code, line, message) = changed("[Voltage Range]", "[Voltage Rnage] 1\n[Voltage Range]");
    assert_eq!((code, line), (LEFT_OUT, 36));
    assert!(message.contains("[Voltage Rnage]"), "{message}");
    let (code, line, message) = changed("Vmeas = 1.5V", "Vmaes = 1.5V");
    assert_eq!((code, line), (LEFT_OUT, 52));
    assert!(message.contains("`Vmaes`"), "{message}");
    // A waveform with an inductance cannot be used.
    assert!(
        messages(CHIP).iter().any(|(code, _, m)| *code == LEFT_OUT && m.contains("inductance"))
    );
}

#[test]
fn faults_have_a_line() {
    let cases = [
        ("0.30        NA ", "0.3O0       NA ", MALFORMED, 39, "`0.3O0` is no number"),
        ("5.0nH       4.0nH ", "5.0NH       4.0nH ", MALFORMED, 12, "`5.0NH`"),
        ("-0.7             0.01 ", "-3.7             0.01 ", MALFORMED, 41, "have to grow"),
        ("1.0n             1.0 ", "2.0n             1.0 ", MALFORMED, 79, "times"),
        ("NA          NA\n[GND Clamp]", "NA\n[GND Clamp]", MALFORMED, 41, "four columns"),
        ("Model_type       3-state", "Model_type       4-state", MALFORMED, 49, "`4-state`"),
        ("1.2/0.5n    1.0/0.8n", "1.2         1.0/0.8n", MALFORMED, 70, "`1.2`"),
        ("[Component]      Chip 1\n", "[Component]\n", MALFORMED, 7, "a name"),
        ("[Notes] ", "[Ramp] ", MALFORMED, 5, "belongs under `[Model]`"),
        ("[Model Selector] SEL", "[Model Selector SEL", MALFORMED, 23, "no `]`"),
        ("[End]", "", MALFORMED, 106, "without `[End]`"),
        ("OUT2   the", "OUT3   the", INCOMPLETE, 23, "`OUT3`"),
        ("3      BUS", "2      BUS", INCOMPLETE, 17, "already a pin `2`"),
        ("BUS           SEL", "BUS           SEE", INCOMPLETE, 17, "`SEE`"),
        ("[Model]          OUT2", "[Model]          IN", INCOMPLETE, 90, "already"),
    ];
    for (from, to, code, line, text) in cases {
        let found = messages(&CHIP.replacen(from, to, 1));
        assert!(CHIP.contains(from), "{from}");
        let is_there = found.iter().any(|(c, l, m)| *c == code && *l == line && m.contains(text));
        assert!(is_there, "{to}: {found:?}");
    }
}

#[test]
fn data_that_look_wrong_give_a_warning() {
    // The voltages of the pull-up count from ground instead of from the supply.
    let wrong = " 6.6             0.10        0.08        0.12\n 3.3             0.0         0.0         0.0\n 2.3             -0.05       -0.04       -0.06\n-3.3             -0.06       -0.05       -0.07\n";
    let from = CHIP.find(" 6.6             -0.06").unwrap();
    let to = from + CHIP[from..].find("[Ramp]").unwrap();
    let text = format!("{}{wrong}{}", &CHIP[..from], &CHIP[to..]);
    let found = messages(&text);
    let is_found = |(code, line, message): &(&str, usize, String)| {
        *code == DOUBTFUL && *line == 48 && message.contains("supply down to the pin")
    };
    assert!(found.iter().any(is_found), "{found:?}");

    let (code, _, message) =
        changed(" 6.6             0.06        0.05 ", " 6.6             0.03        0.05 ");
    assert_eq!(code, DOUBTFUL);
    assert!(message.contains("falls while the voltage rises, in the typical column"), "{message}");
    let (code, _, message) = changed("Vinh = 2.0V\n", "");
    assert_eq!(code, DOUBTFUL);
    assert!(message.contains("2.0 V"), "{message}");
}

#[test]
fn a_package_that_is_missing_is_told() {
    let (code, line, message) = changed("L_pkg            5.0nH       4.0nH       6.0nH\n", "");
    assert_eq!((code, line), (DOUBTFUL, 7));
    assert!(message.contains("lacks `L_pkg`"), "{message}");
}

#[test]
fn a_keyword_stands_once_in_its_part() {
    let twice = "[Voltage Range]  5V NA NA\n[Ramp]\n";
    let (code, line, message) = changed("[Ramp]\n", twice);
    assert_eq!((code, line), (LEFT_OUT, 69));
    assert!(message.contains("a second `[Voltage Range]`"), "{message}");
}

#[test]
fn many_models_are_read_in_a_short_time() {
    // Looking through all names for each new one took minutes.
    let models: String = (0..100_000).map(|index| format!("[Model] m{index}\n")).collect();
    let start = std::time::Instant::now();
    let (file, _) = parse(&format!("[IBIS Ver] 5.0\n{models}[End]\n"));
    assert_eq!(file.models.len(), 100_000);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn another_comment_character_holds_from_its_line_on() {
    let text = CHIP.replacen("[File Rev]       1.0", "[Comment Char] #_char\n[File Rev] 1 # no", 1);
    let text = text.replace("\n|", "\n#");
    let (file, messages) = parse(&text);
    assert!(messages.iter().all(|m| m.severity == Severity::Warning), "{messages:?}");
    assert_eq!(file.models.len(), 3);
}

#[test]
fn files_of_another_kind_are_refused_at_once() {
    for text in ["", "* a netlist\nr1 a 0 1k\n", "[Component] X\n", "\u{0}\u{1}\u{2}"] {
        let found = messages(text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, MALFORMED);
    }
    let board = messages("[IBIS Ver] 4.0\n[Begin Board Description] b\n[Pin] 1\n");
    assert!(board.len() == 1 && board[0].2.contains(".ebd"), "{board:?}");
}

#[test]
fn odd_lines_and_empty_tables_do_not_stop_the_reader() {
    let text = CHIP.replacen("OUT2   the weak one", "=OUT2 = \u{e9}\u{e9}", 1);
    let (file, _) = parse(&text);
    assert_eq!(file.selector("SEL").unwrap().choices[1].1, "= \u{e9}\u{e9}");
    let head = "[IBIS Ver] 5.0\n[Model] M\nModel_type Output\n[Pulldown]\n[Pullup]\n";
    let found = messages(&format!("{head}[End]\n"));
    assert_eq!(found.iter().filter(|(code, ..)| *code == MALFORMED).count(), 2, "{found:?}");
}

#[test]
fn huge_tables_and_endless_faults_stop_the_reader() {
    let head = "[IBIS Ver] 5.0\n[Model] M\nModel_type Output\n[Pulldown]\n";
    let rows: String = (0..200_000).map(|row| format!("{row} 1 1 1\n")).collect();
    let (file, found) = parse(&format!("{head}{rows}[End]\n"));
    assert!(found.iter().any(|m| m.code == TOO_LARGE), "{found:?}");
    assert_eq!(file.models[0].tables[Model::PULLDOWN].as_ref().unwrap().rows.len(), 10_000);

    let found = messages(&format!("{head}{}", "x\n".repeat(100_000)));
    assert_eq!(found.len(), 21, "twenty errors and the note that there are more");
    let found = messages(&format!("[IBIS Ver] 5.0\n{}[End]\n", "[Nothing]\n".repeat(100_000)));
    assert_eq!(found.len(), 201);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..ProptestConfig::default() })]

    /// Whatever happens to a file, there is an answer whose places lie inside the text.
    #[test]
    fn damaged_files_never_panic(
        cuts in prop::collection::vec((0..CHIP.len(), 0_usize..40, "[\\[\\]|=/ \n0-9a-zA-Z.+éµ-]{0,6}"), 1..6),
        end in 0..CHIP.len(),
    ) {
        let mut text = CHIP.to_owned();
        for (at, length, other) in cuts {
            let at = at.min(text.len());
            let to = (at + length).min(text.len());
            if text.is_char_boundary(at) && text.is_char_boundary(to) {
                text.replace_range(at..to, &other);
            }
        }
        if end % 3 == 0 && text.is_char_boundary(end.min(text.len())) {
            text.truncate(end);
        }
        let (file, messages) = parse(&text);
        for model in &file.models {
            let corner = [Corner::Typical, Corner::Minimum, Corner::Fast][end % 3];
            let Ok(buffer) = Behaviour::new(model, Choice { corner, ..Choice::default() }) else {
                continue;
            };
            for shapes in [true, false].into_iter().filter_map(|rises| buffer.shapes(rises)) {
                let shares = shapes.at(shapes.duration() / 2.0);
                prop_assert!(shares.iter().all(|share| share.is_finite()), "{:?}", shares);
            }
        }
        for message in messages {
            let _ = &text[message.span.start as usize..message.span.end as usize];
        }
    }
}
