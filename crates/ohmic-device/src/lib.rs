//! The contract between devices, the circuit compiler and the engine.
//!
//! Every device describes itself by a static part `f(x)` and a charge or flux
//! part `q(x)`, with derivatives `G = df/dx` and `C = dq/dx`. The engine solves
//! `f(x) + dq(x)/dt = 0` and is the only code that integrates, so one
//! evaluation serves every analysis.
//!
//! # Signs
//!
//! `f` at a node is the sum of the currents that leave the node through
//! devices. The current of a two-terminal device flows from its first terminal
//! through the device to its second. A voltage source or inductor adds a branch
//! unknown holding that current, and its branch equation is
//! `v(first) - v(second) - E = 0`; an inductor uses `q = -L i` for `E`.
//!
//! # Models of your own
//!
//! A program can add models: implement [`DeviceModel`], put the devices into a
//! [`Batch`], and hand them to netlists through [`outside`]. The [guide to the
//! library](https://cyberdynecorp.github.io/ohmic/docs/library/devices/) builds one step by step.

mod area;
pub mod circuit;
pub mod detached;
pub mod element;
mod envelope;
pub mod event;
pub mod groups;
pub mod layout;
pub mod losses;
pub mod model;
mod modulation;
pub mod options;
pub mod outside;
mod pull;
mod ratings;
pub mod recall;
pub mod record;
pub mod remark;
mod response;
pub mod warning;

pub use area::{Area, AreaCurve, Stress};
pub use circuit::{
    AnalysisSpec, BalanceRequest, Circuit, ConversionRequest, DcSweep, Drive, FrequencySweep,
    PeriodicNoiseRequest, PeriodicRequest, Probe, SweepScale, Tone, ToneNoiseRequest,
    TransferRequest,
};
pub use detached::{Detached, Terminal};
pub use element::{
    BoundExpression, ElementKind, ElementSpec, ExpressionInputs, HOLDER, ModelCard, PROBE,
    ParamSet, ParamValue, PortSpec, SizeBin, SourceSpec, Waveform,
};
pub use envelope::{Channel, EnvelopeOutput, EnvelopeRequest, Reference, Window};
pub use event::{EventSide, LevelChange, Opening, Restless};
pub use groups::Groups;
pub use layout::{
    ChargeSlot, CircuitLayout, Layout, Topology, UnknownInfo, UnknownKind, UnknownSize,
};
pub use losses::{LossDevice, LossPart, LossPlan};
pub use model::{
    Batch, Detail, Details, DeviceBatch, DeviceModel, EvalContext, InducedNoise, NoiseSource, Port,
    Stamps, Tunable, scatter,
};
pub use modulation::{Modulation, PulseFilter};
pub use options::{GateChargeModel, Integration, Options};
pub use pull::{Chart, Places, PullRequest, PulledPort, Reflection, SecondTone, Spread, Tuning};
pub use ratings::{Derating, Flow, Leads, Rated, Rating, Ratings, Warmth, Watch};
pub use recall::Recall;
pub use record::{Place, Record, Sink};
pub use remark::{Remark, RemarkKind};
pub use response::{FrequencyTable, ResponseFormat};
pub use warning::BuildWarning;
