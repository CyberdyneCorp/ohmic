//! Simulates every condition and every sample.

use ohmic_base::{CancelToken, Severity, SimError, SimResult};
use ohmic_results::{FilePart, Progress};

use super::limit::Finding;
use super::report::{Failure, LimitReport, Report, Yield};
use super::sampling::{Sampling, Stop, Verdict};
use super::tally::Tally;
use super::{Requirement, Verification};
use crate::{BatchObserver, BatchSettings, PointOutcome};

/// Points that are listed at once. The list of all of them would grow with the samples.
const POINTS_AT_ONCE: usize = 4096;

/// Failed points that a report names. The others are only counted.
const NAMED_FAILURES: usize = 20;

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
        Ok(run.report(whole, interrupted, stop))
    }
}

/// A run in progress.
struct Run<'a, 'b> {
    verification: &'a Verification,
    settings: VerifySettings<'b>,
    /// The conditions to simulate: those where a limit applies.
    conditions: Vec<usize>,
    /// What applies under each of them.
    applying: Vec<Vec<usize>>,
    limits: Vec<LimitState>,
    /// Finished samples, and those that keep all limits.
    total: usize,
    good: usize,
    points: usize,
    failed: usize,
    failures: Vec<Failure>,
}

/// What is known of one limit.
#[derive(Default)]
struct LimitState {
    tallies: Vec<(usize, Tally)>,
    /// The samples that keep this limit under every condition.
    good: usize,
}

/// The results of a sample under one condition.
struct Judged {
    condition: usize,
    findings: Vec<(usize, Finding)>,
    failure: Option<String>,
}

impl<'a, 'b> Run<'a, 'b> {
    fn new(verification: &'a Verification, settings: VerifySettings<'b>) -> SimResult<Self> {
        let Selection { condition, sample } = settings.selection;
        let count = verification.conditions.len();
        let refuse = |message: String| Err(SimError::Request(message));
        if condition.is_some_and(|condition| condition >= count) {
            return refuse(format!("there are only {count} conditions"));
        }
        if sample == Some(0) {
            return refuse("samples count from 1".to_owned());
        }
        if sample.is_some() && verification.sampling.is_none() {
            return refuse("the specification has no `.samples`".to_owned());
        }
        let applies = |at: usize| -> Vec<usize> {
            let limits = verification.requirements.iter().enumerate();
            limits.filter(|(_, limit)| limit.conditions.contains(&at)).map(|(n, _)| n).collect()
        };
        let chosen = (0..count).filter(|at| condition.is_none_or(|only| only == *at));
        let (conditions, applying): (Vec<_>, Vec<_>) =
            chosen.map(|at| (at, applies(at))).filter(|(_, limits)| !limits.is_empty()).unzip();
        if conditions.is_empty() {
            return refuse("no limit applies under this condition".to_owned());
        }
        let state = |limit: &Requirement| {
            let own = limit.conditions.iter().filter(|at| conditions.contains(at));
            LimitState { tallies: own.map(|at| (*at, Tally::default())).collect(), good: 0 }
        };
        Ok(Self {
            limits: verification.requirements.iter().map(state).collect(),
            verification,
            settings,
            conditions,
            applying,
            total: 0,
            good: 0,
            points: 0,
            failed: 0,
            failures: Vec::new(),
        })
    }

