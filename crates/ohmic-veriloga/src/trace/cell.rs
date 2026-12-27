//! What a variable holds while a model is followed.

use std::sync::Arc;

use crate::form::Type;
use crate::graph::{Graph, Id};

/// A real value in a model: `still + d(charge)/dt + noise`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Number {
    /// The part that depends on the present state only.
    pub(crate) still: Id,
    /// What stands under the time derivative.
    pub(crate) charge: Id,
    /// Uses of noise sources with their factors.
    pub(crate) noise: Vec<(u32, Id)>,
}

impl Number {
    /// The number zero.
    pub(crate) const ZERO: Self = Self::plain(Id::ZERO);

    /// A value without time derivative and noise.
    pub(crate) const fn plain(still: Id) -> Self {
        Self { still, charge: Id::ZERO, noise: Vec::new() }
    }

    /// Whether there is neither a time derivative nor noise in it.
    pub(crate) fn is_plain(&self) -> bool {
        self.charge == Id::ZERO && self.noise.is_empty()
    }

    /// Joins every part of two numbers.
    fn join(&self, other: &Self, mut each: impl FnMut(Id, Id) -> Id) -> Self {
        let mut noise = Vec::new();
        let sources = self.noise.iter().chain(&other.noise).map(|(source, _)| *source);
        for source in sources {
            if noise.iter().any(|(known, _)| *known == source) {
                continue;
            }
            let of = |number: &Self| {
                let found = number.noise.iter().find(|(known, _)| *known == source);
                found.map_or(Id::ZERO, |(_, factor)| *factor)
            };
            noise.push((source, each(of(self), of(other))));
        }
        noise.retain(|(_, factor)| *factor != Id::ZERO);
        Self {
            still: each(self.still, other.still),
            charge: each(self.charge, other.charge),
            noise,
        }
    }

    pub(crate) fn add(&self, graph: &mut Graph, other: &Self) -> Self {
        self.join(other, |a, b| graph.add(a, b))
    }

    pub(crate) fn subtract(&self, graph: &mut Graph, other: &Self) -> Self {
        self.join(other, |a, b| graph.subtract(a, b))
    }

    pub(crate) fn negate(&self, graph: &mut Graph) -> Self {
        Self::ZERO.subtract(graph, self)
    }

    /// `self` if the condition is not zero, or else `other`.
    pub(crate) fn or(&self, graph: &mut Graph, condition: Id, other: &Self) -> Self {
        self.join(other, |a, b| graph.select(condition, a, b))
    }

    /// The product with a factor that must be fixed if there is a time derivative.
    pub(crate) fn scale(&self, graph: &mut Graph, factor: Id) -> Self {
        let mut times = |part: Id| graph.multiply(part, factor);
        Self {
            still: times(self.still),
            charge: times(self.charge),
            noise: self.noise.iter().map(|(source, part)| (*source, times(*part))).collect(),
        }
    }
}

/// The value of a variable or expression.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cell {
    /// A real number.
    Real(Number),
    /// A whole number.
    Whole(Id),
    /// A text, which always is the same for all devices of a graph.
    Text(Arc<str>),
}

impl Cell {
    /// A real number without time derivative and noise.
    pub(crate) const fn real(id: Id) -> Self {
        Self::Real(Number::plain(id))
    }

    /// What a variable holds before anything is assigned.
    pub(crate) fn zero(value_type: Type) -> Self {
        match value_type {
            Type::Real => Self::real(Id::ZERO),
            Type::Integer => Self::Whole(Id::ZERO),
            Type::Text => Self::Text("".into()),
        }
    }

    /// `self` if the condition is not zero, or else `other`. There is none for two
    /// texts that differ.
    pub(crate) fn or(&self, graph: &mut Graph, condition: Id, other: &Self) -> Option<Self> {
        Some(match (self, other) {
            (Self::Real(a), Self::Real(b)) => Self::Real(a.or(graph, condition, b)),
            (Self::Whole(a), Self::Whole(b)) => Self::Whole(graph.select(condition, *a, *b)),
            (Self::Text(a), Self::Text(b)) if a == b => Self::Text(Arc::clone(a)),
            _ => return None,
        })
    }
}
