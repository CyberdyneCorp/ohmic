//! Analog code models: one output that depends on some inputs.

use ohmic_base::{DriveSlot, MatrixSlot, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, Stamps};

use crate::bridge::Sense;
use crate::smooth::round_off;

/// How the output follows from the inputs, which are given first.
#[derive(Clone, Debug)]
pub(crate) enum Law {
    /// `out_gain * sum(gain * (input + offset)) + out_offset`, with an offset
    /// and gain for each input. This is `summer` and `gain`.
    Sum { terms: Vec<(f64, f64)>, out_gain: f64, out_offset: f64 },
    /// `gain * (input + offset)` between two limits. Each corner is rounded by
    /// a parabola that begins `range` below the limit and ends as far above.
    Limit { offset: f64, gain: f64, lower: f64, upper: f64, range: f64 },
    /// A value that the event side sets.
    Drive(DriveSlot),
    /// The only input times such a value.
    Share(DriveSlot),
}

impl Law {
    /// The output at `inputs`. Writes its derivatives to `slopes`.
    fn eval(&self, inputs: impl Iterator<Item = f64>, drives: &[f64], slopes: &mut [f64]) -> f64 {
        let mut inputs = inputs;
        match self {
            Self::Sum { terms, out_gain, out_offset } => {
                let mut sum = 0.0;
                for (((offset, gain), input), slope) in terms.iter().zip(inputs).zip(slopes) {
                    sum += gain * (input + offset);
                    *slope = out_gain * gain;
                }
                out_gain * sum + out_offset
            }
            Self::Limit { offset, gain, lower, upper, range } => {
                let value = gain * (inputs.next().unwrap_or(0.0) + offset);
                let (limited, [slope, _]) = if value > (lower + upper) / 2.0 {
                    round_off(value, *upper, *range)
                } else {
                    let (limited, slopes) = round_off(-value, -lower, *range);
                    (-limited, slopes)
                };
                if let [first] = slopes {
                    *first = gain * slope;
                }
                limited
            }
            Self::Drive(slot) => drives[slot.index()],
            Self::Share(slot) => {
                let share = drives[slot.index()];
                if let [slope] = slopes {
                    *slope = share;
                }
                share * inputs.next().unwrap_or(0.0)
            }
        }
    }
}

/// Where an output goes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Terminal {
    pub(crate) ends: [Unknown; 2],
    /// The branch of a voltage output. A current output has none; its current
    /// flows from the first node through the device to the second one.
    pub(crate) branch: Option<Unknown>,
}

/// The matrix entries of an output.
#[derive(Clone, Debug)]
pub(crate) struct Output {
    terminal: Terminal,
    /// The equations that the output value enters, with its sign.
    rows: Vec<(Unknown, f64)>,
    /// Entries of the branch: its current in both nodes, then their voltages
    /// in its own equation.
    pub(crate) branch: [MatrixSlot; 4],
}

impl Output {
    pub(crate) fn new(layout: &mut dyn Layout, terminal: Terminal) -> Self {
        let [plus, minus] = terminal.ends;
        let (rows, branch) = match terminal.branch {
            Some(branch) => {
                let entries = [(plus, branch), (minus, branch), (branch, plus), (branch, minus)];
                let slots = entries.map(|(row, column)| layout.entry(row, column));
                (vec![(branch, -1.0)], slots)
            }
            None => (vec![(plus, 1.0), (minus, -1.0)], [MatrixSlot::DISCARD; 4]),
        };
        Self { terminal, rows, branch }
    }

    /// The equations and signs with which the output value counts.
    pub(crate) fn rows(&self) -> &[(Unknown, f64)] {
        &self.rows
    }

    /// Adds the output `value`.
    pub(crate) fn stamp(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>, value: f64) {
        for (row, sign) in &self.rows {
            out.add_f(*row, sign * value);
        }
        if let Some(branch) = self.terminal.branch {
            let [plus, minus] = self.terminal.ends;
            let current = cx.at(branch);
            out.add_f(plus, current);
            out.add_f(minus, -current);
            out.add_f(branch, cx.across(plus, minus));
            for (slot, sign) in self.branch.iter().zip([1.0, -1.0, 1.0, -1.0]) {
                out.add_g(*slot, sign);
            }
        }
    }
}

