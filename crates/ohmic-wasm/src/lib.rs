//! The simulator as a library for web pages.
//!
//! A page has one thread for a simulation, no files and little patience, so
//! this crate streams: [`check`] compiles a netlist, [`outline`] takes one
//! apart for a drawing, [`convert`] makes one of a schematic of `KiCad`, and [`simulate`] runs
//! it and hands every step to a [`Host`] as an [`Event`]. The numbers of a result
//! travel as columns of doubles, never as text.
//!
//! Everything here also runs natively, which is how most of it is tested. Only
//! the module `browser`, which exists for WebAssembly alone, knows JavaScript.
//!
//! A netlist in a page may come from a link, so it is not trusted: it includes
//! only files that came with the [`Request`], runs no scripts,
//! and [`Limits`] bound its size.

#[cfg(target_family = "wasm")]
mod browser;
mod compile;
mod currents;
mod event;
mod files;
mod outline;
mod plan;
mod run;
mod schematic;
mod sink;

pub use compile::{Limits, Request};
pub use event::{
    AnalysisInfo, BusInfo, CheckReport, Column, Event, FourierReport, HarmonicReport,
    MeasurementReport, Message, Opening, Place, TerminalInfo, VariableInfo,
};
pub use outline::{ElementText, HiddenElement, NodeText, Outline, outline};
pub use run::{Host, simulate};
pub use schematic::{Conversion, Drawing, convert};

/// Compiles a netlist and reports what it asks for, without running it.
#[must_use]
pub fn check(request: &Request) -> CheckReport {
    compile::compile(request).report
}
