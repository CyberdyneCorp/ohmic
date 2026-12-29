//! `B`: sources defined by an expression, and capacitors and inductors with such
//! a charge or flux.

use std::f64::consts::TAU;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    BoundExpression, ChargeSlot, DeviceModel, ElementSpec, EvalContext, ExpressionInputs, Layout,
    NoiseSource, Options, Stamps,
};

use crate::params::Reader;
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::{NoiseList, VoltageBranch};

/// Expressions that read at most this many unknowns are evaluated without allocating.
const INLINE: usize = 8;

/// What an expression stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gives {
    Voltage,
    Current,
    Charge,
    Flux,
}

/// An expression, and the equations it is part of.
#[derive(Clone, Debug)]
pub(crate) struct Reading {
    expression: Arc<dyn BoundExpression>,
    /// Equations the expression is added to, with a factor and one entry per
    /// unknown read.
    rows: Vec<(Unknown, f64, Vec<MatrixSlot>)>,
}

impl Reading {
    /// Reserves entries in `equations`, each given with its factor.
    pub(crate) fn new(
        layout: &mut dyn Layout,
        expression: &Arc<dyn BoundExpression>,
        equations: Vec<(Unknown, f64)>,
    ) -> Self {
        let rows = equations
            .into_iter()
            .map(|(row, factor)| {
                let columns = expression.unknowns().iter();
                (row, factor, columns.map(|column| layout.entry(row, *column)).collect())
            })
            .collect();
        Self { expression: Arc::clone(expression), rows }
    }

    /// Every matrix slot of the equations.
    pub(crate) fn slots(&self) -> impl Iterator<Item = MatrixSlot> + '_ {
        self.rows.iter().flat_map(|(_, _, slots)| slots.iter().copied())
    }

    /// Evaluates the expression at `kelvin` and at `frequency` in hertz, and passes its value and
    /// derivatives to `use_result`.
    fn evaluate<R>(
        &self,
        cx: &EvalContext<'_>,
        kelvin: f64,
        frequency: f64,
        use_result: impl FnOnce(f64, &mut [f64]) -> R,
    ) -> R {
        let unknowns = self.expression.unknowns();
        let mut inline = [0.0; 2 * INLINE];
        let mut allocated;
        let buffer = if unknowns.len() <= INLINE {
            &mut inline[..2 * unknowns.len()]
        } else {
            allocated = vec![0.0; 2 * unknowns.len()];
            &mut allocated[..]
        };
        let (values, derivatives) = buffer.split_at_mut(unknowns.len());
        for (value, unknown) in values.iter_mut().zip(unknowns) {
            *value = cx.at(*unknown);
        }
        let inputs =
            ExpressionInputs { values, time: cx.time, temperature: kelvin - CELSIUS, frequency };
        let value = self.expression.eval(&inputs, derivatives);
        use_result(value, derivatives)
    }

    /// What the expression adds to its first equation.
    pub(crate) fn first(&self, cx: &EvalContext<'_>, kelvin: f64) -> f64 {
        let factor = self.rows.first().map_or(0.0, |(_, factor, _)| *factor);
        factor * self.evaluate(cx, kelvin, 0.0, |value, _| value)
    }

    /// Adds `scale` times the expression to its equations.
    pub(crate) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        kelvin: f64,
        scale: f64,
    ) {
        self.evaluate(cx, kelvin, 0.0, |value, derivatives| {
            for (row, factor, slots) in &self.rows {
                out.add_f(*row, factor * (value * scale));
                for (slot, derivative) in slots.iter().zip(derivatives.iter()) {
                    out.add_g(*slot, factor * (derivative * scale));
                }
            }
        });
    }

    /// Adds `scale` times the expression to its equations as a stored charge,
    /// and reports it at `slot`.
    pub(crate) fn store(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        kelvin: f64,
        scale: f64,
        slot: Option<ChargeSlot>,
    ) {
        self.evaluate(cx, kelvin, 0.0, |value, derivatives| {
            let charge = value * scale;
            derivatives.iter_mut().for_each(|derivative| *derivative *= scale);
            if let Some(slot) = slot {
                out.store(slot, charge, derivatives);
            }
            for (row, factor, slots) in &self.rows {
                out.add_q(*row, factor * charge);
                for (slot, derivative) in slots.iter().zip(derivatives.iter()) {
                    out.add_c(*slot, factor * derivative);
                }
            }
        });
    }
}