/// An output without memory.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    name: String,
    law: Law,
    inputs: Vec<Sense>,
    output: Output,
    /// For each input and each row of the output, the entries of both sides.
    slots: Vec<[MatrixSlot; 2]>,
}

impl Block {
    /// The entries that say how the output follows the inputs, with their signs.
    pub(crate) fn gains(&self) -> impl Iterator<Item = (MatrixSlot, f64)> + '_ {
        let rows = self.output.rows.iter().cycle();
        let pairs = self.slots.iter().zip(rows);
        pairs.flat_map(|(slots, (_, sign))| [(slots[0], *sign), (slots[1], -sign)])
    }

    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: String,
        law: Law,
        inputs: Vec<Sense>,
        terminal: Terminal,
    ) -> Self {
        layout.begin_device();
        let output = Output::new(layout, terminal);
        let mut slots = Vec::with_capacity(inputs.len() * output.rows.len());
        for input in &inputs {
            for (row, _) in &output.rows {
                slots.push([input.plus, input.minus].map(|column| layout.entry(*row, column)));
            }
        }
        Self { name, law, inputs, output, slots }
    }
}

impl DeviceModel for Block {
    fn name(&self) -> &str {
        &self.name
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        self.output.branch.iter().chain(self.slots.iter().flatten()).copied().collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        // Nearly every device has one input.
        let (mut one, mut many) = ([0.0], Vec::new());
        let slopes = match self.inputs.len() {
            0 => &mut [][..],
            1 => &mut one[..],
            count => {
                many.resize(count, 0.0);
                &mut many[..]
            }
        };
        let inputs = self.inputs.iter().map(|input| input.read(cx.x));
        let mut value = self.law.eval(inputs, cx.drives, slopes);
        if matches!(self.law, Law::Drive(_)) {
            // A bridge is a source, which source stepping raises from zero.
            value *= cx.source_scale;
        }
        self.output.stamp(cx, out, value);
        let rows = self.output.rows.len();
        for (index, slots) in self.slots.iter().enumerate() {
            let slope = self.output.rows[index % rows].1 * slopes[index / rows];
            out.add_g(slots[0], slope);
            out.add_g(slots[1], -slope);
        }
    }
}

/// The equation of a digital node: its unknown is what the event side says.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    pub(crate) node: Unknown,
    pub(crate) slot: DriveSlot,
    pub(crate) entry: MatrixSlot,
}

impl DeviceModel for Shown {
    fn name(&self) -> &str {
        ""
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        out.add_f(self.node, cx.at(self.node) - cx.drives[self.slot.index()]);
        out.add_g(self.entry, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_smooth() {
        let law = Law::Limit { offset: 0.5, gain: -2.0, lower: -1.0, upper: 3.0, range: 0.25 };
        let eval = |input: f64| {
            let mut slope = [0.0];
            (law.eval([input].into_iter(), &[], &mut slope), slope[0])
        };
        assert_eq!(eval(-0.5), (0.0, -2.0));
        assert_eq!(eval(-5.0), (3.0, 0.0));
        assert_eq!(eval(5.0), (-1.0, 0.0));
        // At the limit itself the parabola is a quarter of `range` inside.
        assert_eq!(eval(-2.0), (3.0 - 0.0625, -1.0));
        assert_eq!(eval(0.0), (-1.0 + 0.0625, -1.0));
        for input in [-2.1, -1.95, -0.05, 0.1] {
            let step = 1e-6;
            let slope = (eval(input + step).0 - eval(input - step).0) / (2.0 * step);
            assert!((slope - eval(input).1).abs() < 1e-6, "{input}");
        }
    }

    #[test]
    fn sums_add_scaled_inputs() {
        let terms = vec![(1.0, 3.0), (2.0, 4.0)];
        let law = Law::Sum { terms, out_gain: 5.0, out_offset: 6.0 };
        let mut slopes = [0.0; 2];
        assert_eq!(law.eval([1.0, -4.0].into_iter(), &[], &mut slopes), -4.0);
        assert_eq!(slopes, [15.0, 20.0]);
    }
}
