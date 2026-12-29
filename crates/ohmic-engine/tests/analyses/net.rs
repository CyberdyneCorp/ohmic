//! Builds circuits and runs them.

use ohmic_base::{CancelToken, SimError, SimWarning, Unknown};
use ohmic_device::{
    AnalysisSpec, Batch, Circuit, CircuitLayout, DeviceBatch, DeviceModel, FrequencySweep, Options,
    Ratings, SweepScale,
};
use ohmic_results::{MemorySink, Observer, Progress, Run, Table, Work};

/// A circuit under construction.
#[derive(Default)]
pub(crate) struct Net {
    pub(crate) layout: CircuitLayout,
    pub(crate) options: Options,
    batches: Vec<Box<dyn DeviceBatch>>,
    nodesets: Vec<(Unknown, f64)>,
    initial_conditions: Vec<(Unknown, f64)>,
}

impl Net {
    pub(crate) fn add(&mut self, device: impl DeviceModel) -> &mut Self {
        self.batches.push(Box::new(Batch(vec![device])));
        self
    }

    pub(crate) fn nodes<const N: usize>(&mut self, names: [&str; N]) -> [Unknown; N] {
        names.map(|name| self.layout.node(name))
    }

    pub(crate) fn nodeset(&mut self, node: &str, voltage: f64) -> &mut Self {
        self.nodesets.push((self.layout.node(node), voltage));
        self
    }

    pub(crate) fn initial(&mut self, node: &str, voltage: f64) -> &mut Self {
        self.initial_conditions.push((self.layout.node(node), voltage));
        self
    }

    pub(crate) fn build(&self) -> Circuit {
        Circuit {
            title: "test circuit".to_owned(),
            topology: self.layout.clone().finish(),
            batches: self.batches.clone(),
            options: self.options.clone(),
            nodesets: self.nodesets.clone(),
            initial_conditions: self.initial_conditions.clone(),
            events: None,
            detached: None,
            ratings: Ratings::default(),
            identity: 0,
        }
    }

    pub(crate) fn run(&self, spec: &AnalysisSpec) -> Outcome {
        simulate(&mut self.build(), spec, &CancelToken::default())
    }

    /// Runs an analysis that has to succeed.
    pub(crate) fn table(&self, spec: &AnalysisSpec) -> Table {
        let outcome = self.run(spec);
        outcome.result.unwrap();
        outcome.table.unwrap()
    }
}

/// Everything a run produced.
#[derive(Debug)]
pub(crate) struct Outcome {
    pub(crate) result: Result<(), SimError>,
    pub(crate) table: Option<Table>,
    /// The totals that follow the densities of `.noise`.
    pub(crate) integrated: Option<Table>,
    pub(crate) fallbacks: Vec<&'static str>,
    pub(crate) fractions: Vec<f64>,
    pub(crate) work: Option<Work>,
    pub(crate) warnings: Vec<SimWarning>,
}

#[derive(Default)]
struct Recorder {
    fallbacks: Vec<&'static str>,
    fractions: Vec<f64>,
    work: Option<Work>,
    warnings: Vec<SimWarning>,
}

impl Observer for Recorder {
    fn progress(&mut self, progress: &Progress) {
        match progress {
            Progress::Fraction(fraction) => self.fractions.push(*fraction),
            Progress::Fallback(name) => self.fallbacks.push(name),
            Progress::Finished(work) => self.work = Some(*work),
            _ => {}
        }
    }

    fn warning(&mut self, warning: &SimWarning) {
        self.warnings.push(warning.clone());
    }
}

pub(crate) fn simulate(
    circuit: &mut Circuit,
    spec: &AnalysisSpec,
    cancel: &CancelToken,
) -> Outcome {
    let mut sink = MemorySink::default();
    let mut recorder = Recorder::default();
    let mut run = Run { sink: &mut sink, observer: &mut recorder, cancel };
    let result = ohmic_engine::run(circuit, spec, &mut run);
    let mut tables = sink.into_tables().into_iter();
    let (table, integrated) = (tables.next(), tables.next());
    assert!(tables.next().is_none(), "more than two tables");
    Outcome {
        result,
        table,
        integrated,
        fallbacks: recorder.fallbacks,
        fractions: recorder.fractions,
        work: recorder.work,
        warnings: recorder.warnings,
    }
}

/// The column with this name.
pub(crate) fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[index.unwrap_or_else(|| panic!("no column {name}"))]
}

pub(crate) fn tran(step: f64, stop: f64) -> AnalysisSpec {
    AnalysisSpec::Tran { step, stop, start: 0.0, max_step: None, uic: false }
}

pub(crate) fn tran_uic(step: f64, stop: f64) -> AnalysisSpec {
    AnalysisSpec::Tran { step, stop, start: 0.0, max_step: None, uic: true }
}

pub(crate) fn decades(points: u32, start: f64, stop: f64) -> FrequencySweep {
    FrequencySweep { scale: SweepScale::Decade, points, start, stop }
}

#[track_caller]
pub(crate) fn assert_close(actual: f64, expected: f64, relative: f64) {
    let allowed = relative * expected.abs().max(f64::MIN_POSITIVE);
    assert!((actual - expected).abs() <= allowed, "{actual:e} is not {expected:e}");
}
