//! What the engine asks the devices of a model.

#![allow(clippy::unwrap_used, reason = "a test may stop at the first mistake")]

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_device::outside::{Allowance, ModelLibrary};
use ohmic_device::{
    CircuitLayout, ElementKind, ElementSpec, EvalContext, ModelCard, Options as DeviceOptions,
    ParamSet,
};
use ohmic_veriloga::{Limits, Models, NoFiles, Options, compile};

const RESISTOR: &str = "`include \"disciplines.vams\"
module r(a, c); inout a, c; electrical a, c; parameter real ohms = 50;
analog I(a, c) <+ V(a, c) / ohms;
endmodule";

/// A question for many devices goes through them once, in their order. A search for each name
/// would come in the order of the names, and take a time that grows with the square.
#[test]
fn a_question_for_many_devices_takes_each_once() {
    let library = compile("r.va", RESISTOR, &NoFiles, &Options::default()).unwrap();
    let models = Models::new(library, &Limits::default());
    let kind = models.kinds().remove(0);
    let card = ModelCard { name: "m".into(), kind, params: ParamSet::default(), bin: None };
    let card = Arc::new(card);
    let mut layout = CircuitLayout::new();
    let names: Vec<String> = (0..100).map(|index| format!("n{index}")).collect();
    let element = |name: &String| ElementSpec {
        name: name.clone(),
        kind: ElementKind::Outside,
        terminals: ["a", "c"].map(|node| layout.node(node)).to_vec(),
        model: Some(Arc::clone(&card)),
        params: ParamSet::default(),
    };
    let elements: Vec<ElementSpec> = names.iter().map(element).collect();
    let mut allowance = Allowance { cancel: CancelToken::default(), values: 100_000 };
    let options = DeviceOptions::default();
    let batches = models.build(&elements, &options, &mut layout, &mut allowance).unwrap();
    let x = vec![0.0; layout.finish().unknowns.len()];
    let cx = EvalContext {
        x: &x,
        state: &[],
        accepted: None,
        time: 0.0,
        slow_time: None,
        transient: true,
        first_iteration: true,
        from_initial_conditions: true,
        at_rest: false,
        small_signal: false,
        gmin: 1e-12,
        source_scale: 1.0,
        drives: &[],
    };
    let mut asked: HashMap<&str, usize> = names.iter().map(String::as_str).zip(0..).collect();
    asked.remove("n7");
    asked.insert("another", 7);
    let mut answers = Vec::new();
    for batch in &batches {
        batch.query_each(&asked, "ohms", &cx, &mut |index, value| answers.push((index, value)));
    }
    let expected: Vec<_> =
        (0..100).filter(|&index| index != 7).map(|index| (index, 50.0)).collect();
    assert_eq!(answers, expected);
}
