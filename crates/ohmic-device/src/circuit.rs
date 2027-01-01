//! A compiled circuit and the analyses requested for it.

use std::num::NonZeroU32;

use ohmic_base::Unknown;

use crate::ratings::Ratings;
use crate::{
    Detached, DeviceBatch, EnvelopeRequest, EventSide, Options, PullRequest, Recall, Topology,
};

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
    /// The same devices apart from each other, if somebody wants to know the
    /// current into every terminal. A change of a device belongs into both.
    pub detached: Option<Box<Detached>>,
    /// What the devices stand. An analysis reports where that is exceeded.
    pub ratings: Ratings,
    /// Tells apart circuits with the same nodes but other elements or values, for an analysis that
    /// goes on in another process.
    pub identity: u64,
}

impl Circuit {
    /// What the devices remember by themselves, new for one analysis.
    #[must_use]
    pub fn recalls(&self) -> Vec<Box<dyn Recall>> {
        self.batches.iter().filter_map(|batch| batch.recall()).collect()
    }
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
        /// Asks for what each element adds, at every so many frequencies.
        summary: Option<NonZeroU32>,
    },
    /// `.tf`: small-signal gain, input and output resistance at DC.
    TransferFunction {
        /// What the gain is measured at.
        output: Probe,
        /// The independent source that drives the circuit.
        source: String,
    },
    /// `.sens`: derivatives of an output by the parameters of the devices.
    Sensitivity {
        /// What is differentiated.
        output: Probe,
        /// Frequencies, or `None` for the operating point.
        sweep: Option<FrequencySweep>,
    },
    /// `.pz`: the poles and zeros of a transfer function.
    PoleZero {
        /// The signal enters between these nodes.
        input: [Unknown; 2],
        /// The output voltage is measured from the first node to the second.
        output: [Unknown; 2],
        /// Whether a current or a voltage drives the input.
        drive: Drive,
        /// Whether to find the poles.
        poles: bool,
        /// Whether to find the zeros.
        zeros: bool,
    },
    /// `.sp`: scattering, admittance and impedance parameters of the ports.
    Scattering {
        /// Frequencies.
        sweep: FrequencySweep,
        /// Whether to add the noise parameters.
        noise: bool,
    },
    /// `.disto`: harmonics of one tone, or the products of two.
    Distortion {
        /// Frequencies of the first tone.
        sweep: FrequencySweep,
        /// The fixed frequency of the second tone as a fraction of the start
        /// of the sweep, or `None` without a second tone.
        ratio: Option<f64>,
    },
    /// `.stb`: the gain of a feedback loop and its margins.
    Stability {
        /// The voltage source that the signal of the loop passes through.
        source: String,
        /// Frequencies.
        sweep: FrequencySweep,
    },
    /// `.pss`: the periodic steady state, by shooting.
    PeriodicSteadyState(PeriodicRequest),
    /// `.hb`: the periodic or two-tone steady state, by harmonic balance.
    HarmonicBalance(BalanceRequest),
    /// `.pnoise`: the noise around a periodic steady state.
    PeriodicNoise(PeriodicNoiseRequest),
    /// `.pnoise` with `f2`: the noise around a steady state of two tones.
    ToneNoise(ToneNoiseRequest),
    /// `.pac`: small signals around a steady state, at every product of its tones.
    PeriodicAc(ConversionRequest),
    /// `.pxf`: the transfer of small signals from every source to an output.
    PeriodicTransfer(TransferRequest),
    /// `.loadpull`: harmonic balance for many impedances at a port.
    LoadPull(PullRequest),
    /// `.env`: harmonic balance whose amplitudes change slowly.
    Envelope(EnvelopeRequest),
}

/// The settings of `.pss`.
#[derive(Clone, Debug, PartialEq)]
pub struct PeriodicRequest {
    /// The fundamental frequency in hertz. For an oscillator it is a guess.
    pub frequency: f64,
    /// How long the circuit settles in a transient analysis first, in seconds.
    /// With zero it starts from the operating point.
    pub settle: f64,
    /// What shows the oscillation. It sets the phase of an oscillator.
    pub observed: Probe,
    /// Least number of time steps in a period.
    pub points: u32,
    /// Highest harmonic in the results.
    pub harmonics: u32,
    /// Limit on the iterations of the shooting method.
    pub iterations: u32,
    /// Largest difference between the ends of a period, relative to the
    /// largest value of each unknown.
    pub tolerance: f64,
    /// Settle from initial conditions without an operating point.
    pub uic: bool,
}

/// One tone of `.hb`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// Its frequency in hertz. For an oscillator it is a guess.
    pub frequency: f64,
    /// Its highest harmonic.
    pub harmonics: u32,
}

