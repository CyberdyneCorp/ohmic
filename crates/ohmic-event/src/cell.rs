//! Analog code models with several inputs and outputs, a memory or unknowns of
//! their own.
//!
//! A [`Law`] gives a static part and a charge for each of its rows, as
//! functions of its columns. A column is an input or an unknown of the model
//! itself, and a row is an output or the equation of such an unknown. The
//! [`Cell`] does the rest, so that a law is only the formulas of the model.

use std::fmt::Debug;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{DriveSlot, MatrixSlot, StateSlot, Unknown};
use ohmic_device::{ChargeSlot, DeviceModel, EvalContext, Layout, Stamps};

use crate::analog::Output;
use crate::bridge::Sense;

/// Numbers that fit without an allocation. Most models need fewer.
const USUAL_SIZE: usize = 48;

/// The formulas of a code model.
pub(crate) trait Law: Debug + Send + Sync {
    /// How many numbers it remembers from one iteration to the next.
    fn memory(&self) -> usize {
        0
    }

    /// The column that the first row follows with a delay, and this delay.
    fn latency(&self, _columns: &[f64]) -> Option<(usize, f64)> {
        None
    }

    /// The column whose unknown moves the output so fast that the accuracy of
    /// the integration must suit [`indicator`](Self::indicator), too.
    fn indicated(&self) -> Option<usize> {
        None
    }

    /// A function of that column with its slope, judged like a charge. It is no
    /// part of the equations.
    fn indicator(&self, _value: f64) -> (f64, f64) {
        (0.0, 0.0)
    }

    /// Writes every row and its derivatives by the columns.
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>);
}

/// Where a law is evaluated.
#[derive(Clone, Copy, Debug)]
pub(crate) struct At<'a> {
    pub(crate) cx: &'a EvalContext<'a>,
    /// The values of the columns.
    pub(crate) columns: &'a [f64],
    memory: &'a [StateSlot],
    drives: &'a [DriveSlot],
}

impl At<'_> {
    /// Whether time stands still: at an operating point, also that at the start
    /// of a transient analysis.
    pub(crate) fn is_rest(&self) -> bool {
        !self.cx.transient || self.cx.time == 0.0
    }

    /// Whether the unknowns of the model keep their starting values. Small
    /// signals see the model as it works in between.
    pub(crate) fn is_held(&self) -> bool {
        self.is_rest() && !self.cx.small_signal
    }

    /// A remembered number, as the last iteration left it.
    pub(crate) fn recall(&self, index: usize) -> Option<f64> {
        (!self.cx.first_iteration).then(|| self.cx.state[self.memory[index].index()])
    }

    /// The same as it was at the last accepted time, once time has moved.
    pub(crate) fn accepted(&self, index: usize) -> Option<f64> {
        self.cx.accepted.map(|state| state[self.memory[index].index()])
    }

    /// A value that the event side has set.
    pub(crate) fn drive(&self, index: usize) -> f64 {
        self.cx.drives[self.drives[index].index()]
    }
}

/// What a law returns. Everything starts at zero.
#[derive(Debug)]
pub(crate) struct Rows<'a> {
    columns: usize,
    /// Static parts, then charges, of all rows.
    values: &'a mut [f64],
    /// Their derivatives in the same order, row by row.
    slopes: &'a mut [f64],
    /// Remembered numbers, if they change.
    saved: [Option<f64>; 2],
    /// Whether the law was evaluated away from its columns.
    pub(crate) limited: bool,
}

impl Rows<'_> {
    /// Sets the static part of a row.
    pub(crate) fn value(&mut self, row: usize, value: f64) {
        self.values[row] = value;
    }

    /// Sets the derivative of a static part.
    pub(crate) fn slope(&mut self, row: usize, column: usize, slope: f64) {
        self.slopes[row * self.columns + column] = slope;
    }

    /// The derivative of a static part as it was set.
    pub(crate) fn present_slope(&self, row: usize, column: usize) -> f64 {
        self.slopes[row * self.columns + column]
    }

    fn charges(&self) -> usize {
        self.values.len() / 2
    }

    /// Sets the charge of a row.
    pub(crate) fn charge(&mut self, row: usize, charge: f64) {
        let first = self.charges();
        self.values[first + row] = charge;
    }

    /// Sets the derivative of a charge.
    pub(crate) fn charge_slope(&mut self, row: usize, column: usize, slope: f64) {
        self.slope(self.charges() + row, column, slope);
    }

    /// Sets a charge that is `factor` times one column.
    pub(crate) fn proportional_charge(
        &mut self,
        at: &At<'_>,
        row: usize,
        column: usize,
        factor: f64,
    ) {
        self.charge(row, factor * at.columns[column]);
        self.charge_slope(row, column, factor);
    }

    /// Sets a row that holds one column at `target`.
    pub(crate) fn hold(&mut self, at: &At<'_>, row: usize, column: usize, target: f64) {
        self.value(row, at.columns[column] - target);
        self.slope(row, column, 1.0);
    }

    /// Remembers a number.
    pub(crate) const fn save(&mut self, index: usize, value: f64) {
        self.saved[index] = Some(value);
    }
}

