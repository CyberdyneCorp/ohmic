//! Runs many points on several threads and hands them back in order. WebAssembly
//! in a browser has no threads, so points run one after another there.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use ohmic_base::{CancelToken, Diagnostic, SimError, SimResult, SimWarning};
use ohmic_circuit::SourceFile;
use ohmic_device::AnalysisSpec;
use ohmic_engine::DenseSolver;
use ohmic_measure::Measurement;
use ohmic_results::{FilePart, NO_FILES, Progress, Table};
#[cfg(not(target_family = "wasm"))]
use rayon::prelude::*;

use crate::{FourierOutcome, Variation};

/// Watches a batch. Calls come from several threads and must return quickly.
pub trait BatchObserver: Sync {
    /// An analysis of point `point` advanced.
    fn progress(&self, _point: usize, _analysis: &'static str, _progress: &Progress) {}

    /// Takes the next part of a file that a model writes at point `point`, as
    /// [`Observer::file`](ohmic_results::Observer::file) does.
    fn file(&self, _point: usize, _part: &FilePart<'_>) -> Result<(), String> {
        Err(NO_FILES.to_owned())
    }

    /// `done` of `total` points have finished, in any order.
    fn finished(&self, _done: usize, _total: usize) {}
}

/// Ignores everything.
impl BatchObserver for () {}

/// How a batch runs. [`new`](Self::new) has the usual settings, and the others
/// follow from those:
///
/// ```
/// use ohmic_base::CancelToken;
/// use ohmic_session::BatchSettings;
///
/// let cancel = CancelToken::default();
/// let only_waveforms = ["tran".to_owned()];
/// let settings =
///     BatchSettings { jobs: 2, analyses: &only_waveforms, ..BatchSettings::new(&cancel) };
/// # assert_eq!(settings.jobs, 2);
/// ```
#[derive(Clone, Copy)]
pub struct BatchSettings<'a> {
    /// Number of worker threads. Zero means one for each CPU core.
    /// WebAssembly always has one.
    /// Results never depend on it.
    pub jobs: usize,
    /// Names of the analyses to run, such as `tran`. Empty means all in the
    /// netlist. `op` can be asked for even when the netlist has no `.op`.
    pub analyses: &'a [String],
    /// Stops the batch when cancelled. Points not yet finished then have the
    /// error [`SimError::Cancelled`].
    pub cancel: &'a CancelToken,
    /// Receives progress.
    pub observer: &'a dyn BatchObserver,
    /// Solves the linear systems of operating points, many points at a time.
    /// Only `op` may then be selected. A point that it cannot solve runs in the
    /// ordinary way, and [`AnalysisOutcome::device`] tells them apart.
    /// Cancelling can lose the whole batch in progress, up to 4096 points;
    /// batches that finished before have been delivered.
    pub solver: Option<&'a dyn DenseSolver>,
    /// Keeps only the columns in memory that `.save`, `.meas` and `.four` name, and perhaps a few
    /// more. Without `.save`, or if no table has one of its names, all stay, as they always do
    /// without this setting. [`select`](crate::select) then gives the same as from all columns.
    pub only_named: bool,
}

impl<'a> BatchSettings<'a> {
    /// Runs every analysis on every core and reports no progress.
    #[must_use]
    pub const fn new(cancel: &'a CancelToken) -> Self {
        Self { jobs: 0, analyses: &[], cancel, observer: &(), solver: None, only_named: false }
    }
}

/// What one analysis produced. It has tables and an error at the same time when
/// the analysis stopped early.
#[derive(Debug)]
pub struct AnalysisOutcome {
    /// The analysis.
    pub spec: AnalysisSpec,
    /// The device that solved its linear systems, if not the CPU. The CPU has
    /// evaluated the circuit elements and checked the result in either case.
    pub device: Option<String>,
    /// Its tables. The last one is partial when the analysis failed.
    pub tables: Vec<Table>,
    /// The `.meas` results that apply to it. Each is a value, or a sentence that
    /// says why there is none.
    pub measurements: Vec<Measurement>,
    /// The `.four` results, for a transient analysis.
    pub fourier: Vec<FourierOutcome>,
    /// What there is to know about the results, each only once. Points of a
    /// sweep that have the same warning all list it.
    pub warnings: Vec<SimWarning>,
    /// What the models of devices write, such as with `$strobe` in Verilog-A.
    pub texts: Vec<String>,
    /// Why it stopped early, if it did.
    pub error: Option<SimError>,
}

