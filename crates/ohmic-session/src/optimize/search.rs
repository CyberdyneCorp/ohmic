//! The search itself, for anything that gives results for values.
//!
//! It covers the whole range first and then narrows: a few places everywhere, a local search from
//! the best of them, differential evolution over the whole range, and a local search again. The
//! steps have fixed sizes, whatever the number of threads, so a seed always gives the same answer.

use std::collections::HashMap;

use ohmic_base::{Random, SimError, SimResult};

use super::Ending;
use super::evolution::{self, Member, minimize, offspring, select, spread};
use super::goals::{Goals, Results, Score};
use super::space::{Scale, Variable, combination, combinations};
use super::surrogate::{Surrogate, wanted};

/// How often the whole range is searched again while some limit does not hold.
const ROUNDS: usize = 3;

/// Generations without a clear gain after which the global search ends.
const PATIENCE: usize = 6;

/// Members of a generation that are as close as this need no differences any more.
const NARROW: f64 = 0.02;

/// Half the width of the first local model, as a part of the whole range.
const FIRST_RADIUS: f64 = 0.2;

/// The same after a step in a series, near a place that is known well.
const NEXT_RADIUS: f64 = 0.1;

/// The local search ends below this. On a logarithmic scale over two decades it is 0.05 %.
const LAST_RADIUS: f64 = 1e-4;

/// The proposals of one step: the part of the region where each looks, and by how much its limits
/// are tighter. A model is never exact, so a proposal right at a limit is often just beyond it.
const PROPOSALS: [(f64, f64); 3] = [(1.0, 1e-3), (0.5, 1e-5), (0.2, 0.0)];

/// Places that are closer than this part of the radius tell a model the same.
const SAME: f64 = 0.02;

/// Combinations of series that are tried at once if all are to be tried.
const COMBINATIONS_AT_ONCE: usize = 64;

/// With more steps than this in the series of all variables, no two are made at the same time.
const MOST_IN_PAIRS: usize = 12;

/// One set of values that was tried.
pub(super) struct Trial {
    pub(super) values: Vec<f64>,
    place: Vec<f64>,
    results: Results,
    pub(super) score: Score,
}

/// Adds the results of each set of values, in their order. An error may come after some of them.
pub(super) type Simulate<'a> = dyn FnMut(&[Vec<f64>], &mut Vec<Results>) -> SimResult<()> + 'a;

/// Why a search ends in the middle of a step.
enum Halt {
    Ending(Ending),
    Error(SimError),
}

pub(super) struct Search<'a> {
    variables: &'a [Variable],
    goals: Goals,
    simulate: &'a mut Simulate<'a>,
    /// The most sets of values to try.
    limit: usize,
    random: Random,
    pub(super) trials: Vec<Trial>,
    /// The places in `trials`, by the bits of the values.
    known: HashMap<Vec<u64>, usize>,
    /// The place of the best trial, the first of several.
    pub(super) best: usize,
}

impl<'a> Search<'a> {
    pub(super) fn new(
        variables: &'a [Variable],
        goals: Goals,
        limit: usize,
        seed: u64,
        simulate: &'a mut Simulate<'a>,
    ) -> Self {
        let random = Random::for_run(seed, 0);
        let (trials, known) = (Vec::new(), HashMap::new());
        Self { variables, goals, simulate, limit, random, trials, known, best: 0 }
    }

    /// Searches, beginning with the values `start`.
    pub(super) fn run(&mut self, start: &[f64]) -> SimResult<Ending> {
        match self.steps(start) {
            Ok(ending) | Err(Halt::Ending(ending)) => Ok(ending),
            Err(Halt::Error(error)) => Err(error),
        }
    }

