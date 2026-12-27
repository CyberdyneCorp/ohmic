//! When digital nodes are open, which their numbers cannot say.

use std::collections::BTreeMap;

/// The times at which nothing drives a digital node, the state `z` of Verilog. The column of the
/// node has the level that is left then, usually 0.5 as for an unknown one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Openings {
    /// For each column the times at which it begins and ends to be open, in turn.
    columns: BTreeMap<usize, Vec<f64>>,
}

impl Openings {
    /// Notes that a column is open from `at` on, or that it no longer is.
    pub fn set(&mut self, column: usize, at: f64, is_open: bool) {
        let times = self.columns.entry(column).or_default();
        if (times.len() % 2 == 1) != is_open {
            times.push(at);
        }
        if times.is_empty() {
            self.columns.remove(&column);
        }
    }

    /// Whether a column is open at a time. A change at this time counts.
    #[must_use]
    pub fn is_open(&self, column: usize, at: f64) -> bool {
        self.times(column).partition_point(|time| *time <= at) % 2 == 1
    }

    /// The times at which a column begins and ends to be open, in turn.
    #[must_use]
    pub fn times(&self, column: usize) -> &[f64] {
        self.columns.get(&column).map_or(&[], Vec::as_slice)
    }

    /// Whether no column is ever open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    /// Every change in the order of time, with its column and whether it is open from then on.
    #[must_use]
    pub fn in_order(&self) -> Vec<(f64, usize, bool)> {
        let of_column = |(column, times): (&usize, &Vec<f64>)| {
            let column = *column;
            let change = move |(index, at)| (at, column, index % 2 == 0);
            times.clone().into_iter().enumerate().map(change).collect::<Vec<_>>()
        };
        let mut all: Vec<_> = self.columns.iter().flat_map(of_column).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_count_from_their_time_on() {
        let mut openings = Openings::default();
        openings.set(3, 0.0, false);
        assert!(openings.is_empty());
        openings.set(3, 1.0, true);
        openings.set(3, 1.5, true);
        openings.set(3, 2.0, false);
        openings.set(1, 1.5, true);
        assert_eq!(openings.times(3), [1.0, 2.0]);
        let states = [0.5, 1.0, 1.9, 2.0].map(|at| openings.is_open(3, at));
        assert_eq!(states, [false, true, true, false]);
        assert!(!openings.is_open(2, 1.0));
        assert_eq!(openings.in_order(), [(1.0, 3, true), (1.5, 1, true), (2.0, 3, false)]);
    }
}
