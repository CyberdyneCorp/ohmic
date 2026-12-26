//! `E`, `G` and `B` with `laplace`: a transfer function between an expression
//! and a voltage or current.
//!
//! The function is a chain of sections, each a ratio of polynomials. A section
//! with the denominator `a[0] + a[1] s + ... + a[n] s^n` has `z`, the input
//! over the denominator, and its derivatives as unknowns:
//!
//! ```text
//! w[i+1] = times[i] dw[i]/dt          w[i] = 2^e[i] d^i z/dt^i
//! input  = sum(weights[i] w[i])       weights[i] = a[i] / 2^e[i]
//! output = sum(outputs[i] w[i])       outputs[i] = b[i] / 2^e[i]
//! ```
//!
//! No exact scale `2^e[i]` is needed for the equations to hold, but with a good
//! one every unknown is about as large as the input at the frequencies where
//! it matters. The logarithms of the `a[i]` give it: the lowest concave line
//! above them, the Newton polygon, falls by the logarithm of a pole from each
//! coefficient to the next. As powers of two the scales cost no digits.
//!
//! The factors of the denominator stay sections of their own as far as the
//! numerator can be shared out among them, because the poles of a polynomial of
//! high order depend much on the last digits of its coefficients.

use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::rational::{Polynomial, product};
use ohmic_base::{MatrixSlot, Rational, SimResult, Unknown};
use ohmic_device::{
    BoundExpression, DeviceModel, ElementSpec, EvalContext, Layout, Options, Stamps,
};

use crate::behavioral::Reading;
use crate::params::{Reader, device_error};
use crate::physics::InstanceTemperature;
use crate::stamp::VoltageBranch;

/// Two polynomials that become one section.
struct Fraction {
    numerator: Polynomial,
    denominator: Polynomial,
}

impl Fraction {
    /// How far the degree of the numerator can still rise.
    fn room(&self) -> usize {
        self.denominator.len() - self.numerator.len()
    }
}

/// One section of the chain.
#[derive(Clone, Debug, PartialEq)]
struct Section {
    /// One less than the unknowns.
    times: Vec<f64>,
    weights: Vec<f64>,
    outputs: Vec<f64>,
}

/// A function as a chain of sections.
#[derive(Clone, Debug, PartialEq)]
struct Chain {
    sections: Vec<Section>,
    /// The factor on the output of the last section.
    gain: f64,
}

/// The power of two next to the size of `value`, which is not zero.
fn exponent(value: f64) -> f64 {
    value.abs().log2()
}

/// A power of two within the range of numbers.
fn power_of_two(exponent: f64) -> f64 {
    2.0_f64.powi(exponent as i32)
}

impl Chain {
    /// `None` when the coefficients leave the range of numbers.
    fn new(function: &Rational) -> Option<Self> {
        let fractions = share_out(function)?;
        // Poles at the origin have no frequency of their own. The gain gives
        // one, so that the integral of a small input is not tiny.
        let poles = (-function.power()).max(0);
        let rise =
            if poles > 0 { exponent(function.gain()).max(0.0) / f64::from(poles) } else { 0.0 };
        let rise = rise.round();
        let sections = fractions.iter().map(|fraction| Section::new(fraction, rise));
        let mut chain = Self { sections: sections.collect::<Option<_>>()?, gain: function.gain() };
        // That gain belongs before the sections that follow, or their unknowns
        // would be as small as it is large.
        let lift = power_of_two(rise * f64::from(poles));
        let integrates = |fraction: &Fraction| fraction.denominator[0] == 0.0;
        if let Some(at) = fractions.iter().position(integrates).filter(|_| lift.is_finite()) {
            chain.sections[at].outputs.iter_mut().for_each(|factor| *factor *= lift);
            chain.gain /= lift;
        }
        Some(chain)
    }
}

/// Gives each factor of the denominator a part of the numerator.
fn share_out(function: &Rational) -> Option<Vec<Fraction>> {
    let origin = |count: i32| {
        let mut factor = vec![0.0; count.max(0) as usize];
        factor.push(1.0);
        factor
    };
    let poles = (function.power() < 0).then(|| origin(-function.power()));
    let mut fractions: Vec<Fraction> = poles
        .into_iter()
        .chain(function.denominator().iter().cloned())
        .map(|denominator| Fraction { numerator: vec![1.0], denominator })
        .collect();
    let zeros = (0..function.power()).map(|_| origin(1));
    let mut factors: Vec<Polynomial> = function.numerator().iter().cloned().chain(zeros).collect();
    factors.sort_by_key(|factor| std::cmp::Reverse(factor.len()));
    for factor in factors {
        let needed = factor.len() - 1;
        while fractions.iter().all(|fraction| fraction.room() < needed) {
            join_widest(&mut fractions)?;
        }
        let fitting = fractions.iter_mut().filter(|fraction| fraction.room() >= needed);
        let tightest = fitting.min_by_key(|fraction| fraction.room())?;
        tightest.numerator = product(&tightest.numerator, &factor).ok()?;
    }
    Some(fractions)
}

