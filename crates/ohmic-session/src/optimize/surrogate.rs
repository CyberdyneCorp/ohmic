//! A cheap stand-in for the simulator near one place, made from the results that are known there.
//!
//! Each result is a sum of cubed distances to the known places and a linear function (Powell, "The
//! theory of radial basis function approximation in 1990"), as in the method CONORBIT of Regis and
//! Wild (Optim. Methods Softw. 32, 2017). Every limit has its own function, which finds the corners
//! where several limits meet, and any number of known places above that of the variables is enough.
//! With enough of them the polynomial is quadratic, which follows curved valleys better.

use ohmic_linalg::Pattern;
use ohmic_linalg::dense::DenseLu;

/// Keeps the matrix regular if the places do not span every direction, as when a series has only
/// one value nearby. It is far below what a simulation resolves.
const TINY: f64 = 1e-9;

/// The most known places that a model uses. More would make it slow.
const MOST_PLACES: usize = 80;

/// How many known places a model of so many variables uses.
pub(super) fn wanted(variables: usize) -> usize {
    (2 * quadratic_terms(variables)).min(MOST_PLACES)
}

fn quadratic_terms(variables: usize) -> usize {
    (variables + 1) * (variables + 2) / 2
}

/// The functions, one for each result.
pub(super) struct Surrogate {
    centre: Vec<f64>,
    radius: f64,
    /// The known places in units of the radius from the centre.
    places: Vec<Vec<f64>>,
    /// Whether the polynomial has squares and products.
    is_quadratic: bool,
    /// For each result: a factor for each place and for each term of the polynomial.
    factors: Vec<Vec<f64>>,
}

/// The terms of the polynomial: 1, the coordinates, and perhaps their products.
fn polynomial(place: &[f64], is_quadratic: bool) -> Vec<f64> {
    let mut terms = vec![1.0];
    terms.extend(place);
    if is_quadratic {
        for (at, a) in place.iter().enumerate() {
            terms.extend(place[at..].iter().map(|b| a * b));
        }
    }
    terms
}

fn cubed_distance(a: &[f64], b: &[f64]) -> f64 {
    let square: f64 = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum();
    square * square.sqrt()
}

impl Surrogate {
    /// Fits the functions to places and their results. `None` if that is not possible.
    pub(super) fn fit(centre: &[f64], radius: f64, known: &[(&[f64], Vec<f64>)]) -> Option<Self> {
        let scaled = |place: &[f64]| -> Vec<f64> {
            place.iter().zip(centre).map(|(at, centre)| (at - centre) / radius).collect()
        };
        let places: Vec<Vec<f64>> = known.iter().map(|(place, _)| scaled(place)).collect();
        let count = places.len();
        let is_quadratic = count > quadratic_terms(centre.len()) + centre.len();
        let terms: Vec<Vec<f64>> =
            places.iter().map(|place| polynomial(place, is_quadratic)).collect();
        let size = count + terms.first()?.len();
        let entry = |row: usize, column: usize| match (row < count, column < count) {
            (true, true) if row == column => TINY,
            (true, true) => cubed_distance(&places[row], &places[column]),
            (true, false) => terms[row][column - count],
            (false, true) => terms[column][row - count],
            (false, false) => {
                if row == column {
                    -TINY
                } else {
                    0.0
                }
            }
        };
        let pattern = Pattern {
            size,
            column_starts: (0..=size).map(|column| column * size).collect(),
            rows: (0..size).flat_map(|_| 0..size as u32).collect(),
        };
        let entries = (0..size).flat_map(|column| (0..size).map(move |row| (row, column)));
        let values: Vec<f64> = entries.map(|(row, column)| entry(row, column)).collect();
        let matrix = DenseLu::new(&pattern, &values).ok()?;
        let results = known.first()?.1.len();
        let solve = |result: usize| {
            let mut right = vec![0.0; size];
            for (right, (_, values)) in right.iter_mut().zip(known) {
                *right = values[result];
            }
            matrix.solve(&right).ok().filter(|found| found.iter().all(|value| value.is_finite()))
        };
        let factors = (0..results).map(solve).collect::<Option<_>>()?;
        Some(Self { centre: centre.to_vec(), radius, places, is_quadratic, factors })
    }

    /// What the results at a place are likely to be.
    pub(super) fn results(&self, place: &[f64]) -> Vec<Option<f64>> {
        let scaled = place.iter().zip(&self.centre).map(|(at, centre)| (at - centre) / self.radius);
        let place: Vec<f64> = scaled.collect();
        let mut terms: Vec<f64> =
            self.places.iter().map(|known| cubed_distance(known, &place)).collect();
        terms.extend(polynomial(&place, self.is_quadratic));
        let sum = |factors: &Vec<f64>| factors.iter().zip(&terms).map(|(f, term)| f * term).sum();
        self.factors.iter().map(sum).map(Some).collect()
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::Random;

    use super::*;

    #[test]
    fn known_places_and_linear_functions_are_exact() {
        let mut random = Random::new(5);
        let linear = |p: &[f64]| 3.0 - 2.0 * p[0] + 1e6 * p[1];
        let curved = |p: &[f64]| (3.0 * p[0]).sin() * p[1];
        let places: Vec<[f64; 2]> =
            (0..9).map(|_| [0.4 + 0.2 * random.uniform(), 0.2 * random.uniform()]).collect();
        let known: Vec<(&[f64], Vec<f64>)> =
            places.iter().map(|p| (&p[..], vec![linear(p), curved(p)])).collect();
        let surrogate = Surrogate::fit(&[0.5, 0.1], 0.1, &known).unwrap();
        for (place, results) in &known {
            for (found, value) in surrogate.results(place).into_iter().zip(results) {
                assert!((found.unwrap() / value - 1.0).abs() < 1e-6);
            }
        }
        let between = [0.51, 0.12];
        let found = surrogate.results(&between);
        assert!((found[0].unwrap() / linear(&between) - 1.0).abs() < 1e-6, "{found:?}");
        assert!((found[1].unwrap() / curved(&between) - 1.0).abs() < 0.02, "{found:?}");
    }

    #[test]
    fn places_on_a_line_are_enough() {
        let places = [[0.1, 0.5], [0.2, 0.5], [0.3, 0.5], [0.4, 0.5]];
        let known: Vec<(&[f64], Vec<f64>)> = places.iter().map(|p| (&p[..], vec![p[0]])).collect();
        let surrogate = Surrogate::fit(&[0.2, 0.5], 0.1, &known).unwrap();
        let found = surrogate.results(&[0.25, 0.5])[0].unwrap();
        assert!((found - 0.25).abs() < 1e-6, "{found}");
    }
}
