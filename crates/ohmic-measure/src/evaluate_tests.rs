use ohmic_base::{Dialect, Severity, SourceId};
use ohmic_results::{Openings, Quantity, TableInfo, Variable};

use std::collections::HashMap;

use super::*;
use crate::evaluate;

/// A triangle on `v(a)`, 0 to 2 and back twice, and a ramp on `v(b)`.
fn table(analysis: &'static str) -> Table {
    let columns = vec![
        vec![0.0, 1.0, 2.0, 3.0, 4.0],
        vec![0.0, 2.0, 0.0, 2.0, 0.0],
        vec![0.0, 0.5, 1.0, 1.5, 2.0],
    ];
    let variables =
        [("time", Quantity::Time), ("v(a)", Quantity::Voltage), ("v(b)", Quantity::Voltage)]
            .map(|(name, quantity)| Variable { name: name.into(), quantity });
    let info =
        TableInfo { analysis, title: String::new(), complex: false, variables: variables.into() };
    Table { info, columns, complete: true, openings: Openings::default() }
}

fn run_on(table: &Table, statements: &[&str]) -> (Vec<Measurement>, Vec<Diagnostic>) {
    let spanned =
        |text: &&str| ((*text).to_owned(), Span::new(SourceId(0), 100, 100 + text.len() as u32));
    let statements: Vec<_> = statements.iter().map(spanned).collect();
    evaluate(&statements, table, &HashMap::from([("VDD".to_owned(), 2.0)]), Dialect::Ngspice)
}

fn run(statements: &[&str]) -> (Vec<Measurement>, Vec<Diagnostic>) {
    run_on(&table("tran"), statements)
}

/// The value of one statement, which must be free of diagnostics.
fn value(text: &str) -> Result<f64, String> {
    let (mut results, diagnostics) = run(&[&format!("tran m {text}")]);
    assert!(diagnostics.is_empty(), "{text}: {diagnostics:?}");
    results.remove(0).value
}

