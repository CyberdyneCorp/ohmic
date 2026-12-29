//! Vectors of real or complex numbers.

use std::sync::Arc;

use num_complex::Complex64;
use ohmic_results::Quantity;

/// The numbers of a vector.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Data {
    Real(Vec<f64>),
    Complex(Vec<Complex64>),
}

impl Data {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Real(values) => values.len(),
            Self::Complex(values) => values.len(),
        }
    }

    /// The value at `index`, or the last one after the end: ngspice extends
    /// the shorter operand of an operation in this way.
    pub(crate) fn extended(&self, index: usize) -> Complex64 {
        let at = index.min(self.len().saturating_sub(1));
        match self {
            Self::Real(values) => values.get(at).copied().unwrap_or(f64::NAN).into(),
            Self::Complex(values) => values.get(at).copied().unwrap_or(f64::NAN.into()),
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = Complex64> {
        (0..self.len()).map(|index| self.extended(index))
    }

    /// Adds the values of another vector at the end.
    pub(crate) fn append(&mut self, more: Self) {
        match (self, more) {
            (Self::Real(values), more) => values.extend(more.reals()),
            (Self::Complex(values), more) => values.extend(more.iter()),
        }
    }

    /// The real parts.
    pub(crate) fn reals(&self) -> Vec<f64> {
        match self {
            Self::Real(values) => values.clone(),
            Self::Complex(values) => values.iter().map(|value| value.re).collect(),
        }
    }

    pub(crate) const fn is_complex(&self) -> bool {
        matches!(self, Self::Complex(_))
    }

    /// The values at these positions, which must exist.
    pub(crate) fn pick(&self, positions: impl Iterator<Item = usize>) -> Self {
        match self {
            Self::Real(values) => Self::Real(positions.map(|at| values[at]).collect()),
            Self::Complex(values) => Self::Complex(positions.map(|at| values[at]).collect()),
        }
    }

    /// Replaces one value, turning the vector complex when it has to be.
    pub(crate) fn set(&mut self, index: usize, value: Complex64, complex: bool) {
        if complex && let Self::Real(values) = self {
            *self = Self::Complex(values.iter().map(|&value| value.into()).collect());
        }
        match self {
            Self::Real(values) => values[index] = value.re,
            Self::Complex(values) => values[index] = value,
        }
    }
}

/// A vector, in a plot or as the result of an expression.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Vector {
    /// The name in a plot, such as `out` or `v1#branch`, or the text of the
    /// expression that made it.
    pub(crate) name: String,
    pub(crate) data: Data,
    pub(crate) quantity: Quantity,
    /// The type that `settype` gave it, where `quantity` has none of that name.
    pub(crate) kind: Option<Arc<str>>,
    /// Lengths of the dimensions, outermost first. Empty for a plain vector.
    pub(crate) dims: Vec<usize>,
    /// Number of the plot it came from. Values that depend on no plot have none.
    pub(crate) plot: Option<usize>,
}

impl Vector {
    pub(crate) fn new(name: impl Into<String>, data: Data) -> Self {
        Self {
            name: name.into(),
            data,
            quantity: Quantity::Other,
            kind: None,
            dims: Vec::new(),
            plot: None,
        }
    }

    pub(crate) fn real(values: Vec<f64>) -> Self {
        Self::new("", Data::Real(values))
    }

    pub(crate) fn number(value: f64) -> Self {
        Self::real(vec![value])
    }

    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    /// The same vector with other numbers, which have no unit.
    pub(crate) fn with(&self, data: Data) -> Self {
        let dims = if data.len() == self.len() { self.dims.clone() } else { Vec::new() };
        Self {
            name: String::new(),
            data,
            quantity: Quantity::Other,
            kind: None,
            dims,
            plot: self.plot,
        }
    }

    /// The only value, as one real number.
    pub(crate) fn scalar(&self) -> Option<f64> {
        (self.len() == 1).then(|| self.data.extended(0).re)
    }

    /// Whether a condition with this value holds: any part is not zero.
    pub(crate) fn is_true(&self) -> bool {
        self.data.iter().any(|value| value.re != 0.0 || value.im != 0.0)
    }
}
