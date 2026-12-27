//! Runs work on a thread of its own while the calling thread stays responsive.

use std::any::Any;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use ohmic_base::CancelToken;

/// How often the calling thread looks for a reason to stop.
const PERIOD: Duration = Duration::from_millis(50);

/// What the main thread of a program has on Linux. Threads get less by default,
/// and netlists nest.
const STACK_BYTES: usize = 8 << 20;

/// Why work gave no result.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stopped<E> {
    /// The calling thread had this reason.
    Asked(E),
    /// The work panicked with this message.
    Panicked(String),
    /// There is no thread for the work.
    NoThread(String),
}

/// Runs `work` on another thread, and `look` on this one every now and then.
/// An error of `look` cancels the work, and is returned once that has ended.
pub(crate) fn watch<T: Send, E>(
    work: impl FnOnce() -> T + Send,
    cancel: &CancelToken,
    mut look: impl FnMut() -> Result<(), E>,
) -> Result<T, Stopped<E>> {
    let (running, ended) = mpsc::channel::<()>();
    thread::scope(|scope| {
        let builder = thread::Builder::new().name("ohmic".to_owned()).stack_size(STACK_BYTES);
        let worker = builder.spawn_scoped(scope, move || {
            // Dropped at the end, also by a panic, which ends the waiting below.
            let _running = running;
            work()
        });
        let worker = worker.map_err(|error| Stopped::NoThread(error.to_string()))?;
        let mut asked = None;
        while ended.recv_timeout(PERIOD) == Err(RecvTimeoutError::Timeout) {
            if asked.is_none()
                && let Err(reason) = look()
            {
                cancel.cancel();
                asked = Some(reason);
            }
        }
        let result = worker.join().map_err(|panic| Stopped::Panicked(message(&*panic)));
        match asked {
            Some(reason) => Err(Stopped::Asked(reason)),
            None => result,
        }
    })
}

/// The text of a panic.
fn message(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().map(String::as_str);
    let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
    text.unwrap_or("unknown reason").to_owned()
}