/// Where a row goes.
#[derive(Clone, Debug)]
pub(crate) enum Row {
    /// The value of an output.
    Output(Output),
    /// The equation of an unknown of the model.
    Equation(Unknown),
}

/// An equation that a row enters, with its sign and two matrix entries for each
/// column.
type Place = (Unknown, f64, Vec<[MatrixSlot; 2]>);

/// One instance of a [`Law`].
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    name: String,
    law: Arc<dyn Law>,
    columns: Vec<Sense>,
    rows: Vec<Row>,
    /// The equations of each row.
    places: Vec<Vec<Place>>,
    memory: Vec<StateSlot>,
    drives: Vec<DriveSlot>,
    indicator: Option<(ChargeSlot, Sense)>,
}

impl Cell {
    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: String,
        law: Arc<dyn Law>,
        columns: Vec<Sense>,
        rows: Vec<Row>,
        drives: Vec<DriveSlot>,
    ) -> Self {
        let mut place = |equation: Unknown, sign: f64| {
            let slots = columns.iter().map(|column| {
                [column.plus, column.minus].map(|unknown| layout.entry(equation, unknown))
            });
            (equation, sign, slots.collect())
        };
        let places = rows.iter().map(|row| match row {
            Row::Output(output) => {
                output.rows().iter().map(|&(equation, sign)| place(equation, sign)).collect()
            }
            Row::Equation(unknown) => vec![place(*unknown, 1.0)],
        });
        let places = places.collect();
        let memory = (0..law.memory()).map(|_| layout.state()).collect();
        let indicator = law.indicated().map(|index| {
            let column = columns[index];
            (layout.charge(&[[column.plus, column.minus]]), column)
        });
        Self { name, law, columns, rows, places, memory, drives, indicator }
    }

    /// See [`Law::latency`].
    fn latency(&self, cx: &EvalContext<'_>) -> Option<(usize, f64)> {
        let columns: Vec<f64> = self.columns.iter().map(|column| column.read(cx.x)).collect();
        self.law.latency(&columns)
    }
}

impl DeviceModel for Cell {
    fn name(&self) -> &str {
        &self.name
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        let outputs = self.rows.iter().filter_map(|row| match row {
            Row::Output(output) => Some(output.branch),
            Row::Equation(_) => None,
        });
        let places = self.places.iter().flatten();
        let columns = places.flat_map(|(_, _, slots)| slots.iter().copied());
        outputs.flatten().chain(columns.flatten()).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let (columns, rows) = (self.columns.len(), self.rows.len());
        let size = columns + 2 * rows * (1 + columns);
        let (mut usual, mut large) = ([0.0; USUAL_SIZE], Vec::new());
        let numbers = if size <= USUAL_SIZE {
            &mut usual[..size]
        } else {
            large.resize(size, 0.0);
            &mut large[..]
        };
        let (inputs, results) = numbers.split_at_mut(columns);
        for (value, column) in inputs.iter_mut().zip(&self.columns) {
            *value = column.read(cx.x);
        }
        let at = At { cx, columns: inputs, memory: &self.memory, drives: &self.drives };
        let (values, slopes) = results.split_at_mut(2 * rows);
        let mut found = Rows { columns, values, slopes, saved: [None; 2], limited: false };
        self.law.eval(&at, &mut found);

        for (slot, value) in self.memory.iter().zip(found.saved) {
            if let Some(value) = value {
                out.save(*slot, value);
            }
        }
        out.limited |= found.limited;
        if let Some((slot, column)) = &self.indicator {
            let (value, slope) = self.law.indicator(column.read(cx.x));
            out.store(*slot, value, &[slope]);
        }
        let (values, charges) = found.values.split_at(rows);
        let (slopes, charge_slopes) = found.slopes.split_at(rows * columns);
        for (index, (row, places)) in self.rows.iter().zip(&self.places).enumerate() {
            if let Row::Output(output) = row {
                output.stamp(cx, out, 0.0);
            }
            for (equation, sign, slots) in places {
                out.add_f(*equation, sign * values[index]);
                out.add_q(*equation, sign * charges[index]);
                let first = index * columns;
                for (column, [plus, minus]) in slots.iter().enumerate() {
                    let (g, c) = (slopes[first + column], charge_slopes[first + column]);
                    out.add_g(*plus, sign * g);
                    out.add_g(*minus, -sign * g);
                    out.add_c(*plus, sign * c);
                    out.add_c(*minus, -sign * c);
                }
            }
        }
    }

    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        let Some((column, delay)) = self.latency(cx) else { return };
        // The slope of 1 is there without its delay.
        let turned = Complex64::cis(-omega * delay) - 1.0;
        for (_, sign, slots) in &self.places[0] {
            let [plus, minus] = slots[column];
            out.extend([(plus, turned * *sign), (minus, -turned * *sign)]);
        }
    }

    fn is_dispersive(&self, cx: &EvalContext<'_>) -> bool {
        self.latency(cx).is_some_and(|(_, delay)| delay != 0.0)
    }
}

