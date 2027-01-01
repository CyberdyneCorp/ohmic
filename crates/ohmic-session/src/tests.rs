//! Tests on a hand-made circuit, which do not depend on the netlist compiler.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::{CancelToken, MatrixSlot, SourceId, Span, Unknown};
use ohmic_circuit::Step;
use ohmic_device::{
    Batch, Circuit, CircuitLayout, DeviceModel, EvalContext, Layout, Options, Ratings, Stamps,
};

use ohmic_results::MemorySink;

use super::*;

/// A current of 1 A into a node that this conductance connects to ground.
#[derive(Clone)]
struct Load {
    node: Unknown,
    slot: MatrixSlot,
    conductance: f64,
}

impl DeviceModel for Load {
    fn name(&self) -> &str {
        "load"
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        out.add_f(self.node, self.conductance * cx.at(self.node) - 1.0);
        out.add_g(self.slot, self.conductance);
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        if name == "g" {
            self.conductance = value;
        }
        Ok(name == "g")
    }
}

fn step(name: &str, values: &[f64]) -> Step {
    Step { target: StepTarget::Parameter(name.to_owned()), values: values.to_vec() }
}

/// Solves to `v(a) = 1 / g`, with `g` initially 0.5.
fn session(analyses: Vec<AnalysisSpec>, overrides: &[(&str, f64)]) -> Session {
    let mut layout = CircuitLayout::new();
    let node = layout.node("a");
    let slot = layout.entry(node, node);
    let load = Load { node, slot, conductance: 0.5 };
    let circuit = Circuit {
        title: "double".to_owned(),
        topology: layout.finish(),
        batches: vec![Box::new(Batch::<Load>(Vec::new())), Box::new(Batch(vec![load]))],
        options: Options::default(),
        nodesets: Vec::new(),
        initial_conditions: Vec::new(),
        events: None,
        detached: None,
        ratings: Ratings::default(),
        identity: 0,
    };
    let deck = Deck {
        circuit,
        main: Default::default(),
        elements: 0,
        analyses,
        measures: Vec::new(),
        saves: Vec::new(),
        derived: Vec::new(),
        cards: HashMap::new(),
        waveforms: HashMap::new(),
        buses: Vec::new(),
        sections: Vec::new(),
        changeable: ohmic_circuit::Changeable::default(),
        scale: 1.0,
        fourier: Vec::new(),
        steps: vec![step("r", &[1.0, 2.0]), step("c", &[5.0])],
        sweeps: Vec::new(),
        alterations: Vec::new(),
        parameters: HashMap::from([("r".to_owned(), 1.0), ("c".to_owned(), 5.0)]),
        dialect: crate::Dialect::Ngspice,
        uses_temperature: false,
        has_noise_sources: false,
        lines: std::collections::HashSet::new(),
        names: Vec::new(),
        stops_when_measured: false,
        functions: HashMap::new(),
        reduction: None,
        shown_seed: None,
        shows_usage: false,
        models: HashMap::new(),
    };
    let versions = Versions {
        altered: Vec::new(),
        analyses: deck.analyses.iter().map(AnalysisSpec::name).collect(),
    };
    let overrides = overrides.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect();
    let source = Arc::new((PathBuf::new(), "".into()));
    Session {
        deck: Arc::new(deck),
        source,
        parsed: Arc::default(),
        libraries: Arc::default(),
        overrides,
        changes: Changes::default(),
        only: None,
        versions: Arc::new(versions),
        context: LoadContext::default(),
        altered: Vec::new(),
        drives: Drives::default(),
    }
}

fn tran() -> AnalysisSpec {
    AnalysisSpec::Tran { step: 1e-3, stop: 1.0, start: 0.0, max_step: None, uic: false }
}

fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn conductance(value: f64) -> Variation {
    let (instance, parameter) = ("load".to_owned(), "g".to_owned());
    Variation {
        devices: vec![DeviceSetting { instance, parameter, value }],
        ..Variation::default()
    }
}

#[test]
fn analyses_are_chosen_by_name_in_netlist_order() {
    let session = session(vec![tran(), AnalysisSpec::Op], &[]);
    let chosen = |wanted: &[&str]| {
        let specs = session.selected(&names(wanted)).unwrap();
        specs.iter().map(AnalysisSpec::name).collect::<Vec<_>>()
    };
    assert_eq!(chosen(&[]), ["tran", "op"]);
    assert_eq!(chosen(&["op", "tran"]), ["tran", "op"]);
    assert_eq!(chosen(&["tran"]), ["tran"]);
    let message = session.selected(&names(&["ac"])).unwrap_err().to_string();
    assert!(message.contains(".ac"), "{message}");
}

#[test]
fn an_operating_point_needs_no_statement() {
    let without_op = session(vec![tran()], &[]);
    assert_eq!(without_op.selected(&names(&["op"])).unwrap(), [AnalysisSpec::Op]);
    assert!(session(Vec::new(), &[]).selected(&[]).is_err(), "nothing to do is an error");
}