/// What one point of a batch produced.
#[derive(Debug)]
pub struct PointOutcome {
    /// Position in the batch, from zero.
    pub index: usize,
    /// What differed from the netlist.
    pub variation: Variation,
    /// Errors and warnings from compiling the netlist at this point and from
    /// its `.meas` statements.
    pub diagnostics: Vec<Diagnostic>,
    /// The texts that `diagnostics` refer to. Empty when the netlist was not
    /// compiled again, so the texts are those it was loaded from.
    pub sources: Vec<SourceFile>,
    /// One entry for each analysis that was started, in netlist order.
    pub analyses: Vec<AnalysisOutcome>,
    /// Why the results of a circuit with an open pin mean nothing, if so: a node is held by
    /// little more than the resistance of the open pin.
    pub loose: Option<String>,
    /// Why the point could not run at all, if so.
    pub error: Option<SimError>,
}

impl PointOutcome {
    /// An outcome without results yet.
    pub(crate) const fn new(index: usize, variation: Variation) -> Self {
        Self {
            index,
            variation,
            diagnostics: Vec::new(),
            sources: Vec::new(),
            analyses: Vec::new(),
            loose: None,
            error: None,
        }
    }

    /// The first failure of the point or one of its analyses.
    #[must_use]
    pub fn failure(&self) -> Option<&SimError> {
        self.error.as_ref().or_else(|| self.analyses.iter().find_map(|run| run.error.as_ref()))
    }
}

/// Points computed for each thread before results are delivered. More would
/// hold more results in memory; fewer would leave threads waiting more often.
#[cfg(not(target_family = "wasm"))]
const POINTS_PER_THREAD: usize = 8;

/// A stack on which every netlist can be read and run. Statements, expressions, subcircuits and models
/// nest, each with a limit, and the deepest ones that are allowed need up to about 5 MiB in a debug
/// build. Threads often get less: 2 MiB from Rust, and 512 KiB on macOS and iOS. Memory that is not
/// used costs nothing but addresses.
pub const STACK_BYTES: usize = 8 << 20;

/// Starts `jobs` worker threads for so many `points`, or one for each core if that is zero. There
/// are never more than there are points or cores, as the others would have nothing to do.
pub(crate) fn pool(jobs: usize, points: usize) -> SimResult<rayon::ThreadPool> {
    builder(jobs, points).build().map_err(|error| cannot_start(&error))
}

fn builder(jobs: usize, points: usize) -> rayon::ThreadPoolBuilder {
    let cores = thread::available_parallelism().map_or(1, NonZeroUsize::get);
    rayon::ThreadPoolBuilder::new().num_threads(jobs.min(points.max(cores))).stack_size(STACK_BYTES)
}

fn cannot_start(error: &rayon::ThreadPoolBuildError) -> SimError {
    SimError::Request(format!("cannot start worker threads: {error}"))
}

/// Sets how many threads this process uses for large circuits outside of
/// [`Session::run_points`](crate::Session::run_points), where [`BatchSettings::jobs`] says it. 0
/// means one for each core, as without this call. It fails after the first analysis, or if it is
/// called twice, because the threads run then.
pub fn set_threads(jobs: usize) -> SimResult<()> {
    if jobs == 0 {
        // They start when a large circuit needs them.
        return Ok(());
    }
    builder(jobs, 1).build_global().map_err(|error| cannot_start(&error))
}

/// Does `work` on a pool of at most `jobs` threads, or of one for each core if that is zero. Everything
/// in it that shares its work uses these threads, and they end with it. This is for work without a
/// setting of its own, such as [`Session::resume_transient`](crate::Session::resume_transient).
pub fn with_threads<T: Send>(jobs: usize, work: impl FnOnce() -> T + Send) -> SimResult<T> {
    Ok(pool(jobs, 1)?.install(work))
}

/// Computes every point with `work` and passes the outcomes to `deliver` in
/// order. Stops at the first error of `deliver`. The work can stay `on_this_thread`.
pub(crate) fn execute(
    points: &[Variation],
    settings: &BatchSettings<'_>,
    #[cfg_attr(target_family = "wasm", expect(unused_variables, reason = "there is one thread"))]
    on_this_thread: bool,
    work: impl Fn(usize, &Variation) -> PointOutcome + Sync,
    mut deliver: impl FnMut(PointOutcome) -> SimResult<()>,
) -> SimResult<()> {
    let done = AtomicUsize::new(0);
    let compute = |(index, variation): (usize, &Variation)| {
        if let Err(error) = settings.cancel.check() {
            let outcome = PointOutcome::new(index, variation.clone());
            return PointOutcome { error: Some(error), ..outcome };
        }
        let outcome = work(index, variation);
        settings.observer.finished(done.fetch_add(1, Ordering::Relaxed) + 1, points.len());
        outcome
    };
    let deliver = |outcomes: Vec<PointOutcome>| outcomes.into_iter().try_for_each(&mut deliver);
    #[cfg(not(target_family = "wasm"))]
    if !on_this_thread {
        return on_threads(points, settings.jobs, compute, deliver);
    }
    in_turn(points, compute, deliver)
}

