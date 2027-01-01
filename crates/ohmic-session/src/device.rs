//! Operating points of a sweep, solved together on another device.

use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::{SimError, SimResult};
use ohmic_circuit::Loaded;
use ohmic_device::AnalysisSpec;
use ohmic_engine::{DenseSolver, OperatingPoint, check_batch, solve_operating_points};
use rayon::prelude::*;

use crate::{BatchSettings, PointOutcome, Session, Source, Variation, batch};

/// Points solved together. More would hold more circuits in memory, and lose
/// more points when the run is cancelled. The documentation names this number.
const POINTS_PER_BATCH: usize = 4096;

/// A point that a [`DenseSolver`] has solved, and the name of that device.
pub(crate) struct Solved<'a> {
    pub(crate) point: OperatingPoint,
    pub(crate) device: &'a str,
}

/// A point whose circuit has been compiled.
struct Prepared {
    session: SimResult<Session>,
    outcome: PointOutcome,
}

impl Session {
    /// Whether [`BatchSettings::solver`] can take this netlist: every selected
    /// analysis must be `.op`, and the circuit must fit into a batch.
    pub fn check_solver(&self, analyses: &[String]) -> SimResult<()> {
        let selected = self.chosen(analyses)?.into_iter().flatten().map(|(_, spec)| spec);
        if let Some(other) = selected.into_iter().find(|spec| !matches!(spec, AnalysisSpec::Op)) {
            return Err(SimError::Request(format!(
                "only operating points can be solved in batches on another device, and `.{}` is \
                 selected; select `op` alone",
                other.name()
            )));
        }
        self.decks().try_for_each(|deck| check_batch(&deck.circuit))
    }

    /// [`run_points`](Self::run_points) with the operating points solved by
    /// `solver` where that works, and in the ordinary way where it does not.
    pub(crate) fn run_on_solver(
        &self,
        points: &[Variation],
        settings: &BatchSettings<'_>,
        solver: &dyn DenseSolver,
        mut deliver: impl FnMut(PointOutcome) -> SimResult<()>,
    ) -> SimResult<()> {
        let pool = batch::pool(settings.jobs, points.len())?;
        let done = AtomicUsize::new(0);
        let finished = || {
            let done = done.fetch_add(1, Ordering::Relaxed) + 1;
            settings.observer.finished(done, points.len());
        };
        for (number, chunk) in points.chunks(POINTS_PER_BATCH).enumerate() {
            let first = number * POINTS_PER_BATCH;
            let outcomes =
                pool.install(|| self.run_batch(first, chunk, settings, solver, &finished))?;
            outcomes.into_iter().try_for_each(&mut deliver)?;
        }
        Ok(())
    }

    fn run_batch(
        &self,
        first: usize,
        points: &[Variation],
        settings: &BatchSettings<'_>,
        solver: &dyn DenseSolver,
        finished: &(impl Fn() + Sync),
    ) -> SimResult<Vec<PointOutcome>> {
        let prepare = |(offset, variation): (usize, &Variation)| {
            let (session, outcome) = match settings.cancel.check() {
                Ok(()) => self.prepare(first + offset, variation),
                Err(error) => (Err(error), PointOutcome::new(first + offset, variation.clone())),
            };
            Prepared { session, outcome }
        };
        let mut prepared: Vec<Prepared> = points.par_iter().enumerate().map(prepare).collect();
        let solved = solve(&prepared, solver, settings)?;
        let finish = |(prepared, solved): (&mut Prepared, Option<OperatingPoint>)| {
            let solved = solved.map(|point| Solved { point, device: solver.device() });
            let cancelled = Err(SimError::Cancelled);
            let session = std::mem::replace(&mut prepared.session, cancelled);
            let outcome = &mut prepared.outcome;
            let source = Source { solved, rows: None };
            let run = |session: Self| session.run_selected(settings, source, outcome);
            let run = ohmic_engine::on_one_thread(|| session.and_then(run));
            outcome.error = run.err();
            finished();
        };
        prepared.par_iter_mut().zip(solved).with_max_len(1).for_each(finish);
        Ok(prepared.into_iter().map(|prepared| prepared.outcome).collect())
    }

    /// Compiles one point. What that found is in the outcome.
    pub(crate) fn prepare(
        &self,
        index: usize,
        variation: &Variation,
    ) -> (SimResult<Self>, PointOutcome) {
        let mut outcome = PointOutcome::new(index, variation.clone());
        let (session, loaded) = self.at(variation);
        if let Some(Loaded { diagnostics, sources, .. }) = loaded {
            (outcome.diagnostics, outcome.sources) = (diagnostics, sources);
        }
        (session, outcome)
    }
}

/// Solves what it can. Nothing is solved once the batch is cancelled; the
/// points then report that themselves.
fn solve(
    prepared: &[Prepared],
    solver: &dyn DenseSolver,
    settings: &BatchSettings<'_>,
) -> SimResult<Vec<Option<OperatingPoint>>> {
    let compiled = prepared.iter().enumerate();
    let compiled = compiled.filter_map(|(at, p)| Some((at, &p.session.as_ref().ok()?.deck)));
    let (places, circuits): (Vec<_>, Vec<_>) =
        compiled.map(|(at, deck)| (at, &deck.circuit)).unzip();
    let mut solved = vec![None; prepared.len()];
    match solve_operating_points(&circuits, solver, settings.cancel) {
        Ok(points) => places.into_iter().zip(points).for_each(|(at, point)| solved[at] = point),
        Err(SimError::Cancelled) => {}
        Err(error) => return Err(error),
    }
    Ok(solved)
}
