//! Runs jobs, one at a time on each worker thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ohmic_base::{Severity, SimError, SimResult, SimWarning};
use ohmic_results::{Observer, Openings, Progress, ResultSink, Run, Table, TableInfo};
use ohmic_session::{Session, Variation};

use crate::job::{Failure, Job, Point, State, Stop, StoredTable, Warning};
use crate::store::{Full, Store};

/// Numbers that are collected before they are added to the record.
const BATCH: usize = 8192;
/// Longest time that rows are held back, so that followers see them grow.
const PATIENCE: Duration = Duration::from_millis(50);
/// Shortest time between two reports of progress.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(50);

/// Takes jobs until the server closes.
pub(crate) fn work(store: &Store) {
    while let Some(job) = store.next() {
        let (state, error) = contain(|| run(store, &job));
        job.finish(state, error);
        store.settle(&job);
    }
}

/// A mistake in the simulator must end its job and nothing else.
fn contain(run: impl FnOnce() -> (State, Option<String>)) -> (State, Option<String>) {
    catch_unwind(AssertUnwindSafe(run))
        .unwrap_or_else(|_| (State::Failed, Some("the simulator failed; this is a bug".to_owned())))
}

/// Runs a job and says how it ended.
fn run(store: &Store, job: &Arc<Job>) -> (State, Option<String>) {
    job.update(|record| {
        record.state = State::Running;
        record.started = Some(Instant::now());
    });
    let Some(request) = job.take_request() else {
        return (State::Failed, Some("the job has no netlist".to_owned()));
    };
    let compiled = request.compile(&store.limits, &job.cancel);
    job.update(|record| (record.messages, record.notes) = (compiled.messages, compiled.notes));
    if let Some(end) = stopped(store, job) {
        return end;
    }
    let Some(session) = compiled.session else {
        return (State::Invalid, Some("the netlist has errors".to_owned()));
    };
    let outcome = run_points(store, job, &session);
    if let Some(end) = stopped(store, job) {
        return end;
    }
    match outcome {
        Err(error) => (State::Failed, Some(error.to_string())),
        Ok(()) if job.read().points.iter().any(|point| !point.errors.is_empty()) => {
            (State::Failed, Some("an analysis failed; see `failures`".to_owned()))
        }
        Ok(()) => (State::Done, None),
    }
}

/// How the job ends if somebody or something stopped it.
fn stopped(store: &Store, job: &Job) -> Option<(State, Option<String>)> {
    let limits = &store.limits;
    Some(match job.stopped()? {
        Stop::Client => (State::Cancelled, None),
        Stop::Shutdown => (State::Cancelled, Some("the server is shutting down".to_owned())),
        Stop::Time => {
            let seconds = limits.run_time.as_secs_f64();
            (State::Failed, Some(format!("the job took longer than the {seconds} s allowed")))
        }
        Stop::Memory => {
            let message = "the results are larger than the server allows; save fewer points or \
                           split the job";
            (State::Failed, Some(message.to_owned()))
        }
    })
}

fn run_points(store: &Store, job: &Arc<Job>, session: &Session) -> SimResult<()> {
    let mut points = session.step_points()?;
    session.check_request(&points, &job.analyses)?;
    session.retain_needed(&mut points, &job.analyses)?;
    job.update(|record| {
        record.title.clone_from(&session.deck().circuit.title);
        record.saves.clone_from(&session.deck().saves);
        record.buses.clone_from(&session.deck().buses);
        record.progress.points = points.len();
    });
    for (index, variation) in points.iter().enumerate() {
        job.cancel.check()?;
        job.update(|record| {
            record.points.push(Point { variation: variation.clone(), ..Point::default() });
        });
        if let Err(error) = run_point(store, job, session, index, variation) {
            job.cancel.check()?;
            fail(job, index, None, &error);
        }
        job.update(|record| record.progress.points_done = index + 1);
    }
    Ok(())
}

fn fail(job: &Job, point: usize, analysis: Option<&'static str>, error: &SimError) {
    let failure = Failure { analysis, message: error.to_string() };
    job.update(|record| record.points[point].errors.push(failure));
}

/// Runs the analyses at one point. One that fails does not stop the others.
fn run_point(
    store: &Store,
    job: &Arc<Job>,
    session: &Session,
    point: usize,
    variation: &Variation,
) -> SimResult<()> {
    let (session, loaded) = session.at(variation);
    let mut session = session.map_err(|error| {
        let loaded = loaded.iter().flat_map(|loaded| &loaded.diagnostics);
        let first = loaded.clone().find(|found| found.severity == Severity::Error);
        first.map_or(error, |found| SimError::Request(found.message.clone()))
    })?;
    for spec in session.selected(&job.analyses)? {
        job.cancel.check()?;
        let analysis = spec.name();
        job.update(|record| {
            let progress = &mut record.progress;
            progress.analysis = Some(analysis);
            (progress.fraction, progress.fallback) = (None, None);
        });
        let first = job.read().tables.len();
        let mut sink = JobSink::new(store, job, point);
        let mut observer = Watcher { job, point, analysis, reported: Instant::now() };
        let mut run = Run { sink: &mut sink, observer: &mut observer, cancel: &job.cancel };
        let result = session.run(&spec, &mut run).and(sink.close());
        if let Err(error) = result {
            job.cancel.check()?;
            fail(job, point, Some(analysis), &error);
        }
        let tables: Vec<Arc<Table>> =
            job.read().tables[first..].iter().map(|stored| stored.table.clone()).collect();
        let measurements = session.measure(&tables).0;
        let complete = tables.iter().filter(|table| table.complete);
        let fourier: Vec<_> = complete.flat_map(|table| session.fourier(table)).collect();
        job.update(|record| {
            let point = &mut record.points[point];
            point.measurements.extend(measurements.into_iter().map(|found| (analysis, found)));
            point.fourier.extend(fourier);
        });
    }
    Ok(())
}

