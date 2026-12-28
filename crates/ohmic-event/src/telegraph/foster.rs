//! The closest line without echoes of the future for tables of its matrices.
//!
//! Currents in a conductor spread like heat, and a dielectric relaxes. Both give
//! an impedance or an admittance of the form that Foster found for networks of
//! resistances and one kind of storage ("A reactance theorem", Bell Syst. Tech. J.
//! 3, 1924):
//!
//! `K0 + s M + sum A s / (s + p)`
//!
//! where all `p` are positive and no `A` has a negative eigenvalue. Every such line
//! is causal and passive, whatever the numbers are. The rates `p` lie on a fixed
//! grid, equally far apart in their logarithm, so that `M` and all `A` follow from a
//! problem of least squares with one minimum. Vector fitting (Gustavsen and Semlyen,
//! IEEE Trans. Power Delivery 14, 1999) also looks for the rates, which takes fewer
//! of them, but its result can be active and then has to be repaired.
//!
//! What the constraint adds is solved by the alternating direction method of
//! multipliers (Boyd and others, Foundations and Trends in Machine Learning 3,
//! 2011): one step solves the equations, the next one takes negative eigenvalues
//! away.

use std::f64::consts::TAU;

use ohmic_base::{CancelToken, SimResult};

use super::growth::Relaxation;
use super::matrix::{Matrix, larger};
use super::sampled::LineTable;

/// The distance of two rates in their logarithm. The error is about
/// `2 exp(-pi^2 / SPACING)`.
const SPACING: f64 = 0.7;
/// The rates go from this share of the first frequency to this multiple of the
/// last one.
const RANGE: [f64; 2] = [0.1, 30.0];
/// The most rates. Those of a table over 20 decades are further apart.
const MOST_RATES: f64 = 80.0;
/// How much the real part counts beside the size of the whole.
const LEAST_LOSS: f64 = 1e-3;
/// The weight of the value at infinity beside all others.
const WEIGHT_OF_INFINITY: f64 = 0.3;
/// Parameters of the iteration: the penalty, the relaxation, the most steps and
/// the change that ends it.
const PENALTY: f64 = 1e-3;
const RELAXATION: f64 = 1.6;
const MOST_STEPS: usize = 3000;
/// Lines with more conductors than this take fewer steps, down to a tenth.
const FEW: usize = 4;
const SMALL_CHANGE: f64 = 1e-9;
/// Relaxations that add less than this share are none.
const NEGLIGIBLE: f64 = 1e-9;

/// `K0 + s M + sum A s / (s + p)` without `K0`, which is the first value of a table.
#[derive(Clone, Debug)]
pub(super) struct Fit {
    /// `M`
    pub(super) storage: Matrix<f64>,
    pub(super) relaxations: Vec<Relaxation<Matrix<f64>>>,
    /// The largest difference at a frequency of the tables, as a share of the
    /// impedance or admittance there, and that frequency.
    pub(super) misfit: (f64, f64),
}

/// `M` and all `A`.
type Solution = (Matrix<f64>, Vec<Matrix<f64>>);

/// The least squares problem.
struct Problem {
    rates: Vec<f64>,
    /// `sum a a^T`, `sum a b` and `sum b b` over all rows, for the factors `a` of the
    /// relaxations and `b` of `M`.
    squares: Matrix<f64>,
    beside: Vec<f64>,
    last: f64,
    /// `sum a D` and `sum b D` for the wanted values `D`.
    wanted: Vec<Matrix<f64>>,
    of_storage: Matrix<f64>,
}

impl Problem {
    fn new(rates: Vec<f64>, size: usize) -> Self {
        let nothing = Matrix::new(size, |_, _| 0.0);
        Self {
            squares: Matrix::new(rates.len(), |_, _| 0.0),
            beside: vec![0.0; rates.len()],
            last: 0.0,
            wanted: vec![nothing.clone(); rates.len()],
            of_storage: nothing,
            rates,
        }
    }

    /// Asks for `sum factors A + factor M = value`.
    fn add(&mut self, factors: &[f64], factor: f64, value: &Matrix<f64>) {
        self.squares.add_square(factors);
        for ((beside, wanted), own) in self.beside.iter_mut().zip(&mut self.wanted).zip(factors) {
            *beside += own * factor;
            wanted.add(*own, value);
        }
        self.last += factor * factor;
        self.of_storage.add(factor, value);
    }

