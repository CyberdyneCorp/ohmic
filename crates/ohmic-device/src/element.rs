//! Resolved elements: what the circuit compiler hands to the models.
//!
//! Names are lower case, parameters are evaluated and nodes are unknowns.

use std::fmt;
use std::sync::Arc;

use ohmic_base::{Rational, Unknown};

use crate::modulation::Modulation;
use crate::response::FrequencyTable;

/// The end of the names of elements that hold a node at zero because nothing else is connected
/// to it. They are not in the netlist, so no result shows them.
pub const HOLDER: &str = "#unused";

/// The end of the names of sources of 0 V that measure a current, and of the nodes behind them.
/// The netlist has neither, so no result shows these nodes. The current is an unknown with the
/// rest of the name, such as `r1` or `m1:g`.
pub const PROBE: &str = "#probe";

/// The value of a parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    /// A number.
    Number(f64),
    /// A list, such as `ic=0.6,5`.
    List(Vec<f64>),
    /// A word or quoted string.
    Text(String),
}

/// Named parameters in the order written. A later value replaces an earlier one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamSet(Vec<(String, ParamValue)>);

impl ParamSet {
    /// Sets `name`, which must be lower case.
    pub fn set(&mut self, name: impl Into<String>, value: ParamValue) {
        let name = name.into();
        match self.0.iter_mut().find(|(existing, _)| *existing == name) {
            Some((_, slot)) => *slot = value,
            None => self.0.push((name, value)),
        }
    }

    /// The value of `name`, if given.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ParamValue> {
        self.0.iter().find(|(existing, _)| existing == name).map(|(_, value)| value)
    }

    /// The value of `name`, if given as a number.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.get(name) {
            Some(ParamValue::Number(value)) => Some(*value),
            _ => None,
        }
    }

    /// Takes out a parameter, if it is there.
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|(known, _)| known != name);
    }

    /// Every parameter in order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ParamValue)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }
}

/// A `.model` card.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelCard {
    /// Model name.
    pub name: String,
    /// Model type: `d`, `npn`, `pnp`, `nmos`, `pmos`, `vdmosn`, `vdmosp`, `njf`,
    /// `pjf`, `nmf`, `pmf`, `gasfet`, `nigbt`, `sw`, `csw`, `r`, `c`, `l`, that of a code model,
    /// such as `d_inverter`, or the name of a model from an
    /// [outside library](crate::outside).
    pub kind: String,
    /// Parameters, `level` included.
    pub params: ParamSet,
    /// The sizes this card is for, when an element got it as one bin of a model.
    pub bin: Option<SizeBin>,
}

/// The range of channel sizes that one card of a binned MOS model is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeBin {
    /// Least and greatest length in metres: `lmin` and `lmax`.
    pub length: [f64; 2],
    /// Least and greatest width in metres: `wmin` and `wmax`.
    pub width: [f64; 2],
}

impl SizeBin {
    /// How far past an edge a size still belongs to the bin, in metres. This is
    /// the tolerance of ngspice.
    const TOLERANCE: f64 = 1e-9;

    /// Whether a channel of this size belongs to the bin.
    #[must_use]
    pub fn holds(&self, length: f64, width: f64) -> bool {
        let within = |size: f64, [least, greatest]: [f64; 2]| {
            size >= least - Self::TOLERANCE && size <= greatest + Self::TOLERANCE
        };
        within(length, self.length) && within(width, self.width)
    }
}