    fn steps(&mut self, start: &[f64]) -> Result<Ending, Halt> {
        let start: Vec<f64> =
            self.variables.iter().zip(start).map(|(v, value)| v.place(*value)).collect();
        if let Some(count) = combinations(self.variables).filter(|count| *count <= self.limit) {
            self.try_places(&[start])?;
            return self.every_combination(count);
        }
        for round in 0..ROUNDS {
            let mut places = spread(self.population(), self.variables.len(), &mut self.random);
            if round == 0 {
                places[0].clone_from(&start);
            }
            let mut members = self.members(places)?;
            if round == 0 {
                self.narrow()?;
            }
            let before = self.best;
            self.evolve(&mut members)?;
            if round > 0 || self.best != before {
                self.narrow()?;
            }
            if self.score().is_met() {
                break;
            }
        }
        Ok(Ending::Settled)
    }

    fn population(&self) -> usize {
        (8 * self.variables.len()).clamp(12, 64)
    }

    fn score(&self) -> Score {
        self.trials.get(self.best).map_or(Score::NONE, |trial| trial.score)
    }

    fn every_combination(&mut self, count: usize) -> Result<Ending, Halt> {
        let all: Vec<usize> = (0..count).collect();
        for part in all.chunks(COMBINATIONS_AT_ONCE) {
            let values = part.iter().map(|index| combination(self.variables, *index)).collect();
            self.try_values(values)?;
        }
        Ok(Ending::Exhausted)
    }

    fn try_places(&mut self, places: &[Vec<f64>]) -> Result<Vec<usize>, Halt> {
        let values = |place: &Vec<f64>| -> Vec<f64> {
            self.variables.iter().zip(place).map(|(variable, at)| variable.value(*at)).collect()
        };
        self.try_values(places.iter().map(values).collect())
    }

    /// Simulates what is not known yet, and returns the trials with these values. Halts when the
    /// search is over.
    fn try_values(&mut self, sets: Vec<Vec<f64>>) -> Result<Vec<usize>, Halt> {
        let key =
            |values: &Vec<f64>| values.iter().map(|value| value.to_bits()).collect::<Vec<_>>();
        let first = self.trials.len();
        let mut new: Vec<Vec<f64>> = Vec::new();
        let mut found = Vec::with_capacity(sets.len());
        let mut is_over = false;
        for values in sets {
            let key = key(&values);
            if let Some(at) = self.known.get(&key) {
                found.push(*at);
            } else if first + new.len() < self.limit {
                found.push(first + new.len());
                self.known.insert(key, first + new.len());
                new.push(values);
            } else {
                is_over = true;
            }
        }
        let mut results = Vec::with_capacity(new.len());
        let outcome = if new.is_empty() { Ok(()) } else { (self.simulate)(&new, &mut results) };
        self.add(new, results);
        match outcome {
            Err(SimError::Cancelled) => Err(Halt::Ending(Ending::Interrupted)),
            Err(error) => Err(Halt::Error(error)),
            Ok(()) if self.score().is_met() && !self.goals.has_objective() => {
                Err(Halt::Ending(Ending::Met))
            }
            Ok(()) if is_over => Err(Halt::Ending(Ending::Limit)),
            Ok(()) => Ok(found),
        }
    }

    fn add(&mut self, sets: Vec<Vec<f64>>, results: Vec<Results>) {
        if self.trials.is_empty() {
            self.goals.settle(results.iter());
        }
        for (values, results) in sets.into_iter().zip(results) {
            let place = self.variables.iter().zip(&values).map(|(v, value)| v.place(*value));
            let (place, score) = (place.collect(), self.goals.score(&results));
            if score.is_better_than(&self.score()) {
                self.best = self.trials.len();
            }
            self.trials.push(Trial { values, place, results, score });
        }
    }

    fn members(&mut self, places: Vec<Vec<f64>>) -> Result<Vec<Member>, Halt> {
        let found = self.try_places(&places)?;
        let member =
            |(place, at): (Vec<f64>, usize)| Member { place, score: self.trials[at].score };
        Ok(places.into_iter().zip(found).map(member).collect())
    }

