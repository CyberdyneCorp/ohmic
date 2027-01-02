//! Rows of a run while it computes them: for a function of the caller, for a file, or for both.

use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_results::{MemorySink, RawEncoding, RawWriter, ResultSink, TableInfo, TeeSink};
use ohmic_session::{BatchSettings, PointOutcome, SelectSink};

use crate::border::{Arena, Array, OhmicRows, RowTeller};
use crate::circuit::{Chosen, Circuit};
use crate::failure::{Failure, Outcome, Status};
use crate::request::only_point;
use crate::run::{Kept, Ran, Running, finished};
use crate::work::Meter;

/// The most numbers of a block, which is half a megabyte.
const MOST_NUMBERS: usize = 1 << 16;

/// Rows do not wait longer than this for others, as long as more of them come.
const PATIENCE: Duration = Duration::from_millis(50);

/// What to do with the rows.
#[derive(Default)]
pub(crate) struct Ways {
    pub(crate) teller: Option<RowTeller>,
    /// The most rows of a block, or 0.
    pub(crate) block: usize,
    pub(crate) raw: Option<(PathBuf, RawEncoding)>,
    /// Whether the results have no tables.
    pub(crate) discard: bool,
}

/// What there is to say about a table. The numbers are those of `ohmic.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum Event {
    Begin = 1,
    More = 2,
    End = 3,
}

/// News from the thread of the simulation.
pub(crate) struct News {
    event: Event,
    table: usize,
    /// Of a new table.
    info: Option<TableInfo>,
    first: usize,
    count: usize,
    values: Vec<f64>,
}

/// Collects rows to blocks for the thread of the caller.
struct Feed {
    sender: SyncSender<News>,
    /// The most rows of a block that the caller wants, and the numbers of a row.
    most: usize,
    width: usize,
    /// The number of the next table.
    tables: usize,
    first: usize,
    count: usize,
    values: Vec<f64>,
    sent: Instant,
}

impl Feed {
    fn new(sender: SyncSender<News>, block: usize) -> Self {
        let most = if block == 0 { usize::MAX } else { block };
        let (values, sent) = (Vec::new(), Instant::now());
        Self { sender, most, width: 1, tables: 0, first: 0, count: 0, values, sent }
    }

    fn send(&mut self, event: Event, info: Option<TableInfo>) -> SimResult<()> {
        let news = News {
            event,
            table: self.tables.saturating_sub(1),
            info,
            first: self.first,
            count: self.count,
            values: std::mem::take(&mut self.values),
        };
        self.first += self.count;
        self.count = 0;
        self.sent = Instant::now();
        // The other end listens until the run is over, unless it panicked.
        self.sender.send(news).map_err(|_| SimError::Cancelled)
    }

    fn flush(&mut self) -> SimResult<()> {
        if self.count == 0 { Ok(()) } else { self.send(Event::More, None) }
    }
}

impl ResultSink for Feed {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        // What is left of a table that did not end.
        self.flush()?;
        (self.first, self.width) = (0, info.row_len().max(1));
        self.tables += 1;
        self.send(Event::Begin, Some(info.clone()))
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        self.values.extend_from_slice(row);
        self.count += 1;
        let is_full = self.values.len() + self.width > MOST_NUMBERS || self.count >= self.most;
        if is_full || self.sent.elapsed() >= PATIENCE { self.flush() } else { Ok(()) }
    }

    fn end(&mut self) -> SimResult<()> {
        self.flush()?;
        self.send(Event::End, None)
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        // The rows before a failure. Nobody is left to hear of another one.
        let _ = self.flush();
    }
}

/// Passes news on to the function of the caller.
pub(crate) struct Teller {
    function: RowTeller,
    /// The texts about the present table.
    heading: Option<Heading>,
}

struct Heading {
    is_complex: bool,
    name: *const c_char,
    signals: Array<*const c_char>,
    units: Array<*const c_char>,
    _texts: Arena,
}

impl Heading {
    fn new(info: &TableInfo) -> Self {
        let mut texts = Arena::default();
        let names: Vec<_> = info.variables.iter().map(|signal| &signal.name).collect();
        let units: Vec<_> = info.variables.iter().map(|one| one.quantity.unit()).collect();
        Self {
            is_complex: info.complex,
            name: texts.text(info.analysis),
            signals: texts.texts(&names),
            units: texts.texts(&units),
            _texts: texts,
        }
    }
}

impl Teller {
    pub(crate) const fn new(function: RowTeller) -> Self {
        Self { function, heading: None }
    }

