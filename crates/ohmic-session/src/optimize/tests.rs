//! The search on functions whose best values are known.

use ohmic_base::{Random, SimError};

use super::Ending;
use super::goals::{Goal, Goals, Results, Score};
use super::search::Search;
use super::space::tests::{series, variable};
use super::space::{Scale, Variable, combination, combinations};
use crate::verify::Bounds;

/// What a search gave.
struct Found {
    values: Vec<f64>,
    score: Score,
    tried: usize,
    ending: Ending,
}

fn at_least(least: f64) -> Goal {
    Goal::Within(Bounds { least: Some(least), ..Bounds::default() })
}

fn at_most(most: f64) -> Goal {
    Goal::Within(Bounds { most: Some(most), ..Bounds::default() })
}

/// A cube with these limits along every coordinate.
fn cube(count: usize, low: f64, high: f64) -> Vec<Variable> {
    vec![variable(low, high, Scale::Linear); count]
}

fn search(
    variables: &[Variable],
    goals: &[Goal],
    limit: usize,
    seed: u64,
    function: &dyn Fn(&[f64]) -> Results,
) -> Found {
    let mut simulate = |sets: &[Vec<f64>], results: &mut Vec<Results>| {
        results.extend(sets.iter().map(|values| function(values)));
        Ok(())
    };
    let goals = Goals::new(goals.to_vec());
    let mut search = Search::new(variables, goals, limit, seed, &mut simulate);
    let start: Vec<f64> = variables.iter().map(|variable| variable.value(0.9)).collect();
    let ending = search.run(&start).unwrap();
    let (tried, best) = (search.trials.len(), &search.trials[search.best]);
    Found { values: best.values.clone(), score: best.score, tried, ending }
}

/// How many places at random it takes to be as good, or `most` if they never are.
fn random_search(
    variables: &[Variable],
    goals: &[Goal],
    target: &Score,
    most: usize,
    seed: u64,
    function: &dyn Fn(&[f64]) -> Results,
) -> usize {
    let goals = Goals::new(goals.to_vec());
    let mut random = Random::new(seed);
    let is_good = |_: &usize| {
        let values: Vec<f64> = variables.iter().map(|v| v.value(random.uniform())).collect();
        !target.is_better_than(&goals.score(&function(&values)))
    };
    (0..most).find(is_good).map_or(most, |at| at + 1)
}

fn sphere(x: &[f64]) -> Results {
    vec![Some(x.iter().map(|x| (x - 1.0) * (x - 1.0)).sum())]
}

fn rosenbrock(x: &[f64]) -> Results {
    let term =
        |pair: &[f64]| 100.0 * (pair[1] - pair[0] * pair[0]).powi(2) + (1.0 - pair[0]).powi(2);
    vec![Some(x.windows(2).map(term).sum())]
}

/// The spring of Belegundu: wire, coil and number of turns for the least weight.
fn spring(x: &[f64]) -> Results {
    let (d, w, n) = (x[0], x[1], x[2]);
    let shear = (4.0 * w * w - d * w) / (12566.0 * (w * d.powi(3) - d.powi(4)));
    vec![
        Some((n + 2.0) * w * d * d),
        Some(1.0 - w.powi(3) * n / (71785.0 * d.powi(4))),
        Some(shear + 1.0 / (5108.0 * d * d) - 1.0),
        Some(1.0 - 140.45 * d / (w * w * n)),
        Some((w + d) / 1.5 - 1.0),
    ]
}

fn crescent(x: &[f64]) -> Results {
    vec![
        Some((x[0] - 10.0).powi(3) + (x[1] - 20.0).powi(3)),
        Some((x[0] - 5.0).powi(2) + (x[1] - 5.0).powi(2)),
        Some((x[0] - 6.0).powi(2) + (x[1] - 5.0).powi(2)),
    ]
}

/// Some values without a result, as where a circuit does not converge.
fn with_holes(x: &[f64]) -> Results {
    if (7.0 * x[0]).sin() > 0.8 { vec![None] } else { rosenbrock(x) }
}

