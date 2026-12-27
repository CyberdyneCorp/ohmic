//! Sends the rows of a running analysis to the page, many at a time.

use std::collections::{BTreeMap, BTreeSet};

use ohmic_base::{BusSpec, SimError, SimResult};
use ohmic_results::{Bus, MemorySink, Part, ResultSink, Signal, Table, TableInfo};
use ohmic_session::Save;

use crate::currents::CurrentLog;
use crate::event::{BusInfo, Column, Event, Opening, VariableInfo};
use crate::run::Host;

/// Longest time in milliseconds that rows are held back.
pub(crate) const PATIENCE: f64 = 50.0;
/// Numbers after which rows are sent at once.
const BATCH: usize = 1 << 16;
/// What the description of a column counts for, in numbers.
const COLUMN_COST: usize = 8;

/// What all tables of one simulation share.
#[derive(Debug)]
pub(crate) struct Ledger {
    /// How many tables there are.
    pub(crate) tables: usize,
    /// How many more numbers the page takes.
    pub(crate) room: usize,
    /// How many there were at first, for messages.
    pub(crate) limit: usize,
    /// For each `.save` whether a table had it, or `None` before any table
    /// that it applies to.
    pub(crate) found: Vec<Option<bool>>,
    /// Whether the host refused an event, which ends the simulation. Any other
    /// error ends only one analysis.
    pub(crate) refused: bool,
}

impl Ledger {
    fn take(&mut self, count: usize) -> SimResult<()> {
        self.room = self.room.checked_sub(count).ok_or_else(|| {
            SimError::Request(format!(
                "the results have more than the {} numbers that this page allows; use a larger \
                 step, a shorter time or fewer points",
                self.limit
            ))
        })?;
        Ok(())
    }
}

/// For each column when it opens and closes.
type Openings = BTreeMap<usize, Vec<f64>>;

/// Turns the rows of one analysis into events.
pub(crate) struct PageSink<'a> {
    host: &'a dyn Host,
    ledger: &'a mut Ledger,
    saves: &'a [Save],
    buses: &'a [BusSpec],
    point: usize,
    analysis: usize,
    /// The columns, then the signals of `.save` that are no columns.
    signals: Vec<Signal>,
    waiting: Vec<Column>,
    /// Changes of open nodes that wait: when and which column.
    openings: Openings,
    /// The columns that are open now.
    open: BTreeSet<usize>,
    count: usize,
    sent: f64,
    is_open: bool,
    /// Keeps the tables too, when something must be computed from them.
    memory: Option<MemorySink>,
    /// The currents into the terminals, if the page asked for them.
    currents: Option<CurrentLog>,
}

impl<'a> PageSink<'a> {
    pub(crate) fn new(
        host: &'a dyn Host,
        ledger: &'a mut Ledger,
        (saves, buses): (&'a [Save], &'a [BusSpec]),
        (point, analysis): (usize, usize),
        keep: bool,
        currents: Option<CurrentLog>,
    ) -> Self {
        Self {
            host,
            ledger,
            saves,
            buses,
            point,
            analysis,
            signals: Vec::new(),
            waiting: Vec::new(),
            openings: BTreeMap::new(),
            open: BTreeSet::new(),
            count: 0,
            sent: host.now(),
            is_open: false,
            memory: keep.then(MemorySink::default),
            currents,
        }
    }

    /// Ends the last table, whether or not the analysis did, and returns the
    /// tables that were kept.
    pub(crate) fn finish(mut self) -> SimResult<Vec<Table>> {
        self.close(false)?;
        Ok(self.memory.map(MemorySink::into_tables).unwrap_or_default())
    }

    fn emit(&mut self, event: Event) -> SimResult<()> {
        let result = self.host.emit(event);
        self.ledger.refused |= result.is_err();
        result
    }

    /// Adds what `.save` asks for and is no column, and marks what is one.
    fn choose(&mut self, info: &TableInfo) -> Vec<VariableInfo> {
        let mut requested = vec![false; info.variables.len()];
        self.signals =
            (0..info.variables.len()).filter_map(|index| Signal::column(info, index)).collect();
        for (save, found) in self.saves.iter().zip(&mut self.ledger.found) {
            let name = save.signal.trim();
            if !save.applies_to(info.requested_as()) {
                continue;
            }
            if name.eq_ignore_ascii_case("all") {
                *found = Some(true);
                continue;
            }
            let signal = Signal::resolve(info, name).ok();
            *found = Some(signal.is_some() || *found == Some(true));
            let Some(signal) = signal else { continue };
            if let Some(index) = signal.as_column() {
                requested[index] = true;
            } else if !self.signals.contains(&signal) {
                self.signals.push(signal);
                requested.push(true);
            }
        }
        let both = self.signals.iter().zip(requested);
        both.map(|(signal, requested)| VariableInfo::new(&signal.variable, requested)).collect()
    }