/// Does the work for one point, on this thread or where it can use others.
pub(crate) fn alone(
    settings: &BatchSettings<'_>,
    #[cfg_attr(target_family = "wasm", expect(unused_variables, reason = "there is one thread"))]
    on_this_thread: bool,
    work: impl FnOnce() -> PointOutcome + Send,
) -> SimResult<PointOutcome> {
    #[cfg(not(target_family = "wasm"))]
    if !on_this_thread {
        let outcome = pool(settings.jobs, 1)?.install(work);
        settings.observer.finished(1, 1);
        return Ok(outcome);
    }
    let outcome = ohmic_engine::on_one_thread(work);
    settings.observer.finished(1, 1);
    Ok(outcome)
}

/// Calls `compute` for every point on `jobs` threads, and `deliver` with a few
/// outcomes at a time in the order of `points`.
#[cfg(not(target_family = "wasm"))]
fn on_threads(
    points: &[Variation],
    jobs: usize,
    compute: impl Fn((usize, &Variation)) -> PointOutcome + Sync,
    mut deliver: impl FnMut(Vec<PointOutcome>) -> SimResult<()>,
) -> SimResult<()> {
    let pool = pool(jobs, points.len())?;
    let size = pool.current_num_threads() * POINTS_PER_THREAD;
    let is_only = points.len() == 1;
    for (number, chunk) in points.chunks(size).enumerate() {
        let first = number * size;
        let outcomes = pool.install(|| {
            // One point per task: points take milliseconds or more.
            let points = chunk.par_iter().enumerate().with_max_len(1);
            let compute = |(offset, variation)| {
                let point = (first + offset, variation);
                // Large circuits use the threads that no other point needs.
                if is_only {
                    compute(point)
                } else {
                    ohmic_engine::on_one_thread(|| compute(point))
                }
            };
            points.map(compute).collect()
        });
        deliver(outcomes)?;
    }
    Ok(())
}

/// Calls `compute` and `deliver` for one point after another, on this thread.
fn in_turn(
    points: &[Variation],
    compute: impl Fn((usize, &Variation)) -> PointOutcome,
    mut deliver: impl FnMut(Vec<PointOutcome>) -> SimResult<()>,
) -> SimResult<()> {
    points.iter().enumerate().try_for_each(|point| {
        let outcome = ohmic_engine::on_one_thread(|| compute(point));
        deliver(vec![outcome])
    })
}

