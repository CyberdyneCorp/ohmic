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

/// A voltage or current given by an expression.
#[derive(Clone, Debug)]
pub(crate) struct Behavioral {
    name: String,
    expression: Arc<dyn BoundExpression>,
    ends: [Unknown; 2],
    branch: Option<VoltageBranch>,
    /// Equations the expression is added to, with a sign and one entry per unknown read.
    rows: Vec<(Unknown, f64, Vec<MatrixSlot>)>,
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
        let rows = equations
            .into_iter()
            .map(|(row, sign)| {
                let columns = expression.unknowns().iter();
                (row, sign, columns.map(|column| layout.entry(row, *column)).collect())
            })
            .collect();
        Ok(Self {
            name: spec.name.clone(),
            expression: Arc::clone(expression),
            ends,
            branch,
            rows,
            multiplier,
            first,
            second,
            divides,
            temperature,
            factor: 1.0,
        })
    }

    /// Evaluates the expression and passes its value and derivatives to `use_result`.
    fn evaluate<R>(&self, cx: &EvalContext<'_>, use_result: impl FnOnce(f64, &[f64]) -> R) -> R {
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
        let inputs = ExpressionInputs {
            values,
            time: cx.time,
            temperature: self.temperature.ambient - CELSIUS,
        };
        let value = self.expression.eval(&inputs, derivatives);
        derivatives.iter_mut().for_each(|derivative| *derivative *= self.factor);
        use_result(value * self.factor, derivatives)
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
        let rows = self.rows.iter().flat_map(|(_, _, slots)| slots.iter().copied());
        branch.chain(rows).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        if let Some(branch) = &self.branch {
            branch.stamp(cx, out);
        }
        self.evaluate(cx, |value, derivatives| {
            for (row, sign, slots) in &self.rows {
                out.add_f(*row, sign * value);
                for (slot, derivative) in slots.iter().zip(derivatives) {
                    out.add_g(*slot, sign * derivative);
                }
            }
        });
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let current = match &self.branch {
            Some(branch) => cx.at(branch.current),
            None => self.evaluate(cx, |value, _| value),
        };
        match name {
            "v" => Some(voltage),
            "i" => Some(current),
            "p" => Some(voltage * current),
            _ => None,
        }
    }
}