    /// Runs samples until there are enough. Returns whether the run was interrupted, and why it
    /// ended early.
    fn samples(&mut self, sampling: &Sampling) -> SimResult<(bool, Option<Stop>)> {
        let at_once = (POINTS_AT_ONCE / self.conditions.len()).max(1);
        for look in sampling.looks() {
            while self.total < look {
                let end = look.min(self.total + at_once);
                let numbers = self.total as u64 + 1..=end as u64;
                if self.block(&numbers.map(Some).collect::<Vec<_>>())? {
                    return Ok((true, None));
                }
            }
            if look < sampling.count
                && let Some(stop) = sampling.stop(self.good, self.total)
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
            before: self.points,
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
                self.count(&std::mem::take(&mut sample), number);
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
        let failure = failure(outcome);
        let requirements = &self.verification.requirements;
        let finding = |&at: &usize| {
            let limit = &requirements[at];
            let finding = match &failure {
                Some(reason) => Finding::Nothing(reason.clone()),
                None => find(limit, outcome),
            };
            (at, finding)
        };
        let findings: Vec<_> = self.applying[place].iter().map(finding).collect();
        let condition = self.conditions[place];
        if let Some(watch) = &mut self.settings.watch {
            watch(&Point { condition, sample, outcome, findings: &findings })?;
        }
        Ok(Judged { condition, findings, failure })
    }

    fn count(&mut self, sample: &[Judged], number: Option<u64>) {
        let mut holds = vec![true; self.limits.len()];
        for Judged { condition, findings, failure } in sample {
            self.points += 1;
            if let Some(reason) = failure {
                self.failed += 1;
                if self.failures.len() < NAMED_FAILURES {
                    let (condition, reason) = (*condition, reason.clone());
                    self.failures.push(Failure { condition, sample: number, reason });
                }
            }
            for (limit, finding) in findings {
                holds[*limit] &= finding.holds();
                let tallies = &mut self.limits[*limit].tallies;
                if let Some((_, tally)) = tallies.iter_mut().find(|(at, _)| at == condition) {
                    tally.add(finding, number);
                }
            }
        }
        self.total += 1;
        self.good += usize::from(holds.iter().all(|holds| *holds));
        for (limit, holds) in self.limits.iter_mut().zip(holds) {
            limit.good += usize::from(holds);
        }
    }

    fn report(self, sampling: Option<Sampling>, interrupted: bool, stop: Option<Stop>) -> Report {
        let total = self.total;
        let share = |good| {
            let sampling = sampling.filter(|_| total > 0)?;
            Some(Yield { good, total, interval: sampling.interval(good, total), stop })
        };
        // Without samples each condition has been counted like one, which must be good.
        let verdict = |good| match sampling {
            _ if interrupted => Verdict::Undecided,
            Some(sampling) => sampling.verdict(good, total),
            None if good == total => Verdict::Pass,
            None => Verdict::Miss,
        };
        let limit = |limit: LimitState| LimitReport {
            verdict: (!limit.tallies.is_empty()).then(|| verdict(limit.good)),
            share: share(limit.good).filter(|_| !limit.tallies.is_empty()),
            tallies: limit.tallies,
        };
        Report {
            verdict: verdict(self.good),
            overall: share(self.good),
            limits: self.limits.into_iter().map(limit).collect(),
            points: self.points,
            failed: self.failed,
            failures: self.failures,
            interrupted,
        }
    }
}

/// Why a point has no results that count, if so.
fn failure(outcome: &PointOutcome) -> Option<String> {
    if let Some(error) = &outcome.error {
        // What the compiler says is more useful than that there was an error.
        let mut errors = outcome.diagnostics.iter().filter(|d| d.severity == Severity::Error);
        return Some(errors.next().map_or_else(|| error.to_string(), |d| d.message.clone()));
    }
    outcome.analyses.iter().find_map(|run| {
        let failed = run.warnings.iter().find(|warning| warning.is_failure());
        let reason = run.error.as_ref().map(ToString::to_string);
        let reason = reason.or_else(|| failed.map(ToString::to_string))?;
        Some(format!("{}: {reason}", run.spec.name()))
    })
}

/// The value of a measurement at a point. If several analyses give it, the worst one counts.
fn find(limit: &Requirement, outcome: &PointOutcome) -> Finding {
    let measurements = outcome.analyses.iter().flat_map(|run| &run.measurements);
    let own = measurements.filter(|found| found.name.eq_ignore_ascii_case(&limit.measurement));
    let findings = own.map(|found| Finding::new(found.value.clone(), &limit.bounds));
    let worst =
        findings.reduce(|worst, next| if next.is_worse_than(&worst) { next } else { worst });
    worst.unwrap_or_else(|| {
        let mut errors = outcome.diagnostics.iter().filter(|d| d.severity == Severity::Error);
        let reason = errors.next().map(|error| error.message.clone());
        Finding::Nothing(reason.unwrap_or_else(|| "it was not measured".to_owned()))
    })
}

/// Counts points over all blocks.
struct Shifted<'a> {
    inner: &'a dyn BatchObserver,
    before: usize,
    total: usize,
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