/// Checks for laws.
#[cfg(test)]
pub(crate) mod check {
    use super::*;

    /// The surroundings of a law under test.
    #[derive(Clone, Debug, Default)]
    pub(crate) struct Bench {
        pub(crate) state: Vec<f64>,
        pub(crate) accepted: Option<Vec<f64>>,
        pub(crate) drives: Vec<f64>,
        pub(crate) time: f64,
        pub(crate) small_signal: bool,
    }

    /// Values and slopes of all rows, static parts first.
    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Found {
        pub(crate) values: Vec<f64>,
        pub(crate) slopes: Vec<f64>,
        pub(crate) saved: [Option<f64>; 2],
        pub(crate) limited: bool,
    }

    impl Bench {
        pub(crate) fn eval(&self, law: &dyn Law, rows: usize, columns: &[f64]) -> Found {
            let cx = EvalContext {
                x: &[],
                state: &self.state,
                accepted: self.accepted.as_deref(),
                time: self.time,
                slow_time: None,
                transient: self.time > 0.0,
                first_iteration: false,
                from_initial_conditions: false,
                small_signal: self.small_signal,
                at_rest: false,
                gmin: 0.0,
                source_scale: 1.0,
                drives: &self.drives,
            };
            let memory: Vec<_> = (0..law.memory() as u32).map(StateSlot).collect();
            let drives: Vec<_> = (0..self.drives.len() as u32).map(DriveSlot).collect();
            let at = At { cx: &cx, columns, memory: &memory, drives: &drives };
            let mut values = vec![0.0; 2 * rows];
            let mut slopes = vec![0.0; 2 * rows * columns.len()];
            let mut out = Rows {
                columns: columns.len(),
                values: &mut values,
                slopes: &mut slopes,
                saved: [None; 2],
                limited: false,
            };
            law.eval(&at, &mut out);
            let (saved, limited) = (out.saved, out.limited);
            Found { values, slopes, saved, limited }
        }

        /// Compares every slope with a difference over `2 * step`.
        pub(crate) fn assert_slopes(&self, law: &dyn Law, rows: usize, columns: &[f64], step: f64) {
            let found = self.eval(law, rows, columns);
            for column in 0..columns.len() {
                let moved = |by: f64| {
                    let mut moved = columns.to_vec();
                    moved[column] += by;
                    self.eval(law, rows, &moved).values
                };
                let (up, down) = (moved(step), moved(-step));
                for row in 0..2 * rows {
                    let expected = (up[row] - down[row]) / (2.0 * step);
                    let slope = found.slopes[row * columns.len() + column];
                    let size = expected.abs().max(slope.abs());
                    // Differences lose digits where the values are large.
                    let rounding = 1e-15 * found.values[row].abs() / step;
                    assert!(
                        (slope - expected).abs() <= 1e-4 * size + 10.0 * rounding + 1e-9,
                        "{law:?} at {columns:?}: slope {slope} of row {row} by column {column}, \
                         but the difference is {expected}"
                    );
                }
            }
        }
    }
}