    /// The solution. Nothing if the numbers are too far apart.
    fn solve(&self, cancel: &CancelToken) -> SimResult<Option<Solution>> {
        // Without `M`, and with columns of the same size.
        let rest = |i: usize, j: usize| {
            self.squares.at(i, j) - self.beside[i] * self.beside[j] / self.last
        };
        let scales: Vec<f64> =
            (0..self.rates.len()).map(|k| rest(k, k).max(1e-300).sqrt()).collect();
        let squares = Matrix::new(scales.len(), |i, j| {
            rest(i, j) / (scales[i] * scales[j]) + if i == j { PENALTY } else { 0.0 }
        });
        let Some([_, inverse]) = squares.root() else { return Ok(None) };
        let inverse = inverse.transposed().times(&inverse);
        let wanted: Vec<_> = self
            .wanted
            .iter()
            .enumerate()
            .map(|(k, wanted)| {
                let known = wanted.plus(-self.beside[k] / self.last, &self.of_storage);
                known.scaled(1.0 / scales[k])
            })
            .collect();
        let sizes = passive(&inverse, &wanted, cancel)?;
        let sizes: Vec<_> =
            sizes.iter().zip(&scales).map(|(size, scale)| size.scaled(1.0 / scale)).collect();
        let known = sizes
            .iter()
            .zip(&self.beside)
            .fold(self.of_storage.clone(), |sum, (size, beside)| sum.plus(-beside, size));
        Ok(Some((known.scaled(1.0 / self.last), sizes)))
    }
}

/// The matrices without negative eigenvalues that come closest to the equations with
/// this `inverse`.
fn passive(
    inverse: &Matrix<f64>,
    wanted: &[Matrix<f64>],
    cancel: &CancelToken,
) -> SimResult<Vec<Matrix<f64>>> {
    let nothing = wanted.iter().map(|matrix| matrix.scaled(0.0)).collect::<Vec<_>>();
    let (mut found, mut debts) = (nothing.clone(), nothing);
    let size = wanted.first().map_or(1, Matrix::size).max(FEW);
    let steps = (MOST_STEPS * FEW * FEW / (size * size)).max(MOST_STEPS / 10);
    for _ in 0..steps {
        cancel.check()?;
        let sides: Vec<_> = wanted
            .iter()
            .zip(found.iter().zip(&debts))
            .map(|(wanted, (found, debt))| wanted.plus(PENALTY, &found.plus(-1.0, debt)))
            .collect();
        let (mut change, mut largest) = (0.0_f64, 0.0_f64);
        for (k, (found, debt)) in found.iter_mut().zip(&mut debts).enumerate() {
            let mut free = found.scaled(0.0);
            sides.iter().zip(inverse.row(k)).for_each(|(side, &factor)| free.add(factor, side));
            let ahead = free.scaled(RELAXATION).plus(1.0 - RELAXATION, found).plus(1.0, debt);
            let next = ahead.without_negative();
            change = change.max(next.plus(-1.0, found).largest());
            largest = largest.max(next.largest());
            *debt = ahead.plus(-1.0, &next);
            *found = next;
        }
        if change <= SMALL_CHANGE * largest {
            break;
        }
    }
    Ok(found)
}

/// The factors of the real and the imaginary part of all relaxations.
fn parts(rates: &[f64], omega: f64) -> [Vec<f64>; 2] {
    let real = |rate: &f64| 1.0 / (1.0 + (rate / omega).powi(2));
    let imaginary = |rate: &f64| 1.0 / (rate / omega + omega / rate);
    [rates.iter().map(real).collect(), rates.iter().map(imaginary).collect()]
}

fn rates(first: f64, last: f64) -> Vec<f64> {
    let [low, high] = [RANGE[0] * first, RANGE[1] * last].map(|frequency| (TAU * frequency).ln());
    let count = ((high - low) / SPACING).ceil().min(MOST_RATES);
    (0..=count as u32).map(|k| (low + (high - low) * f64::from(k) / count).exp()).collect()
}

/// The frequencies above zero, each with the root of its share of the logarithmic
/// axis.
fn weighted(frequencies: &[f64]) -> Vec<(f64, f64)> {
    let frequencies: Vec<f64> = frequencies.iter().copied().filter(|&f| f > 0.0).collect();
    let last = frequencies.len().saturating_sub(1);
    let whole = (frequencies.last().copied().unwrap_or(1.0)
        / frequencies.first().copied().unwrap_or(1.0))
    .ln();
    let share = |k: usize| {
        let (from, to) = (frequencies[k.saturating_sub(1)], frequencies[last.min(k + 1)]);
        if last == 0 { 1.0 } else { ((to / from).ln() / (2.0 * whole)).sqrt() }
    };
    (0..frequencies.len()).map(|k| (frequencies[k], share(k))).collect()
}

/// Two tables in units in which the last storage is 1 for all conductors.
struct View<'a> {
    loss: &'a LineTable,
    storage: &'a LineTable,
    scale: Matrix<f64>,
}