#[test]
fn every_kind_of_measurement() {
    for (text, expected) in [
        ("trig v(a) val=1 rise=1 targ v(a) val=1 fall=2", 3.0),
        ("TRIG V(A) VAL=1 RISE=1 TARG V(B) VAL=1 CROSS=LAST", 1.5),
        ("trig at=0.25 targ v(a) val=1 rise=2", 2.25),
        ("targ v(a) val=1 rise=2 trig at=0.25", 2.25),
        ("delay v(a) val=1 rise=1 targ v(a) val=1 rise=2", 2.0),
        ("trig v(a) val=1 td=1 rise=1 targ at=4", 1.5),
        ("trig v(a) val=1 rise=1 from=1 targ v(a) val=1 fall=1", -1.0),
        ("when v(a)=1", 0.5),
        ("when v(a)=1 fall=last", 3.5),
        ("when v(a) = 1 last", 3.5),
        ("when v(a)=1 cross=3", 2.5),
        ("when v(a)=1 from=0.6 to=3", 1.5),
        ("when v(a)=v(b) cross=1", 1.6),
        ("find v(b) at=1.5", 0.75),
        ("find v(b) when v(a)=1 rise=2", 1.25),
        ("find v(a,b) at=1", 1.5),
        ("find v(b) at=4.000000000000001", 2.0),
        ("deriv v(b) at=1.5", 0.5),
        ("derivative v(b) when v(a)=1 fall=1", 0.5),
        ("avg v(a)", 1.0),
        ("avg v(b) from=1 to=2", 0.75),
        ("avg v(b) td=1 to=2", 0.75),
        ("rms v(a)", (4.0f64 / 3.0).sqrt()),
        ("integ v(a) to=1", 1.0),
        ("integral v(a) from='1/2' to=1", 0.75),
        ("min v(b) from=1", 0.5),
        ("max v(b) to=1.5", 0.75),
        ("pp v(b) from=1 to=2", 0.5),
        ("min_at v(b)", 0.0),
        ("max_at v(b)", 4.0),
        ("param='vdd * 2'", 4.0),
        ("param = {vdd/4}", 0.5),
        ("param = vdd + 1k", 1002.0),
    ] {
        let got = value(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert!((got - expected).abs() < 1e-12, "{text}: {got}");
    }
}

#[test]
fn levels_can_be_expressions() {
    for text in ["when v(a)='vdd/2'", "when v(a)={vdd/2}", "when v(a)=vdd/2", "when v(a)=1000m"] {
        assert_eq!(value(text), Ok(0.5), "{text}");
    }
    assert_eq!(value("trig v(a) val='vdd/2' rise=1 targ at={2*vdd}"), Ok(3.5));
}

#[test]
fn later_statements_use_earlier_results() {
    let (results, diagnostics) = run(&[
        "tran T1 when v(a)=1 rise=1",
        "tran t2 when v(a)=1 rise=2",
        "ac skipped when v(a)=1",
        "tran period param='t2-t1'",
        "tran half find v(b) at='period/2'",
        "tran vdd param='7'",
        "tran shadowed param='vdd'",
    ]);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let expected = [("T1", 0.5), ("t2", 2.5), ("period", 2.0), ("half", 0.5), ("vdd", 7.0)];
    for (result, (name, value)) in results.iter().zip(expected) {
        assert_eq!((result.name.as_str(), &result.value), (name, &Ok(value)));
    }
    assert_eq!(results[5].value, Ok(7.0));
}

#[test]
fn failures_spread_to_dependent_results() {
    let (results, diagnostics) = run(&[
        "tran never when v(a)=5",
        "tran next param='never + 1'",
        "tran level when v(a)=never",
    ]);
    assert!(diagnostics.is_empty());
    assert!(results[0].value.as_ref().unwrap_err().contains("v(a)"));
    for result in &results[1..] {
        assert!(result.value.as_ref().unwrap_err().contains("never"), "{result:?}");
    }
}

#[test]
fn what_the_results_lack_is_an_error_value() {
    for (text, expected) in [
        ("find v(nope) at=1", "v(nope)"),
        ("when v(a)=v(nope)", "v(nope)"),
        ("find v(a) at=4.5", "outside"),
        ("trig v(a) val=1 rise=3 targ at=1", "trigger"),
        ("trig at=1 targ v(a) val=1 rise=3", "target"),
        ("avg v(a) from=1 to=1", "no length"),
        ("max vdb(a)", "complex"),
    ] {
        let message = value(text).unwrap_err();
        assert!(message.contains(expected), "{text}: {message}");
    }
    let (results, _) = run(&["tran m avg v(a) from=5 to=6"]);
    assert!(results[0].value.is_err());
}

#[test]
fn malformed_statements_are_diagnosed_in_place() {
    // The second value is the text the diagnostic points at.
    for (text, culprit) in [
        ("tran m err v(a) v(b)", "err"),
        ("tran m avg v(a) form=1", "form"),
        ("tran m avg v(a) from=1 from=2", "from"),
        ("tran m avg v(a) rise=1", "rise"),
        ("tran m avg v(a) at=1", "at"),
        ("tran m trig v(a) val=1 targ v(a) val=1 rise=1", "trig"),
        ("tran m trig v(a) val=1 rise=1 fall=1 targ at=1", "fall"),
        ("tran m trig v(a) val=1 rise=0 targ at=1", "0"),
        ("tran m trig v(a) val=1 rise=1.5 targ at=1", "1.5"),
        ("tran m trig v(a) val=1 rise=1 trig at=1", "trig"),
        ("tran m find v(a) at=1 td=2", "td"),
        ("tran m find v(a) v(b)", "v(b)"),
        ("tran m when v(a) 1", "1"),
        ("tran m param='1' goal=2", "goal"),
        ("tran m param='1+nothing'", "nothing"),
        ("fft m max v(a)", "fft"),
        ("m max v(a)", "m"),
    ] {
        let (results, diagnostics) = run(&[text]);
        assert!(results.is_empty(), "{text}: {results:?}");
        assert_eq!(diagnostics.len(), 1, "{text}");
        let span = diagnostics[0].span;
        let at = &text[span.start as usize - 100..span.end as usize - 100];
        assert_eq!((at, diagnostics[0].severity), (culprit, Severity::Error), "{text}");
    }
    for text in [
        "",
        "tran",
        "tran m",
        "tran m avg",
        "tran m when v(a)=",
        "tran m param",
        "tran m param=",
        "tran m find v(a)",
        "tran m find v(a at=1",
        "tran m trig at=1",
        "tran m avg v(a) from=2 to=1",
        "tran = 1",
    ] {
        let (results, diagnostics) = run(&[text]);
        assert_eq!((results.len(), diagnostics.len()), (0, 1), "{text}: {diagnostics:?}");
    }
}

#[test]
fn harmless_oddities_are_warned_about() {
    let warning = |table: &Table, text: &str| {
        let (results, diagnostics) = run_on(table, &[text]);
        assert!(results[0].value.is_ok(), "{results:?}");
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].severity, Severity::Warning);
        diagnostics[0].code
    };
    let (tran, dc) = (table("tran"), table("dc"));
    assert_eq!(warning(&tran, "tran m avg v(a) to=5"), code::WINDOW_CLIPPED);
    assert_eq!(warning(&dc, "dc m when v(a)=1 td=1"), code::NO_EFFECT);
    assert_eq!(warning(&tran, "tran m trig v(b,a) rise=1 targ at=1"), code::NO_EFFECT);
}