/// The time dependence of an independent source, with defaults filled in.
/// Times are in seconds, frequencies in hertz and phases in degrees.
#[derive(Clone, Debug, PartialEq)]
#[allow(missing_docs, reason = "field names are those of the SPICE syntax")]
pub enum Waveform {
    /// `pulse(v1 v2 td tr tf pw per np)`. After `np` periods the source stays at `v1`; it is
    /// infinite for pulses without an end.
    Pulse { v1: f64, v2: f64, td: f64, tr: f64, tf: f64, pw: f64, per: f64, np: f64 },
    /// `sin(vo va freq td theta phase)`.
    Sin { vo: f64, va: f64, freq: f64, td: f64, theta: f64, phase: f64 },
    /// `exp(v1 v2 td1 tau1 td2 tau2)`.
    Exp { v1: f64, v2: f64, td1: f64, tau1: f64, td2: f64, tau2: f64 },
    /// `pwl(t1 v1 ...) r=repeat td=delay`, as increasing times and their values.
    Pwl { points: Vec<(f64, f64)>, repeat: Option<f64>, delay: f64 },
    /// `sffm(vo va fc mdi fs td phasem phasec)`.
    Sffm { vo: f64, va: f64, fc: f64, mdi: f64, fs: f64, td: f64, phases: [f64; 2] },
    /// `am(vo vmo vma fm fc td phasem phasec)`.
    Am { vo: f64, vmo: f64, vma: f64, fm: f64, fc: f64, td: f64, phases: [f64; 2] },
    /// `vmrf`: a carrier that bits modulate.
    Modulated(Arc<Modulation>),
    /// `trnoise` and `trrandom`: random values that add to the DC value, as
    /// times that never decrease and values with straight lines between them.
    Random { points: Arc<[(f64, f64)]> },
    /// `external`: a program sets the value with [`DeviceModel::drive`](crate::DeviceModel::drive).
    /// The points are as those of `Random`. Before the first one, unless that is at time zero or
    /// earlier, the source has its DC value.
    External { points: Arc<[(f64, f64)]> },
}

/// What makes a voltage source a port of `.sp`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortSpec {
    /// Position among the ports, from 1.
    pub number: u32,
    /// Reference impedance in ohms. It lies in series with the source in
    /// every analysis.
    pub impedance: f64,
    /// Peak power in watts that the port sends into a matched load in a
    /// transient analysis.
    pub power: f64,
    /// Frequency of that power in hertz.
    pub frequency: f64,
}

/// The settings of an independent source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceSpec {
    /// DC value. When absent, the value of the waveform at time zero is used.
    pub dc: Option<f64>,
    /// AC magnitude, if one is given. Zero counts as given: `.pz` takes such a
    /// voltage source out of the circuit, too.
    pub ac_magnitude: Option<f64>,
    /// AC phase in degrees.
    pub ac_phase: f64,
    /// Time dependence, if any.
    pub waveform: Option<Waveform>,
    /// Port number and impedance, for a voltage source that is a port.
    pub port: Option<PortSpec>,
    /// Magnitude and phase in degrees of the two tones of `.disto`.
    pub distortion: [Option<[f64; 2]>; 2],
}

/// Values of the quantities an expression reads.
#[derive(Clone, Copy, Debug)]
pub struct ExpressionInputs<'a> {
    /// One value per entry of [`BoundExpression::unknowns`].
    pub values: &'a [f64],
    /// Time in seconds.
    pub time: f64,
    /// Temperature in degrees Celsius, `temper` in SPICE.
    pub temperature: f64,
    /// The frequency of small signals in hertz, `hertz` in SPICE. It is 0 at an
    /// operating point.
    pub frequency: f64,
}

/// An expression whose node voltages and branch currents have been resolved.
pub trait BoundExpression: Send + Sync + fmt::Debug {
    /// The distinct unknowns the expression reads. Ground never appears.
    fn unknowns(&self) -> &[Unknown];

    /// Whether the expression depends on the frequency.
    fn has_frequency(&self) -> bool {
        false
    }