    /// The global search. It leaves a quarter of the trials for the local one.
    fn evolve(&mut self, members: &mut [Member]) -> Result<(), Halt> {
        // What the local search has found takes part.
        if let Some(worst) = members.iter_mut().max_by(|a, b| a.score.order(&b.score)) {
            let Trial { place, score, .. } = &self.trials[self.best];
            *worst = Member { place: place.clone(), score: *score };
        }
        let mut idle = 0;
        while idle < PATIENCE
            && evolution::width(members) > NARROW
            && self.trials.len() < self.limit - self.limit / 4
        {
            let before = self.score();
            let children = offspring(members, &mut self.random);
            let children = self.members(children)?;
            select(members, children.into_iter());
            idle = if self.score().is_clearly_better_than(&before) { 0 } else { idle + 1 };
        }
        Ok(())
    }

    /// The local search around the best place, for the values between limits and those of series.
    fn narrow(&mut self) -> Result<(), Halt> {
        // Without results there is nothing to fit.
        if self.trials[self.best].score.missing > 0 {
            return Ok(());
        }
        self.follow_models(FIRST_RADIUS)?;
        loop {
            let before = self.score();
            self.step_through_series()?;
            if self.free().is_empty() || !self.score().is_clearly_better_than(&before) {
                return Ok(());
            }
            self.follow_models(NEXT_RADIUS)?;
        }
    }

    /// Follows models in a region that grows with success and shrinks without it.
    fn follow_models(&mut self, mut radius: f64) -> Result<(), Halt> {
        while radius > LAST_RADIUS {
            let (before, centre) = (self.score(), self.trials[self.best].place.clone());
            let places = self.proposals(&centre, radius);
            self.try_places(&places)?;
            if !self.score().is_clearly_better_than(&before) {
                radius /= 2.0;
                continue;
            }
            let new = &self.trials[self.best].place;
            if distance(new, &centre) > 0.9 * radius {
                radius = (2.0 * radius).min(FIRST_RADIUS);
            }
        }
        Ok(())
    }

    /// The variables that are not of a series.
    fn free(&self) -> Vec<usize> {
        let is_free = |at: &usize| self.variables[*at].count().is_none();
        (0..self.variables.len()).filter(is_free).collect()
    }

    /// Places to try within `radius` of the centre.
    fn proposals(&mut self, centre: &[f64], radius: f64) -> Vec<Vec<f64>> {
        let count = centre.len();
        let within = |cube: &[f64], part: f64| -> Vec<f64> {
            let at = |(at, centre): (&f64, &f64)| {
                let radius = part * radius;
                let (low, high) = ((centre - radius).max(0.0), (centre + radius).min(1.0));
                at.mul_add(high - low, low)
            };
            cube.iter().zip(centre).map(at).collect()
        };
        let known = self.near(centre, radius);
        let missing = (count + 2).saturating_sub(known.len());
        let surrogate = (missing == 0).then(|| Surrogate::fit(centre, radius, &known)).flatten();
        let mut random = self.random.clone();
        let Some(surrogate) = surrogate else {
            let places = spread(missing.max(4), count, &mut random);
            self.random = random;
            return places.iter().map(|place| within(place, 1.0)).collect();
        };
        let (variables, goals) = (self.variables, &self.goals);
        let start = vec![0.5; count];
        let mut places: Vec<Vec<f64>> = Vec::new();
        for (part, tighter) in PROPOSALS {
            let score = |cube: &[f64]| {
                let place = on_series(variables, within(cube, part));
                goals.score_within(&surrogate.results(&place), tighter)
            };
            let generations = 40 + 12 * count;
            let place = within(&minimize(&start, generations, &mut random, score), part);
            let mut others = places.iter().map(Vec::as_slice).chain(known.iter().map(|k| k.0));
            if others.all(|other| distance(other, &place) > SAME * radius) {
                places.push(place);
            }
        }
        // Those that no model has asked for show where it is wrong.
        let others = spread(PROPOSALS.len() + 1 - places.len(), count, &mut random);
        places.extend(others.iter().map(|place| within(place, 1.0)));
        self.random = random;
        places
    }

