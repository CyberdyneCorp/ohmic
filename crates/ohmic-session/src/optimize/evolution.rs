//! Differential evolution: new places from the differences between known ones.
//!
//! The method is that of Storn and Price (J. Global Optim. 11, 1997) in the form "current to
//! p-best" of Zhang and Sanderson (IEEE Trans. Evol. Comput. 13, 2009). Factors are drawn anew for
//! each place instead of being learnt, which needs fewer rules.

use ohmic_base::Random;

use super::goals::Score;

/// The part of the places that count as the best ones.
const BEST_PART: f64 = 0.15;

/// The chance that a coordinate comes from the new place and not from the old one.
const CROSSOVER: f64 = 0.9;

/// A place in the unit cube with its score.
#[derive(Clone, Debug)]
pub(super) struct Member {
    pub(super) place: Vec<f64>,
    pub(super) score: Score,
}

/// Another place for each member. They all come from the members as they are, so they can be
/// tried at the same time.
pub(super) fn offspring(members: &[Member], random: &mut Random) -> Vec<Vec<f64>> {
    let mut order: Vec<usize> = (0..members.len()).collect();
    order.sort_by(|&a, &b| members[a].score.order(&members[b].score));
    let best = ((members.len() as f64 * BEST_PART).ceil() as usize).max(2).min(members.len());
    let child = |member: &Member| {
        let leader = &members[order[below(best, random)]].place;
        let one = &members[below(members.len(), random)].place;
        let other = &members[below(members.len(), random)].place;
        let factor = random.uniform().mul_add(0.5, 0.4);
        let always = below(member.place.len(), random);
        let coordinate = |(at, &old): (usize, &f64)| {
            if at != always && random.uniform() >= CROSSOVER {
                return old;
            }
            let new = old + factor * (leader[at] - old + one[at] - other[at]);
            // Half the way to the limit that it would cross.
            if new < 0.0 {
                old / 2.0
            } else if new > 1.0 {
                f64::midpoint(old, 1.0)
            } else {
                new
            }
        };
        member.place.iter().enumerate().map(coordinate).collect()
    };
    members.iter().map(child).collect()
}

/// Keeps the better one of each member and its child.
pub(super) fn select(members: &mut [Member], children: impl Iterator<Item = Member>) {
    for (member, child) in members.iter_mut().zip(children) {
        // An equal one replaces its parent, so that a plateau is crossed.
        if !member.score.is_better_than(&child.score) {
            *member = child;
        }
    }
}

/// The largest distance between two members along one coordinate.
pub(super) fn width(members: &[Member]) -> f64 {
    let count = members.first().map_or(0, |member| member.place.len());
    let along = |at: usize| {
        let values = members.iter().map(|member| member.place[at]);
        let (low, high) = (values.clone().fold(1.0, f64::min), values.fold(0.0, f64::max));
        high - low
    };
    (0..count).map(along).fold(0.0, f64::max)
}

/// Places that cover the unit cube evenly along every coordinate: a Latin hypercube (McKay,
/// Beckman and Conover, Technometrics 21, 1979).
pub(super) fn spread(count: usize, dimensions: usize, random: &mut Random) -> Vec<Vec<f64>> {
    let mut places = vec![Vec::with_capacity(dimensions); count];
    for _ in 0..dimensions {
        let mut cells: Vec<usize> = (0..count).collect();
        for at in (1..count).rev() {
            cells.swap(at, below(at + 1, random));
        }
        for (place, cell) in places.iter_mut().zip(cells) {
            place.push((cell as f64 + random.uniform()) / count as f64);
        }
    }
    places
}

/// A whole number below `count`.
fn below(count: usize, random: &mut Random) -> usize {
    ((random.uniform() * count as f64) as usize).min(count.saturating_sub(1))
}

/// Looks for the best place in the unit cube with a function that costs next to nothing. `start`
/// is one of the places to begin with.
pub(super) fn minimize(
    start: &[f64],
    generations: usize,
    random: &mut Random,
    score: impl Fn(&[f64]) -> Score,
) -> Vec<f64> {
    let member = |place: Vec<f64>| Member { score: score(&place), place };
    let count = (6 * start.len()).clamp(16, 60);
    let mut members: Vec<Member> = std::iter::once(start.to_vec())
        .chain(spread(count, start.len(), random))
        .map(member)
        .collect();
    for _ in 0..generations {
        let children = offspring(&members, random);
        select(&mut members, children.into_iter().map(member));
    }
    let better = |a: Member, b: Member| if b.score.is_better_than(&a.score) { b } else { a };
    members.into_iter().reduce(better).map_or_else(|| start.to_vec(), |best| best.place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spread_has_one_place_in_every_cell() {
        let places = spread(10, 3, &mut Random::new(3));
        for at in 0..3 {
            let mut cells: Vec<usize> =
                places.iter().map(|place| (place[at] * 10.0) as usize).collect();
            cells.sort_unstable();
            assert_eq!(cells, (0..10).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_smooth_function_reaches_its_minimum_within_the_cube() {
        // The minimum of the second coordinate lies outside.
        let score = |place: &[f64]| Score {
            missing: 0,
            beyond: 0.0,
            cost: (place[0] - 0.3).powi(2) + 5.0 * (place[1] - 1.2).powi(2),
        };
        let best = minimize(&[0.5, 0.5], 60, &mut Random::new(1), score);
        assert!((best[0] - 0.3).abs() < 1e-3 && best[1] > 0.999, "{best:?}");
    }
}
