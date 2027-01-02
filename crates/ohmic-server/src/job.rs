//! One simulation: what was asked, how far it is and what it has found.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ohmic_base::{BusSpec, CancelToken};
use ohmic_results::Table;
use ohmic_session::{FourierOutcome, Measurement, Save, Variation};
use serde::Serialize;
use tokio::sync::watch;

use crate::netlist::{Message, Request};

/// Locks even after a thread panicked while it held the lock. Everything
/// behind the locks of this crate is valid after each single change.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where a job is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    /// Waiting for a thread.
    Queued,
    Running,
    /// Every analysis succeeded.
    Done,
    /// Something failed. Results found before that are kept.
    Failed,
    /// The netlist has errors, so nothing ran.
    Invalid,
    /// A client asked to stop.
    Cancelled,
}

impl State {
    pub(crate) const fn is_over(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

/// Why a job was told to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Client,
    Time,
    Memory,
    Shutdown,
}

/// A table of results.
pub(crate) struct StoredTable {
    /// The position of its point in the sweep, from zero.
    pub(crate) point: usize,
    pub(crate) table: Arc<Table>,
    /// Whether no more rows will come.
    pub(crate) closed: bool,
}

/// One point of a sweep.
#[derive(Default)]
pub(crate) struct Point {
    pub(crate) variation: Variation,
    /// Why an analysis, or the whole point, failed.
    pub(crate) errors: Vec<Failure>,
    pub(crate) measurements: Vec<(&'static str, Measurement)>,
    pub(crate) fourier: Vec<FourierOutcome>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct Failure {
    /// Absent when the point could not run at all.
    pub(crate) analysis: Option<&'static str>,
    pub(crate) message: String,
}

/// A warning about results, with the first point and analysis that gave it.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Warning {
    /// `error` for a test in the circuit that has failed, otherwise `warning`.
    pub(crate) severity: &'static str,
    pub(crate) message: String,
    /// Counted from 1.
    pub(crate) point: usize,
    pub(crate) analysis: &'static str,
}

/// How far the job is.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Progress {
    /// Points of the sweep that are finished, and how many there are.
    pub(crate) points_done: usize,
    pub(crate) points: usize,
    pub(crate) analysis: Option<&'static str>,
    /// The part of the present analysis that is done, from 0 to 1.
    pub(crate) fraction: Option<f64>,
    /// What the simulator tries because plain iteration failed.
    pub(crate) fallback: Option<&'static str>,
}

/// What changes while a job runs.
pub(crate) struct Record {
    pub(crate) state: State,
    pub(crate) started: Option<Instant>,
    pub(crate) finished: Option<Instant>,
    pub(crate) title: String,
    pub(crate) error: Option<String>,
    pub(crate) messages: Vec<Message>,
    /// The Verilog-A sources that were read in the place of compiled models.
    pub(crate) notes: Vec<String>,
    pub(crate) progress: Progress,
    pub(crate) points: Vec<Point>,
    pub(crate) tables: Vec<StoredTable>,
    /// What the netlist asks to keep, which is the default selection.
    pub(crate) saves: Vec<Save>,
    /// The vectors at the pins of Verilog modules.
    pub(crate) buses: Vec<BusSpec>,
    /// What there is to know about the results, each only once.
    pub(crate) warnings: Vec<Warning>,
    /// What the models of devices wrote, up to a limit.
    pub(crate) texts: Vec<String>,
}

/// A job. The parts that never change can be read without a lock.
pub(crate) struct Job {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    pub(crate) analyses: Vec<String>,
    pub(crate) cancel: CancelToken,
    /// Numbers of results that count against the limits.
    pub(crate) reserved: AtomicUsize,
    created: SystemTime,
    pub(crate) submitted: Instant,
    /// Taken by the thread that runs the job.
    request: Mutex<Option<Request>>,
    stop: OnceLock<Stop>,
    record: Mutex<Record>,
    changed: watch::Sender<()>,
}

impl Job {
    pub(crate) fn new(
        id: String,
        name: Option<String>,
        analyses: Vec<String>,
        request: Request,
    ) -> Self {
        let record = Record {
            state: State::Queued,
            started: None,
            finished: None,
            title: String::new(),
            error: None,
            messages: Vec::new(),
            notes: Vec::new(),
            progress: Progress::default(),
            points: Vec::new(),
            tables: Vec::new(),
            saves: Vec::new(),
            buses: Vec::new(),
            warnings: Vec::new(),
            texts: Vec::new(),
        };
        Self {
            id,
            name,
            analyses,
            cancel: CancelToken::default(),
            reserved: AtomicUsize::new(0),
            created: SystemTime::now(),
            submitted: Instant::now(),
            request: Mutex::new(Some(request)),
            stop: OnceLock::new(),
            record: Mutex::new(record),
            changed: watch::Sender::new(()),
        }
    }

