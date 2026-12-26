//! `E`, `F`, `G` and `H`: linear controlled sources.

use ohmic_base::{MatrixSlot, SimResult, Unknown};
use ohmic_device::{DeviceModel, ElementSpec, EvalContext, Layout, Stamps, Tunable};

use crate::params::{Reader, above_zero, finite};
use crate::stamp::VoltageBranch;
use crate::tune::multiplier;

/// What the source follows: the difference of two node voltages, or one branch current.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Control {
    /// Voltage from the first to the second node.
    Voltage([Unknown; 2]),
    /// A branch current.
    Current(Unknown),
}

impl Control {
    /// The present value of the control.
    pub(crate) fn value(self, cx: &EvalContext<'_>) -> f64 {
        match self {
            Self::Voltage([plus, minus]) => cx.across(plus, minus),
            Self::Current(branch) => cx.at(branch),
        }
    }

    /// The unknowns and their weights. A current leaves the second place unused.
    fn terms(self) -> [(Unknown, f64); 2] {
        match self {
            Self::Voltage([plus, minus]) => [(plus, 1.0), (minus, -1.0)],
            Self::Current(branch) => [(branch, 1.0), (Unknown::GROUND, 0.0)],
        }
    }
}

/// One equation the source adds to, with a sign and an entry for each controlling unknown.
type Row = (Unknown, f64, [(MatrixSlot, f64); 2]);

/// A voltage or current proportional to a control.
#[derive(Clone, Debug)]
pub(crate) struct Controlled {
    name: String,
    control: Control,
    gain: f64,
    multiplier: f64,
    ends: [Unknown; 2],
    branch: Option<VoltageBranch>,
    rows: Vec<Row>,
}

impl Controlled {
    /// Builds a source whose voltage follows `control`: `E` and `H`.
    pub(crate) fn voltage(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        control: Control,
        gain: f64,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        Reader::instance(spec).finish(&[])?;
        let branch = VoltageBranch::new(layout, &spec.name, ends);
        let rows = vec![row(layout, branch.current, -1.0, control)];
        let gain = finite(&spec.name, "gain", gain)?;
        let name = spec.name.clone();
        Ok(Self { name, control, gain, multiplier: 1.0, ends, branch: Some(branch), rows })
    }

    /// Builds a source whose current follows `control`: `G` and `F`.
    pub(crate) fn current(
        spec: &ElementSpec,
        ends: [Unknown; 2],
        control: Control,
        gain: f64,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut reader = Reader::instance(spec);
        let multiplier = reader.positive(&["m"], 1.0)?;
        reader.finish(&[])?;
        let rows = vec![row(layout, ends[0], 1.0, control), row(layout, ends[1], -1.0, control)];
        let gain = finite(&spec.name, "gain", gain)?;
        Ok(Self { name: spec.name.clone(), control, gain, multiplier, ends, branch: None, rows })
    }
}

fn row(layout: &mut dyn Layout, equation: Unknown, sign: f64, control: Control) -> Row {
    let entries =
        control.terms().map(|(column, weight)| (layout.entry(equation, column), sign * weight));
    (equation, sign, entries)
}

impl DeviceModel for Controlled {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        true
    }

    fn is_proportional(&self) -> bool {
        true
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        let branch = self.branch.iter().flat_map(VoltageBranch::slots);
        let rows = self.rows.iter().flat_map(|(_, _, entries)| entries.map(|(slot, _)| slot));
        branch.chain(rows).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        if let Some(branch) = &self.branch {
            branch.stamp(cx, out);
        }
        let gain = self.gain * self.multiplier;
        let value = gain * self.control.value(cx);
        for (equation, sign, entries) in &self.rows {
            out.add_f(*equation, sign * value);
            for (slot, weight) in entries {
                out.add_g(*slot, weight * gain);
            }
        }
    }

    fn set_parameter(&mut self, name: &str, value: f64) -> SimResult<bool> {
        match name {
            "gain" => self.gain = finite(&self.name, name, value)?,
            "m" if self.branch.is_none() => {
                self.multiplier = above_zero(&self.name, name, value)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn tunables(&self) -> Vec<Tunable> {
        let mut list = vec![Tunable::new("gain", self.gain)];
        list.extend(multiplier(self.multiplier));
        list
    }

    fn query(&self, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let voltage = cx.across(self.ends[0], self.ends[1]);
        let current = match &self.branch {
            Some(branch) => cx.at(branch.current),
            None => self.gain * self.multiplier * self.control.value(cx),
        };
        match name {
            "gain" => Some(self.gain),
            "v" => Some(voltage),
            "i" => Some(current),
            "p" => Some(voltage * current),
            _ => None,
        }
    }
}
