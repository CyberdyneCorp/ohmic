//! Expressions of vectors.

mod calculus;
mod eval;
mod functions;
mod operators;
mod parse;
mod spectrum;
#[cfg(test)]
mod tests;

pub(crate) use calculus::interpolated;
pub(crate) use eval::{Context, Definition, Definitions};
pub(crate) use parse::{Expr, Parsed, parse, parse_all};
pub(crate) use spectrum::{Window, densities, smoothed, transform, transform_at};