/// Texts of models that a job keeps.
const MOST_TEXTS: usize = 200;

/// Passes progress on, but not at every time step, and warnings.
struct Watcher<'a> {
    job: &'a Job,
    point: usize,
    analysis: &'static str,
    reported: Instant,
}

impl Observer for Watcher<'_> {
    fn progress(&mut self, news: &Progress) {
        match news {
            Progress::Fraction(fraction) if self.reported.elapsed() >= PROGRESS_INTERVAL => {
                self.reported = Instant::now();
                self.job.update(|record| record.progress.fraction = Some(*fraction));
            }
            Progress::Fallback(name) => {
                self.job.update(|record| record.progress.fallback = Some(name));
            }
            Progress::Text(text) => self.job.update(|record| match record.texts.len() {
                ..MOST_TEXTS => record.texts.push(text.clone()),
                MOST_TEXTS => record.texts.push("there are more texts, which are left out".into()),
                _ => {}
            }),
            _ => {}
        }
    }

    fn warning(&mut self, warning: &SimWarning) {
        let message = warning.to_string();
        let severity = if warning.is_failure() { "error" } else { "warning" };
        self.job.update(|record| {
            // Every point of a sweep may repeat it.
            if record.warnings.iter().all(|known| known.message != message) {
                let (point, analysis) = (self.point + 1, self.analysis);
                record.warnings.push(Warning { severity, message, point, analysis });
            }
        });
    }
}

/// Adds rows to the record of a job, many at a time.
struct JobSink<'a> {
    store: &'a Store,
    job: &'a Job,
    point: usize,
    /// Numbers in a row of the open table. Zero means that none is open.
    width: usize,
    rows: Vec<f64>,
    added: Instant,
}

impl<'a> JobSink<'a> {
    fn new(store: &'a Store, job: &'a Job, point: usize) -> Self {
        Self { store, job, point, width: 0, rows: Vec::new(), added: Instant::now() }
    }

    fn reserve(&self, count: usize) -> SimResult<()> {
        self.store.reserve(self.job, count).map_err(|full| {
            self.job.stop(Stop::Memory);
            SimError::Request(match full {
                Full::Job => "the results are too large for one job".to_owned(),
                Full::Server => "the server has no more room for results".to_owned(),
            })
        })
    }

    /// Moves the collected rows into the record.
    fn flush(&mut self) -> SimResult<()> {
        self.added = Instant::now();
        if self.rows.is_empty() {
            return Ok(());
        }
        self.reserve(self.rows.len())?;
        self.job.update(|record| {
            let Some(stored) = record.tables.last_mut() else { return };
            let table = Arc::make_mut(&mut stored.table);
            let cell = table.info.values_per_cell();
            for row in self.rows.chunks_exact(self.width) {
                for (column, values) in table.columns.iter_mut().zip(row.chunks(cell)) {
                    column.extend_from_slice(values);
                }
            }
        });
        self.rows.clear();
        Ok(())
    }

    /// Ends the open table, whether or not it is complete.
    fn close(&mut self) -> SimResult<()> {
        let result = self.flush();
        self.width = 0;
        self.job.update(|record| {
            if let Some(stored) = record.tables.last_mut() {
                stored.closed = true;
            }
        });
        result
    }
}

impl ResultSink for JobSink<'_> {
    fn begin(&mut self, info: &TableInfo) -> SimResult<()> {
        self.close()?;
        // Names need memory too, and a sweep repeats them at every point.
        self.reserve(info.variables.len() * 8)?;
        self.width = info.row_len();
        let columns = vec![Vec::new(); info.variables.len()];
        let table = Arc::new(Table {
            info: info.clone(),
            columns,
            complete: false,
            openings: Openings::default(),
        });
        let stored = StoredTable { point: self.point, table, closed: false };
        self.job.update(|record| record.tables.push(stored));
        Ok(())
    }

    fn row(&mut self, row: &[f64]) -> SimResult<()> {
        if self.width == 0 || row.len() != self.width {
            return Err(SimError::Request("a row does not fit its table".to_owned()));
        }
        self.rows.extend_from_slice(row);
        if self.rows.len() >= BATCH || self.added.elapsed() >= PATIENCE {
            self.flush()?;
        }
        Ok(())
    }

    fn opening(&mut self, at: f64, column: usize, is_open: bool) -> SimResult<()> {
        self.reserve(1)?;
        self.job.update(|record| {
            if let Some(stored) = record.tables.last_mut() {
                Arc::make_mut(&mut stored.table).openings.set(column, at, is_open);
            }
        });
        Ok(())
    }

    fn end(&mut self) -> SimResult<()> {
        self.flush()?;
        self.job.update(|record| {
            if let Some(stored) = record.tables.last_mut() {
                Arc::make_mut(&mut stored.table).complete = true;
            }
        });
        self.close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netlist::{Request, Source};

    #[test]
    fn a_panic_ends_only_its_job() {
        let source = Source {
            netlist: "t\nR1 a 0 1\n.op\n".to_owned(),
            files: [].into(),
            parameters: [].into(),
            dialect: None,
        };
        let job = Job::new("1".into(), None, Vec::new(), Request::new(source, None).unwrap());
        // The panic comes while the record is locked, which is the worst moment.
        let outcome = contain(|| {
            job.update(|_| panic!("on purpose"));
            (State::Done, None)
        });
        assert_eq!(outcome.0, State::Failed);
        job.finish(outcome.0, outcome.1);
        assert_eq!(job.read().state, State::Failed);
    }
}
