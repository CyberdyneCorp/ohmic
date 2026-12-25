//! A compiled circuit and the analyses requested for it.

use ohmic_base::Unknown;

use crate::{DeviceBatch, EventSide, Options, Topology};

/// A circuit the engine can solve.
#[derive(Clone)]
pub struct Circuit {
    /// The title line.
    pub title: String,
    /// Unknowns, matrix entries and state count.
    pub topology: Topology,
    /// The devices, with their temperature already set from `options`.
    pub batches: Vec<Box<dyn DeviceBatch>>,
    /// Tolerances, limits and temperature.
    pub options: Options,
    /// `.nodeset`: starting guesses that are released after convergence.
    pub nodesets: Vec<(Unknown, f64)>,
    /// `.ic`: voltages held during the transient operating point.
    pub initial_conditions: Vec<(Unknown, f64)>,
    /// The digital part, if there is one. Analyses work on copies of it.
    pub events: Option<Box<dyn EventSide>>,
}

/// How the points of a frequency sweep are spread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepScale {
    /// Points per decade.
    Decade,
    /// Points per octave.
    Octave,
    /// Total number of points, evenly spaced.
    Linear,
}

/// A frequency sweep in hertz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrequencySweep {
    /// How points are spread.
    pub scale: SweepScale,
    /// Points per decade or octave, or in total.
    pub points: u32,
    /// First frequency.
    pub start: f64,
    /// Last frequency.
    pub stop: f64,
}

/// One variable of a DC sweep.
#[derive(Clone, Debug, PartialEq)]
pub struct DcSweep {
    /// A source or resistor name, or `temp` for the temperature in Celsius.
    pub target: String,
    /// First value.
    pub start: f64,
    /// Last value.
    pub stop: f64,
    /// Increment; negative when sweeping down.
    pub step: f64,
}

/// A requested analysis.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum AnalysisSpec {
    /// `.op`
    Op,
    /// `.dc`: the first sweep varies fastest.
    Dc(Vec<DcSweep>),
    /// `.tran`
    Tran {
        /// Suggested output interval.
        step: f64,
        /// Last time.
        stop: f64,
        /// First time that is recorded.
        start: f64,
        /// Largest internal step, if given.
        max_step: Option<f64>,
        /// Start from initial conditions without an operating point.
        uic: bool,
    },
    /// `.ac`
    Ac(FrequencySweep),
    /// `.noise`
    Noise {
        /// The output voltage is measured from the first node to the second.
        output: [Unknown; 2],
        /// The source the input noise refers to.
        source: String,
        /// Frequencies.
        sweep: FrequencySweep,
    },
}

impl AnalysisSpec {
    /// The name used in result tables: `op`, `dc`, `tran`, `ac` or `noise`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Op => "op",
            Self::Dc(_) => "dc",
            Self::Tran { .. } => "tran",
            Self::Ac(_) => "ac",
            Self::Noise { .. } => "noise",
        }
    }
}