    /// Evaluates the expression and writes its derivative by each unknown.
    fn eval(&self, inputs: &ExpressionInputs<'_>, derivatives: &mut [f64]) -> f64;
}

/// The type of an element and the data only that type has. Large data is behind a pointer, because
/// a layout can have a million resistors and capacitors.
#[derive(Clone, Debug)]
#[allow(missing_docs, reason = "field names repeat the variant documentation")]
pub enum ElementKind {
    /// `R`, in ohms. The value may come from the model and geometry instead.
    Resistor { value: Option<f64> },
    /// `C`, in farads. The value may come from the model and geometry instead.
    Capacitor { value: Option<f64> },
    /// `L`, in henries.
    Inductor { value: f64 },
    /// `K`: mutual inductance in henries between two inductor branches. No terminals.
    Coupling { branches: [Unknown; 2], mutual: f64 },
    /// `V`.
    VoltageSource(Box<SourceSpec>),
    /// `I`.
    CurrentSource(Box<SourceSpec>),
    /// `E`: voltage `gain * (v(control[0]) - v(control[1]))`.
    Vcvs { control: [Unknown; 2], gain: f64 },
    /// `G`: current `gain * (v(control[0]) - v(control[1]))`.
    Vccs { control: [Unknown; 2], gain: f64 },
    /// `F`: current `gain * i(control)`.
    Cccs { control: Unknown, gain: f64 },
    /// `H`: voltage `gain * i(control)`.
    Ccvs { control: Unknown, gain: f64 },
    /// `B` with `v=`.
    BehavioralVoltage(Arc<dyn BoundExpression>),
    /// `B` with `i=`.
    BehavioralCurrent(Arc<dyn BoundExpression>),
    /// `C` with `q=`: the charge on the first terminal, with its opposite on the second.
    BehavioralCharge(Arc<dyn BoundExpression>),
    /// `L` with an expression as its flux, by its current and other quantities.
    BehavioralFlux(Arc<dyn BoundExpression>),
    /// `ddt(...)` in an expression. The only terminal is the unknown that has this
    /// value, and that nothing else decides.
    Derivative(Arc<dyn BoundExpression>),
    /// `idt(...)` in an expression, with the value at an operating point. The
    /// terminal is that of a derivative.
    Integral { input: Arc<dyn BoundExpression>, initial: f64 },
    /// `E` or `G` with `freq`: a table of the response over frequency.
    Response { input: Arc<dyn BoundExpression>, table: Arc<FrequencyTable>, current: bool },
    /// `E`, `G` or `B` with `laplace`: a voltage, or else a current, that is a
    /// function of `s` times an expression.
    Laplace { input: Arc<dyn BoundExpression>, function: Arc<Rational>, current: bool },
    /// `S`: switch controlled by `v(control[0]) - v(control[1])`.
    VoltageSwitch { control: [Unknown; 2] },
    /// `W`: switch controlled by a branch current.
    CurrentSwitch { control: Unknown },
    /// `D`: anode, cathode.
    Diode,
    /// `Q`: collector, base, emitter and optionally substrate.
    Bjt,
    /// `J`: drain, gate, source.
    Jfet,
    /// `Z`: drain, gate, source.
    Mesfet,
    /// `B` of `PSpice`: drain, gate, source.
    Gasfet,
    /// `Z` with a model of type `nigbt`: collector, gate, emitter.
    Igbt,
    /// `M`: drain, gate, source, bulk. With a model of type `vdmosn` or `vdmosp`: drain, gate,
    /// source and optionally the thermal nodes junction and case.
    Mosfet,
    /// `N`: terminals in the order of a model from an [outside library](crate::outside).
    Outside,
}

/// One element, ready for a model to build.
#[derive(Clone, Debug)]
pub struct ElementSpec {
    /// Name with its subcircuit path, such as `x1.r3`.
    pub name: String,
    /// The type of element.
    pub kind: ElementKind,
    /// Terminals in SPICE order.
    pub terminals: Vec<Unknown>,
    /// The model card, for elements that name one.
    pub model: Option<Arc<ModelCard>>,
    /// Instance parameters such as `w`, `l`, `area`, `m`, `ic` or `temp`.
    pub params: ParamSet,
}
