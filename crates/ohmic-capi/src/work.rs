//! Calculations on a thread of their own, while the thread of the caller looks for reasons to stop.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use ohmic_base::CancelToken;
use ohmic_results::Progress;
use ohmic_session::BatchObserver;

use crate::border::Teller;
use crate::failure::{Failure, Outcome, Status, caught};

/// How often the thread of the caller looks.
const PERIOD: Duration = Duration::from_millis(50);

/// Things that wait for the thread of the caller. The work waits if there are more.
const WAITING: usize = 2;

/// What the main thread of a program has on Linux. Other threads often get less, and netlists nest.
const STACK_BYTES: usize = 8 << 20;

/// Runs `work` on another thread, and `look` on this one every now and then. Once `look` is true,
/// `cancel` is cancelled, and `work` is expected to end soon.
pub(crate) fn run<T: Send>(
    cancel: &CancelToken,
    mut look: impl FnMut() -> bool,
    work: impl FnOnce() -> Outcome<T> + Send,
) -> Outcome<T> {
    run_fed(cancel, |_: Option<()>| look(), |_running| work())
}

/// The same for work that sends something to this thread meanwhile, which `look` gets at once. Without
/// anything new it gets `None` every now and then. After a stop nobody looks any more, but the work can
/// still send.
fn run_fed<T: Send, N: Send>(
    cancel: &CancelToken,
    mut look: impl FnMut(Option<N>) -> bool,
    work: impl FnOnce(SyncSender<N>) -> Outcome<T> + Send,
) -> Outcome<T> {
    let (sender, news) = mpsc::sync_channel::<N>(WAITING);
    thread::scope(|scope| {
        let builder = thread::Builder::new().name("ohmic".to_owned()).stack_size(STACK_BYTES);
        // The sender is dropped at the end, which ends the waiting below.
        let worker = builder.spawn_scoped(scope, move || caught(|| work(sender)));
        let worker = worker.map_err(|error| {
            Failure::new(Status::Internal, format!("cannot start a thread: {error}"))
        })?;
        let (mut is_stopped, mut looked) = (false, Instant::now());
        loop {
            let new = news.recv_timeout(PERIOD.saturating_sub(looked.elapsed()));
            if matches!(new, Err(RecvTimeoutError::Disconnected)) {
                break;
            }
            let mut look = |news| {
                if !is_stopped && look(news) {
                    cancel.cancel();
                    is_stopped = true;
                }
            };
            if let Ok(news) = new {
                look(Some(news));
            }
            // Also if there is always something new.
            if looked.elapsed() >= PERIOD {
                look(None);
                looked = Instant::now();
            }
        }
        // `caught` has the panics of the work already.
        worker.join().unwrap_or_else(|_| Err(Failure::new(Status::Internal, "a thread was lost")))
    })
}

/// The ways in which a caller follows and stops a calculation.
#[derive(Default)]
pub(crate) struct Watch {
    pub(crate) stop: Option<CancelToken>,
    pub(crate) teller: Option<Teller>,
}

impl Watch {
    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| stop.check().is_err())
    }

    /// Fails if the caller asked to stop before anything began.
    pub(crate) fn check(&self) -> Outcome<()> {
        if self.is_stopped() { Err(Failure::stopped()) } else { Ok(()) }
    }

    /// Runs work without a measure for its progress.
    pub(crate) fn run<T: Send>(
        &self,
        cancel: &CancelToken,
        work: impl FnOnce() -> Outcome<T> + Send,
    ) -> Outcome<T> {
        self.check()?;
        run(cancel, || self.is_stopped(), work)
    }

    /// Runs work whose progress `meter` knows. A stop by the function for progress counts like one
    /// by the handle.
    pub(crate) fn run_metered<T: Send>(
        &self,
        cancel: &CancelToken,
        meter: &Meter,
        work: impl FnOnce() -> Outcome<T> + Send,
    ) -> Outcome<T> {
        self.run_told(cancel, || meter.fraction(), work)
    }

    /// The same for work whose progress is `done`, from 0 to 1.
    pub(crate) fn run_told<T: Send>(
        &self,
        cancel: &CancelToken,
        done: impl Fn() -> f64,
        work: impl FnOnce() -> Outcome<T> + Send,
    ) -> Outcome<T> {
        self.run_rows(cancel, done, |_: ()| false, |_running| work())
    }

    /// The same for work that also has news for `tell`, which can stop it as well.
    pub(crate) fn run_rows<T: Send, N: Send>(
        &self,
        cancel: &CancelToken,
        done: impl Fn() -> f64,
        mut tell: impl FnMut(N) -> bool,
        work: impl FnOnce(SyncSender<N>) -> Outcome<T> + Send,
    ) -> Outcome<T> {
        self.check()?;
        let mut told = 0.0;
        let look = |news| {
            if let Some(news) = news {
                return self.is_stopped() || tell(news);
            }
            // The two parts of the fraction are not read at once.
            told = done().max(told);
            self.is_stopped() || self.teller.is_some_and(|teller| teller.tell(told))
        };
        let result = run_fed(cancel, look, work)?;
        if let Some(teller) = self.teller
            && cancel.check().is_ok()
        {
            // Too late to stop.
            teller.tell(1.0);
        }
        Ok(result)
    }
}