/// The settings of `.hb`.
#[derive(Clone, Debug, PartialEq)]
pub struct BalanceRequest {
    /// One tone or two.
    pub tones: Vec<Tone>,
    /// Among the products `a f1 + b f2` of two tones, those with
    /// `|a| + |b|` up to this number are kept.
    pub order: u32,
    /// Least number of times per period and tone at which devices are
    /// evaluated, if given.
    pub points: Option<u32>,
    /// Limit on the iterations of Newton's method.
    pub iterations: u32,
    /// What shows the oscillation, if the circuit is an oscillator whose
    /// frequency is to be found. It then sets the phase.
    pub oscillator: Option<Probe>,
}

/// The settings of `.pnoise`.
#[derive(Clone, Debug, PartialEq)]
pub struct PeriodicNoiseRequest {
    /// The output voltage is measured from the first node to the second.
    pub output: [Unknown; 2],
    /// The source the input noise refers to, if any.
    pub source: Option<String>,
    /// Frequencies, counted from the harmonics below.
    pub sweep: FrequencySweep,
    /// The harmonic of the fundamental next to which the output is observed.
    pub harmonic: u32,
    /// The harmonic next to which the input signal lies. It may be negative, for
    /// a signal below its harmonic.
    pub input_harmonic: i32,
    /// Whether the circuit is an oscillator, whose phase noise is wanted.
    pub oscillator: bool,
    /// How to find the steady state. `harmonics` only sets the least number of
    /// time steps.
    pub steady: PeriodicRequest,
}

/// The settings of `.pnoise` with two tones.
#[derive(Clone, Debug, PartialEq)]
pub struct ToneNoiseRequest {
    /// The output voltage is measured from the first node to the second.
    pub output: [Unknown; 2],
    /// The source the input noise refers to, if any.
    pub source: Option<String>,
    /// Frequencies, counted from the products below.
    pub sweep: FrequencySweep,
    /// The output is observed next to the product `a f1 + b f2`, given by `a`
    /// and `b`.
    pub product: [i32; 2],
    /// The same for the input signal. The product may lie below zero, for a
    /// signal below its mirror image.
    pub input_product: [i32; 2],
    /// How to find the steady state.
    pub steady: BalanceRequest,
}

/// The settings of `.pac`, and what `.pxf` has in common with it.
#[derive(Clone, Debug, PartialEq)]
pub struct ConversionRequest {
    /// Frequencies, counted from the products below.
    pub sweep: FrequencySweep,
    /// The outputs are observed next to the product `a f1 + b f2`, given by `a` and `b`. Next to a product
    /// below zero, the amplitude is that of a signal with a negative frequency.
    pub product: [i32; 2],
    /// The same for the small signals of the sources.
    pub input: [i32; 2],
    /// How to find the steady state.
    pub steady: BalanceRequest,
}

/// The settings of `.pxf`.
#[derive(Clone, Debug, PartialEq)]
pub struct TransferRequest {
    /// The output voltage is measured from the first node to the second.
    pub output: [Unknown; 2],
    /// The voltage and current sources whose way to the output is of interest.
    pub sources: Vec<String>,
    /// Frequencies, products and the steady state.
    pub conversion: ConversionRequest,
}

/// A quantity that an analysis observes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// The voltage from the first node to the second.
    Voltage([Unknown; 2]),
    /// A branch current.
    Current(Unknown),
}

/// What drives the input of a pole-zero analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    /// `cur`: a current source, which leaves the input open.
    Current,
    /// `vol`: a voltage source, which shorts the input for the poles.
    Voltage,
}

impl AnalysisSpec {
    /// The name used in result tables and on the command line, which is that
    /// of the statement: `op`, `dc`, `tran`, `ac` and so on.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Op => "op",
            Self::Dc(_) => "dc",
            Self::Tran { .. } => "tran",
            Self::Ac(_) => "ac",
            Self::Noise { .. } => "noise",
            Self::TransferFunction { .. } => "tf",
            Self::Sensitivity { .. } => "sens",
            Self::PoleZero { .. } => "pz",
            Self::Scattering { .. } => "sp",
            Self::Distortion { .. } => "disto",
            Self::Stability { .. } => "stb",
            Self::PeriodicSteadyState(_) => "pss",
            Self::HarmonicBalance(_) => "hb",
            Self::PeriodicNoise(_) | Self::ToneNoise(_) => "pnoise",
            Self::PeriodicAc(_) => "pac",
            Self::PeriodicTransfer(_) => "pxf",
            Self::LoadPull(_) => "loadpull",
            Self::Envelope(_) => "env",
        }
    }

    /// Whether the results contain noise.
    #[must_use]
    pub const fn has_noise(&self) -> bool {
        matches!(
            self,
            Self::Noise { .. }
                | Self::Scattering { noise: true, .. }
                | Self::PeriodicNoise(_)
                | Self::ToneNoise(_)
        )
    }
}