    /// Whether to stop.
    fn tell(&mut self, news: News) -> bool {
        if let Some(info) = &news.info {
            self.heading = Some(Heading::new(info));
        }
        let Some(heading) = &self.heading else { return false };
        let values = if news.values.is_empty() { std::ptr::null() } else { news.values.as_ptr() };
        self.function.tell(&OhmicRows {
            event: news.event as i32,
            is_complex: i32::from(heading.is_complex),
            table: news.table,
            name: heading.name,
            signals: heading.signals.0,
            units: heading.units.0,
            signal_count: heading.signals.1,
            first: news.first,
            count: news.count,
            values,
        })
    }
}

impl Circuit {
    /// Runs analyses without a sweep, and passes the rows on meanwhile.
    pub(crate) fn run_rows(
        &self,
        analyses: Option<&str>,
        running: &Running,
        ways: Ways,
    ) -> Outcome<Ran> {
        let Chosen { session, names, found } = self.chosen(analyses, &running.watch)?;
        let point = only_point(&session, &names)?;
        session.check_request(std::slice::from_ref(&point), &names)?;
        let analyses = session.selected(&names)?;
        running.watch.check()?;
        let mut raw = ways.raw.as_ref().map(|(path, form)| self.create(path, *form)).transpose()?;
        let mut memory = (!ways.discard).then(MemorySink::default);
        let cancel = CancelToken::default();
        let meter = Meter::new(1, analyses.len());
        let settings = BatchSettings {
            jobs: running.jobs(1, &analyses),
            analyses: &names,
            observer: &meter,
            ..BatchSettings::new(&cancel)
        };
        let saves = running.saves();
        let mut teller = ways.teller.map(Teller::new);
        let has_teller = teller.is_some();
        let tell = |news| teller.as_mut().is_some_and(|teller| teller.tell(news));
        let (outcome, missing, written) = running.watch.run_rows(
            &cancel,
            || meter.fraction(),
            tell,
            |sender| {
                let mut feed = has_teller.then(|| Feed::new(sender, ways.block));
                let mut sinks: Vec<&mut dyn ResultSink> = Vec::new();
                sinks.extend(raw.as_mut().map(|raw| raw as &mut dyn ResultSink));
                sinks.extend(memory.as_mut().map(|memory| memory as &mut dyn ResultSink));
                sinks.extend(feed.as_mut().map(|feed| feed as &mut dyn ResultSink));
                let mut sink = SelectSink::new(TeeSink::new(sinks), saves.clone());
                let outcome = session.run_point_into(&point, &settings, &mut sink)?;
                let (_, missing) = sink.into_parts();
                let written = raw.as_mut().map_or(Ok(()), RawWriter::finish);
                Ok((outcome, missing, written))
            },
        )?;
        let is_lost = |save: &&ohmic_session::Save| missing.iter().all(|one| one.contains(save));
        let lost = saves.iter().filter(is_lost).cloned().collect();
        let kept = Kept { saves, lost };
        let outcomes = vec![with_tables(outcome, memory)];
        let (results, failure) = finished((&self.found, found), &session, outcomes, kept, &cancel);
        let unwritten = written.err().map(|error| Failure::new(Status::File, error.to_string()));
        Ok((results, failure.or(unwritten)))
    }

    /// Creates a raw file, but not in place of a file that the circuit was read from.
    fn create(
        &self,
        path: &Path,
        encoding: RawEncoding,
    ) -> Outcome<RawWriter<std::io::BufWriter<std::fs::File>>> {
        let real = path.canonicalize().ok();
        let is_same = |file: &PathBuf| real.is_some() && file.canonicalize().ok() == real;
        if self.files.iter().any(is_same) {
            let message =
                format!("writing `{}` would destroy a file that was read", path.display());
            return Err(Failure::argument(message));
        }
        if path.metadata().is_ok_and(|found| !found.is_file()) {
            // The number of rows stands before them, so the writer has to go back.
            let message = format!("`{}` is no ordinary file", path.display());
            return Err(Failure::argument(message));
        }
        RawWriter::create(path, encoding)
            .map_err(|error| Failure::new(Status::File, format!("`{}`: {error}", path.display())))
    }
}

/// Puts the tables that were kept in memory in place of those that only have what `.meas` needs.
fn with_tables(mut outcome: PointOutcome, memory: Option<MemorySink>) -> PointOutcome {
    let mut tables = memory.map(MemorySink::into_tables).unwrap_or_default().into_iter();
    for analysis in &mut outcome.analyses {
        // Every table began in both places.
        analysis.tables = tables.by_ref().take(analysis.tables.len()).collect();
    }
    outcome
}
