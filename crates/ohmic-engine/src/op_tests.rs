use std::sync::{Arc, Mutex};

use ohmic_base::MatrixSlot;
use ohmic_device::{
    Batch, CircuitLayout, DeviceModel, EvalContext, Layout, Options, Ratings, Record, Sink, Stamps,
};

use super::*;
use crate::newton::ChargeTerm;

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
        detached: None,
        ratings: Ratings::default(),
        identity: 0,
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
        search.step_sources(&mut newton, &problem),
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

/// A device that turns `idle` watts into heat, and 500 more above 150 degrees.
/// It loses one watt for each kelvin above 25 degrees.
#[derive(Clone)]
struct Heater {
    idle: f64,
    hard: HardJunction,
}

impl DeviceModel for Heater {
    fn name(&self) -> &str {
        "heater"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let celsius = cx.at(self.hard.node);
        let share = 1.0 / (1.0 + ((150.0 - celsius) / 10.0).exp());
        out.add_f(self.hard.node, celsius - 25.0 - self.idle - 500.0 * share);
        out.add_g(self.hard.slot, 1.0 - 50.0 * share * (1.0 - share));
    }
    fn junction(&self) -> Option<(Unknown, f64)> {
        Some((self.hard.node, 25.0))
    }
}

/// The temperature of a [`Heater`], with a `.nodeset` if there is one.
fn heated(idle: f64, nodeset: Option<f64>) -> f64 {
    let mut layout = CircuitLayout::new();
    let node = layout.node("tj");
    let hard = HardJunction { node, slot: layout.entry(node, node) };
    let circuit = Circuit {
        topology: layout.finish(),
        batches: vec![Box::new(Batch(vec![Heater { idle, hard }]))],
        nodesets: nodeset.map(|celsius| (node, celsius)).into_iter().collect(),
        initial_conditions: Vec::new(),
        ..circuit()
    };
    let cancel = CancelToken::default();
    let mut newton = Newton::new(&circuit).unwrap();
    let search = Search::new(&circuit, false, &cancel);
    search.solve(&mut newton, &mut ohmic_results::Silent).unwrap().x[1]
}

#[test]
fn a_junction_runs_away_only_where_its_cool_state_ends() {
    assert!((heated(60.0, None) - 85.8142).abs() < 0.001, "{}", heated(60.0, None));
    assert!((heated(80.0, None) - 605.0).abs() < 0.1, "{}", heated(80.0, None));
    assert!((heated(60.0, Some(600.0)) - 585.0).abs() < 0.1, "a guess selects the hot state");
}

/// A current of 1 mA into 1 megohm, by a device without limits of its own. It remembers
/// at which voltages it was evaluated.
#[derive(Clone)]
struct Unlimited {
    node: Unknown,
    slot: MatrixSlot,
    seen: Arc<Mutex<Vec<f64>>>,
}

impl DeviceModel for Unlimited {
    fn name(&self) -> &str {
        "unlimited"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let voltage = cx.at(self.node);
        self.seen.lock().unwrap().push(voltage);
        out.add_f(self.node, 1e-6 * voltage - 1e-3);
        out.add_g(self.slot, 1e-6);
    }
    fn is_unlimited(&self) -> bool {
        true
    }
}

#[test]
fn voltages_grow_slowly_where_devices_have_no_limits() {
    let mut layout = CircuitLayout::new();
    let node = layout.node("a");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let device = Unlimited { node, slot: layout.entry(node, node), seen: Arc::clone(&seen) };
    let circuit = Circuit {
        topology: layout.finish(),
        batches: vec![Box::new(Batch(vec![device]))],
        ..circuit()
    };
    let cancel = CancelToken::default();
    let search = Search::new(&circuit, false, &cancel);
    let mut newton = Newton::new(&circuit).unwrap();
    let problem = Problem::at_rest(search.conditions, &[]);
    let found = search.solve_cold(&mut newton, &problem, circuit.options.itl1).unwrap();
    assert!((found.solution.x[node.index()] - 1000.0).abs() < 1e-6);
    let seen = seen.lock().unwrap();
    assert_eq!(seen[..8], [0.0, 10.0, 20.0, 40.0, 80.0, 160.0, 320.0, 640.0]);
}

