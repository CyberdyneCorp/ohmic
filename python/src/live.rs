//! The class `Live`: a transient analysis that Python runs in slices.

use std::sync::{Mutex, MutexGuard};

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::AnalysisSpec;
use ohmic_results::{MemorySink, Notes, Openings, Run, Signal, TableInfo};
use ohmic_session::{PausedTransient, Pauses, Session};
use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;

use crate::errors::{refused, warn_failure, warn_simulation};
use crate::table::Table;
use crate::task;
use crate::values::Number;

/// A transient analysis that runs beside your program, one slice of time after the other.
///
/// Circuit.live() begins one, and it waits at time zero. Before each go_on(), drive() says what the
/// sources written with external do, and afterwards live['v(out)'] is the present value of a signal,
/// with the names of a Table.
#[pyclass(frozen, module = "ohmic")]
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
        notes: &mut Notes,
        cancel: &CancelToken,
    ) -> SimResult<Vec<ohmic_results::Table>> {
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

#[pymethods]
impl Live {
    /// The present time in seconds.
    #[getter]
    fn time(&self) -> PyResult<f64> {
        Ok(self.state()?.row.first().copied().unwrap_or(0.0))
    }

    /// Whether the analysis has ended: at its stop time, or because a slice failed or was stopped.
    #[getter]
    fn ended(&self) -> PyResult<bool> {
        Ok(matches!(self.state()?.stage, Stage::Ended))
    }

    /// Let a source written with external follow these pairs of time and value.
    ///
    /// Between them are straight lines, and two values at one time are a jump. They replace what
    /// the source was told for the time from the first of them on, and it keeps the last value.
    fn drive(&self, source: &str, points: Vec<(Number, Number)>) -> PyResult<()> {
        let points: Vec<_> =
            points.into_iter().map(|(Number(time), Number(value))| (time, value)).collect();
        let mut state = self.state()?;
        state.session.drive(&source.to_lowercase(), &points).map_err(|error| refused(&error))
    }

    /// Change the resistance in series with a voltage source written with external.
    ///
    /// math.inf disconnects the source.
    fn set_resistance(&self, source: &str, ohms: &Bound<'_, PyAny>) -> PyResult<()> {
        let is_open = ohms.extract::<f64>().is_ok_and(|ohms| ohms == f64::INFINITY);
        let ohms = if is_open { f64::INFINITY } else { ohms.extract::<Number>()?.0 };
        let mut state = self.state()?;
        let changed = state.session.set_resistance(&source.to_lowercase(), ohms);
        changed.map_err(|error| refused(&error))
    }

    /// Go on until a time in seconds, and return the rows of this slice.
    ///
    /// The last row is at exactly this time, or at the stop time if that comes first. A time that
    /// has passed adds no rows. Only the last slice is complete: it reaches the stop time.
    fn go_on(&self, py: Python<'_>, until: Number) -> PyResult<Table> {
        let mut state = self.state()?;
        if matches!(state.stage, Stage::Ended) {
            return Err(PyValueError::new_err("the analysis has ended"));
        }
        let cancel = CancelToken::default();
        let mut notes = Notes::default();
        let present = &mut *state;
        let tables = task::run(py, &cancel, || present.go_on(until.0, &mut notes, &cancel))?;
        for warning in &notes.warnings.0 {
            let warn = if warning.is_failure() { warn_failure } else { warn_simulation };
            warn(py, &format!("tran: {warning}"))?;
        }
        let table = tables.map_err(|error| refused(&error))?.pop();
        let mut table = table.unwrap_or_else(|| ohmic_results::Table {
            info: state.info.clone(),
            columns: vec![Vec::new(); state.info.variables.len()],
            complete: false,
            openings: Openings::default(),
        });
        // A slice has an end of its own, but the analysis goes on.
        table.complete = matches!(state.stage, Stage::Ended);
        let vectors = state.session.deck().buses.as_slice().into();
        Table::new(py, table, &state.analysis, None, vectors)
    }

    fn __getitem__(&self, signal: &str) -> PyResult<f64> {
        let state = self.state()?;
        let signal = Signal::resolve(&state.info, signal).map_err(PyKeyError::new_err)?;
        Ok(signal.at(&state.row)[0])
    }

    fn __repr__(&self) -> PyResult<String> {
        let end = if self.ended()? { ", ended" } else { "" };
        Ok(format!("<Live at {:e} s{end}>", self.time()?))
    }
}

impl Live {
    /// Computes the operating point at time zero.
    pub(crate) fn begin(py: Python<'_>, session: Session) -> PyResult<Self> {
        let Some(analysis) = session.analyses().first().cloned() else {
            return Err(PyValueError::new_err("there is no analysis"));
        };
        let info = session.transient_table();
        let state = State { session, analysis, stage: Stage::New, info, row: Vec::new() };
        let live = Self(Mutex::new(state));
        live.go_on(py, Number(0.0))?;
        Ok(live)
    }

    /// Never waits for another thread, which may need the interpreter to finish.
    fn state(&self) -> PyResult<MutexGuard<'_, State>> {
        self.0
            .try_lock()
            .map_err(|_| PyRuntimeError::new_err("another thread is using the analysis"))
    }
}
