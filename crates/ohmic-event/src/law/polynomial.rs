//! `spice2poly`: a polynomial in several inputs.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;

/// Steps to the next product of factors in the order of SPICE2: by degree, and
/// within a degree by the first factor. The indices of the factors, of which there
/// are `count`, never decrease. It starts with none.
pub fn next_product(factors: &mut Vec<usize>, count: usize) {
    match factors.iter().rposition(|&factor| factor + 1 < count) {
        Some(index) => {
            let next = factors[index] + 1;
            factors[index..].fill(next);
        }
        None => {
            let degree = factors.len() + 1;
            *factors = vec![0; degree];
        }
    }
}

/// The columns are the inputs, and the only row is the output.
#[derive(Clone, Debug)]
pub(crate) struct Polynomial {
    constant: f64,
    /// Coefficients, each with the inputs that it multiplies.
    terms: Vec<(f64, Vec<usize>)>,
}

impl Polynomial {
    pub(crate) fn read(reader: &mut Reader<'_>, inputs: usize) -> SimResult<Self> {
        let copies = reader.number("m", 1.0)?;
        let coefficients = reader.list("coef")?;
        let [constant, ref others @ ..] = coefficients[..] else {
            return reader.error("`coef` is missing");
        };
        if others.is_empty() {
            return reader.error("`coef` needs at least two values: the constant comes first");
        }
        let mut factors = Vec::new();
        let terms = others.iter().map(|&coefficient| {
            next_product(&mut factors, inputs);
            (copies * coefficient, factors.clone())
        });
        let terms = terms.filter(|(coefficient, _)| *coefficient != 0.0).collect();
        Ok(Self { constant: copies * constant, terms })
    }
}

impl Law for Polynomial {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let mut sum = self.constant;
        for (coefficient, factors) in &self.terms {
            sum += factors.iter().fold(*coefficient, |so_far, &input| so_far * at.columns[input]);
            for (place, &input) in factors.iter().enumerate() {
                let others = factors.iter().enumerate().filter(|(other, _)| *other != place);
                let slope = others.fold(*coefficient, |so_far, (_, &by)| so_far * at.columns[by]);
                out.slope(0, input, out.present_slope(0, input) + slope);
            }
        }
        out.value(0, sum);
    }
}

#[cfg(test)]
mod tests {
    use super::next_product;

    #[test]
    fn products_come_in_the_order_of_spice2() {
        let mut factors = Vec::new();
        let mut found = Vec::new();
        for _ in 0..9 {
            next_product(&mut factors, 2);
            found.push(factors.clone());
        }
        let expected: [&[usize]; 9] =
            [&[0], &[1], &[0, 0], &[0, 1], &[1, 1], &[0, 0, 0], &[0, 0, 1], &[0, 1, 1], &[1, 1, 1]];
        assert_eq!(found, expected);
    }
}
