use ohmic_base::MatrixSlot;
use ohmic_device::{Batch, CircuitLayout, DeviceModel, EvalContext, Layout, Options, Stamps};

use super::*;

const VT: f64 = 0.025;

/// A supply of 5 V behind 1 ohm that drives a junction without limiting.
/// Plain iteration cannot solve it within its limit.
#[derive(Clone)]
struct HardJunction {
    node: Unknown,
    slot: MatrixSlot,
}

impl DeviceModel for HardJunction {
    fn name(&self) -> &str {
        "hard"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let voltage = cx.at(self.node);
        let growth = (voltage / VT).exp();
        let supply = 5.0 * cx.source_scale;
        out.add_f(self.node, 1e-14 * (growth - 1.0) + cx.gmin * voltage + voltage - supply);
        out.add_g(self.slot, 1e-14 / VT * growth + cx.gmin + 1.0);
    }
}

fn circuit() -> Circuit {
    let mut layout = CircuitLayout::new();
    let node = layout.node("a");
    let device = HardJunction { node, slot: layout.entry(node, node) };
    Circuit {
        title: String::new(),
        topology: layout.finish(),
        batches: vec![Box::new(Batch(vec![device]))],
        options: Options::default(),
        nodesets: Vec::new(),
        initial_conditions: vec![(node, 0.25)],
        events: None,
    }
}

/// `exp(v / VT) 1e-14 = 5 - v`, solved by repeated substitution.
fn expected() -> f64 {
    (0..100).fold(0.8, |v, _| VT * ((5.0 - v) / 1e-14f64).ln())
}

#[test]
fn every_fallback_finds_the_same_point() {
    let circuit = circuit();
    let cancel = CancelToken::default();
    let search = Search::new(&circuit, false, &cancel);
    let mut newton = Newton::new(&circuit).unwrap();
    let problem = Problem::at_rest(search.conditions, &[]);
    let plain = search.solve_cold(&mut newton, &problem, circuit.options.itl1);
    assert!(matches!(plain, Err(SimError::NoConvergence { .. })));

    let results = [
        search.reduce_gmin(&mut newton, &problem, Gmin::Shunt),
        search.step_sources(&mut newton),
        pseudo::solve(&search, &mut newton, &problem),
    ];
    for (method, result) in results.into_iter().enumerate() {
        let voltage = result.unwrap_or_else(|error| panic!("method {method}: {error}")).x[1];
        assert!((voltage - expected()).abs() < 2e-5, "method {method}: {voltage}");
    }
}

#[test]
fn initial_conditions_are_held_only_for_a_transient_analysis() {
    let circuit = circuit();
    let cancel = CancelToken::default();
    let mut newton = Newton::new(&circuit).unwrap();
    let mut solve = |transient| {
        let search = Search::new(&circuit, transient, &cancel);
        search.solve(&mut newton, &mut ohmic_results::Silent).unwrap().x[1]
    };
    assert!((solve(true) - 0.25).abs() < 1e-8);
    assert!((solve(false) - expected()).abs() < 2e-5);
}
