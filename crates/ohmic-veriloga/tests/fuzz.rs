//! Broken text must lead to an error, never to a panic or an endless run.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ohmic_base::CancelToken;
use ohmic_device::outside::{Allowance, ModelLibrary};
use ohmic_device::{
    CircuitLayout, DeviceBatch, ElementKind, ElementSpec, EvalContext, ModelCard,
    Options as DeviceOptions, ParamSet, Stamps, Topology,
};
use ohmic_veriloga::{Library, Limits, Models, NoFiles, Options, compile};
use proptest::prelude::*;

const EVERYTHING: &str = include_str!("models/everything.va");
const NESTED: &str = include_str!("models/nested.va");

/// Compiles with small limits, and checks that it is over soon and that every message
/// can be shown.
fn survive(text: &str) {
    let limits =
        Limits { bytes: 1 << 20, files: 20, tokens: 100_000, elements: 1000, values: 100_000 };
    let options = Options { limits, ..Options::default() };
    let start = Instant::now();
    let problems = match compile("fuzz.va", text, &NoFiles, &options) {
        Ok(library) => {
            let shown = library.warnings.iter().map(|problem| problem.render(&library.sources));
            let shown = shown.collect();
            build(library, &limits);
            shown
        }
        Err(why) => why.to_string(),
    };
    assert!(problems.len() < 1 << 20);
    assert!(start.elapsed() < Duration::from_secs(20));
}

/// Places a device of every module and evaluates it once.
fn build(library: Library, limits: &Limits) {
    let terminals: Vec<usize> = library.modules.iter().map(|module| module.terminals).collect();
    let models = Models::new(library, limits);
    let mut allowance = Allowance { cancel: CancelToken::default(), values: limits.values };
    for (kind, count) in models.kinds().into_iter().zip(terminals) {
        let mut layout = CircuitLayout::new();
        let nodes = (0..count).map(|node| layout.node(&format!("n{node}"))).collect();
        let card = ModelCard { name: "m".into(), kind, params: ParamSet::default(), bin: None };
        let element = ElementSpec {
            name: "n1".into(),
            kind: ElementKind::Outside,
            terminals: nodes,
            model: Some(Arc::new(card)),
            params: ParamSet::default(),
        };
        let options = DeviceOptions::default();
        if let Ok(batches) = models.build(&[element], &options, &mut layout, &mut allowance) {
            evaluate(&batches, &layout.finish());
        }
    }
}

/// Evaluates all devices away from zero.
fn evaluate(batches: &[Box<dyn DeviceBatch>], topology: &Topology) {
    let (unknowns, slots) = (topology.unknowns.len(), topology.entries.len());
    let mut x: Vec<f64> = (0..unknowns).map(|index| 0.1 * index as f64).collect();
    x[0] = 0.0;
    let state = vec![0.0; topology.states];
    let cx = EvalContext {
        x: &x,
        state: &state,
        accepted: None,
        time: 0.0,
        slow_time: None,
        transient: true,
        first_iteration: true,
        from_initial_conditions: false,
        at_rest: false,
        small_signal: false,
        gmin: 1e-12,
        source_scale: 1.0,
        drives: &[],
    };
    let mut next_state = state.clone();
    for batch in batches {
        batch.eval(
            &cx,
            &mut Stamps {
                f: &mut vec![0.0; unknowns],
                q: &mut vec![0.0; unknowns],
                charges: &mut vec![0.0; topology.charges],
                charge_slopes: &mut vec![0.0; topology.charge_slopes.len()],
                g: &mut vec![0.0; slots],
                c: &mut vec![0.0; slots],
                next_state: &mut next_state,
                limited: false,
                details: None,
            },
        );
        batch.noise(&cx, &mut Vec::new());
        batch.remarks(&cx, true, &mut Vec::new());
    }
}

/// Splits a text behind every word, number and sign.
fn parts(text: &str) -> Vec<&str> {
    text.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_').collect()
}

fn word() -> impl Strategy<Value = String> {
    let words = [EVERYTHING, NESTED].into_iter().flat_map(parts);
    let words: Vec<String> = words.map(str::to_owned).collect();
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
        model in proptest::sample::select(vec![EVERYTHING, NESTED]),
        changes in proptest::collection::vec((any::<prop::sample::Index>(), 0..4, word()), 1..6)
    ) {
        let mut words: Vec<String> = parts(model).into_iter().map(str::to_owned).collect();
        for (at, kind, word) in changes {
            let at = at.index(words.len());
            match kind {
                0 => words[at] = word,
                1 => words.insert(at, word),
                2 if words.len() > 1 => drop(words.remove(at)),
                2 => {}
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
        format!("module m; {} endmodule module n; endmodule", many(&|at| format!("n x{at}();"))),
        format!(
            "module m; n x({}a); endmodule module n({}a); endmodule",
            many(&|at| format!("a{at},")),
            many(&|at| format!("p{at},"))
        ),
        format!(
            "module m; n x(); {} endmodule module n; {} endmodule",
            many(&|at| format!("defparam x.r{at} = 1;")),
            many(&|at| format!("parameter r{at} = 0;"))
        ),
        // Together these would be far too large.
        format!(
            "module m; {} endmodule module n; {} endmodule",
            many(&|at| format!("n x{at}();")),
            many(&|at| format!("real r{at};"))
        ),
    ];
    let start = Instant::now();
    for text in texts {
        let _ = compile("long.va", &text, &NoFiles, &Options::default());
    }
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

/// The model that the changes start from is a good one.
#[test]
fn the_nested_model_compiles() {
    let library = compile("nested.va", NESTED, &NoFiles, &Options::default()).unwrap();
    assert!(library.warnings.is_empty(), "{:?}", library.warnings);
    build(library, &Limits::default());
}
