//! A transient analysis that a program runs in slices, beside its own work.

use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::AnalysisSpec;
use ohmic_results::{MemorySink, Openings, Run, Signal, Table, TableInfo};
use ohmic_session::{PausedTransient, Pauses, Session};

use crate::circuit::Circuit;
use crate::failure::{Failure, Outcome, Status};
use crate::messages::Messages;
use crate::request::only_point;
use crate::results::{Analysis, Notes, Point, Results};
use crate::threads::sharing;
use crate::work::Watch;

/// One analysis. Only one thread at a time can use it, and a second one does not wait.
pub(crate) struct Live(Mutex<State>);

struct State {
    session: Session,
    analysis: AnalysisSpec,
    stage: Stage,
    /// The columns of `row`, which has the present values.
    info: TableInfo,
    row: Vec<f64>,
}

enum Stage {
    New,
    Waits(Box<PausedTransient>),
    /// At the stop time, or after a failure.
    Ended,
}

impl State {
    /// Runs a slice, and returns its rows.
    fn go_on(
        &mut self,
        until: f64,
        notes: &mut ohmic_results::Notes,
        cancel: &CancelToken,
    ) -> SimResult<Vec<Table>> {
        let mut sink = MemorySink::default();
        let mut run = Run { sink: &mut sink, observer: notes, cancel };
        let mut pauses = Pauses { until: Some(until), ..Pauses::default() };
        let Self { session, analysis, .. } = self;
        let paused = match std::mem::replace(&mut self.stage, Stage::Ended) {
            Stage::New => session.begin_transient(analysis, &mut pauses, &mut run)?,
            Stage::Waits(paused) => {
                session.resume_transient(analysis, (*paused, false), &mut pauses, &mut run)?
            }
            Stage::Ended => None,
        };
        let tables = sink.into_tables();
        if let Some(paused) = paused {
            self.row = self.session.last_row(&paused);
            self.stage = Stage::Waits(Box::new(paused));
        } else if let Some(table) = tables.last().filter(|table| table.rows() > 0) {
            self.info = table.info.clone();
            self.row = table.columns.iter().filter_map(|column| column.last().copied()).collect();
        }
        Ok(tables)
    }
}

impl Circuit {
    /// Computes the operating point at time zero, and waits there. The results have this one row.
    pub(crate) fn live(&self, tran: Option<&str>, watch: &Watch) -> Outcome<(Live, Results)> {
        let chosen = self.chosen(Some(tran.unwrap_or("tran")), watch)?;
        only_point(&chosen.session, &chosen.names)?;
        let analyses = chosen.session.selected(&chosen.names)?;
        let [analysis @ AnalysisSpec::Tran { .. }] = &analyses[..] else {
            return Err(Failure::argument("a live analysis is one `.tran`"));
        };
        let session = Session::clone(&chosen.session);
        let info = session.transient_table();
        let analysis = analysis.clone();
        let live =
            Live(Mutex::new(State { session, analysis, stage: Stage::New, info, row: Vec::new() }));
        let mut results = live.go_on(0.0, watch)?;
        let mut list = chosen.found;
        list.extend(results.messages.list.iter().cloned());
        results.messages = Arc::new(Messages::new(list));
        Ok((live, results))
    }
}

impl Live {
    fn state(&self) -> Outcome<MutexGuard<'_, State>> {
        match self.0.try_lock() {
            Ok(state) => Ok(state),
            // A panic left the analysis ended, which is a good state.
            Err(TryLockError::Poisoned(state)) => Ok(state.into_inner()),
            Err(TryLockError::WouldBlock) => {
                Err(Failure::new(Status::Busy, "another thread is using the live analysis"))
            }
        }
    }

    /// Goes on until exactly this time, and returns the rows of this slice.
    pub(crate) fn go_on(&self, until: f64, watch: &Watch) -> Outcome<Results> {
        if !until.is_finite() {
            return Err(Failure::argument(format!("the time must be finite, but it is {until}")));
        }
        let mut state = self.state()?;
        if matches!(state.stage, Stage::Ended) {
            return Err(Failure::argument("the live analysis has ended"));
        }
        let cancel = CancelToken::default();
        let mut notes = ohmic_results::Notes::default();
        let present = &mut *state;
        let shares_work = present.session.shares_work();
        let tables = watch.run(&cancel, || {
            let mut slice = || present.go_on(until, &mut notes, &cancel);
            // A small circuit has no use for other threads, and starting them takes time.
            Ok(if shares_work { sharing(slice)?? } else { slice()? })
        })?;
        let mut table = tables.into_iter().last().unwrap_or_else(|| Table {
            info: state.info.clone(),
            columns: vec![Vec::new(); state.info.variables.len()],
            complete: false,
            openings: Openings::default(),
        });
        // A slice has an end of its own, but the analysis goes on.
        table.complete = matches!(state.stage, Stage::Ended);
        let mut list = Notes::new(&[], Vec::new());
        list.warn("tran", &notes.warnings.0);
        let analysis = Analysis {
            name: state.analysis.name(),
            tables: vec![table],
            sweeps: Vec::new(),
            measurements: Vec::new(),
            fourier: Vec::new(),
            written: notes.texts,
            error: None,
        };
        let point = Point {
            values: Vec::new(),
            name: None,
            error: None,
            analyses: vec![analysis],
            origin: None,
        };
        let messages = Arc::new(Messages::new(list.list));
        Ok(Results { points: vec![point], messages, ..Results::default() })
    }

    /// Lets a source follow these times and values, with straight lines between them.
    pub(crate) fn drive(&self, source: &str, points: &[(f64, f64)]) -> Outcome<()> {
        Ok(self.state()?.session.drive(&source.trim().to_lowercase(), points)?)
    }

    /// Changes the resistance in series with a source. Infinity disconnects it.
    pub(crate) fn set_resistance(&self, source: &str, ohms: f64) -> Outcome<()> {
        if ohms.is_nan() || ohms < 0.0 {
            let message = format!("a resistance is 0, positive or infinite, but this is {ohms}");
            return Err(Failure::argument(message));
        }
        Ok(self.state()?.session.set_resistance(&source.trim().to_lowercase(), ohms)?)
    }

    pub(crate) fn time(&self) -> Outcome<f64> {
        Ok(self.state()?.row.first().copied().unwrap_or(0.0))
    }

    pub(crate) fn has_ended(&self) -> Outcome<bool> {
        Ok(matches!(self.state()?.stage, Stage::Ended))
    }

    /// The present value of a signal.
    pub(crate) fn value(&self, signal: &str) -> Outcome<f64> {
        let state = self.state()?;
        let signal = Signal::resolve(&state.info, signal).map_err(Failure::not_found)?;
        Ok(signal.at(&state.row)[0])
    }
}