impl View<'_> {
    fn seen(&self, table: &LineTable, frequency: f64) -> Matrix<f64> {
        self.scale.around(&table.at(frequency))
    }

    /// The typical size of the loss and of the whole at a frequency.
    fn sizes(&self, frequency: f64) -> [f64; 2] {
        let mean = |table| self.seen(table, frequency).trace() / self.scale.size() as f64;
        let loss = mean(self.loss).abs();
        [loss, loss.hypot(TAU * frequency * mean(self.storage))]
    }

    /// Asks for the values at these frequencies of both tables.
    fn problem(
        &self,
        places: [&[(f64, f64)]; 2],
        rates: Vec<f64>,
        cancel: &CancelToken,
    ) -> SimResult<Problem> {
        let mut problem = Problem::new(rates, self.scale.size());
        let at_rest = self.seen(self.loss, 0.0);
        for &(frequency, weight) in places[0] {
            cancel.check()?;
            let [loss, whole] = self.sizes(frequency);
            let weight = weight / (loss + LEAST_LOSS * whole);
            let [mut factors, _] = parts(&problem.rates, TAU * frequency);
            factors.iter_mut().for_each(|factor| *factor *= weight);
            let change = self.seen(self.loss, frequency).plus(-1.0, &at_rest);
            problem.add(&factors, 0.0, &change.scaled(weight));
        }
        for &(frequency, weight) in places[1] {
            cancel.check()?;
            let weight = weight / self.sizes(frequency)[1];
            let omega = TAU * frequency;
            let [_, mut factors] = parts(&problem.rates, omega);
            factors.iter_mut().for_each(|factor| *factor *= weight);
            let wanted = self.seen(self.storage, frequency).scaled(weight * omega);
            problem.add(&factors, weight * omega, &wanted);
        }
        Ok(problem)
    }

    /// The best solution whose storage is positive definite, if there is one.
    fn solve(&self, problem: &mut Problem, cancel: &CancelToken) -> SimResult<Option<Solution>> {
        let none = vec![0.0; problem.rates.len()];
        // Tables that no line has can ask for less storage than there is. Then what is
        // stored at last counts more.
        let known =
            self.storage.infinity().map(|last| (WEIGHT_OF_INFINITY, self.scale.around(last)));
        let insisting =
            [1.0, 1e3].map(|weight| Some((weight, Matrix::identity(self.scale.size()))));
        for wish in std::iter::once(known).chain(insisting) {
            if let Some((weight, value)) = wish {
                problem.add(&none, weight, &value.scaled(weight));
            }
            let solution = problem.solve(cancel)?;
            if solution.as_ref().is_some_and(|(storage, _)| storage.root().is_some()) {
                return Ok(solution);
            }
        }
        Ok(None)
    }

    /// See [`Fit::misfit`].
    fn misfit(
        &self,
        fit: &Fit,
        places: [&[(f64, f64)]; 2],
        cancel: &CancelToken,
    ) -> SimResult<(f64, f64)> {
        let rates: Vec<f64> = fit.relaxations.iter().map(|term| term.rate).collect();
        let mut worst = (0.0, 0.0);
        for &(frequency, _) in places.into_iter().flatten() {
            cancel.check()?;
            let omega = TAU * frequency;
            let [at_rest, wanted] = [0.0, frequency].map(|place| self.seen(self.loss, place));
            let mut loss = at_rest.plus(-1.0, &wanted);
            let mut storage = fit.storage.plus(-1.0, &self.seen(self.storage, frequency));
            storage = storage.scaled(omega);
            let [real, imaginary] = parts(&rates, omega);
            for (term, (real, imaginary)) in fit.relaxations.iter().zip(real.iter().zip(&imaginary))
            {
                loss.add(*real, &term.size);
                storage.add(*imaginary, &term.size);
            }
            let error = loss.largest().hypot(storage.largest()) / self.sizes(frequency)[1];
            if larger(error, worst.0) != worst.0 {
                worst = (error, frequency);
            }
        }
        Ok(worst)
    }
}

