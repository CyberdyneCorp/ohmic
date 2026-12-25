//! All jobs: the queue, the finished ones, and the memory they share.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Instant;

use crate::config::Limits;
use crate::job::{Job, State, Stop, lock};

/// Why a job was not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    QueueFull,
    TooManyJobs,
    Closing,
}

/// Why results could not be kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Full {
    Job,
    Server,
}

#[derive(Default)]
struct Jobs {
    known: HashMap<String, Arc<Job>>,
    waiting: VecDeque<Arc<Job>>,
    closing: bool,
}

/// The jobs of the server. Worker threads take them out in turn.
pub(crate) struct Store {
    pub(crate) limits: Limits,
    jobs: Mutex<Jobs>,
    arrival: Condvar,
    /// Numbers of results held by all jobs.
    held: AtomicUsize,
}

impl Store {
    pub(crate) fn new(limits: Limits) -> Self {
        let jobs = Mutex::new(Jobs::default());
        Self { limits, jobs, arrival: Condvar::new(), held: AtomicUsize::new(0) }
    }

    /// Puts a job into the queue. The oldest finished job makes room for it
    /// when too many are remembered.
    pub(crate) fn submit(&self, job: Arc<Job>) -> Result<(), Refusal> {
        let mut jobs = lock(&self.jobs);
        if jobs.closing {
            return Err(Refusal::Closing);
        }
        if jobs.waiting.len() >= self.limits.queue {
            return Err(Refusal::QueueFull);
        }
        if jobs.known.len() >= self.limits.jobs && !self.forget_oldest(&mut jobs) {
            return Err(Refusal::TooManyJobs);
        }
        jobs.known.insert(job.id.clone(), job.clone());
        jobs.waiting.push_back(job);
        drop(jobs);
        self.arrival.notify_one();
        Ok(())
    }

    /// Waits for the next job. `None` means that the server closes.
    pub(crate) fn next(&self) -> Option<Arc<Job>> {
        let mut jobs = lock(&self.jobs);
        loop {
            if jobs.closing {
                return None;
            }
            if let Some(job) = jobs.waiting.pop_front() {
                return Some(job);
            }
            jobs = self.arrival.wait(jobs).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub(crate) fn find(&self, id: &str) -> Option<Arc<Job>> {
        lock(&self.jobs).known.get(id).cloned()
    }

    /// Every job, the newest first.
    pub(crate) fn list(&self) -> Vec<Arc<Job>> {
        let mut list: Vec<Arc<Job>> = lock(&self.jobs).known.values().cloned().collect();
        list.sort_by_key(|job| std::cmp::Reverse(job.submitted));
        list
    }

    /// Stops a job. One that still waits ends at once.
    pub(crate) fn cancel(&self, job: &Job, reason: Stop) {
        job.stop(reason);
        let mut jobs = lock(&self.jobs);
        let before = jobs.waiting.len();
        jobs.waiting.retain(|waiting| waiting.id != job.id);
        if jobs.waiting.len() < before {
            job.finish(State::Cancelled, None);
        }
    }

    /// Stops a job and forgets its results.
    pub(crate) fn remove(&self, job: &Job) {
        self.cancel(job, Stop::Client);
        self.forget(&mut lock(&self.jobs), &job.id);
    }

    fn forget(&self, jobs: &mut Jobs, id: &str) {
        if let Some(job) = jobs.known.remove(id) {
            // What a running job still adds is given back when it ends.
            self.release(&job);
        }
    }

    /// Gives back the memory of a job that nobody can find any more.
    fn release(&self, job: &Job) {
        self.held.fetch_sub(job.reserved.swap(0, Ordering::Relaxed), Ordering::Relaxed);
    }

    /// Called when a job has ended, in case it was removed while it ran.
    pub(crate) fn settle(&self, job: &Job) {
        let jobs = lock(&self.jobs);
        if !jobs.known.contains_key(&job.id) {
            self.release(job);
        }
    }

    fn forget_oldest(&self, jobs: &mut Jobs) -> bool {
        let ended = jobs.known.values().filter_map(|job| Some((job.read().finished?, &job.id)));
        let Some((_, id)) = ended.min().map(|(at, id)| (at, id.clone())) else { return false };
        self.forget(jobs, &id);
        true
    }

    /// Books memory for `count` more numbers of a job. Finished jobs are
    /// forgotten, the oldest first, when the server has no more room.
    pub(crate) fn reserve(&self, job: &Job, count: usize) -> Result<(), Full> {
        if job.reserved() + count > self.limits.job_values {
            return Err(Full::Job);
        }
        while self.held.load(Ordering::Relaxed) + count > self.limits.total_values {
            if !self.forget_oldest(&mut lock(&self.jobs)) {
                return Err(Full::Server);
            }
        }
        self.held.fetch_add(count, Ordering::Relaxed);
        job.reserved.fetch_add(count, Ordering::Relaxed);
        Ok(())
    }

    /// Stops jobs that ran too long and forgets results that are too old.
    pub(crate) fn tidy(&self) {
        let now = Instant::now();
        let mut jobs = lock(&self.jobs);
        let mut old = Vec::new();
        for job in jobs.known.values() {
            let record = job.read();
            let since = |at: Option<Instant>| at.map(|at| now.saturating_duration_since(at));
            if since(record.finished).is_some_and(|age| age > self.limits.keep) {
                old.push(job.id.clone());
            } else if record.finished.is_none()
                && since(record.started).is_some_and(|age| age > self.limits.run_time)
            {
                job.stop(Stop::Time);
            }
        }
        for id in old {
            self.forget(&mut jobs, &id);
        }
    }

    /// Accepts no more jobs and stops the ones there are.
    pub(crate) fn close(&self) {
        let mut jobs = lock(&self.jobs);
        jobs.closing = true;
        jobs.waiting.clear();
        for job in jobs.known.values() {
            job.stop(Stop::Shutdown);
            if job.read().started.is_none() {
                job.finish(State::Cancelled, Some("the server is shutting down".to_owned()));
            }
        }
        drop(jobs);
        self.arrival.notify_all();
    }

    /// How many jobs wait and run.
    pub(crate) fn load(&self) -> (usize, usize) {
        let jobs = lock(&self.jobs);
        let running = jobs.known.values().filter(|job| job.read().state == State::Running).count();
        (jobs.waiting.len(), running)
    }
}
