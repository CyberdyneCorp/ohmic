//! Runs analyses at one point or many, and makes results of what they gave.

use std::sync::Arc;

use ohmic_base::{CancelToken, SimResult};
use ohmic_session::{BatchSettings, PointOutcome, Save, Variation, select};

use crate::circuit::{Chosen, Circuit};
use crate::failure::{Failure, Outcome, Status};
use crate::messages::{Message, Messages};
use crate::request::{only_point, with_steps};
use crate::results::{Notes, Point, Results, place, reason};
use crate::signals::Origin;
use crate::work::{Meter, Watch};

/// Analyses that use several threads even at a single point.
const PARALLEL: [&str; 7] = ["pss", "hb", "pnoise", "pac", "pxf", "loadpull", "env"];

/// How to run, apart from what.
#[derive(Default)]
pub(crate) struct Running {
    /// The names of the signals to keep. None means all.
    pub(crate) signals: Vec<String>,
    pub(crate) jobs: usize,
    pub(crate) watch: Watch,
}

/// Results, and what went wrong with a part of them.
pub(crate) type Ran = (Results, Option<Failure>);

impl Circuit {
    /// Runs analyses of a netlist without a sweep.
    pub(crate) fn run(&self, analyses: Option<&str>, running: &Running) -> Outcome<Ran> {
        let chosen = self.chosen(analyses, &running.watch)?;
        let point = only_point(&chosen.session, &chosen.names)?;
        self.run_points(chosen, vec![point], running)
    }

    /// Runs analyses at all of these points, for every point of the netlist.
    pub(crate) fn sweep(
        &self,
        points: &[Variation],
        analyses: Option<&str>,
        running: &Running,
    ) -> Outcome<Ran> {
        let chosen = self.chosen(analyses, &running.watch)?;
        let points = with_steps(&chosen.session, points)?;
        self.run_points(chosen, points, running)
    }

    fn run_points(
        &self,
        Chosen { session, names, found }: Chosen,
        mut points: Vec<Variation>,
        running: &Running,
    ) -> Outcome<Ran> {
        session.check_request(&points, &names)?;
        session.retain_needed(&mut points, &names)?;
        let analyses = session.selected(&names)?;
        let is_parallel = analyses.iter().any(|spec| PARALLEL.contains(&spec.name()));
        let cancel = CancelToken::default();
        let meter = Meter::new(points.len(), analyses.len());
        let settings = BatchSettings {
            // Starting a thread for each core takes longer than many a simulation.
            jobs: if points.len() == 1 && !is_parallel { 1 } else { running.jobs },
            analyses: &names,
            observer: &meter,
            ..BatchSettings::new(&cancel)
        };
        let saves = running.signals.iter();
        let saves: Vec<_> =
            saves.map(|name| Save { analysis: None, signal: name.clone() }).collect();
        let mut lost = saves.clone();
        let mut notes = Notes::new(&self.found, found);
        let outcomes = running.watch.run_metered(&cancel, &meter, || {
            let mut outcomes = Vec::new();
            session.run_points(&points, &settings, |mut outcome| {
                keep(&mut outcome, &saves, &mut lost)?;
                outcomes.push(outcome);
                Ok(())
            })?;
            Ok(outcomes)
        })?;
        outcomes.iter().for_each(|outcome| notes.add(outcome));
        let failure = failure(&outcomes, &cancel);
        if failure.is_none() {
            let lost =
                lost.iter().map(|save| format!("no result has the signal `{}`", save.signal));
            notes.list.extend(lost.map(Message::of_result));
        }
        let point = |outcome: PointOutcome| {
            // Values of devices need every unknown.
            let origin = || Origin::new(Arc::clone(&session), outcome.variation.clone());
            let origin = saves.is_empty().then(origin);
            Point::new(outcome, origin)
        };
        let points = outcomes.into_iter().map(point).collect();
        let messages = Arc::new(Messages::new(notes.list));
        Ok((Results { points, messages, ..Results::default() }, failure))
    }
}

/// Reduces the tables to the signals in `saves`, and takes those that exist out of `lost`.
fn keep(outcome: &mut PointOutcome, saves: &[Save], lost: &mut Vec<Save>) -> SimResult<()> {
    if saves.is_empty() {
        return Ok(());
    }
    for table in outcome.analyses.iter_mut().flat_map(|analysis| &mut analysis.tables) {
        let selection = select(table, saves)?;
        lost.retain(|save| selection.missing.contains(save));
        *table = selection.table;
    }
    Ok(())
}

/// Says what failed, if anything did: the first failure, and how many points have one.
fn failure(outcomes: &[PointOutcome], cancel: &CancelToken) -> Option<Failure> {
    let mut failed = outcomes.iter().filter(|outcome| outcome.failure().is_some());
    let first = failed.next()?;
    if cancel.check().is_err() {
        return Some(Failure::stopped());
    }
    let count = failed.count() + 1;
    let analysis = first.analyses.iter().find(|analysis| analysis.error.is_some());
    let message = match (&first.error, analysis) {
        (None, Some(analysis)) => {
            let error = analysis.error.as_ref().map(ToString::to_string).unwrap_or_default();
            format!("{}: {error}", place(first, analysis.spec.name()))
        }
        _ => format!("{}: {}", place(first, "netlist"), reason(first).unwrap_or_default()),
    };
    let all = outcomes.len();
    let message =
        if all == 1 { message } else { format!("{message} ({count} of {all} points failed)") };
    Some(Failure::new(Status::Simulation, message))
}
