//! `s_xfer`: a transfer function in the Laplace variable.
//!
//! With the denominator `s^n + a[n-1] s^(n-1) + ... + a[0]`, a chain of `n`
//! integrators holds `z` and its derivatives:
//!
//! ```text
//! z' = z1,  z1' = z2,  ...  zn = u - a[0] z - a[1] z1 - ...
//! y  = b[0] z + b[1] z1 + ... + b[n] zn
//! ```
//!
//! The coefficients of real filters span many powers of ten, so the unknowns
//! are `w[i] = w0^(n-i) z[i]` with a typical angular frequency `w0`. They all
//! have about the size of the input.

use ohmic_base::{MatrixSlot, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, Stamps};

use crate::analog::{Output, Terminal};
use crate::bridge::Sense;

/// A transfer function, lowest power first.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Function {
    pub(crate) numerator: Vec<f64>,
    pub(crate) denominator: Vec<f64>,
    /// The integrators at time zero, lowest derivative first. As in XSPICE they
    /// are scaled so that the output is the sum of their products with the
    /// numerator, before the denominator is divided by its highest coefficient.
    pub(crate) initial: Vec<f64>,
    pub(crate) in_offset: f64,
    pub(crate) gain: f64,
}

/// The same in terms of scaled unknowns.
#[derive(Clone, Debug, PartialEq)]
struct Scaled {
    /// Typical angular frequency.
    rate: f64,
    /// `y = sum(output[i] w[i]) + direct * u`.
    output: Vec<f64>,
    direct: f64,
    /// `w[n-1]' = rate * (u - sum(feedback[i] w[i]))`.
    feedback: Vec<f64>,
    initial: Vec<f64>,
}

impl Function {
    /// The order of the denominator, whose last coefficient is not zero.
    fn order(&self) -> usize {
        self.denominator.len() - 1
    }

    fn scaled(&self) -> Scaled {
        let order = self.order();
        let highest = self.denominator[order];
        let a: Vec<f64> = self.denominator.iter().map(|value| value / highest).collect();
        // Each term gives the frequency at which it equals the highest one.
        // The largest of these is where the function starts to fall for good.
        let rates = a[..order].iter().enumerate();
        let rate = rates
            .map(|(power, value)| value.abs().powf(1.0 / (order - power) as f64))
            .fold(0.0, f64::max);
        let rate = if rate > 0.0 { rate } else { 1.0 };
        let scale = |power: usize| rate.powi(power as i32 - order as i32);
        let feedback: Vec<f64> =
            a[..order].iter().enumerate().map(|(power, value)| value * scale(power)).collect();
        let b = |power: usize| self.numerator.get(power).copied().unwrap_or(0.0) / highest;
        // The highest derivative is replaced by what it depends on.
        let direct = b(order);
        let output = (0..order).map(|i| b(i) * scale(i) - direct * feedback[i]).collect();
        // The chain is larger by the coefficient that `b` was divided by.
        let initial = |i: usize| self.initial.get(i).map_or(0.0, |z| z * highest / scale(i));
        Scaled { rate, output, direct, feedback, initial: (0..order).map(initial).collect() }
    }
}

/// The matrix entries of the integrators and the output.
#[derive(Clone, Debug)]
struct Slots {
    /// Of each unknown in its own equation, and of the next one there.
    chain: Vec<[MatrixSlot; 2]>,
    /// Of every unknown in the last equation.
    feedback: Vec<MatrixSlot>,
    /// Of the input in the last equation.
    input: [MatrixSlot; 2],
    /// For each row of the output: every unknown, then the input.
    output: Vec<(f64, Vec<MatrixSlot>, [MatrixSlot; 2])>,
}

/// One transfer function between an input and an output.
#[derive(Clone, Debug)]
pub(crate) struct Transfer {
    name: String,
    in_offset: f64,
    gain: f64,
    scaled: Scaled,
    input: Sense,
    states: Vec<Unknown>,
    output: Output,
    slots: Slots,
}

