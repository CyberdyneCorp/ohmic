//! `E` and `G` with `freq`: a table of the response over frequency.
//!
//! At an operating point the output is the input times the response at 0 Hz. For
//! small signals it is `H(j omega)` times the change of the input.

use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    BoundExpression, DeviceModel, ElementSpec, EvalContext, FrequencyTable, Layout, Options, Stamps,
};

use crate::behavioral::Reading;
use crate::params::Reader;
use crate::physics::InstanceTemperature;
use crate::stamp::VoltageBranch;

/// A voltage or current that follows an expression with a response from a table.
#[derive(Clone, Debug)]
pub(crate) struct Response {
    name: String,
    ends: [Unknown; 2],
    branch: Option<VoltageBranch>,
    input: Reading,
    table: Arc<FrequencyTable>,
    multiplier: f64,
    /// The gain at 0 Hz.
    at_rest: f64,
    temperature: InstanceTemperature,
}

impl Response {
    /// Builds a voltage source, or a current source when `current` is set.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        expression: &Arc<dyn BoundExpression>,
        table: &Arc<FrequencyTable>,
        current: bool,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let multiplier = if current { reader.positive(&["m"], 1.0)? } else { 1.0 };
        let temperature = InstanceTemperature::read(&mut reader)?;
        reader.finish(&[])?;
        let branch = (!current).then(|| VoltageBranch::new(layout, &spec.name, ends));
        let equations = match &branch {
            Some(branch) => vec![(branch.current, -1.0)],
            None => vec![(ends[0], 1.0), (ends[1], -1.0)],
        };
        Ok(Self {
            name: spec.name.clone(),
            ends,
            branch,
            input: Reading::new(layout, expression, equations),
            table: Arc::clone(table),
            multiplier,
            at_rest: multiplier * table.at(0.0).re,
            temperature,
        })
    }
}

impl DeviceModel for Response {
    fn name(&self) -> &str {
        &self.name
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.temperature.update(&self.name, options)
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        let branch = self.branch.iter().flat_map(VoltageBranch::slots);
        branch.chain(self.input.slots()).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        if let Some(branch) = &self.branch {
            branch.stamp(cx, out);
        }
        self.input.stamp(cx, out, self.temperature.ambient, self.at_rest);
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        let there = self.multiplier * self.table.at(omega / std::f64::consts::TAU);
        let factors = [self.at_rest.into(), there];
        self.input.disperse(cx, self.temperature.ambient, omega, factors, out);
    }

    fn is_dispersive(&self, _cx: &EvalContext<'_>) -> bool {
        true
    }

    fn needs_frequency(&self) -> bool {
        true
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let current = match &self.branch {
            Some(branch) => cx.at(branch.current),
            None => self.at_rest * self.input.first(cx, self.temperature.ambient),
        };
        match name {
            "v" => Some(voltage),
            "i" => Some(current),
            "p" => Some(voltage * current),
            _ => None,
        }
    }
}
