//! Devices with closed-form behaviour. They stand in for the real models.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use num_complex::Complex64;
use ohmic_base::{CancelToken, MatrixSlot, SimError, SimResult, StateSlot, Unknown};
use ohmic_device::{DeviceModel, EvalContext, InducedNoise, Layout, NoiseSource, Options, Stamps};

use crate::net::Net;

pub(crate) const BOLTZMANN: f64 = 1.380_649e-23;
/// Thermal voltage used by every diode here.
pub(crate) const VT: f64 = 0.025;

/// Entries for a current between two nodes that depends on their voltage.
#[derive(Clone, Debug)]
struct Pair {
    ends: [Unknown; 2],
    slots: [MatrixSlot; 4],
}

impl Pair {
    fn new(layout: &mut dyn Layout, [a, b]: [Unknown; 2]) -> Self {
        let slots = [(a, a), (a, b), (b, a), (b, b)].map(|(row, col)| layout.entry(row, col));
        Self { ends: [a, b], slots }
    }

    fn across(&self, cx: &EvalContext<'_>) -> f64 {
        cx.across(self.ends[0], self.ends[1])
    }

    fn current(&self, out: &mut Stamps<'_>, value: f64, slope: f64) {
        out.add_f(self.ends[0], value);
        out.add_f(self.ends[1], -value);
        for (slot, sign) in self.slots.iter().zip([1.0, -1.0, -1.0, 1.0]) {
            out.add_g(*slot, sign * slope);
        }
    }

    fn charge(&self, out: &mut Stamps<'_>, value: f64, slope: f64) {
        out.add_q(self.ends[0], value);
        out.add_q(self.ends[1], -value);
        for (slot, sign) in self.slots.iter().zip([1.0, -1.0, -1.0, 1.0]) {
            out.add_c(*slot, sign * slope);
        }
    }
}

/// Entries for a branch whose current flows from the first node to the second.
#[derive(Clone, Debug)]
struct Branch {
    ends: [Unknown; 2],
    current: Unknown,
    slots: [MatrixSlot; 4],
}

impl Branch {
    fn new(layout: &mut dyn Layout, name: &str, [a, b]: [Unknown; 2]) -> Self {
        let i = layout.branch(name);
        let slots = [(a, i), (b, i), (i, a), (i, b)].map(|(row, col)| layout.entry(row, col));
        Self { ends: [a, b], current: i, slots }
    }

    /// Adds the branch current to both nodes and the voltage to the branch.
    fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        out.add_f(self.ends[0], cx.at(self.current));
        out.add_f(self.ends[1], -cx.at(self.current));
        out.add_f(self.current, cx.across(self.ends[0], self.ends[1]));
        for (slot, sign) in self.slots.iter().zip([1.0, -1.0, 1.0, -1.0]) {
            out.add_g(*slot, sign);
        }
    }
}

/// A resistor with a linear temperature coefficient, thermal noise and
/// flicker noise.
#[derive(Clone, Debug)]
pub(crate) struct Resistor {
    name: String,
    pair: Pair,
    resistance: f64,
    pub(crate) coefficient: f64,
    pub(crate) flicker: f64,
    pub(crate) induced: Option<InducedNoise>,
    temperature: f64,
}

impl Resistor {
    fn value(&self) -> f64 {
        self.resistance * (1.0 + self.coefficient * (self.temperature - 300.15))
    }
}

impl DeviceModel for Resistor {
    fn name(&self) -> &str {
        &self.name
    }
    fn is_linear(&self) -> bool {
        true
    }
    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature = options.temperature;
        Ok(())
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let conductance = 1.0 / self.value();
        self.pair.current(out, conductance * self.pair.across(cx), conductance);
    }
    fn noise(&self, _: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        out.push(NoiseSource {
            name: format!("{}.thermal", self.name),
            from: self.pair.ends[0],
            to: self.pair.ends[1],
            white: 4.0 * BOLTZMANN * self.temperature / self.value(),
            flicker: self.flicker,
            exponent: 1.0,
            induced: self.induced,
        });
    }
    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        if name != "r" {
            return Ok(false);
        }
        if value == 0.0 {
            let message = "resistance is zero".to_owned();
            return Err(SimError::Device { instance: self.name.clone(), message });
        }
        self.resistance = value;
        Ok(true)
    }
    fn query(&self, name: &str, _: &EvalContext<'_>) -> Option<f64> {
        (name == "r").then_some(self.resistance)
    }
}

/// A capacitor with an optional initial voltage.
#[derive(Clone, Debug)]
pub(crate) struct Capacitor {
    name: String,
    pair: Pair,
    capacitance: f64,
    initial: Option<f64>,
}

