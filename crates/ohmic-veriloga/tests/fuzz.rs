//! Broken text must lead to an error, never to a panic or an endless run.

use std::time::{Duration, Instant};

use ohmic_veriloga::{Limits, NoFiles, Options, compile};
use proptest::prelude::*;

const EVERYTHING: &str = include_str!("models/everything.va");

/// Compiles with small limits, and checks that it is over soon and that every message
/// can be shown.
fn survive(text: &str) {
    let limits =
        Limits { bytes: 1 << 20, files: 20, tokens: 100_000, elements: 1000, values: 100_000 };
    let options = Options { limits, ..Options::default() };
    let start = Instant::now();
    let problems = match compile("fuzz.va", text, &NoFiles, &options) {
        Ok(library) => {
            library.warnings.iter().map(|problem| problem.render(&library.sources)).collect()
        }
        Err(why) => why.to_string(),
    };
    assert!(problems.len() < 1 << 20);
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// Splits a text behind every word, number and sign.
fn parts(text: &str) -> Vec<&str> {
    text.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_').collect()
}

fn word() -> impl Strategy<Value = String> {
    let words: Vec<String> = parts(EVERYTHING).into_iter().map(str::to_owned).collect();
    prop_oneof![
        8 => proptest::sample::select(words),
        1 => "[(){}\\[\\]<>+*/%$`'\"\\\\,;:@#=!~&|^?. \n-]{1,4}",
        1 => "[0-9]{1,12}[.eE'a-zA-Z]{0,3}[0-9]{0,4}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, ..ProptestConfig::default() })]

    #[test]
    fn any_text_survives(text in "\\PC{0,200}") {
        survive(&text);
    }

    #[test]
    fn any_order_of_words_survives(words in proptest::collection::vec(word(), 0..200)) {
        survive(&words.concat());
        survive(&format!("module m(a); {} endmodule", words.concat()));
        survive(&format!("module m(a); analog begin {} end endmodule", words.concat()));
    }

    /// A complete model with a few changes gets far into the checker.
    #[test]
    fn a_changed_model_survives(
        changes in proptest::collection::vec((any::<prop::sample::Index>(), 0..4, word()), 1..6)
    ) {
        let mut words: Vec<String> = parts(EVERYTHING).into_iter().map(str::to_owned).collect();
        for (at, kind, word) in changes {
            let at = at.index(words.len());
            match kind {
                0 => words[at] = word,
                1 => words.insert(at, word),
                2 => drop(words.remove(at)),
                _ => words.truncate(at.max(1)),
            }
        }
        survive(&words.concat());
    }
}

/// Lists of many things must not take a time that grows with their square.
#[test]
fn long_models_are_quick() {
    let many = |part: &dyn Fn(usize) -> String| -> String { (0..30_000).map(part).collect() };
    let texts = [
        format!("module m({}a); endmodule", many(&|at| format!("p{at},"))),
        format!("module m; {} endmodule", many(&|at| format!("real x{at};"))),
        format!("module m; {} endmodule", many(&|at| format!("parameter real x{at} = {at};"))),
        format!("module m; real x; analog begin {} end endmodule", many(&|_| "x = x;".into())),
        format!("module m; real x; analog begin {} end endmodule", many(&|_| "x = y;".into())),
        many(&|at| format!("module m{at}; endmodule\n")),
        many(&|at| format!("`define M{at} 1\n`line\n")),
        many(&|_| "`ifdef A\n".into()),
    ];
    let start = Instant::now();
    for text in texts {
        let _ = compile("long.va", &text, &NoFiles, &Options::default());
    }
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}
