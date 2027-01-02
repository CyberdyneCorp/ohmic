//! How many threads calculate: what each call asks for, and the limit that the program sets for all.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use ohmic_base::SimResult;

/// The most threads for the work of one call, or 0 without a limit.
static MOST: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn set_limit(most: usize) {
    MOST.store(most, Ordering::Relaxed);
}

/// The threads for a call that asks for `jobs`, where 0 stands for one for each core.
pub(crate) fn allowed(jobs: usize) -> usize {
    let cores = || thread::available_parallelism().map_or(1, NonZeroUsize::get);
    within(MOST.load(Ordering::Relaxed), jobs, cores)
}

fn within(most: usize, jobs: usize, cores: impl FnOnce() -> usize) -> usize {
    match (most, jobs) {
        (0, _) => jobs,
        // A limit above the number of cores asks for no more threads than there would be without it.
        (_, 0) => most.min(cores()),
        _ => most.min(jobs),
    }
}

/// Does work that shares itself among threads without asking how many: on those that the limit allows.
/// Without a limit they are the ones of the whole process, which wait for more work afterwards.
pub(crate) fn sharing<T: Send>(work: impl FnOnce() -> T + Send) -> SimResult<T> {
    match allowed(0) {
        0 => Ok(work()),
        most => ohmic_session::with_threads(most, work),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_only_takes_threads_away() {
        let of = |most, jobs| within(most, jobs, || 8);
        assert_eq!([of(0, 0), of(0, 3)], [0, 3], "without a limit");
        assert_eq!([of(2, 0), of(2, 1), of(2, 5)], [2, 1, 2]);
        assert_eq!([of(20, 0), of(20, 12)], [8, 12]);
    }
}
