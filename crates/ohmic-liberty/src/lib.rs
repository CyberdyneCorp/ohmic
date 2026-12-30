//! Characterises logic cells, and reads, writes and compares Liberty files.
//!
//! The [guide](https://cyberdynecorp.github.io/ohmic/docs/guide/characterization/) describes the
//! commands `ohmic characterize` and `ohmic compare-lib`, which this crate does the work for. Its
//! `DESIGN.md` says what is measured, and how.

pub mod characterize;
pub mod compare;
pub mod format;
pub mod library;
pub mod logic;