/// The closest causal and passive line for a table of losses, `r` or `g`, and one of
/// what is stored, `l` or `c`. Nothing if the last value of `storage` is not positive
/// definite.
pub(super) fn fit(
    loss: &LineTable,
    storage: &LineTable,
    cancel: &CancelToken,
) -> SimResult<Option<Fit>> {
    // A table with one value says the same at the frequencies of the other one.
    let own = [loss, storage].map(|table| weighted(table.frequencies()));
    let places = [0, 1].map(|k| {
        let is_enough = own[k].len() >= own[1 - k].len().min(2);
        if is_enough { &own[k][..] } else { &own[1 - k][..] }
    });
    let all = || places.into_iter().flatten().map(|(frequency, _)| *frequency);
    let (first, last) = (all().fold(f64::INFINITY, f64::min), all().fold(0.0, f64::max));
    let Some([back, scale]) = storage.at(last).root() else { return Ok(None) };
    if last == 0.0 {
        let fit = Fit { storage: storage.at(0.0), relaxations: Vec::new(), misfit: (0.0, 0.0) };
        return Ok(Some(fit));
    }
    let view = View { loss, storage, scale };
    let mut problem = view.problem(places, rates(first, last), cancel)?;
    let Some((found, sizes)) = view.solve(&mut problem, cancel)? else { return Ok(None) };
    let terms = problem.rates.iter().zip(sizes).map(|(&rate, size)| Relaxation { rate, size });
    let mut fit = Fit {
        storage: found,
        relaxations: terms.filter(|term| term.size.trace() > NEGLIGIBLE * term.rate).collect(),
        misfit: (0.0, 0.0),
    };
    fit.misfit = view.misfit(&fit, places, cancel)?;
    fit.storage = back.around(&fit.storage);
    fit.relaxations.iter_mut().for_each(|term| term.size = back.around(&term.size));
    Ok(Some(fit))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test fails by panicking")]
mod tests {
    use super::*;

    fn table(frequencies: &[f64], value: impl Fn(f64) -> [f64; 3]) -> LineTable {
        let cells: Vec<f64> = frequencies.iter().flat_map(|&frequency| value(frequency)).collect();
        LineTable::new(2, frequencies.to_vec(), &cells, None, false).unwrap()
    }

    fn decades() -> Vec<f64> {
        std::iter::once(0.0)
            .chain((0..41).map(|k| 1e6 * 10.0_f64.powf(f64::from(k) / 10.0)))
            .collect()
    }

    /// The relaxations lie on a grid, but they also describe one that lies between
    /// its places.
    #[test]
    fn a_relaxation_is_found_again() {
        let rate = TAU * 3e8;
        let share = |frequency: f64| parts(&[rate], TAU * frequency).map(|part| part[0]);
        let loss = table(&decades(), |f| {
            let own = share(f)[0];
            [20.0f64.mul_add(own, 1.0), 5.0 * own, 30.0f64.mul_add(own, 2.0)]
        });
        let storage = table(&decades(), |f| {
            let own = share(f.max(1.0))[1] / (TAU * f.max(1.0));
            [20.0f64.mul_add(own, 300e-9), 5.0f64.mul_add(own, 60e-9), 30.0f64.mul_add(own, 250e-9)]
        });
        let found = fit(&loss, &storage, &CancelToken::default()).unwrap().unwrap();
        assert!(found.misfit.0 < 1e-2, "{:?}", found.misfit);
        assert!((found.storage.at(0, 0) / 300e-9 - 1.0).abs() < 1e-2, "{:?}", found.storage);
        let whole: f64 = found.relaxations.iter().map(|term| term.size.at(1, 1)).sum();
        assert!((whole / 30.0 - 1.0).abs() < 0.05, "{whole}");
    }

    /// A table can have millions of rows, which take seconds.
    #[test]
    fn long_tables_can_be_cancelled() {
        let one = table(&decades(), |_| [1.0, 0.0, 1.0]);
        let view = View { loss: &one, storage: &one, scale: Matrix::identity(2) };
        let places = weighted(one.frequencies());
        let places = [&places[..]; 2];
        let fit = Fit { storage: Matrix::identity(2), relaxations: Vec::new(), misfit: (0.0, 0.0) };
        let cancel = CancelToken::default();
        assert!(view.problem(places, vec![1.0], &cancel).is_ok());
        assert!(view.misfit(&fit, places, &cancel).is_ok());
        cancel.cancel();
        assert!(view.problem(places, vec![1.0], &cancel).is_err());
        assert!(view.misfit(&fit, places, &cancel).is_err());
    }

    /// Whatever the tables say, the line can store energy and take it away, but not
    /// make it.
    #[test]
    fn every_fit_is_passive() {
        let loss = table(&decades(), |f| {
            let x = (f / 1e7).ln_1p();
            [1.0 - 3.0 * x, 9.0 * x.sin(), 1.0 + 40.0 * x.cos()]
        });
        let storage = table(&decades(), |f| {
            let x = (f / 1e8).ln_1p();
            [x.mul_add(200e-9, 300e-9), 90e-9 * x.cos(), 250e-9]
        });
        let found = fit(&loss, &storage, &CancelToken::default()).unwrap().unwrap();
        assert!(found.storage.root().is_some());
        assert!(found.misfit.0 > 0.1, "{:?}", found.misfit);
        for term in &found.relaxations {
            assert!(term.rate > 0.0 && term.size.is_loss(1e-9), "{term:?}");
        }
    }
}