/// The last digits are noise, as with other time steps.
fn noisy(x: &[f64]) -> Results {
    let noise = Random::new(x[0].to_bits() ^ x[1].to_bits()).uniform();
    sphere(x).into_iter().map(|value| value.map(|value| value + 1.0 + 1e-3 * noise)).collect()
}

#[test]
fn known_minima_are_found_with_fewer_attempts_than_at_random() {
    let (plane, space) = (cube(2, -5.0, 10.0), cube(3, -5.0, 10.0));
    let valley = cube(2, -2.0, 2.0);
    let goals = [Goal::Smallest];
    for (variables, function, tolerance, most) in [
        (&space, &sphere as &dyn Fn(&[f64]) -> Results, 1e-6, 300),
        (&valley, &rosenbrock, 1e-4, 400),
        (&plane, &noisy, 1.001, 250),
    ] {
        for seed in 1..=3 {
            let found = search(variables, &goals, 800, seed, function);
            let Score { cost, .. } = found.score;
            assert!(cost < tolerance && found.tried < most, "{cost} after {}", found.tried);
            assert_eq!(found.ending, Ending::Settled);
            // To be only as good as the tolerance.
            let target = Score { cost: tolerance, ..found.score };
            let random = random_search(variables, &goals, &target, 20_000, seed, function);
            assert!(random > 3 * found.tried, "{random} at random, {} here", found.tried);
        }
    }
}

#[test]
fn places_without_results_do_not_end_the_search() {
    // A hole can hide the best place, so not every seed finds it.
    let costs = [1, 2, 3, 4].map(|seed| {
        let found = search(&cube(2, -2.0, 2.0), &[Goal::Smallest], 800, seed, &with_holes);
        assert!(found.score.is_met() && found.score.cost < 1.0, "{}", found.score.cost);
        found.score.cost
    });
    assert!(costs.iter().filter(|cost| **cost < 0.05).count() >= 3, "{costs:?}");
    let nothing = |_: &[f64]| vec![None];
    let found = search(&cube(2, -2.0, 2.0), &[Goal::Smallest], 800, 1, &nothing);
    assert!(!found.score.is_met() && found.tried > 1);
}

#[test]
fn limits_hold_at_the_optimum() {
    // The published optimum of this problem (G06 of Koziel and Michalewicz) is -6961.814, in the
    // corner of a region that is 0.007 % of the whole.
    let (first, second) =
        (variable(13.0, 100.0, Scale::Linear), variable(0.0, 100.0, Scale::Linear));
    let goals = [Goal::Smallest, at_least(100.0), at_most(82.81)];
    // That of the spring is 0.012665.
    let parts = [(0.05, 0.2), (0.25, 1.3), (2.0, 15.0)];
    let parts = parts.map(|(low, high)| variable(low, high, Scale::Linear));
    let zero = at_most(0.0);
    let spring_goals = [Goal::Smallest, zero, zero, zero, zero];
    for seed in 1..=3 {
        let found = search(&[first.clone(), second.clone()], &goals, 600, seed, &crescent);
        assert!(found.score.is_met(), "{}", found.score.beyond);
        assert!((-6961.82..-6900.0).contains(&found.score.cost), "{}", found.score.cost);
        let found = search(&parts, &spring_goals, 800, seed, &spring);
        assert!(found.score.is_met(), "{}", found.score.beyond);
        assert!((0.012_665..0.013_3).contains(&found.score.cost), "{}", found.score.cost);
    }
}

#[test]
fn a_search_without_an_objective_ends_when_the_limits_hold() {
    let goals = [Goal::Within(Bounds { least: Some(8.9), most: Some(9.1), target: None })];
    let found = search(&cube(2, -5.0, 10.0), &goals, 600, 1, &sphere);
    assert!(found.score.is_met() && found.ending == Ending::Met && found.tried < 60);
}

