//! Simulates every condition and every sample.

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_results::{FilePart, Progress};

use super::Verification;
use super::count::{Count, Judged, applying};
use super::limit::Finding;
use super::report::Report;
use super::sampling::{Sampling, Stop};
use crate::{BatchObserver, BatchSettings, PointOutcome};

/// Points that are listed at once. The list of all of them would grow with the samples.
const POINTS_AT_ONCE: usize = 4096;

/// Which part of a specification to run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Only the condition at this place in the list.
    pub condition: Option<usize>,
    /// Only the random sample with this number, from 1. There is no yield then.
    pub sample: Option<u64>,
}

/// One simulated point, for a function that watches the run.
#[derive(Debug)]
pub struct Point<'a> {
    /// The place of the condition in the list.
    pub condition: usize,
    /// The number of the sample, from 1, if there are random samples.
    pub sample: Option<u64>,
    /// Everything that the simulation gave.
    pub outcome: &'a PointOutcome,
    /// The limits that apply, by their place in the list, with what was found.
    pub findings: &'a [(usize, Finding)],
}

/// Receives every point in order: samples one after the other, each under all conditions.
pub type Watch<'a> = dyn FnMut(&Point<'_>) -> SimResult<()> + 'a;

/// How to run a specification. [`new`](Self::new) has the usual settings.
pub struct VerifySettings<'a> {
    /// See [`BatchSettings::jobs`]. Results never depend on it.
    pub jobs: usize,
    /// Stops the run. The report then says what was finished before.
    pub cancel: &'a CancelToken,
    /// Receives progress. Points count over the whole run.
    pub observer: &'a dyn BatchObserver,
    /// Runs only a part.
    pub selection: Selection,
    /// Receives every point. An error from it ends the run.
    pub watch: Option<&'a mut Watch<'a>>,
    /// Whether `watch` needs every column of the results, as for a file with waveforms, and not
    /// only those that measurements use.
    pub all_columns: bool,
}

impl<'a> VerifySettings<'a> {
    /// Runs everything on every core.
    #[must_use]
    pub fn new(cancel: &'a CancelToken) -> Self {
        Self {
            jobs: 0,
            cancel,
            observer: &(),
            selection: Selection::default(),
            watch: None,
            all_columns: false,
        }
    }
}

impl Verification {
    /// Runs the specification, or the part of it that is selected.
    ///
    /// Only counts, means and the worst results stay in memory, however many samples there are.
    /// Fails only if the request makes no sense or `watch` fails; a point that does not converge
    /// is a result.
    pub fn run(&self, settings: VerifySettings<'_>) -> SimResult<Report> {
        let mut run = Run::new(self, settings)?;
        let whole = self.sampling.filter(|_| run.settings.selection.sample.is_none());
        let (interrupted, stop) = match whole {
            Some(sampling) => run.samples(&sampling)?,
            None => {
                let sample = run.settings.selection.sample;
                (run.block(&[sample])?, None)
            }
        };
        Ok(run.count.report(whole, interrupted, stop))
    }
}

/// A run in progress.
struct Run<'a, 'b> {
    verification: &'a Verification,
    settings: VerifySettings<'b>,
    /// The conditions to simulate: those where a limit applies. This list, like every one of
    /// conditions, is in ascending order.
    conditions: Vec<usize>,
    /// What applies under each of them.
    applying: Vec<Vec<usize>>,
    count: Count,
}

impl<'a, 'b> Run<'a, 'b> {
    fn new(verification: &'a Verification, settings: VerifySettings<'b>) -> SimResult<Self> {
        verification.check(settings.selection)?;
        let condition = settings.selection.condition;
        let count = verification.conditions.len();
        let applies = |at: usize| applying(&verification.requirements, at);
        let chosen = (0..count).filter(|at| condition.is_none_or(|only| only == *at));
        let (conditions, applying): (Vec<_>, Vec<_>) =
            chosen.map(|at| (at, applies(at))).filter(|(_, limits)| !limits.is_empty()).unzip();
        Ok(Self {
            count: Count::new(&verification.requirements, &conditions),
            verification,
            settings,
            conditions,
            applying,
        })
    }