/// Does the same work for many items on `jobs` threads, or on one for each CPU core if that is
/// zero. WebAssembly always has one. The results are in the order of the items, and the first
/// item with an error gives the error, so nothing depends on the number of threads.
///
/// ```
/// use ohmic_base::CancelToken;
/// use ohmic_session::in_parallel;
///
/// let squares = in_parallel(&[1, 2, 3], 2, &CancelToken::default(), |k| Ok(k * k))?;
/// assert_eq!(squares, [1, 4, 9]);
/// # Ok::<(), ohmic_base::SimError>(())
/// ```
pub fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    jobs: usize,
    cancel: &CancelToken,
    work: impl Fn(&T) -> SimResult<R> + Sync,
) -> SimResult<Vec<R>> {
    let work = |item: &T| cancel.check().and_then(|()| work(item));
    #[cfg(target_family = "wasm")]
    {
        let _ = jobs;
        items.iter().map(work).collect()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        // Not the first error in time.
        let results: Vec<SimResult<R>> = pool(jobs, items.len())?
            .install(|| items.par_iter().with_max_len(1).map(work).collect());
        results.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;

    #[test]
    fn points_in_turn_are_delivered_in_order_until_an_error() {
        let compute = |(index, point): (usize, &Variation)| PointOutcome::new(index, point.clone());
        let mut seen = Vec::new();
        let result = in_turn(&points(5), compute, |outcomes| {
            seen.extend(outcomes.iter().map(|outcome| outcome.index));
            if seen.len() == 3 { Err(SimError::Cancelled) } else { Ok(()) }
        });
        assert!(matches!(result, Err(SimError::Cancelled)));
        assert_eq!(seen, [0, 1, 2]);
    }

    fn points(count: usize) -> Vec<Variation> {
        (0..count).map(|k| Variation::of_parameters(vec![("x".to_owned(), k as f64)])).collect()
    }

    /// Finishes early points last, which would expose ordering by completion.
    fn slow_start(index: usize, variation: &Variation) -> PointOutcome {
        std::thread::sleep(Duration::from_micros(if index.is_multiple_of(8) { 2000 } else { 10 }));
        PointOutcome::new(index, variation.clone())
    }

    #[test]
    fn the_first_error_in_order_counts() {
        let work = |item: &u64| {
            std::thread::sleep(Duration::from_millis(5 - item));
            if *item < 2 { Ok(*item) } else { Err(SimError::Request(item.to_string())) }
        };
        for jobs in [1, 4] {
            let result = in_parallel(&[0, 1, 2, 3, 4], jobs, &CancelToken::default(), work);
            assert_eq!(result.unwrap_err().to_string(), "2");
        }
    }

    #[test]
    fn order_does_not_depend_on_the_number_of_threads() {
        let points = points(100);
        let cancel = CancelToken::default();
        for jobs in [1, 3, 16] {
            let settings = BatchSettings { jobs, ..BatchSettings::new(&cancel) };
            let mut received = Vec::new();
            execute(&points, &settings, false, slow_start, |outcome| {
                assert_eq!(outcome.index, received.len());
                received.push(outcome.variation);
                Ok(())
            })
            .unwrap();
            assert_eq!(received, points, "{jobs} jobs");
        }
    }

    #[test]
    fn threads_without_work_are_not_started() {
        let cores = std::thread::available_parallelism().unwrap().get();
        assert_eq!(pool(100_000, 2).unwrap().current_num_threads(), cores.max(2));
        assert_eq!(pool(cores + 5, cores + 3).unwrap().current_num_threads(), cores + 3);
        assert_eq!(pool(1, 9).unwrap().current_num_threads(), 1);
    }

    #[test]
    fn a_pool_holds_work_without_a_setting() {
        // Threads usually have 2 MiB.
        let wanted = 5 << 20;
        let seen = with_threads(2, || {
            let start = 0_u8;
            (rayon::current_num_threads(), stack_used((&raw const start).addr(), wanted))
        });
        let (threads, used) = seen.unwrap();
        assert_eq!(threads, 2);
        assert!(used >= wanted);
    }

    /// Calls itself until it is so many bytes away from `start`, and returns how many. What one call
    /// takes depends on the system and the optimization.
    fn stack_used(start: usize, wanted: usize) -> usize {
        let frame = std::hint::black_box([1_u8; 2048]);
        let used = start.abs_diff(frame.as_ptr().addr());
        let used = if used < wanted { stack_used(start, wanted) } else { used };
        // The frame is needed after the call, so that the call cannot take its place.
        used * usize::from(frame[used % 2048])
    }

    #[test]
    fn work_runs_on_the_requested_number_of_threads() {
        let cancel = CancelToken::default();
        let settings = BatchSettings { jobs: 3, ..BatchSettings::new(&cancel) };
        let threads = Mutex::new(std::collections::HashSet::new());
        let work = |index, variation: &Variation| {
            threads.lock().unwrap().insert(std::thread::current().id());
            slow_start(index, variation)
        };
        execute(&points(100), &settings, false, work, |_| Ok(())).unwrap();
        assert!((2..=3).contains(&threads.lock().unwrap().len()));
    }

    #[test]
    fn cancelling_keeps_finished_points_and_marks_the_rest() {
        let cancel = CancelToken::default();
        let settings = BatchSettings { jobs: 1, ..BatchSettings::new(&cancel) };
        let mut finished = 0;
        let mut cancelled = 0;
        let work = |index, variation: &Variation| {
            if index == 10 {
                cancel.cancel();
            }
            PointOutcome::new(index, variation.clone())
        };
        execute(&points(50), &settings, false, work, |outcome| {
            match outcome.failure() {
                None => finished += 1,
                Some(SimError::Cancelled) => cancelled += 1,
                Some(other) => panic!("{other}"),
            }
            Ok(())
        })
        .unwrap();
        assert_eq!((finished, cancelled), (11, 39));
    }

    #[test]
    fn a_failed_delivery_stops_the_batch() {
        let cancel = CancelToken::default();
        let settings = BatchSettings { jobs: 1, ..BatchSettings::new(&cancel) };
        let computed = AtomicUsize::new(0);
        let work = |index, variation: &Variation| {
            computed.fetch_add(1, Ordering::Relaxed);
            PointOutcome::new(index, variation.clone())
        };
        let full = |_| Err(SimError::Request("disk full".to_owned()));
        assert!(execute(&points(1000), &settings, false, work, full).is_err());
        assert_eq!(computed.into_inner(), POINTS_PER_THREAD);
    }

    #[test]
    fn work_can_stay_on_the_thread_that_asks() {
        let cancel = CancelToken::default();
        let settings = BatchSettings::new(&cancel);
        let caller = std::thread::current().id();
        let work = |index, variation: &Variation| {
            assert_eq!(std::thread::current().id(), caller);
            PointOutcome::new(index, variation.clone())
        };
        execute(&points(3), &settings, true, work, |_| Ok(())).unwrap();
    }
}