/// How far a run is.
pub(crate) struct Meter {
    points: usize,
    /// The analyses of each point.
    analyses: usize,
    finished: AtomicUsize,
    /// Of a single point: the analyses that ended, and the bits of the share of the present one.
    ended: AtomicUsize,
    share: AtomicU64,
}

impl Meter {
    pub(crate) const fn new(points: usize, analyses: usize) -> Self {
        Self {
            points,
            analyses,
            finished: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
            share: AtomicU64::new(0),
        }
    }

    /// The part that is done, from 0 to 1.
    pub(crate) fn fraction(&self) -> f64 {
        let whole = |done: f64, all: usize| (done / all.max(1) as f64).min(1.0);
        if self.points != 1 {
            return whole(self.finished.load(Ordering::Relaxed) as f64, self.points);
        }
        let share = f64::from_bits(self.share.load(Ordering::Relaxed));
        whole(self.ended.load(Ordering::Relaxed) as f64 + share, self.analyses)
    }
}

impl BatchObserver for Meter {
    fn progress(&self, _point: usize, _analysis: &'static str, progress: &Progress) {
        let Progress::Fraction(share) = progress else { return };
        // Only a single point is followed, and one thread reports it.
        if self.points == 1 {
            let last = f64::from_bits(self.share.swap(share.to_bits(), Ordering::Relaxed));
            if *share < last {
                self.ended.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn finished(&self, done: usize, _total: usize) {
        self.finished.fetch_max(done, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_the_work_is_an_error() {
        let failure =
            run::<()>(&CancelToken::default(), || false, || panic!("a test")).unwrap_err();
        assert_eq!(failure.status, Status::Internal);
        assert!(failure.message.contains("a test"));
    }

    #[test]
    fn a_reason_to_stop_reaches_the_work() {
        let cancel = CancelToken::default();
        let work = || {
            while cancel.check().is_ok() {
                thread::sleep(Duration::from_millis(1));
            }
            Ok(3)
        };
        assert_eq!(run(&cancel, || true, work), Ok(3));
    }

    #[test]
    fn news_come_in_order_and_do_not_hold_up_a_stop() {
        let send = |sender: SyncSender<usize>| {
            (0..100).for_each(|number| sender.send(number).unwrap());
            Ok(())
        };
        let mut got = Vec::new();
        let look = |news: Option<usize>| {
            got.extend(news);
            got.len() == 10
        };
        let cancel = CancelToken::default();
        assert_eq!(run_fed(&cancel, look, send), Ok(()));
        assert!(got.iter().copied().eq(0..10) && cancel.check().is_err());
    }

    #[test]
    fn progress_counts_the_analyses_of_one_point_and_the_points_of_many() {
        let one = Meter::new(1, 2);
        one.progress(0, "tran", &Progress::Fraction(0.5));
        assert_eq!(one.fraction(), 0.25);
        one.progress(0, "ac", &Progress::Fraction(0.0));
        assert_eq!(one.fraction(), 0.5);
        let many = Meter::new(4, 1);
        many.progress(2, "tran", &Progress::Fraction(0.9));
        many.finished(1, 4);
        assert_eq!(many.fraction(), 0.25);
    }
}