impl Transfer {
    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: String,
        function: &Function,
        input: Sense,
        terminal: Terminal,
    ) -> Self {
        layout.begin_device();
        let order = function.order();
        let states: Vec<Unknown> =
            (0..order).map(|index| layout.internal_node(&name, &format!("s{index}"))).collect();
        let output = Output::new(layout, terminal);
        let mut row = |row: Unknown| {
            let states = states.iter().map(|state| layout.entry(row, *state)).collect::<Vec<_>>();
            (states, [layout.entry(row, input.plus), layout.entry(row, input.minus)])
        };
        let outputs = output.rows().iter().map(|(equation, sign)| {
            let (states, input) = row(*equation);
            (*sign, states, input)
        });
        let outputs = outputs.collect();
        let (feedback, input_slots) = states.last().map_or_else(Default::default, |last| {
            let (states, input) = row(*last);
            (states, Some(input))
        });
        let chain = (0..order)
            .map(|index| {
                let next = states.get(index + 1).copied().unwrap_or(Unknown::GROUND);
                [states[index], next].map(|column| layout.entry(states[index], column))
            })
            .collect();
        let slots = Slots {
            chain,
            feedback,
            input: input_slots.unwrap_or([MatrixSlot::DISCARD; 2]),
            output: outputs,
        };
        let scaled = function.scaled();
        let (in_offset, gain) = (function.in_offset, function.gain);
        Self { name, in_offset, gain, scaled, input, states, output, slots }
    }

    /// The equations of the integrators.
    fn integrate(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, input: f64) {
        // At rest the integrators have their initial values, as in ngspice.
        // Small signals see the function itself.
        let is_held = !cx.small_signal && (!cx.transient || cx.time == 0.0);
        let Scaled { rate, feedback, initial, .. } = &self.scaled;
        for (index, &state) in self.states.iter().enumerate() {
            let [own, next] = self.slots.chain[index];
            let value = if cx.from_initial_conditions { initial[index] } else { cx.at(state) };
            out.add_q(state, value / rate);
            out.add_c(own, 1.0 / rate);
            if is_held {
                out.add_f(state, cx.at(state) - initial[index]);
                out.add_g(own, 1.0);
            } else if let Some(following) = self.states.get(index + 1) {
                out.add_f(state, -cx.at(*following));
                out.add_g(next, -1.0);
            } else {
                let sum: f64 = feedback.iter().zip(&self.states).map(|(a, w)| a * cx.at(*w)).sum();
                out.add_f(state, sum - input);
                for (slot, a) in self.slots.feedback.iter().zip(feedback) {
                    out.add_g(*slot, *a);
                }
                out.add_g(self.slots.input[0], -self.gain);
                out.add_g(self.slots.input[1], self.gain);
            }
        }
    }
}

impl DeviceModel for Transfer {
    fn name(&self) -> &str {
        &self.name
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        let Slots { chain, feedback, input, output } = &self.slots;
        let mut slots = [&self.output.branch[..], feedback, input].concat();
        slots.extend(chain.iter().flatten());
        for (_, states, input) in output {
            slots.extend(states.iter().chain(input));
        }
        slots
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let input = self.gain * (self.input.read(cx.x) + self.in_offset);
        self.integrate(cx, out, input);
        let Scaled { output, direct, .. } = &self.scaled;
        let states = output.iter().zip(&self.states).map(|(b, w)| b * cx.at(*w));
        self.output.stamp(cx, out, states.sum::<f64>() + direct * input);
        for (sign, states, inputs) in &self.slots.output {
            for (slot, b) in states.iter().zip(output) {
                out.add_g(*slot, sign * b);
            }
            let slope = sign * direct * self.gain;
            out.add_g(inputs[0], slope);
            out.add_g(inputs[1], -slope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(2 + 3 s + 4 s^2) / (5e12 + 1e6 s + 2 s^2)`, checked at a few real `s`.
    #[test]
    fn scaling_keeps_the_function() {
        let function = Function {
            numerator: vec![2.0, 3.0, 4.0],
            denominator: vec![5e12, 1e6, 2.0],
            initial: vec![1.0, 2.0],
            in_offset: 0.0,
            gain: 1.0,
        };
        let scaled = function.scaled();
        assert!(scaled.feedback.iter().all(|value| value.abs() <= 1.0 + 1e-12));
        for s in [1e3, 1e6, 1e8] {
            // From the chain: w1 = s w0 / rate and s w1 / rate = u - feedback.
            let p = s / scaled.rate;
            let w0 = 1.0 / (p * p + scaled.feedback[1] * p + scaled.feedback[0]);
            let found = scaled.output[0] * w0 + scaled.output[1] * p * w0 + scaled.direct;
            let expected = (2.0 + 3.0 * s + 4.0 * s * s) / (5e12 + 1e6 * s + 2.0 * s * s);
            assert!((found / expected - 1.0).abs() < 1e-9, "{found} {expected}");
        }
        // The output starts at `2 * 1 + 3 * 2`, and at what the highest
        // derivative, `-(5e12 * 1 + 1e6 * 2) / 2`, adds to it.
        let start: f64 = scaled.output.iter().zip(&scaled.initial).map(|(b, w)| b * w).sum();
        let expected = 2.0 + 6.0 - 4.0 * (5e12 + 2e6) / 2.0;
        assert!((start / expected - 1.0).abs() < 1e-12, "{start} {expected}");
    }
}