    /// Runs samples until there are enough. Returns whether the run was interrupted, and why it
    /// ended early.
    fn samples(&mut self, sampling: &Sampling) -> SimResult<(bool, Option<Stop>)> {
        let at_once = (POINTS_AT_ONCE / self.conditions.len()).max(1);
        for look in sampling.looks() {
            while self.count.total < look {
                let end = look.min(self.count.total + at_once);
                let numbers = self.count.total as u64 + 1..=end as u64;
                if self.block(&numbers.map(Some).collect::<Vec<_>>())? {
                    return Ok((true, None));
                }
            }
            if look < sampling.count
                && let Some(stop) = sampling.stop(self.count.good, self.count.total)
            {
                return Ok((false, Some(stop)));
            }
        }
        Ok((false, None))
    }

    /// Runs these samples under all conditions. Returns whether that was interrupted.
    fn block(&mut self, samples: &[Option<u64>]) -> SimResult<bool> {
        let verification = self.verification;
        let conditions = self.conditions.clone();
        let points: Vec<_> = samples
            .iter()
            .flat_map(|sample| conditions.iter().map(|at| verification.point(*at, *sample)))
            .collect();
        let observer = Shifted {
            inner: self.settings.observer,
            before: self.count.points,
            total: conditions.len() * self.samples_in_all(),
        };
        let settings = BatchSettings {
            jobs: self.settings.jobs,
            observer: &observer,
            only_named: !self.settings.all_columns,
            ..BatchSettings::new(self.settings.cancel)
        };
        // A sample counts only as a whole.
        let mut sample = Vec::new();
        let result = verification.session.run_points(&points, &settings, |outcome| {
            if matches!(outcome.failure(), Some(SimError::Cancelled)) {
                return Err(SimError::Cancelled);
            }
            let number = samples[outcome.index / conditions.len()];
            sample.push(self.judge(outcome.index % conditions.len(), number, &outcome)?);
            // Without random samples, every condition has a value of its own.
            if number.is_none() || sample.len() == conditions.len() {
                self.count.add(&std::mem::take(&mut sample), number);
            }
            Ok(())
        });
        match result {
            Err(SimError::Cancelled) => Ok(true),
            other => other.map(|()| false),
        }
    }

    fn samples_in_all(&self) -> usize {
        let whole = self.verification.sampling.filter(|_| self.settings.selection.sample.is_none());
        whole.map_or(1, |sampling| sampling.count)
    }

    /// Compares one point with the limits that apply there.
    fn judge(
        &mut self,
        place: usize,
        sample: Option<u64>,
        outcome: &PointOutcome,
    ) -> SimResult<Judged> {
        let condition = self.conditions[place];
        let requirements = &self.verification.requirements;
        let judged = Judged::new(requirements, &self.applying[place], condition, outcome);
        if let Some(watch) = &mut self.settings.watch {
            watch(&Point { condition, sample, outcome, findings: &judged.findings })?;
        }
        Ok(judged)
    }
}

/// Counts points over all blocks.
pub(crate) struct Shifted<'a> {
    pub(crate) inner: &'a dyn BatchObserver,
    /// The points of the blocks before this one.
    pub(crate) before: usize,
    pub(crate) total: usize,
}

impl BatchObserver for Shifted<'_> {
    fn progress(&self, point: usize, analysis: &'static str, progress: &Progress) {
        self.inner.progress(self.before + point, analysis, progress);
    }

    fn file(&self, point: usize, part: &FilePart<'_>) -> Result<(), String> {
        self.inner.file(self.before + point, part)
    }

    fn finished(&self, done: usize, _: usize) {
        self.inner.finished(self.before + done, self.total);
    }
}