/// The current is the cube root of the voltage. Each Newton step doubles the distance from the
/// solution, on the other side.
#[derive(Clone)]
struct Runaway {
    node: Unknown,
    slot: MatrixSlot,
}

impl DeviceModel for Runaway {
    fn name(&self) -> &str {
        "runaway"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let distance = cx.at(self.node) - 1.0;
        out.add_f(self.node, distance.cbrt());
        out.add_g(self.slot, distance.cbrt() / (3.0 * distance));
    }
    fn is_unlimited(&self) -> bool {
        true
    }
}

#[test]
fn a_time_step_that_runs_away_is_given_up_early() {
    let mut layout = CircuitLayout::new();
    let node = layout.node("a");
    let device = Runaway { node, slot: layout.entry(node, node) };
    let circuit = Circuit {
        topology: layout.finish(),
        batches: vec![Box::new(Batch(vec![device]))],
        ..circuit()
    };
    let cancel = CancelToken::default();
    let search = Search::new(&circuit, false, &cancel);
    let history = vec![0.0; circuit.topology.unknowns.len()];
    let iterations = |charge| {
        let mut newton = Newton::new(&circuit).unwrap();
        let problem = Problem { charge, ..Problem::at_rest(search.conditions, &[]) };
        match newton.solve(&circuit, &problem, Start::Cold, 60, &cancel) {
            Err(SimError::NoConvergence { iterations, .. }) => iterations,
            other => panic!("{:?}", other.map(|found| found.iterations)),
        }
    };
    // At rest, methods that take the last state as their start may still use it.
    assert_eq!(iterations(None), 60);
    let step = ChargeTerm { rate: 1.0, share: 1.0, history: &history, accepted: &[] };
    assert_eq!(iterations(Some(step)), 20);
}

/// A slow device that counts how often it is evaluated.
#[derive(Clone)]
struct Sleeper {
    node: Unknown,
    slot: MatrixSlot,
    count: Arc<Mutex<u32>>,
}

impl Sleeper {
    fn contribute(&self, cx: &EvalContext<'_>, out: &mut impl Sink) {
        *self.count.lock().unwrap() += 1;
        out.add_f(self.node, cx.at(self.node));
        out.add_g(self.slot, 1.0);
    }
}

impl DeviceModel for Sleeper {
    fn name(&self) -> &str {
        "sleeper"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.contribute(cx, out);
    }
    fn record(&self, cx: &EvalContext<'_>, record: &mut Record) {
        self.contribute(cx, record);
    }
    fn is_slow(&self) -> bool {
        true
    }
    fn can_rest(&self) -> bool {
        true
    }
}

/// What resting devices leave out must not be what keeps the others from a solution.
#[test]
fn nothing_rests_in_a_time_step_that_takes_many_iterations() {
    let mut layout = CircuitLayout::new();
    let [bad, good] = ["a", "b"].map(|name| layout.node(name));
    let runaway = Runaway { node: bad, slot: layout.entry(bad, bad) };
    let count = Arc::new(Mutex::new(0));
    let sleeper = Sleeper { node: good, slot: layout.entry(good, good), count: Arc::clone(&count) };
    let circuit = Circuit {
        topology: layout.finish(),
        batches: vec![Box::new(Batch(vec![runaway])), Box::new(Batch(vec![sleeper; 64]))],
        ..circuit()
    };
    let cancel = CancelToken::default();
    let search = Search::new(&circuit, false, &cancel);
    let history = vec![0.0; circuit.topology.unknowns.len()];
    let step = ChargeTerm { rate: 1.0, share: 1.0, history: &history, accepted: &[] };
    let problem = Problem { charge: Some(step), ..Problem::at_rest(search.conditions, &[]) };
    let mut newton = Newton::new(&circuit).unwrap();
    newton.evaluation.begin_steps();
    assert!(newton.solve(&circuit, &problem, Start::Cold, 60, &cancel).is_err());
    // Twice to begin with, and in the last ten of twenty iterations.
    assert_eq!(*count.lock().unwrap(), 64 * 12);
}