impl DeviceModel for Capacitor {
    fn name(&self) -> &str {
        &self.name
    }
    fn is_linear(&self) -> bool {
        true
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let voltage = match self.initial {
            Some(initial) if cx.from_initial_conditions => initial,
            _ => self.pair.across(cx),
        };
        self.pair.charge(out, self.capacitance * voltage, self.capacitance);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Inductor {
    name: String,
    branch: Branch,
    own: MatrixSlot,
    inductance: f64,
    initial: Option<f64>,
}

impl DeviceModel for Inductor {
    fn name(&self) -> &str {
        &self.name
    }
    fn is_linear(&self) -> bool {
        true
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.branch.stamp(cx, out);
        out.add_q(self.branch.current, -self.inductance * cx.at(self.branch.current));
        out.add_c(self.own, -self.inductance);
    }
    fn query(&self, name: &str, _: &EvalContext<'_>) -> Option<f64> {
        if name == "ic" { self.initial } else { None }
    }
}

/// The value of a source over time.
#[derive(Clone, Debug)]
pub(crate) enum Wave {
    Constant,
    /// `offset + amplitude * sin(omega t)`.
    Sine {
        offset: f64,
        amplitude: f64,
        omega: f64,
    },
    /// Straight lines between points.
    Lines(Vec<(f64, f64)>),
}

impl Wave {
    fn value(&self, dc: f64, time: f64) -> f64 {
        match self {
            Self::Constant => dc,
            Self::Sine { offset, amplitude, omega } => offset + amplitude * (omega * time).sin(),
            Self::Lines(points) => {
                let after = points.partition_point(|&(t, _)| t <= time);
                match (after.checked_sub(1).map(|k| points[k]), points.get(after)) {
                    (Some((t0, v0)), Some(&(t1, v1))) => v0 + (v1 - v0) * (time - t0) / (t1 - t0),
                    (Some((_, v)), None) | (None, Some(&(_, v))) => v,
                    (None, None) => dc,
                }
            }
        }
    }

    fn corner(&self, time: f64) -> Option<f64> {
        match self {
            Self::Lines(points) => points.iter().map(|&(t, _)| t).find(|&t| t > time),
            _ => None,
        }
    }
}

/// A voltage or current source. The branch is present for a voltage source.
#[derive(Clone, Debug)]
pub(crate) struct Source {
    name: String,
    ends: [Unknown; 2],
    branch: Option<Branch>,
    dc: f64,
    ac: f64,
    wave: Wave,
}

impl DeviceModel for Source {
    fn name(&self) -> &str {
        &self.name
    }
    fn is_linear(&self) -> bool {
        true
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let value = if cx.transient { self.wave.value(self.dc, cx.time) } else { self.dc };
        let value = value * cx.source_scale;
        if let Some(branch) = &self.branch {
            branch.stamp(cx, out);
            out.add_f(branch.current, -value);
        } else {
            out.add_f(self.ends[0], value);
            out.add_f(self.ends[1], -value);
        }
    }
    fn ac_excitation(&self, rhs: &mut [Complex64]) {
        if let Some(branch) = &self.branch {
            rhs[branch.current.index()] += self.ac;
        } else {
            rhs[self.ends[0].index()] -= self.ac;
            rhs[self.ends[1].index()] += self.ac;
        }
    }
    fn next_breakpoint(&self, time: f64) -> Option<f64> {
        self.wave.corner(time)
    }
    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        if name == "dc" {
            self.dc = value;
        }
        Ok(name == "dc")
    }
    fn query(&self, name: &str, _: &EvalContext<'_>) -> Option<f64> {
        (name == "dc").then_some(self.dc)
    }
}

/// `i = is (exp(v / VT) - 1) + gmin v` with charge `tt i`.
#[derive(Clone, Debug)]
pub(crate) struct Diode {
    pub(crate) pair: DiodeEnds,
    pub(crate) saturation: f64,
    pub(crate) transit: f64,
    /// Without limiting, iteration climbs down the exponential very slowly.
    pub(crate) limits: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct DiodeEnds {
    pair: Pair,
    state: StateSlot,
}

impl DeviceModel for Diode {
    fn name(&self) -> &str {
        "d1"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let voltage = self.pair.pair.across(cx);
        let critical = VT * (VT / (std::f64::consts::SQRT_2 * self.saturation)).ln();
        let mut at = voltage;
        if cx.from_initial_conditions {
            out.save(self.pair.state, at);
        } else if self.limits {
            if cx.first_iteration {
                at = critical;
            } else {
                let old = cx.state[self.pair.state.index()];
                if voltage > critical && (voltage - old).abs() > 2.0 * VT {
                    // Follow the tangent current instead of the voltage.
                    let argument = 1.0 + (voltage - old) / VT;
                    at = if argument > 0.0 { old + VT * argument.ln() } else { critical };
                }
            }
            out.limited |= at != voltage;
            out.save(self.pair.state, at);
        }
        let growth = (at / VT).exp();
        let conductance = self.saturation * growth / VT;
        let slope = conductance + cx.gmin;
        let current = self.saturation * (growth - 1.0) + cx.gmin * at;
        self.pair.pair.current(out, current + slope * (voltage - at), slope);
        let charge = self.transit * self.saturation * (growth - 1.0);
        let capacitance = self.transit * conductance;
        self.pair.pair.charge(out, charge + capacitance * (voltage - at), capacitance);
    }
}

/// A current given by a function of voltage and time.
#[derive(Clone)]
pub(crate) struct Curve {
    pair: Pair,
    /// Returns the current and its slope.
    function: fn(f64, f64) -> (f64, f64),
    /// Whether to claim that limiting never ends.
    pub(crate) always_limits: bool,
    /// Cancels the token after so many evaluations.
    pub(crate) fuse: Option<(CancelToken, Arc<AtomicU32>)>,
}

impl DeviceModel for Curve {
    fn name(&self) -> &str {
        "curve"
    }
    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        if let Some((token, left)) = &self.fuse
            && left.fetch_sub(1, Ordering::Relaxed) == 1
        {
            token.cancel();
        }
        let (current, slope) = (self.function)(self.pair.across(cx), cx.time);
        self.pair.current(out, current, slope);
        out.limited |= self.always_limits;
    }
}

impl Net {
    pub(crate) fn resistor(&mut self, name: &str, ends: [&str; 2], resistance: f64) -> &mut Self {
        let device = self.make_resistor(name, ends, resistance);
        self.add(device)
    }

