//! `.option autostop`: ends a transient analysis once it has all measurements.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ohmic_base::{Dialect, SimResult, Span};
use ohmic_circuit::Deck;
use ohmic_measure::{Functions, Measurement, Names};
use ohmic_results::{ResultSink, TableInfo};

use crate::keep::{self, KeepSink};

/// Points between a complete set of measurements and the look that confirms it.
const CONFIRMING: usize = 3;

/// The measurements of an analysis under way.
pub(crate) struct Watcher {
    measures: Vec<(String, Span)>,
    parameters: HashMap<String, f64>,
    functions: Functions,
    dialect: Dialect,
    seen: Mutex<Seen>,
}

struct Seen {
    kept: KeepSink,
    rows: usize,
    /// At how many points to look again. Each look reads all points so far, so they get rarer.
    next: usize,
    found: Option<Vec<Measurement>>,
}

impl Watcher {
    /// `None` if the netlist does not ask for it, or wants results of the whole time.
    pub(crate) fn new(deck: &Deck) -> Option<Self> {
        let kept = KeepSink::new(Some(keep::Names::of_measures(deck)));
        let needs_all = !deck.fourier.is_empty() || deck.has_losses() || deck.has_ratings();
        (deck.stops_when_measured && !needs_all).then(|| Self {
            measures: deck.measures.clone(),
            parameters: deck.parameters.clone(),
            functions: deck.functions.clone(),
            dialect: deck.dialect,
            seen: Mutex::new(Seen { kept, rows: 0, next: CONFIRMING, found: None }),
        })
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether everything is measured, so that more points would change nothing.
    pub(crate) fn is_done(&self) -> bool {
        let seen = &mut *self.seen();
        if seen.rows < seen.next {
            return false;
        }
        let Some(table) = seen.kept.latest() else { return false };
        let Self { parameters, functions, dialect, .. } = self;
        let names = Names { parameters, functions, dialect: *dialect };
        let found = ohmic_measure::finished(&self.measures, table, names);
        let wait = if found.is_some() { CONFIRMING } else { CONFIRMING.max(seen.rows / 50) };
        seen.next = seen.rows + wait;
        let is_confirmed = found.is_some() && seen.found == found;
        seen.found = found;
        is_confirmed
    }

    /// Passes results on to `inner` and keeps what the measurements read.
    pub(crate) fn sink<'a>(&'a self, inner: &'a mut dyn ResultSink) -> WatchedSink<'a> {
        WatchedSink { inner, watcher: self }
    }
}

pub(crate) struct WatchedSink<'a> {
    inner: &'a mut dyn ResultSink,
    watcher: &'a Watcher,
}

impl ResultSink for WatchedSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.watcher.seen().kept.begin(info)?;
        self.inner.begin(info)
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let mut seen = self.watcher.seen();
        seen.rows += 1;
        seen.kept.row(row)?;
        drop(seen);
        self.inner.row(row)
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        self.inner.terminal_currents(at, currents)
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        self.inner.opening(at, column, is_open)
    }

    fn end(&mut self) -> SimResult<()> {
        self.inner.end()
    }
}