#[test]
fn a_parameter_given_when_loading_is_not_stepped() {
    let labels = |session: Session| {
        session.step_points().unwrap().iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    assert_eq!(labels(session(Vec::new(), &[])), ["r=1, c=5", "r=2, c=5"]);
    assert_eq!(labels(session(Vec::new(), &[("r", 7.0)])), ["c=5"]);
}

#[test]
fn unknown_parameters_are_errors_before_anything_runs() {
    let session = session(vec![AnalysisSpec::Op], &[]);
    let points = [Variation::default(), Variation::of_parameters(vec![("rr".to_owned(), 1.0)])];
    let cancel = CancelToken::default();
    let result = session.run_points(&points, &BatchSettings::new(&cancel), |_| panic!("ran"));
    assert!(result.unwrap_err().to_string().contains("`rr`"));
}

#[test]
fn altering_a_missing_device_or_parameter_is_an_error() {
    let mut session = session(Vec::new(), &[]);
    let setting = |instance: &str, parameter: &str| DeviceSetting {
        instance: instance.to_owned(),
        parameter: parameter.to_owned(),
        value: 1.0,
    };
    session.alter(&setting("load", "g")).unwrap();
    assert!(session.alter(&setting("load", "x")).is_err());
    assert!(session.alter(&setting("r1", "g")).is_err());
}

#[test]
fn device_settings_change_one_point_and_not_the_session() {
    let session = session(vec![AnalysisSpec::Op], &[]);
    let points: Vec<Variation> = (1..=40).map(|g| conductance(f64::from(g))).collect();
    let cancel = CancelToken::default();
    let voltages = |jobs| {
        let settings = BatchSettings { jobs, ..BatchSettings::new(&cancel) };
        let mut voltages = Vec::new();
        session
            .run_points(&points, &settings, |outcome| {
                assert!(outcome.failure().is_none(), "{:?}", outcome.failure());
                voltages.push(outcome.analyses[0].tables[0].columns[0][0]);
                Ok(())
            })
            .unwrap();
        voltages
    };
    let serial = voltages(1);
    for (index, voltage) in serial.iter().enumerate() {
        // The engine may add its minimum conductance of 1e-12 to the node.
        assert!((voltage * (index + 1) as f64 - 1.0).abs() < 1e-9, "{index}: {voltage}");
    }
    assert_eq!(serial, voltages(4), "threads must not change a single bit");
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut ohmic_results::Silent, cancel: &cancel };
    session.clone().run(&AnalysisSpec::Op, &mut run).unwrap();
    assert!((sink.into_tables()[0].columns[0][0] - 2.0).abs() < 1e-9);
}

#[test]
fn a_point_shares_the_circuit_until_it_changes_it() {
    let session = session(vec![AnalysisSpec::Op], &[]);
    let (point, _) = session.at(&Variation::default());
    let mut point = point.unwrap();
    assert!(Arc::ptr_eq(&session.deck, &point.deck));
    let (instance, parameter) = ("load".to_owned(), "g".to_owned());
    point.alter(&DeviceSetting { instance, parameter, value: 2.0 }).unwrap();
    assert!(!Arc::ptr_eq(&session.deck, &point.deck));
}

#[test]
fn a_measurement_without_its_analysis_is_reported() {
    let mut session = session(vec![AnalysisSpec::Op], &[]);
    let span = Span::new(SourceId(0), 3, 9);
    Arc::make_mut(&mut session.deck).measures = vec![("tran peak max v(a)".to_owned(), span)];
    let found = session.check_measures();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].code, found[0].span), ("W0901", span));
    Arc::make_mut(&mut session.deck).analyses.push(tran());
    assert!(session.check_measures().is_empty());
}

#[test]
fn malformed_measurements_are_found_without_data() {
    let mut session = session(vec![tran()], &[]);
    let place = |start| Span::new(SourceId(0), start, start + 1);
    let add = |text: &str, start| (text.to_owned(), place(start));
    Arc::make_mut(&mut session.deck).measures =
        vec![add("tran m avg v(a) from=0 to=5", 0), add("tran peak maximum v(a)", 1)];
    let found = session.check_measures();
    assert_eq!(found.iter().map(|d| d.span).collect::<Vec<_>>(), [place(1)], "{found:?}");
}

/// Solves systems of one equation, and cancels the run in the first batch that
/// it gets after a delivery.
struct Interrupted {
    delivered: AtomicUsize,
    cancel: CancelToken,
}

impl DenseSolver for Interrupted {
    fn device(&self) -> &str {
        "test device"
    }

    fn solve(
        &self,
        size: usize,
        matrices: Vec<f64>,
        right_sides: Vec<f64>,
        cancel: &CancelToken,
    ) -> SimResult<DenseAnswers> {
        assert_eq!(size, 1);
        if self.delivered.load(Ordering::Relaxed) > 0 {
            self.cancel.cancel();
        }
        cancel.check()?;
        let values: Vec<f64> = right_sides.iter().zip(&matrices).map(|(b, a)| b / a).collect();
        Ok(DenseAnswers { solved: vec![true; values.len()], values })
    }
}

/// The guide names the 4096 points that an interruption can lose.
#[test]
fn cancelling_loses_no_more_than_the_batch_in_progress() {
    let session = session(vec![AnalysisSpec::Op], &[]);
    let points: Vec<Variation> = (1..=10_000).map(|g| conductance(f64::from(g))).collect();
    let cancel = CancelToken::default();
    let solver = Interrupted { delivered: AtomicUsize::new(0), cancel: cancel.clone() };
    let settings = BatchSettings { solver: Some(&solver), ..BatchSettings::new(&cancel) };
    let mut finished = Vec::new();
    session
        .run_points(&points, &settings, |outcome| {
            assert_eq!(outcome.index, solver.delivered.fetch_add(1, Ordering::Relaxed));
            match outcome.failure() {
                None => {
                    assert_eq!(outcome.analyses[0].device.as_deref(), Some("test device"));
                    finished.push(outcome.index);
                }
                Some(error) => assert!(matches!(error, SimError::Cancelled), "{error}"),
            }
            Ok(())
        })
        .unwrap();
    assert!(finished.into_iter().eq(0..4096), "the first batch is kept, the second is lost");
    assert_eq!(solver.delivered.into_inner(), points.len(), "every point is accounted for");
}
