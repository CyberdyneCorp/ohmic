//! ngspice raw files, binary and ASCII.
//!
//! A file holds one or more plots. Each is a text header that names the
//! columns, followed by the values: little-endian 64-bit floats after
//! `Binary:`, or decimal text after `Values:`.

mod error;
mod read;
mod write;

pub use error::RawError;
pub use read::{RawPlot, RawVariable, read_raw};
pub use write::{RawEncoding, RawWriter, write_raw_table};

use crate::{
    BALANCE, DISTORTION, ENVELOPE, LOAD_PULL, LOSSES, PERIODIC_AC, PERIODIC_NOISE,
    PERIODIC_TRANSFER, Quantity, RATINGS, SHOOTING, STABILITY,
};

/// The analysis name of a table of total noise, which is a single point.
pub const INTEGRATED_NOISE: &str = "integrated noise";

/// The analysis name of tables read from a plot of unknown kind.
pub const UNKNOWN_ANALYSIS: &str = "raw";

/// Analysis names and what ngspice calls their plots.
const PLOT_NAMES: [(&str, &str); 39] = [
    ("op", "Operating Point"),
    ("dc", "DC transfer characteristic"),
    ("tran", "Transient Analysis"),
    ("ac", "AC Analysis"),
    ("noise", "Noise Spectral Density Curves"),
    (INTEGRATED_NOISE, "Integrated Noise"),
    ("tf", "Transfer Function"),
    ("sens", "Sensitivity Analysis"),
    ("pz", "Pole-Zero Analysis"),
    ("sp", "SP Analysis"),
    (DISTORTION[0], "DISTORTION - 2nd harmonic"),
    (DISTORTION[1], "DISTORTION - 3rd harmonic"),
    (DISTORTION[2], "DISTORTION - IM: f1+f2"),
    (DISTORTION[3], "DISTORTION - IM: f1-f2"),
    (DISTORTION[4], "DISTORTION - IM: 2f1-f2"),
    (STABILITY[0], "Loop Gain Analysis"),
    (STABILITY[1], "Margins of Loop Gain"),
    (SHOOTING[0], "Time Domain Periodic Steady State Analysis"),
    (SHOOTING[1], "Frequency Domain Periodic Steady State Analysis"),
    (SHOOTING[2], "Periodic Steady State Accuracy"),
    (BALANCE[0], "Harmonic Balance Analysis"),
    (BALANCE[1], "Time Domain Harmonic Balance Analysis"),
    (BALANCE[2], "Harmonic Balance Error Estimate"),
    (PERIODIC_NOISE[0], "Periodic Noise Spectral Density Curves"),
    (PERIODIC_NOISE[1], "Periodic Noise Summary"),
    (PERIODIC_AC[0], "Periodic AC Analysis"),
    (PERIODIC_AC[1], "Periodic AC Analysis of All Products"),
    (PERIODIC_AC[2], "Periodic AC Summary"),
    (PERIODIC_TRANSFER[0], "Periodic Transfer Function"),
    (PERIODIC_TRANSFER[1], "Periodic Transfer Function of All Products"),
    (PERIODIC_TRANSFER[2], "Periodic Transfer Function Summary"),
    (LOAD_PULL[0], "Load Pull"),
    (LOAD_PULL[1], "Optimum of Load Pull"),
    (ENVELOPE[0], "Envelope Analysis"),
    (ENVELOPE[1], "Envelopes of All Harmonics"),
    (ENVELOPE[2], "Envelope Spectrum"),
    (ENVELOPE[3], "Envelope Summary"),
    (LOSSES, "Losses of Devices"),
    (RATINGS, "Ratings of Devices"),
];

/// The plot name for an analysis; an unknown analysis keeps its own name.
fn plot_name(analysis: &str) -> &str {
    PLOT_NAMES.iter().find(|(name, _)| *name == analysis).map_or(analysis, |(_, plot)| plot)
}

/// The analysis that makes a plot with this name.
fn analysis_name(plot: &str) -> &'static str {
    PLOT_NAMES
        .iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(plot))
        .map_or(UNKNOWN_ANALYSIS, |(analysis, _)| analysis)
}

/// The type name ngspice gives a column.
const fn type_name(quantity: Quantity, is_scale: bool) -> &'static str {
    match quantity {
        Quantity::Time => "time",
        Quantity::Frequency => "frequency",
        // ngspice also shows the level of a digital node as a voltage.
        Quantity::Voltage | Quantity::Logic => "voltage",
        Quantity::Current => "current",
        Quantity::Temperature if is_scale => "temp-sweep",
        Quantity::Temperature => "temperature",
        Quantity::NoiseDensity => "voltage-density",
        Quantity::Power => "power",
        Quantity::Number | Quantity::Energy | Quantity::Percent | Quantity::Other => "notype",
    }
}

/// What a column with this type name measures.
fn quantity(type_name: &str) -> Quantity {
    match type_name.to_ascii_lowercase().as_str() {
        "time" => Quantity::Time,
        "frequency" => Quantity::Frequency,
        "voltage" => Quantity::Voltage,
        "current" => Quantity::Current,
        "temp-sweep" | "temperature" => Quantity::Temperature,
        "power" => Quantity::Power,
        "voltage-density" | "current-density" => Quantity::NoiseDensity,
        _ => Quantity::Other,
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