/// Makes one fraction of the two that have most room.
fn join_widest(fractions: &mut Vec<Fraction>) -> Option<()> {
    fractions.sort_by_key(Fraction::room);
    let (second, first) = (fractions.pop()?, fractions.pop()?);
    fractions.push(Fraction {
        numerator: product(&first.numerator, &second.numerator).ok()?,
        denominator: product(&first.denominator, &second.denominator).ok()?,
    });
    Some(())
}

impl Section {
    /// `rise` is the exponent of the frequency of poles at the origin.
    fn new(fraction: &Fraction, rise: f64) -> Option<Self> {
        let scales = scales(&fraction.denominator, rise);
        let scaled = |factor: &[f64]| -> Option<Vec<f64>> {
            let scaled = factor.iter().zip(&scales).map(|(value, scale)| {
                // In two steps, since the power alone may be out of range.
                let half = (scale / 2.0).trunc();
                value * power_of_two(-half) * power_of_two(half - scale)
            });
            let scaled: Vec<f64> = scaled.collect();
            scaled.iter().all(|value| value.is_finite()).then_some(scaled)
        };
        let times: Vec<f64> =
            scales.windows(2).map(|pair| power_of_two(pair[1] - pair[0])).collect();
        let is_fine = times.iter().all(|time| time.is_normal());
        is_fine.then_some(Self {
            times,
            weights: scaled(&fraction.denominator)?,
            outputs: scaled(&fraction.numerator)?,
        })
    }
}

/// The exponent of the scale of each power.
fn scales(denominator: &[f64], rise: f64) -> Vec<f64> {
    let known: Vec<(usize, f64)> = denominator
        .iter()
        .enumerate()
        .filter(|(_, value)| **value != 0.0)
        .map(|(power, value)| (power, exponent(*value)))
        .collect();
    let first = known.first().map_or(0, |(power, _)| *power);
    let line = |power: usize| {
        let before = known.iter().filter(|(at, _)| *at <= power);
        let heights = before.flat_map(|&(left, low)| {
            let after = known.iter().filter(move |(at, _)| *at >= power && *at > left);
            after.map(move |&(right, high)| {
                low + (high - low) * (power - left) as f64 / (right - left) as f64
            })
        });
        let own = known.iter().find(|(at, _)| *at == power).map(|(_, value)| *value);
        heights.chain(own).fold(f64::NEG_INFINITY, f64::max).round()
    };
    (0..denominator.len())
        .map(|power| match first.checked_sub(power) {
            Some(below) => line(first) + rise * below as f64,
            None => line(power),
        })
        .collect()
}

/// A constant derivative: row, column, matrix slot and value.
#[derive(Clone, Copy, Debug)]
struct Entry {
    row: Unknown,
    column: Unknown,
    slot: MatrixSlot,
    value: f64,
}

/// A voltage or current that is a function of `s` times an expression.
#[derive(Clone, Debug)]
pub(crate) struct Laplace {
    name: String,
    ends: [Unknown; 2],
    branch: Option<VoltageBranch>,
    /// The equations that the expression is part of.
    input: Reading,
    conductances: Vec<Entry>,
    capacitances: Vec<Entry>,
    /// What gives the output, without its sign: `(unknown, factor)`.
    output: Vec<(Unknown, f64)>,
    temperature: InstanceTemperature,
}

