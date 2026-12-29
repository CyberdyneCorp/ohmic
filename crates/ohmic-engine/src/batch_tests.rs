use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{
    Batch, CircuitLayout, DeviceModel, EvalContext, Layout, Options, Ratings, Stamps,
};
use ohmic_results::{MemorySink, Silent};

use super::*;

/// A current into a node whose load takes `v + v³` and the current of a
/// junction, which plain iteration cannot solve.
#[derive(Clone)]
struct Load {
    node: Unknown,
    slot: MatrixSlot,
    current: f64,
    saturation: f64,
}

const VT: f64 = 0.025;

impl DeviceModel for Load {
    fn name(&self) -> &str {
        "load"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let v = cx.at(self.node);
        let growth = self.saturation * (v / VT).exp();
        let source = self.current * cx.source_scale;
        out.add_f(self.node, v + v.powi(3) + growth - self.saturation - source);
        out.add_g(self.slot, 1.0 + 3.0 * v * v + growth / VT);
    }
}

fn circuit(currents: &[f64], saturation: f64) -> Circuit {
    let mut layout = CircuitLayout::new();
    let mut load = |(index, &current): (usize, &f64)| {
        let node = layout.node(&format!("n{index}"));
        Load { node, slot: layout.entry(node, node), current, saturation }
    };
    let loads: Vec<Load> = currents.iter().enumerate().map(&mut load).collect();
    Circuit {
        title: String::new(),
        topology: layout.finish(),
        batches: vec![Box::new(Batch(loads))],
        options: Options::default(),
        nodesets: Vec::new(),
        initial_conditions: Vec::new(),
        events: None,
        detached: None,
        ratings: Ratings::default(),
        identity: 0,
    }
}

/// Solves diagonal systems, which are all that these circuits have, and then
/// lets `spoil` change the answers.
struct Diagonal<F>(F);

impl<F: Fn(&mut DenseAnswers) + Sync> DenseSolver for Diagonal<F> {
    fn device(&self) -> &str {
        "test device"
    }
    fn solve(
        &self,
        size: usize,
        matrices: Vec<f64>,
        right_sides: Vec<f64>,
        _cancel: &CancelToken,
    ) -> SimResult<DenseAnswers> {
        let place = |row: usize| (row / size) * size * size + (row % size) * (size + 1);
        let values = right_sides.iter().enumerate().map(|(row, b)| b / matrices[place(row)]);
        let values: Vec<f64> = values.collect();
        let solved = values.chunks(size).map(|x| x.iter().all(|v| v.is_finite())).collect();
        let mut answers = DenseAnswers { values, solved };
        (self.0)(&mut answers);
        Ok(answers)
    }
}

fn solve(
    circuits: &[Circuit],
    spoil: impl Fn(&mut DenseAnswers) + Sync,
) -> SimResult<Vec<Option<OperatingPoint>>> {
    let circuits: Vec<&Circuit> = circuits.iter().collect();
    solve_operating_points(&circuits, &Diagonal(spoil), &CancelToken::default())
}

fn table_of(run: impl FnOnce(&mut Run<'_>) -> SimResult<()>) -> Vec<Vec<f64>> {
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    run(&mut Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel }).unwrap();
    let table = sink.into_tables().remove(0);
    assert!(table.complete);
    table.columns
}

#[test]
fn a_batch_gives_the_table_of_op() {
    let mut circuits: Vec<Circuit> =
        (0..50).map(|k| circuit(&[0.1 * f64::from(k), -0.03 * f64::from(k)], 0.0)).collect();
    let points = solve(&circuits, |_| {}).unwrap();
    for (circuit, point) in circuits.iter_mut().zip(points) {
        let point = point.unwrap();
        let batch = table_of(|run| write_operating_point(circuit, &point, run));
        let alone = table_of(|run| crate::run(circuit, &ohmic_device::AnalysisSpec::Op, run));
        for (batch, alone) in batch.iter().zip(&alone) {
            assert!((batch[0] - alone[0]).abs() <= 1e-6 * alone[0].abs(), "{batch:?} {alone:?}");
        }
    }
}

#[test]
fn hard_and_different_circuits_are_handed_back() {
    let mut guided = circuit(&[1.0], 0.0);
    guided.nodesets.push((Unknown(1), 0.5));
    let circuits = [
        guided,
        circuit(&[1.0], 0.0),
        circuit(&[1.0, 2.0], 0.0),
        circuit(&[5.0], 1e-14),
        circuit(&[], 0.0),
        circuit(&[2.0], 0.0),
    ];
    let points = solve(&circuits, |_| {}).unwrap();
    let solved: Vec<bool> = points.iter().map(Option::is_some).collect();
    assert_eq!(solved, [false, true, false, false, false, true]);
}

#[test]
fn circuits_that_do_not_fit_are_refused_with_the_reason() {
    let reason = |circuit: &Circuit| check_batch(circuit).unwrap_err().to_string();
    assert!(check_batch(&circuit(&[1.0; MAX_BATCH_EQUATIONS], 0.0)).is_ok());
    let large = reason(&circuit(&[1.0; MAX_BATCH_EQUATIONS + 1], 0.0));
    assert!(large.contains("65 equations; the limit is 64"), "{large}");
    let mut guided = circuit(&[1.0], 0.0);
    guided.nodesets.push((Unknown(1), 0.5));
    assert!(reason(&guided).contains("`.nodeset`"));
}

/// The device says that every answer is right, but none is.
#[test]
fn wrong_answers_are_found_whatever_the_device_claims() {
    let circuits = [circuit(&[1.0], 0.0), circuit(&[2.0], 0.0)];
    let wrong: [fn(&mut DenseAnswers); 4] = [
        |answers| answers.values.fill(0.0),
        |answers| answers.values.fill(1e-7),
        |answers| answers.values.fill(f64::NAN),
        |answers| answers.values.iter_mut().for_each(|v| *v = -*v),
    ];
    for spoil in wrong {
        let points = solve(&circuits, spoil).unwrap();
        assert!(points.iter().all(Option::is_none));
    }
}

#[test]
fn an_answer_the_device_could_not_verify_is_not_used() {
    let circuits = [circuit(&[1.0], 0.0), circuit(&[2.0], 0.0)];
    // The first circuit leaves after one step, and the second goes on alone.
    let one = |answers: &mut DenseAnswers| {
        if answers.solved.len() == 2 {
            answers.solved[0] = false;
        }
    };
    let points = solve(&circuits, one).unwrap();
    assert!(points[0].is_none() && points[1].is_some());
}

#[test]
fn a_device_that_loses_answers_fails_the_batch() {
    let circuits = [circuit(&[1.0], 0.0)];
    let error = solve(&circuits, |answers| answers.values.clear()).unwrap_err();
    assert!(error.to_string().contains("test device did not answer"), "{error}");
}

#[test]
fn cancelling_stops_the_batch() {
    let (circuit, cancel) = (circuit(&[1.0], 0.0), CancelToken::default());
    cancel.cancel();
    let result = solve_operating_points(&[&circuit], &Diagonal(|_: &mut DenseAnswers| {}), &cancel);
    assert!(matches!(result, Err(SimError::Cancelled)));
}