    /// Reads the record. Do not hold on to it: the simulation waits.
    pub(crate) fn read(&self) -> MutexGuard<'_, Record> {
        lock(&self.record)
    }

    /// Changes the record and wakes everyone who follows the job.
    pub(crate) fn update<T>(&self, change: impl FnOnce(&mut Record) -> T) -> T {
        let result = change(&mut self.read());
        self.changed.send_replace(());
        result
    }

    pub(crate) fn follow(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    pub(crate) fn take_request(&self) -> Option<Request> {
        lock(&self.request).take()
    }

    /// Asks the simulation to stop. The first reason counts.
    pub(crate) fn stop(&self, reason: Stop) {
        let _ = self.stop.set(reason);
        self.cancel.cancel();
    }

    pub(crate) fn stopped(&self) -> Option<Stop> {
        self.stop.get().copied()
    }

    /// Ends the job. A job ends only once.
    pub(crate) fn finish(&self, state: State, error: Option<String>) {
        drop(self.take_request());
        self.update(|record| {
            if record.state.is_over() {
                return;
            }
            (record.state, record.error) = (state, error);
            record.finished = Some(Instant::now());
            for stored in &mut record.tables {
                stored.closed = true;
            }
        });
    }

    pub(crate) fn reserved(&self) -> usize {
        self.reserved.load(Ordering::Relaxed)
    }

    /// The answer to a question about the state of the job.
    pub(crate) fn status(&self) -> Status {
        let record = self.read();
        let end = record.finished.unwrap_or_else(Instant::now);
        let started = record.started;
        let waited = started.unwrap_or(end).saturating_duration_since(self.submitted);
        let failure = |(index, point): (usize, &Point)| {
            let parameters = point.variation.values().collect();
            let errors = point.errors.clone();
            (!errors.is_empty()).then_some(PointFailure { point: index + 1, parameters, errors })
        };
        Status {
            id: self.id.clone(),
            name: self.name.clone(),
            state: record.state,
            error: record.error.clone(),
            title: record.title.clone(),
            created_at: self.created.duration_since(UNIX_EPOCH).map_or(0.0, |t| t.as_secs_f64()),
            waited_seconds: waited.as_secs_f64(),
            run_seconds: started.map(|at| end.saturating_duration_since(at).as_secs_f64()),
            progress: record.progress.clone(),
            diagnostics: record.messages.clone(),
            notes: record.notes.clone(),
            warnings: record.warnings.clone(),
            texts: record.texts.clone(),
            failures: record.points.iter().enumerate().filter_map(failure).collect(),
            tables: record.tables.len(),
        }
    }
}

/// The state of a job as a client sees it.
#[derive(Debug, Serialize)]
pub(crate) struct Status {
    id: String,
    name: Option<String>,
    pub(crate) state: State,
    error: Option<String>,
    title: String,
    created_at: f64,
    waited_seconds: f64,
    run_seconds: Option<f64>,
    progress: Progress,
    diagnostics: Vec<Message>,
    notes: Vec<String>,
    warnings: Vec<Warning>,
    texts: Vec<String>,
    failures: Vec<PointFailure>,
    tables: usize,
}

#[derive(Debug, Serialize)]
struct PointFailure {
    /// Counted from 1.
    point: usize,
    parameters: BTreeMap<String, f64>,
    errors: Vec<Failure>,
}
