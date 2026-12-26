//! `ddt` and `idt` in expressions: an unknown `y` with an equation of its own.
//!
//! ```text
//! y - d(x)/dt = 0          derivative:  f = y,   q = -x
//! d(y)/dt - x = 0          integral:    f = -x,  q = y
//! ```
//!
//! So the engine integrates, with its control of the error, and small signals
//! see `s x` and `x / s`. An integral has its initial value while the circuit
//! rests, because the equation above would ask for `x = 0`.

use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    BoundExpression, DeviceModel, ElementSpec, EvalContext, Layout, Options, Stamps,
};

use crate::behavioral::Reading;
use crate::params::Reader;
use crate::physics::InstanceTemperature;

/// The derivative or the integral of an expression.
#[derive(Clone, Debug)]
pub(crate) struct Memory {
    name: String,
    /// The result, which is a voltage.
    result: Unknown,
    diagonal: MatrixSlot,
    /// The expression, with the sign it has in the equation.
    input: Reading,
    /// The value at the start, for an integral.
    initial: Option<f64>,
    temperature: InstanceTemperature,
}

impl Memory {
    /// Builds an integral when there is an `initial` value, or else a derivative.
    pub(crate) fn new(
        spec: &ElementSpec,
        result: Unknown,
        input: &Arc<dyn BoundExpression>,
        initial: Option<f64>,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        Ok(Self {
            name: spec.name.clone(),
            result,
            diagonal: layout.entry(result, result),
            input: Reading::new(layout, input, vec![(result, -1.0)]),
            initial,
            temperature,
        })
    }

    fn differentiate(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        out.add_f(self.result, cx.at(self.result));
        out.add_g(self.diagonal, 1.0);
        self.input.store(cx, out, self.temperature.ambient, 1.0, None);
    }

    fn integrate(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, initial: f64) {
        let value = if cx.from_initial_conditions { initial } else { cx.at(self.result) };
        out.add_q(self.result, value);
        out.add_c(self.diagonal, 1.0);
        if !cx.small_signal && (!cx.transient || cx.time == 0.0) {
            out.add_f(self.result, cx.at(self.result) - initial);
            out.add_g(self.diagonal, 1.0);
        } else {
            self.input.stamp(cx, out, self.temperature.ambient, 1.0);
        }
    }
}

impl DeviceModel for Memory {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        std::iter::once(self.diagonal).chain(self.input.slots()).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        match self.initial {
            Some(initial) => self.integrate(cx, out, initial),
            None => self.differentiate(cx, out),
        }
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        self.input.disperse_evenly(
            cx,
            self.temperature.ambient,
            omega,
            (1.0, self.initial.is_none()),
            out,
        );
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        self.input.has_frequency()
    }

    fn needs_frequency(&self) -> bool {
        self.input.has_frequency()
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        match name {
            "v" => Some(cx.at(self.result)),
            // Where the integral starts under `uic`.
            "ic" => self.initial,
            _ => None,
        }
    }
}