    pub(crate) fn make_resistor(
        &mut self,
        name: &str,
        ends: [&str; 2],
        resistance: f64,
    ) -> Resistor {
        let ends = self.nodes(ends);
        Resistor {
            name: name.to_owned(),
            pair: Pair::new(&mut self.layout, ends),
            resistance,
            coefficient: 0.0,
            flicker: 0.0,
            induced: None,
            temperature: 300.15,
        }
    }

    pub(crate) fn capacitor(&mut self, name: &str, ends: [&str; 2], capacitance: f64) -> &mut Self {
        self.capacitor_at(name, ends, capacitance, None)
    }

    pub(crate) fn capacitor_at(
        &mut self,
        name: &str,
        ends: [&str; 2],
        capacitance: f64,
        initial: Option<f64>,
    ) -> &mut Self {
        let ends = self.nodes(ends);
        let pair = Pair::new(&mut self.layout, ends);
        self.add(Capacitor { name: name.to_owned(), pair, capacitance, initial })
    }

    pub(crate) fn inductor(
        &mut self,
        name: &str,
        ends: [&str; 2],
        inductance: f64,
        initial: Option<f64>,
    ) -> &mut Self {
        let ends = self.nodes(ends);
        let branch = Branch::new(&mut self.layout, name, ends);
        let own = self.layout.entry(branch.current, branch.current);
        self.add(Inductor { name: name.to_owned(), branch, own, inductance, initial })
    }

    pub(crate) fn voltage(
        &mut self,
        name: &str,
        ends: [&str; 2],
        dc: f64,
        wave: Wave,
    ) -> &mut Self {
        let ends = self.nodes(ends);
        let branch = Some(Branch::new(&mut self.layout, name, ends));
        self.add(Source { name: name.to_owned(), ends, branch, dc, ac: 1.0, wave })
    }

    pub(crate) fn current(&mut self, name: &str, ends: [&str; 2], dc: f64, ac: f64) -> &mut Self {
        let ends = self.nodes(ends);
        let (branch, wave) = (None, Wave::Constant);
        self.add(Source { name: name.to_owned(), ends, branch, dc, ac, wave })
    }

    pub(crate) fn diode(&mut self, ends: [&str; 2], transit: f64, limits: bool) -> &mut Self {
        let ends = self.nodes(ends);
        let pair = Pair::new(&mut self.layout, ends);
        let pair = DiodeEnds { pair, state: self.layout.state() };
        self.add(Diode { pair, saturation: 1e-14, transit, limits })
    }

    pub(crate) fn make_curve(
        &mut self,
        ends: [&str; 2],
        function: fn(f64, f64) -> (f64, f64),
    ) -> Curve {
        let ends = self.nodes(ends);
        let pair = Pair::new(&mut self.layout, ends);
        Curve { pair, function, always_limits: false, fuse: None }
    }

    pub(crate) fn curve(
        &mut self,
        ends: [&str; 2],
        function: fn(f64, f64) -> (f64, f64),
    ) -> &mut Self {
        let device = self.make_curve(ends, function);
        self.add(device)
    }
}