#[test]
fn limits_that_exclude_each_other_leave_the_best_compromise() {
    let both = |x: &[f64]| vec![Some(x[0]), Some(x[0])];
    let goals = [at_least(3.0), at_most(2.0)];
    let found = search(&cube(1, 0.0, 10.0), &goals, 400, 1, &both);
    assert!(!found.score.is_met() && found.ending != Ending::Met);
    assert!((1.99..=3.01).contains(&found.values[0]), "{:?}", found.values);
}

#[test]
fn there_are_never_more_attempts_than_allowed() {
    for limit in [1, 5, 13, 50] {
        let found = search(&cube(3, -5.0, 10.0), &[Goal::Smallest], limit, 1, &sphere);
        assert_eq!((found.tried, found.ending), (limit, Ending::Limit));
    }
    // The start is the first one.
    let found = search(&cube(3, -5.0, 10.0), &[Goal::Smallest], 1, 1, &sphere);
    assert_eq!(found.values, [8.5; 3]);
}

#[test]
fn all_combinations_of_a_series_are_tried_if_they_are_few() {
    let parts = [series("E24", 1e3, 1e4), series("E24", 1e3, 1e4)];
    let error = |x: &[f64]| vec![Some((x[1] / (x[0] + x[1]) - 0.314_16).abs())];
    let best = |parts: &[Variable]| {
        let all = 0..combinations(parts).unwrap();
        all.map(|at| error(&combination(parts, at))[0].unwrap()).fold(f64::INFINITY, f64::min)
    };
    let found = search(&parts, &[Goal::Smallest], 700, 1, &error);
    assert_eq!((found.ending, found.tried), (Ending::Exhausted, 625));
    assert_eq!(found.score.cost, best(&parts));
    // With too many the search looks at a part of them, and may miss the best one.
    let many = [series("E96", 1e3, 1e5), series("E96", 1e3, 1e5)];
    let found = search(&many, &[Goal::Smallest], 600, 1, &error);
    let (cost, best) = (found.score.cost, best(&many));
    assert!(found.tried < 300 && (best..best + 1e-3).contains(&cost), "{cost} {best}");
}

#[test]
fn a_step_in_a_series_takes_the_other_values_along() {
    // Each value of the series needs another one beside it, so a step of one alone is never good.
    let parts = [series("E12", 1.0, 100.0), variable(1.0, 100.0, Scale::Log)];
    let function =
        |x: &[f64]| vec![Some((x[0] - 33.0).abs()), Some(x[0] * x[1]), Some(x[0] * x[1])];
    let goals = [Goal::Smallest, at_least(99.0), at_most(101.0)];
    for seed in 1..=8 {
        let found = search(&parts, &goals, 600, seed, &function);
        assert!(found.score.is_met() && found.values[0] == 33.0, "{seed}: {:?}", found.values);
    }
}

#[test]
fn stopping_keeps_what_was_finished() {
    let variables = cube(2, -5.0, 10.0);
    let mut sets_done = 0;
    let mut simulate = |sets: &[Vec<f64>], results: &mut Vec<Results>| {
        for values in sets {
            if sets_done == 20 {
                return Err(SimError::Cancelled);
            }
            results.push(sphere(values));
            sets_done += 1;
        }
        Ok(())
    };
    let goals = Goals::new(vec![Goal::Smallest]);
    let mut search = Search::new(&variables, goals, 600, 1, &mut simulate);
    assert_eq!(search.run(&[0.0, 0.0]).unwrap(), Ending::Interrupted);
    assert_eq!(search.trials.len(), 20);
    let best = search.trials[search.best].score;
    assert!(search.trials.iter().all(|trial| !trial.score.is_better_than(&best)));
    drop(search);
    let mut fail = |_: &[Vec<f64>], _: &mut Vec<Results>| Err(SimError::Request("no".to_owned()));
    let goals = Goals::new(vec![Goal::Smallest]);
    let mut search = Search::new(&variables, goals, 600, 1, &mut fail);
    assert!(search.run(&[0.0, 0.0]).is_err());
}
