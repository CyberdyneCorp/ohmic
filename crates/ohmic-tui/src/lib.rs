//! Graphical terminal interface built on Termite.
//!
//! [`run`] opens a netlist in an editor, simulates it on another thread and
//! shows the waveforms while they grow. [`open_tables`] shows finished tables, such as
//! those of a raw file. [`App`] is the model behind both; it can be driven
//! and painted without a terminal.

mod app;
mod decimate;
mod event;
#[cfg(test)]
mod fixture;
mod format;
mod live;
mod script;
mod theme;
mod ui;
mod wave;
mod worker;

pub use app::App;
pub use live::{Document, open_tables, run};
pub use theme::Appearance;
