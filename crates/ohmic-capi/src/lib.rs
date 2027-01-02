//! Ohmic for programs in C and C++.
//!
//! Programs use the functions here through `include/ohmic.h`, which describes each of them, or through
//! the classes of `include/ohmic.hpp`. The
//! [guide](https://cyberdynecorp.github.io/ohmic/docs/library/c/) has complete programs, and `DESIGN.md`
//! says who owns what and why the `unsafe` code is sound. Programs in Rust use `ohmic_session`.
//!
//! This is the only crate of Ohmic with `unsafe` code. It is in `border`, which reads and writes through
//! the pointers of the caller, and in `exports`, which passes them on.

mod border;
#[deny(unsafe_code)]
mod circuit;
#[deny(unsafe_code)]
mod document;
mod exports;
#[deny(unsafe_code)]
mod failure;
#[deny(unsafe_code)]
mod handles;
#[deny(unsafe_code)]
mod inputs;
#[deny(unsafe_code)]
mod layouts;
#[deny(unsafe_code)]
mod live;
#[deny(unsafe_code)]
mod messages;
#[deny(unsafe_code)]
mod records;
#[deny(unsafe_code)]
mod request;
#[deny(unsafe_code)]
mod results;
#[deny(unsafe_code)]
mod rows;
#[deny(unsafe_code)]
mod run;
#[deny(unsafe_code)]
mod signals;
#[deny(unsafe_code)]
mod specification;
#[deny(unsafe_code)]
mod texts;
#[deny(unsafe_code)]
mod threads;
#[deny(unsafe_code)]
mod trees;
#[deny(unsafe_code)]
mod work;

pub use border::{
    OhmicAxis, OhmicFaultsOptions, OhmicInput, OhmicLayoutOptions, OhmicLoadOptions,
    OhmicOptimizeOptions, OhmicPoint, OhmicProgressFn, OhmicRankOptions, OhmicRows, OhmicRowsFn,
    OhmicRowsOptions, OhmicRunOptions, OhmicSpecificationOptions, OhmicValue, OhmicVerifyOptions,
};
pub use exports::circuit::*;
pub use exports::general::*;
pub use exports::layouts::*;
pub use exports::live::*;
pub use exports::messages::*;
pub use exports::results::*;
pub use exports::specifications::*;
pub use exports::tables::*;
pub use handles::{
    OhmicAnalysis, OhmicCircuit, OhmicComparison, OhmicExtraction, OhmicFaultReport, OhmicLive,
    OhmicMessages, OhmicRanking, OhmicResults, OhmicSpecification, OhmicStop, OhmicTable,
    OhmicVerification,
};
pub use records::*;
