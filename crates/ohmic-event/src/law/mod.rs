//! The formulas of the analog code models that a [`Cell`](crate::cell::Cell)
//! evaluates.

pub(crate) mod arithmetic;
pub(crate) mod diode;
pub(crate) mod dynamic;
pub(crate) mod grid;
pub(crate) mod memory;
pub(crate) mod polynomial;
pub(crate) mod pull;
pub(crate) mod supply;
pub(crate) mod switch;
pub(crate) mod variable;
pub(crate) mod zener;