#[test]
fn an_operating_point_has_parameters_and_values() {
    let mut op = table("op");
    op.columns.iter_mut().for_each(|column| column.truncate(1));
    let statements = ["op a param='vdd'", "op b max v(a)", "op c find v(a)"];
    let (results, diagnostics) = run_on(&op, &statements);
    assert!(diagnostics.is_empty());
    assert_eq!(results[0].value, Ok(2.0));
    assert!(results[1].value.as_ref().unwrap_err().contains("single point"));
    assert_eq!(results[2].value, Ok(op.columns[1][0]));
}

#[test]
fn empty_and_joined_input_does_not_panic() {
    let mut empty = table("tran");
    empty.columns.iter_mut().for_each(Vec::clear);
    for text in ["tran m max v(a)", "tran m when v(a)=1", "tran m find v(a) at=1"] {
        assert!(run_on(&empty, &[text]).0[0].value.is_err());
    }
    // A statement joined from several lines is shorter than its span.
    let span = Span::new(SourceId(0), 7, 99);
    let statements = [("tran m avg v(a) form=1".to_owned(), span)];
    let (_, diagnostics) = evaluate(&statements, &table("tran"), &HashMap::new(), Dialect::Ngspice);
    assert_eq!(diagnostics[0].span, span);
}

/// Every sequence of words must give one result or one diagnostic.
#[test]
fn word_soup_never_panics_or_disappears() {
    const WORDS: [&str; 24] = [
        "trig", "targ", "when", "find", "deriv", "avg", "param", "at", "val", "rise", "last", "td",
        "from", "to", "v(a)", "v(a,b)", "v(", "=", "=", "=", "1", "2", "'vdd/2'", "delay",
    ];
    let mut seed = 1u32;
    let mut next = |limit: usize| {
        // The multiplier and increment are those of Numerical Recipes.
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as usize % limit
    };
    let table = table("tran");
    for _ in 0..20_000 {
        let words: Vec<&str> = (0..next(12)).map(|_| WORDS[next(WORDS.len())]).collect();
        let text = format!("tran m {}", words.join(" "));
        let (results, diagnostics) = run_on(&table, &[&text]);
        let errors = diagnostics.iter().filter(|d| d.severity == Severity::Error).count();
        assert_eq!(results.len() + errors, 1, "{text}");
    }
}

#[test]
fn ltspice_leaves_out_signs() {
    let table = table("tran");
    let run = |text: &str, dialect| {
        let span = Span::new(SourceId(0), 0, text.len() as u32);
        evaluate(&[(text.to_owned(), span)], &table, &HashMap::new(), dialect)
    };
    for (text, expected) in [
        ("tran m pp v(a) FROM 0.5 TO 1.5", 1.0),
        ("tran m find v(b) AT 2", 1.0),
        ("tran m TRIG v(a)=1 RISE=1 TARG v(a) = 1 FALL 2", 3.0),
        ("tran m trig at=0.25 targ v(a) val=1 rise=2", 2.25),
        ("tran m when v(a)=1 fall=last", 3.5),
        ("tran m PARAM 2*3", 6.0),
    ] {
        let (results, diagnostics) = run(text, Dialect::Ltspice);
        assert!(diagnostics.is_empty(), "{text}: {diagnostics:?}");
        assert_eq!(results[0].value, Ok(expected), "{text}");
    }
    assert!(!run("tran m pp v(a) FROM 0 TO 1", Dialect::Ngspice).1.is_empty());
}

