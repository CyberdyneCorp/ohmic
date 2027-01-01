use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::MatrixSlot;
use ohmic_device::{
    Batch, CircuitLayout, DeviceModel, EvalContext, Layout, Options, Ratings, Stamps,
};

use super::*;

/// A conductance at an inner node with the name of the device, which counts how often it says
/// its name.
#[derive(Clone)]
struct Counted {
    name: String,
    node: Unknown,
    slot: MatrixSlot,
    initial: f64,
    asked: Arc<AtomicUsize>,
}

impl DeviceModel for Counted {
    fn name(&self) -> &str {
        self.asked.fetch_add(1, Ordering::Relaxed);
        &self.name
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        out.add_f(self.node, cx.at(self.node));
        out.add_g(self.slot, 1.0);
    }
    fn query(&self, name: &str, _: &EvalContext<'_>) -> Option<f64> {
        (name == "ic").then_some(self.initial)
    }
}

#[test]
fn looking_for_initial_values_takes_each_device_once() {
    let (count, asked) = (300, Arc::new(AtomicUsize::new(0)));
    let mut layout = CircuitLayout::new();
    let mut device = |index: u32| {
        let name = format!("m{index}#");
        let node = layout.node(&name);
        let slot = layout.entry(node, node);
        Counted { name, node, slot, initial: f64::from(index), asked: Arc::clone(&asked) }
    };
    let devices: Vec<Counted> = (0..count).map(&mut device).collect();
    let nodes: Vec<Unknown> = devices.iter().map(|device| device.node).collect();
    let circuit = Circuit {
        title: String::new(),
        topology: layout.finish(),
        batches: vec![Box::new(Batch(devices))],
        options: Options::default(),
        nodesets: Vec::new(),
        initial_conditions: Vec::new(),
        events: None,
        detached: None,
        ratings: Ratings::default(),
        identity: 0,
    };
    let mut newton = Newton::new(&circuit).unwrap();
    let before = asked.load(Ordering::Relaxed);
    let (solution, _) = initial_state(&circuit, &mut newton).unwrap();
    assert!(
        nodes.iter().zip(0..).all(|(node, index)| solution.x[node.index()] == f64::from(index))
    );
    // With a search for each node it was 300 times 301 / 2.
    assert!(asked.load(Ordering::Relaxed) - before <= 2 * nodes.len());
}