    /// The nearest trials with all results, no more than a model needs.
    fn near(&self, centre: &[f64], radius: f64) -> Vec<(&[f64], Vec<f64>)> {
        let mut near: Vec<(f64, &Trial)> =
            self.trials.iter().map(|trial| (distance(&trial.place, centre), trial)).collect();
        near.retain(|(distance, trial)| *distance <= 2.0 * radius && trial.score.missing == 0);
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut chosen: Vec<(&[f64], Vec<f64>)> = Vec::new();
        for (_, trial) in near {
            if chosen.len() == wanted(centre.len()) {
                break;
            }
            if chosen.iter().all(|(place, _)| distance(place, &trial.place) > SAME * radius) {
                chosen.push((&trial.place, trial.results.iter().copied().flatten().collect()));
            }
        }
        chosen
    }

    /// Tries the next values of each series, and of each two at the same time, until none is
    /// better. Two together matter where only their ratio counts. The other variables stay, or go
    /// where a model expects the best place for the new value.
    fn step_through_series(&mut self) -> Result<(), Halt> {
        loop {
            let (best, before) = (self.best, self.score());
            let single = self.steps_from(&self.trials[best].values, 0);
            let mut sets: Vec<Vec<f64>> = single.iter().map(|(_, values)| values.clone()).collect();
            if single.len() <= MOST_IN_PAIRS {
                let second = |(at, values): &(usize, Vec<f64>)| self.steps_from(values, at + 1);
                sets.extend(single.iter().flat_map(second).map(|(_, values)| values));
            }
            let free = self.free();
            if !free.is_empty() {
                let places = self.adapted(&single, &free);
                self.try_places(&places)?;
            }
            self.try_values(sets)?;
            // With values between limits there may always be a slightly better one.
            let goes_on = if free.is_empty() {
                self.best != best
            } else {
                self.score().is_clearly_better_than(&before)
            };
            if !goes_on {
                return Ok(());
            }
        }
    }

    /// For each step in a series the places where models expect the best values of the `free`
    /// variables.
    fn adapted(&mut self, steps: &[(usize, Vec<f64>)], free: &[usize]) -> Vec<Vec<f64>> {
        let centre = &self.trials[self.best].place;
        let mut random = self.random.clone();
        let mut places = Vec::new();
        for (at, values) in steps {
            let mut target = centre.clone();
            target[*at] = self.variables[*at].place(values[*at]);
            let radius = distance(&target, centre).max(NEXT_RADIUS);
            let known = self.near(centre, radius);
            let Some(surrogate) = Surrogate::fit(centre, radius, &known) else { continue };
            let place = |cube: &[f64]| {
                let mut place = target.clone();
                for (at, part) in free.iter().zip(cube) {
                    let shift = 2.0f64.mul_add(*part, -1.0) * radius;
                    place[*at] = (centre[*at] + shift).clamp(0.0, 1.0);
                }
                place
            };
            for tighter in [1e-2, 1e-3] {
                let score = |cube: &[f64]| {
                    self.goals.score_within(&surrogate.results(&place(cube)), tighter)
                };
                let start = vec![0.5; free.len()];
                let found = minimize(&start, 40 + 12 * free.len(), &mut random, score);
                places.push(place(&found));
            }
        }
        self.random = random;
        places
    }

    /// One step up and down in the series of each variable from the one at `first` on, with the
    /// place of the variable.
    fn steps_from(&self, values: &[f64], first: usize) -> Vec<(usize, Vec<f64>)> {
        let mut steps = Vec::new();
        for (at, variable) in self.variables.iter().enumerate().skip(first) {
            for next in variable.neighbours(values[at]) {
                let mut values = values.to_vec();
                values[at] = next;
                steps.push((at, values));
            }
        }
        steps
    }
}

/// The largest distance along one coordinate.
fn distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
}

/// The place whose values the simulation would take: those of a series are few.
fn on_series(variables: &[Variable], mut place: Vec<f64>) -> Vec<f64> {
    for (at, variable) in place.iter_mut().zip(variables) {
        if matches!(variable.scale, Scale::Series(_)) {
            *at = variable.place(variable.value(*at));
        }
    }
    place
}