impl Laplace {
    /// Builds a voltage source, or a current source when `current` is set.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        expression: &Arc<dyn BoundExpression>,
        function: &Rational,
        current: bool,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let multiplier = if current { reader.positive(&["m"], 1.0)? } else { 1.0 };
        let temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        let chain = Chain::new(function).filter(|_| function.is_proper()).ok_or_else(|| {
            device_error(&spec.name, "the coefficients of its transfer function are out of range")
        })?;
        let gain = chain.gain * multiplier;
        let branch = (!current).then(|| VoltageBranch::new(layout, &spec.name, ends));
        let rows = match &branch {
            Some(branch) => vec![(branch.current, -1.0)],
            None => vec![(ends[0], 1.0), (ends[1], -1.0)],
        };
        let mut equations =
            Equations { layout, conductances: Vec::new(), capacitances: Vec::new() };
        // The equation that reads the expression, and what the last section gives.
        let mut input = Vec::new();
        let mut output: Vec<(Unknown, f64)> = Vec::new();
        for (index, section) in chain.sections.iter().enumerate() {
            let states = equations.section(&spec.name, index, section);
            match output.first() {
                None => input.push((states[0], -1.0)),
                Some(_) => output.iter().for_each(|(column, factor)| {
                    equations.conductance(states[0], *column, -factor);
                }),
            }
            output = states.into_iter().zip(section.outputs.iter().copied()).collect();
            output.retain(|(_, factor)| *factor != 0.0);
        }
        output.iter_mut().for_each(|(_, factor)| *factor *= gain);
        for &(row, sign) in &rows {
            output.iter().for_each(|(column, factor)| {
                equations.conductance(row, *column, sign * factor);
            });
        }
        if chain.sections.is_empty() {
            input = rows.iter().map(|(row, sign)| (*row, sign * gain)).collect();
        }
        let Equations { conductances, capacitances, layout } = equations;
        let input = Reading::new(layout, expression, input);
        let name = spec.name.clone();
        Ok(Self { name, ends, branch, input, conductances, capacitances, output, temperature })
    }
}

/// The equations being built.
struct Equations<'a> {
    layout: &'a mut dyn Layout,
    conductances: Vec<Entry>,
    capacitances: Vec<Entry>,
}

impl Equations<'_> {
    fn conductance(&mut self, row: Unknown, column: Unknown, value: f64) {
        let slot = self.layout.entry(row, column);
        self.conductances.push(Entry { row, column, slot, value });
    }

    /// Adds the unknowns of a section. The caller subtracts the input in the
    /// equation of the first.
    fn section(&mut self, name: &str, index: usize, section: &Section) -> Vec<Unknown> {
        let states: Vec<Unknown> = (0..section.weights.len())
            .map(|power| self.layout.internal_node(name, &format!("s{index}_{power}")))
            .collect();
        for (state, weight) in states.iter().zip(&section.weights) {
            if *weight != 0.0 {
                self.conductance(states[0], *state, *weight);
            }
        }
        for (pair, time) in states.windows(2).zip(&section.times) {
            let (column, row) = (pair[0], pair[1]);
            // Over `time`, so that a state of one volt has a charge of one coulomb.
            // The charge of a fast one would otherwise be too small for the
            // tolerance of charges, and the time steps would ignore it.
            let rate = time.recip().max(1.0);
            self.conductance(row, row, rate);
            let slot = self.layout.entry(row, column);
            self.capacitances.push(Entry { row, column, slot, value: -time * rate });
        }
        states
    }
}