/// Lines at 0, 1, 2 and 3 Hz. The one at 0 Hz is the highest, and the window
/// starts just above it.
fn spectrum() -> Table {
    let names = ["frequency", "v(a)"];
    let variables = names.map(|name| Variable { name: name.into(), quantity: Quantity::Voltage });
    let info = TableInfo {
        analysis: "sp",
        title: String::new(),
        complex: true,
        variables: variables.into(),
    };
    let columns = vec![
        vec![0.0, 0.0, 1.0, 0.0, 2.0, 0.0, 3.0, 0.0],
        vec![9.0, 0.0, 1.0, 1.0, 0.0, -4.0, 2.0, 0.0],
    ];
    Table { info, columns, complete: true, openings: Openings::default() }
}

#[test]
fn a_peak_is_a_line_of_the_spectrum() {
    let measure = |text: &str| {
        let (mut results, diagnostics) = run_on(&spectrum(), &[&format!("sp m {text}")]);
        let codes: Vec<_> = diagnostics.iter().map(|found| found.code).collect();
        (results.remove(0).value.unwrap(), codes)
    };
    assert_eq!(measure("max_at mag(v(a)) from=0.1 to=3"), (2.0, vec![]));
    assert_eq!(measure("max mag(v(a)) from=0.1 to=3"), (4.0, vec![]));
    // The real part is highest elsewhere, and a message says that it was taken.
    assert_eq!(measure("max_at v(a) from=0.1 to=3"), (3.0, vec![code::REAL_PART]));
    // One value is as much the real part as the highest one, and one message is enough.
    assert_eq!(measure("find v(a) at=1"), (1.0, vec![code::REAL_PART]));
    assert_eq!(measure("find mag(v(a)) at=2"), (4.0, vec![]));
    assert_eq!(measure("deriv v(a) at=2.5"), (2.0, vec![code::REAL_PART]));
    assert_eq!(measure("when v(a)=5"), (0.5, vec![code::REAL_PART]));
    assert_eq!(
        measure("trig v(a) val=5 cross=1 targ v(a) val=1 cross=2"),
        (2.0, vec![code::REAL_PART])
    );
    // Between two lines there is nothing.
    let text = "sp m max mag(v(a)) from=2.25 to=2.75";
    let found = run_on(&spectrum(), &[text]).0.remove(0).value;
    assert!(found.unwrap_err().contains("no frequency"));
}

/// ngspice 47 has these with `par`, too.
#[test]
fn expressions_take_the_place_of_signals() {
    for (text, expected) in [
        ("find par('v(a)*v(b)+vdd') at=1", 3.0),
        ("max PAR('v(b) + time')", 6.0),
        ("when par(\"v(a)-v(b)\")=0 cross=1", 1.6),
        ("when v(b)=par('v(a)-0.5') cross=1", 1.0 / 3.0),
    ] {
        let found = value(text).unwrap();
        assert!((found - expected).abs() < 1e-12, "{text}: {found}");
    }
    assert!(value("max par('v(zz)*2')").unwrap_err().contains("there is no `v(zz)`"));
    let (_, diagnostics) = run(&["tran m max par('v(a)*')"]);
    assert_eq!(diagnostics.len(), 1);
}

/// As in `.param`: ngspice 47 has these numbers, too.
#[test]
fn powers_are_those_of_parameters() {
    for (text, expected) in [
        ("param='(-vdd)**3'", 8.0),
        ("param='(-2)^3'", 8.0),
        ("param='pwr(-2,3)'", 8.0),
        ("param='pow(-2,3)'", -8.0),
        ("max par('(0-v(b))**3+vdd')", 2.0),
        ("min par('(0-v(b))**3')", -8.0),
    ] {
        assert_eq!(value(text), Ok(expected), "{text}");
    }
}