impl Reading {
    /// Whether the expression depends on the frequency of small signals.
    pub(crate) fn has_frequency(&self) -> bool {
        self.expression.has_frequency()
    }

    /// Adds what small signals of the angular frequency `omega` see beyond the
    /// derivatives at 0 Hz. The expression has the first of the `factors` there,
    /// and the second one at `omega`.
    pub(crate) fn disperse(
        &self,
        cx: &EvalContext<'_>,
        kelvin: f64,
        omega: f64,
        [before, after]: [Complex64; 2],
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        let slopes = |frequency| self.evaluate(cx, kelvin, frequency, |_, slopes| slopes.to_vec());
        let at_rest = slopes(0.0);
        let there = if self.has_frequency() { slopes(omega / TAU) } else { at_rest.clone() };
        for (_, sign, slots) in &self.rows {
            for (slot, (old, new)) in slots.iter().zip(at_rest.iter().zip(&there)) {
                out.push((*slot, *sign * (after * new - before * old)));
            }
        }
    }

    /// The same for an expression that has a constant factor at every frequency, as
    /// a charge if it is `stored`. Nothing for one without a frequency.
    pub(crate) fn disperse_evenly(
        &self,
        cx: &EvalContext<'_>,
        kelvin: f64,
        omega: f64,
        (scale, stored): (f64, bool),
        out: &mut Vec<(MatrixSlot, Complex64)>,
    ) {
        if self.has_frequency() {
            let factor =
                if stored { Complex64::new(0.0, omega * scale) } else { Complex64::from(scale) };
            self.disperse(cx, kelvin, omega, [factor, factor], out);
        }
    }
}

/// A voltage, a current, a charge or a flux given by an expression.
#[derive(Clone, Debug)]
pub(crate) struct Behavioral {
    name: String,
    ends: [Unknown; 2],
    branch: Option<VoltageBranch>,
    reading: Reading,
    gives: Gives,
    /// Where the charge is reported, if the expression gives one.
    stored: Option<ChargeSlot>,
    /// The voltage of a capacitor, or the current of an inductor, that a transient
    /// analysis with `uic` starts from.
    initial: Option<f64>,
    multiplier: f64,
    first: f64,
    second: f64,
    /// Whether the temperature coefficients are those of a resistance, by which
    /// the current is divided.
    divides: bool,
    /// Whether the resistor has thermal noise.
    noisy: bool,
    temperature: InstanceTemperature,
    /// Multiplier and temperature coefficients combined.
    factor: f64,
}

impl Behavioral {
    /// Builds a voltage source, a current source, a capacitor or an inductor.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        expression: &Arc<dyn BoundExpression>,
        gives: Gives,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let has_branch = matches!(gives, Gives::Voltage | Gives::Flux);
        let multiplier = if has_branch { 1.0 } else { reader.positive(&["m"], 1.0)? };
        let initial = reader.number(&["ic"])?;
        let first = reader.or(&["tc1"], 0.0)?;
        let second = reader.or(&["tc2"], 0.0)?;
        let temperature = InstanceTemperature::read(&mut reader)?;
        // Set for a resistor given by an expression.
        let divides = reader.or(&["reciproctc"], 0.0)? != 0.0;
        let noisy = reader.or(&["noisy"], 0.0)? != 0.0;
        reader.finish(&[])?;
        let branch = has_branch.then(|| VoltageBranch::new(layout, &spec.name, ends));
        let equations = match &branch {
            Some(branch) => vec![(branch.current, -1.0)],
            None => vec![(ends[0], 1.0), (ends[1], -1.0)],
        };
        let stored = (gives == Gives::Charge).then(|| {
            let controls = expression.unknowns().iter().map(|&unknown| [unknown, Unknown::GROUND]);
            layout.charge(&controls.collect::<Vec<_>>())
        });
        Ok(Self {
            name: spec.name.clone(),
            ends,
            branch,
            reading: Reading::new(layout, expression, equations),
            gives,
            stored,
            initial,
            multiplier,
            first,
            second,
            divides,
            noisy,
            temperature,
            factor: 1.0,
        })
    }
}