impl DeviceModel for Laplace {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        let branch = self.branch.iter().flat_map(VoltageBranch::slots);
        let entries = self.conductances.iter().chain(&self.capacitances).map(|entry| entry.slot);
        branch.chain(entries).chain(self.input.slots()).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        if let Some(branch) = &self.branch {
            branch.stamp(cx, out);
        }
        for entry in &self.conductances {
            out.add_f(entry.row, entry.value * cx.at(entry.column));
            out.add_g(entry.slot, entry.value);
        }
        for entry in &self.capacitances {
            out.add_q(entry.row, entry.value * cx.at(entry.column));
            out.add_c(entry.slot, entry.value);
        }
        self.input.stamp(cx, out, self.temperature.ambient, 1.0);
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        self.input.disperse_evenly(cx, self.temperature.ambient, omega, (1.0, false), out);
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.input.has_frequency()
    }

    fn needs_frequency(&self) -> bool {
        self.input.has_frequency()
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let current = match &self.branch {
            Some(branch) => cx.at(branch.current),
            None if self.output.is_empty() => self.input.first(cx, self.temperature.ambient),
            None => self.output.iter().map(|(state, factor)| factor * cx.at(*state)).sum(),
        };
        match name {
            "v" => Some(voltage),
            "i" => Some(current),
            "p" => Some(voltage * current),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use ohmic_base::rational::RationalError;

    use super::*;

    impl Section {
        /// The ratio of output and input at a real `s`.
        fn at(&self, s: f64) -> f64 {
            let mut state = 1.0;
            let states = std::iter::once(1.0).chain(self.times.iter().map(|time| {
                state *= time * s;
                state
            }));
            let states: Vec<f64> = states.collect();
            let sum =
                |factors: &[f64]| factors.iter().zip(&states).map(|(a, w)| a * w).sum::<f64>();
            sum(&self.outputs) / sum(&self.weights)
        }
    }

    impl Chain {
        fn at(&self, s: f64) -> f64 {
            self.gain * self.sections.iter().map(|section| section.at(s)).product::<f64>()
        }
    }

    fn polynomial(coefficients: &[f64]) -> Rational {
        Rational::polynomial(coefficients).unwrap()
    }

    fn over(numerator: &Rational, denominator: &Rational) -> Result<Rational, RationalError> {
        numerator.multiply(&denominator.invert()?)
    }

    #[track_caller]
    fn close(found: f64, expected: f64) {
        assert!((found / expected - 1.0).abs() < 1e-13, "{found} is not {expected}");
    }

    #[test]
    fn a_chain_is_the_function() {
        let numerator = polynomial(&[2.0, 3.0, 4.0]);
        let denominator = polynomial(&[5e12, 1e6, 2.0]).multiply(&polynomial(&[0.0, 1.0])).unwrap();
        let chain = Chain::new(&over(&numerator, &denominator).unwrap()).unwrap();
        assert_eq!(chain.sections.len(), 2);
        for s in [1e-3, 1.0, 1e3, 1e6, 1e8] {
            let expected = (2.0 + 3.0 * s + 4.0 * s * s) / (5e12 + 1e6 * s + 2.0 * s * s) / s;
            close(chain.at(s), expected);
        }
    }

    #[test]
    fn the_gain_of_an_integral_goes_before_what_follows() {
        // 1e12 / s^2 / (1 + s/1e6): the second section sees the whole integral.
        let below = polynomial(&[0.0, 0.0, 1.0]).multiply(&polynomial(&[1.0, 1e-6])).unwrap();
        let chain = Chain::new(&over(&polynomial(&[1e12]), &below).unwrap()).unwrap();
        assert_eq!(chain.sections.len(), 2);
        assert_eq!(chain.sections[0].outputs, [1.0]);
        assert!((0.25..=4.0).contains(&chain.gain), "{}", chain.gain);
        for s in [1.0, 1e6, 1e9] {
            close(chain.at(s), 1e12 / (s * s) / (1.0 + s / 1e6));
        }
    }

    #[test]
    fn a_numerator_of_high_degree_joins_sections() {
        let pole = |rate: f64| polynomial(&[1.0, 1.0 / rate]);
        let numerator = polynomial(&[1.0, 1e-3, 1e-7, 1e-12]);
        let below = pole(1e3).multiply(&pole(1e5)).unwrap().multiply(&pole(1e7)).unwrap();
        let chain = Chain::new(&over(&numerator, &below).unwrap()).unwrap();
        assert_eq!(chain.sections.len(), 1);
        for s in [1.0f64, 1e4, 1e8] {
            let above = 1.0 + 1e-3 * s + 1e-7 * s * s + 1e-12 * s * s * s;
            close(chain.at(s), above / ((1.0 + s / 1e3) * (1.0 + s / 1e5) * (1.0 + s / 1e7)));
        }
    }

    /// Poles that lie powers of ten apart each get an unknown of their own size.
    #[test]
    fn scales_follow_the_poles() {
        let rates = [1.0, 1e4, 1e9];
        let factor = rates
            .iter()
            .fold(vec![1.0], |factor, rate| product(&factor, &[1.0, 1.0 / rate]).unwrap());
        let section =
            Section::new(&Fraction { numerator: vec![1.0], denominator: factor }, 0.0).unwrap();
        for (time, rate) in section.times.iter().zip(rates) {
            assert!((0.5..=2.0).contains(&(time * rate)), "{time}");
        }
        assert!(section.weights.iter().all(|weight| (0.5..=2.0).contains(weight)));
    }

    #[test]
    fn a_large_gain_speeds_up_an_integrator() {
        let function = over(&polynomial(&[1e12]), &polynomial(&[0.0, 0.0, 1.0])).unwrap();
        let chain = Chain::new(&function).unwrap();
        assert_eq!(chain.sections[0].times, [2.0_f64.powi(-20); 2]);
        close(chain.at(10.0), 1e10);
    }
}