    /// Whether a column has one real number for each row.
    fn is_real(&self, index: usize, info: &TableInfo) -> bool {
        !info.complex
            || (index == 0 && info.has_scale())
            || self.signals[index].part != Part::Native
    }

    fn flush(&mut self) -> SimResult<()> {
        self.sent = self.host.now();
        if !self.openings.is_empty() {
            let nodes = std::mem::take(&mut self.openings).into_iter();
            let nodes = nodes.map(|(column, times)| Opening { column, times }).collect();
            self.emit(Event::Openings { table: self.ledger.tables - 1, nodes })?;
        }
        if self.count == 0 {
            return Ok(());
        }
        let empty = |column: &Column| Column {
            real: Vec::new(),
            imaginary: column.imaginary.as_ref().map(|_| Vec::new()),
        };
        let next = self.waiting.iter().map(empty).collect();
        let columns = std::mem::replace(&mut self.waiting, next);
        let count = std::mem::take(&mut self.count);
        self.emit(Event::Rows { table: self.ledger.tables - 1, count, columns })
    }

    fn close(&mut self, complete: bool) -> SimResult<()> {
        if !std::mem::take(&mut self.is_open) {
            return Ok(());
        }
        self.flush()?;
        if let Some(event) = self.currents.as_mut().and_then(|log| log.take(self.ledger.tables - 1))
        {
            self.emit(event)?;
        }
        self.emit(Event::TableEnd { table: self.ledger.tables - 1, complete })
    }
}

impl ResultSink for PageSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.close(false)?;
        self.open.clear();
        let variables = self.choose(info);
        self.ledger.take(variables.len() * COLUMN_COST)?;
        let column = |index| Column {
            real: Vec::new(),
            imaginary: (!self.is_real(index, info)).then(Vec::new),
        };
        self.waiting = (0..variables.len()).map(column).collect();
        let has_scale = info.has_scale();
        let buses = Bus::known(self.buses, info).into_iter().map(|bus| BusInfo {
            name: bus.name,
            range: bus.range,
            bits: bus.columns.iter().map(|at| info.variables[*at].name.clone()).collect(),
        });
        let buses = buses.collect();
        self.emit(Event::Table {
            table: self.ledger.tables,
            point: self.point,
            analysis: self.analysis,
            name: info.analysis,
            complex: info.complex,
            has_scale,
            outer_sweeps: info.point_columns().saturating_sub(1),
            variables,
            buses,
        })?;
        self.ledger.tables += 1;
        self.is_open = true;
        self.memory.as_mut().map_or(Ok(()), |memory| memory.begin(info))
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        let mut size = 0;
        for (signal, column) in self.signals.iter().zip(&mut self.waiting) {
            let [real, imaginary] = signal.at(row);
            column.real.push(real);
            size += 1;
            if let Some(values) = &mut column.imaginary {
                values.push(imaginary);
                size += 1;
            }
        }
        self.count += 1;
        if let Err(full) = self.ledger.take(size) {
            self.flush()?;
            return Err(full);
        }
        if let Some(memory) = &mut self.memory {
            memory.row(row)?;
        }
        if self.count * size >= BATCH || self.host.now() - self.sent >= PATIENCE {
            self.flush()?;
        }
        Ok(())
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        let is_new = if is_open { self.open.insert(column) } else { self.open.remove(&column) };
        if is_new {
            self.ledger.take(1)?;
            self.openings.entry(column).or_default().push(at);
        }
        self.memory.as_mut().map_or(Ok(()), |memory| memory.opening(at, column, is_open))
    }

    fn terminal_currents(&mut self, at: f64, currents: &[f64]) -> SimResult<()> {
        if let Some(log) = &mut self.currents {
            log.add(at, currents);
        }
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        if let Some(memory) = &mut self.memory {
            memory.end()?;
        }
        self.close(true)
    }
}
