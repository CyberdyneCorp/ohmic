//! The points that a netlist asks for with `.step`, `sweep` and `.alter`.

use ohmic_base::SimResult;
use ohmic_circuit::{Deck, StepTarget};

use crate::variation::too_many_points;
use crate::{DeviceSetting, MAX_POINTS, Session, Variation, product};

impl Session {
    /// The points that the netlist asks for: a single nominal point when it
    /// has no sweep. A parameter fixed when loading is not stepped.
    pub fn step_points(&self) -> SimResult<Vec<Variation>> {
        self.step_points_except(|_| false)
    }

    /// Like [`step_points`](Self::step_points), without the parameters that are
    /// `fixed`, now or when loading. The first `.step` varies fastest. Analyses with a sweep of
    /// their own come after the others, each at its points. The points of each
    /// `.alter` block follow those of the netlist above it.
    pub fn step_points_except(&self, fixed: impl Fn(&str) -> bool) -> SimResult<Vec<Variation>> {
        let is_given = |name: &str| self.overrides.iter().any(|(given, _)| given == name);
        let fixed = |name: &str| is_given(name) || fixed(name);
        if self.versions.altered.is_empty() {
            return points_of(&self.deck, &fixed);
        }
        let mut points = Vec::new();
        for (alteration, deck) in self.decks().enumerate() {
            let title =
                alteration.checked_sub(1).and_then(|block| self.deck.alterations.get(block));
            let version = Variation {
                name: title.filter(|title| !title.is_empty()).cloned(),
                alteration: Some(alteration),
                ..Variation::default()
            };
            points.extend(product(&points_of(deck, &fixed)?, &[version])?);
            if points.len() > MAX_POINTS {
                return Err(too_many_points());
            }
        }
        Ok(points)
    }

    /// How many points [`step_points`](Self::step_points) gives at most,
    /// without the memory that they need.
    #[must_use]
    pub fn point_count(&self) -> usize {
        self.decks().map(count_points).fold(0, usize::saturating_add)
    }

    /// The most unknowns of the circuit, over the netlist and its `.alter` blocks.
    #[must_use]
    pub fn unknown_count(&self) -> usize {
        let counts = self.decks().map(|deck| deck.circuit.topology.unknowns.len());
        counts.max().unwrap_or_default()
    }

    /// Leaves out the points at which none of the analyses with these names
    /// runs. No names means all.
    pub fn retain_needed(&self, points: &mut Vec<Variation>, names: &[String]) -> SimResult<()> {
        let chosen = self.chosen(names)?;
        points.retain(|point| chosen[point.version()].iter().any(|(place, _)| point.runs(*place)));
        Ok(())
    }
}

/// The points of the netlist above the first `.alter`, or after one of them.
fn points_of(deck: &Deck, fixed: &impl Fn(&str) -> bool) -> SimResult<Vec<Variation>> {
    let is_free =
        |target: &StepTarget| !matches!(target, StepTarget::Parameter(name) if fixed(name));
    let mut steps = vec![Variation::default()];
    for step in deck.steps.iter().filter(|step| is_free(&step.target)) {
        let point = |value: &f64| changed(Variation::default(), &step.target, *value);
        steps = product(&steps, &step.values.iter().map(point).collect::<Vec<_>>())?;
    }
    if deck.sweeps.is_empty() {
        return Ok(steps);
    }
    let mut own = Vec::new();
    let others = without_sweep(deck);
    if !others.is_empty() {
        own.push(Variation { analyses: Some(others), ..Variation::default() });
    }
    for sweep in &deck.sweeps {
        let start = Variation { analyses: Some(sweep.analyses.clone()), ..Variation::default() };
        let point = |row: &Vec<f64>| {
            let values = sweep.targets.iter().zip(row).filter(|(target, _)| is_free(target));
            values.fold(start.clone(), |point, (target, value)| changed(point, target, *value))
        };
        own.extend(sweep.rows.iter().map(point));
    }
    product(&own, &steps)
}

fn count_points(deck: &Deck) -> usize {
    let steps = deck.steps.iter().map(|step| step.values.len());
    let sweeps = deck.sweeps.iter().map(|sweep| sweep.rows.len()).sum::<usize>();
    let others = deck.sweeps.is_empty() || !without_sweep(deck).is_empty();
    steps.fold(sweeps + usize::from(others), usize::saturating_mul)
}

/// The analyses that run once at every point of `.step`.
fn without_sweep(deck: &Deck) -> Vec<usize> {
    let has_own = |place: &usize| deck.sweeps.iter().any(|sweep| sweep.analyses.contains(place));
    (0..deck.analyses.len()).filter(|place| !has_own(place)).collect()
}

/// `point` with another value for `target`.
pub(crate) fn changed(mut point: Variation, target: &StepTarget, value: f64) -> Variation {
    match target {
        StepTarget::Parameter(name) => point.parameters.push((name.clone(), value)),
        StepTarget::Device { instance, parameter } => point.devices.push(DeviceSetting {
            instance: instance.clone(),
            parameter: (*parameter).to_owned(),
            value,
        }),
    }
    point
}