impl Behavioral {
    /// The unknowns with `voltage` between the ends.
    fn charged_to(&self, voltage: f64, cx: &EvalContext<'_>) -> Vec<f64> {
        let mut x = cx.x.to_vec();
        let [first, second] = self.ends;
        if first.is_ground() {
            x[second.index()] = -voltage;
        } else {
            x[first.index()] = cx.at(second) + voltage;
        }
        x
    }
}

impl Behavioral {
    /// The noise of the resistance at this operating point.
    fn thermal_noise(&self, cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let unknowns = self.reading.expression.unknowns();
        // The expression is the voltage over the resistance, so without a voltage its slope is
        // the conductance.
        let conductance =
            self.reading.evaluate(cx, self.temperature.ambient, frequency, |current, slopes| {
                if voltage != 0.0 {
                    return current / voltage;
                }
                let of_end = |end: Unknown| unknowns.iter().position(|unknown| *unknown == end);
                let first = of_end(self.ends[0]).or_else(|| of_end(self.ends[1]));
                first.map_or(0.0, |at| slopes[at])
            });
        let density = self.temperature.thermal_noise() * (self.factor * conductance).abs();
        NoiseList::new(&self.name, out).white("thermal", self.ends, density);
    }
}

impl DeviceModel for Behavioral {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)?;
        let heating = self.temperature.heating(&self.name, None)?;
        let polynomial = heating.polynomial(self.first, self.second);
        self.factor = self.multiplier * if self.divides { 1.0 / polynomial } else { polynomial };
        Ok(())
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        let branch = self.branch.iter().flat_map(VoltageBranch::slots);
        branch.chain(self.reading.slots()).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        if let Some(branch) = &self.branch {
            branch.stamp(cx, out);
        }
        let kelvin = self.temperature.ambient;
        match (self.gives, self.initial) {
            (Gives::Voltage | Gives::Current, _) => {
                self.reading.stamp(cx, out, kelvin, self.factor);
            }
            (Gives::Charge, Some(voltage)) if cx.from_initial_conditions => {
                let x = self.charged_to(voltage, cx);
                let cx = EvalContext { x: &x, ..*cx };
                self.reading.store(&cx, out, kelvin, self.factor, self.stored);
            }
            (Gives::Charge | Gives::Flux, _) => {
                self.reading.store(cx, out, kelvin, self.factor, self.stored);
            }
        }
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        let stored = matches!(self.gives, Gives::Charge | Gives::Flux);
        let scale = (self.factor, stored);
        self.reading.disperse_evenly(cx, self.temperature.ambient, omega, scale, out);
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.reading.has_frequency()
    }

    fn needs_frequency(&self) -> bool {
        self.reading.has_frequency()
    }

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        if self.noisy && !self.reading.has_frequency() {
            self.thermal_noise(cx, 0.0, out);
        }
    }

    fn noise_at(&self, cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        if self.noisy && self.reading.has_frequency() {
            self.thermal_noise(cx, frequency, out);
        }
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        if name == "v" {
            return Some(voltage);
        }
        let value = || self.factor * self.reading.first(cx, self.temperature.ambient);
        match (self.gives, name) {
            (_, "ic") => return self.initial,
            (Gives::Charge, "q") => return Some(value()),
            // The equation of the branch subtracts it.
            (Gives::Flux, "flux") => return Some(-value()),
            (Gives::Charge, _) => return None,
            _ => {}
        }
        let current = self.branch.as_ref().map_or_else(value, |branch| cx.at(branch.current));
        match name {
            "i" => Some(current),
            "p" => Some(voltage * current),
            _ => None,
        }
    }
}
