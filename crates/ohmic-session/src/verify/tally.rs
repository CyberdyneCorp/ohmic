//! Counts results without keeping them.

use super::limit::{Bounds, Finding};

/// The worst result so far, and the sample that gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Worst {
    /// What was found.
    pub finding: Finding,
    /// The number of the sample, from 1, if there are random samples.
    pub sample: Option<u64>,
}

/// What is known of the results of one limit under one condition.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    /// The results so far.
    pub count: usize,
    /// Those that miss the limit.
    pub missed: usize,
    /// Those that are numbers. Only they are in the mean and the deviation.
    pub measured: usize,
    /// The worst one. Of several that are equally bad it is the first.
    pub worst: Option<Worst>,
    mean: f64,
    /// The sum of squared distances from the mean.
    squares: f64,
}

impl Tally {
    /// Adds a result, by the method of Welford (Technometrics 4, 1962).
    pub(super) fn add(&mut self, finding: &Finding, sample: Option<u64>) {
        self.count += 1;
        self.missed += usize::from(!finding.holds());
        if let Some(value) = finding.value() {
            self.measured += 1;
            let distance = value - self.mean;
            self.mean += distance / self.measured as f64;
            self.squares += distance * (value - self.mean);
        }
        if self.worst.as_ref().is_none_or(|worst| finding.is_worse_than(&worst.finding)) {
            self.worst = Some(Worst { finding: finding.clone(), sample });
        }
    }

    /// The mean of the numbers.
    #[must_use]
    pub fn mean(&self) -> Option<f64> {
        (self.measured > 0).then_some(self.mean)
    }

    /// The standard deviation of the numbers, estimated from the sample.
    #[must_use]
    pub fn deviation(&self) -> Option<f64> {
        (self.measured > 1).then(|| (self.squares / (self.measured - 1) as f64).sqrt())
    }

    /// See [`Bounds::capability`].
    #[must_use]
    pub fn capability(&self, bounds: &Bounds) -> Option<f64> {
        bounds.capability(self.mean()?, self.deviation()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_failures() {
        let bounds = Bounds { most: Some(1e6 + 3.0), ..Bounds::default() };
        let mut tally = Tally::default();
        assert_eq!((tally.mean(), tally.deviation()), (None, None));
        for (index, value) in [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0].into_iter().enumerate() {
            tally.add(&Finding::new(Ok(1e6 + value), &bounds), Some(index as u64 + 1));
        }
        assert_eq!((tally.count, tally.missed), (8, 7));
        assert_eq!(tally.mean(), Some(1e6 + 5.0));
        assert!((tally.deviation().unwrap_or(0.0) - (32.0_f64 / 7.0).sqrt()).abs() < 1e-9);
        assert_eq!(tally.worst.as_ref().and_then(|worst| worst.sample), Some(8));
        for sample in 9..=10 {
            tally.add(&Finding::Nothing("no convergence".to_owned()), Some(sample));
        }
        assert_eq!((tally.count, tally.missed, tally.measured), (10, 9, 8));
        assert_eq!(tally.worst.and_then(|worst| worst.sample), Some(9));
    }
}
