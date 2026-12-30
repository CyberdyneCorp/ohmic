//! The request of `.env`.

use std::sync::Arc;

use ohmic_base::Unknown;

use crate::circuit::BalanceRequest;
use crate::modulation::Modulation;

/// The settings of `.env`: harmonic balance whose amplitudes change slowly.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopeRequest {
    /// The carriers and their harmonics.
    pub steady: BalanceRequest,
    /// The time between two results in seconds, and the longest step.
    pub step: f64,
    /// The end in seconds.
    pub stop: f64,
    /// The product whose envelope is examined, by the harmonic of each tone.
    pub product: [i32; 2],
    /// Where the spectrum begins in seconds.
    pub from: f64,
    /// How the ends of the spectrum are treated.
    pub window: Window,
    /// The voltage whose powers and errors are wanted, if any.
    pub output: Option<EnvelopeOutput>,
}

/// What the envelope is multiplied by before its spectrum is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    /// Raised cosine, which is zero at both ends. For signals that do not repeat.
    #[default]
    Hann,
    /// Nothing, for whole periods of the signal.
    Rectangular,
}

/// A voltage across a load that carries a signal.
#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopeOutput {
    /// It is measured from the first node to the second.
    pub nodes: [Unknown; 2],
    /// The resistance in ohms that turns it into a power.
    pub load: f64,
    /// The channel and its neighbours, if known.
    pub channel: Option<Channel>,
    /// What the signal should be, if known.
    pub reference: Option<Reference>,
}

/// A channel around the carrier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    /// Its width in hertz.
    pub width: f64,
    /// The distance to the middle of the neighbours, which are as wide.
    pub spacing: f64,
}

/// The signal without errors.
#[derive(Clone, Debug, PartialEq)]
pub enum Reference {
    /// That of a source.
    Source(Arc<Modulation>),
    /// A voltage in the circuit, compared once in each `symbol`, in seconds.
    Voltage {
        /// It is measured from the first node to the second.
        nodes: [Unknown; 2],
        /// The time between two symbols.
        symbol: f64,
    },
}
