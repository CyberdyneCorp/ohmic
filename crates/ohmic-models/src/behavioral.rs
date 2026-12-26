//! `B`: sources defined by an expression.

use std::sync::Arc;

use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{
    BoundExpression, DeviceModel, ElementSpec, EvalContext, ExpressionInputs, Layout, Options,
    Stamps,
};

use crate::params::Reader;
use crate::physics::{CELSIUS, InstanceTemperature};
use crate::stamp::VoltageBranch;

/// Expressions that read at most this many unknowns are evaluated without allocating.
const INLINE: usize = 8;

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

    /// Evaluates the expression at `kelvin` and passes its value and
    /// derivatives to `use_result`.
    fn evaluate<R>(
        &self,
        cx: &EvalContext<'_>,
        kelvin: f64,
        use_result: impl FnOnce(f64, &[f64]) -> R,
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
        let inputs = ExpressionInputs { values, time: cx.time, temperature: kelvin - CELSIUS };
        let value = self.expression.eval(&inputs, derivatives);
        use_result(value, derivatives)
    }

    /// What the expression adds to its first equation.
    pub(crate) fn first(&self, cx: &EvalContext<'_>, kelvin: f64) -> f64 {
        let factor = self.rows.first().map_or(0.0, |(_, factor, _)| *factor);
        factor * self.evaluate(cx, kelvin, |value, _| value)
    }

    /// Adds `scale` times the expression to its equations.
    pub(crate) fn stamp(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        kelvin: f64,
        scale: f64,
    ) {
        self.evaluate(cx, kelvin, |value, derivatives| {
            for (row, factor, slots) in &self.rows {
                out.add_f(*row, factor * (value * scale));
                for (slot, derivative) in slots.iter().zip(derivatives) {
                    out.add_g(*slot, factor * (derivative * scale));
                }
            }
        });
    }
}

/// A voltage or current given by an expression.
#[derive(Clone, Debug)]
pub(crate) struct Behavioral {
    name: String,
    ends: [Unknown; 2],
    branch: Option<VoltageBranch>,
    reading: Reading,
    multiplier: f64,
    first: f64,
    second: f64,
    /// Whether the temperature coefficients are those of a resistance, by which
    /// the current is divided.
    divides: bool,
    temperature: InstanceTemperature,
    /// Multiplier and temperature coefficients combined.
    factor: f64,
}

impl Behavioral {
    /// Builds a voltage source, or a current source when `current` is set.
    pub(crate) fn new(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        expression: &Arc<dyn BoundExpression>,
        current: bool,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let multiplier = if current { reader.positive(&["m"], 1.0)? } else { 1.0 };
        let first = reader.or(&["tc1"], 0.0)?;
        let second = reader.or(&["tc2"], 0.0)?;
        let temperature = InstanceTemperature::read(&mut reader)?;
        // Set for a resistor given by an expression.
        let divides = reader.or(&["reciproctc"], 0.0)? != 0.0;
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
            reading: Reading::new(layout, expression, equations),
            multiplier,
            first,
            second,
            divides,
            temperature,
            factor: 1.0,
        })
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
        self.reading.stamp(cx, out, self.temperature.ambient, self.factor);
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let current = match &self.branch {
            Some(branch) => cx.at(branch.current),
            None => self.factor * self.reading.first(cx, self.temperature.ambient),
        };
        match name {
            "v" => Some(voltage),
            "i" => Some(current),
            "p" => Some(voltage * current),
            _ => None,
        }
    }
}
