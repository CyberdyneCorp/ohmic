//! Evaluates a compiled expression and its derivatives.

use super::operator::{Binary, Unary};

/// Index of an earlier step of a [`Program`].
pub(super) type StepId = usize;

/// One step of a program. Operands are results of earlier steps.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Step {
    Constant(f64),
    Input(usize),
    Time,
    Temperature,
    Frequency,
    Unary(Unary, StepId),
    Binary(Binary, StepId, StepId),
    /// The second operand where the first is not zero, else the third.
    Select(StepId, StepId, StepId),
    Table(Box<Table>, StepId),
}

impl Step {
    /// The steps that this one reads.
    fn operands(&self) -> [Option<StepId>; 3] {
        match *self {
            Self::Constant(_)
            | Self::Input(_)
            | Self::Time
            | Self::Temperature
            | Self::Frequency => [None; 3],
            Self::Unary(_, a) | Self::Table(_, a) => [Some(a), None, None],
            Self::Binary(_, a, b) => [Some(a), Some(b), None],
            Self::Select(a, b, c) => [Some(a), Some(b), Some(c)],
        }
    }

    /// The same step with other places for the steps that it reads.
    fn with_operands(&self, place: impl Fn(StepId) -> StepId) -> Self {
        match self {
            Self::Unary(function, a) => Self::Unary(*function, place(*a)),
            Self::Binary(operator, a, b) => Self::Binary(*operator, place(*a), place(*b)),
            Self::Select(a, b, c) => Self::Select(place(*a), place(*b), place(*c)),
            Self::Table(table, a) => Self::Table(table.clone(), place(*a)),
            leaf => leaf.clone(),
        }
    }
}

/// Straight lines between points with increasing abscissas.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Table {
    pub(super) points: Vec<(f64, f64)>,
    /// Hold the end values outside the points, instead of extending the end lines.
    pub(super) clamp: bool,
}

/// Values that change during a simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inputs<'a> {
    /// One value for each index that the environment gave as
    /// [`Symbol::Input`](super::Symbol::Input).
    pub values: &'a [f64],
    /// Time in seconds.
    pub time: f64,
    /// Temperature in degrees Celsius.
    pub temperature: f64,
    /// The frequency of small signals in hertz, or 0.
    pub frequency: f64,
}

/// An expression with every name resolved, ready for fast evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// The result is the last step.
    pub(super) steps: Vec<Step>,
}

impl Program {
    /// A program that is a constant.
    pub(super) fn of_constant(value: f64) -> Self {
        Self { steps: vec![Step::Constant(value)] }
    }

    /// The part of `steps` that the result of the step `last` needs.
    pub(super) fn ending_at(steps: &[Step], last: StepId) -> Self {
        let mut needed = vec![false; last + 1];
        needed[last] = true;
        for (id, step) in steps[..=last].iter().enumerate().rev() {
            if needed[id] {
                step.operands().into_iter().flatten().for_each(|operand| needed[operand] = true);
            }
        }
        let mut places = vec![0; last + 1];
        let mut kept = Vec::new();
        for id in (0..=last).filter(|id| needed[*id]) {
            places[id] = kept.len();
            kept.push(steps[id].with_operands(|operand| places[operand]));
        }
        Self { steps: kept }
    }

    /// How many steps there are, with the numbers in tables.
    #[must_use]
    pub fn size(&self) -> usize {
        let of_table = |step: &Step| match step {
            Step::Table(table, _) => 2 * table.points.len(),
            _ => 0,
        };
        self.steps.len() + self.steps.iter().map(of_table).sum::<usize>()
    }

    /// The inputs that the value depends on, in rising order.
    #[must_use]
    pub fn used_inputs(&self) -> Vec<usize> {
        let input = |step: &Step| if let Step::Input(index) = step { Some(*index) } else { None };
        let mut inputs: Vec<usize> = self.steps.iter().filter_map(input).collect();
        inputs.sort_unstable();
        inputs.dedup();
        inputs
    }

    /// The same with other places for the inputs.
    #[must_use]
    pub fn with_inputs(mut self, place: impl Fn(usize) -> usize) -> Self {
        for step in &mut self.steps {
            if let Step::Input(index) = step {
                *index = place(*index);
            }
        }
        self
    }

    /// The value, if it is the same for all inputs.
    #[must_use]
    pub fn constant(&self) -> Option<f64> {
        match self.steps.last() {
            Some(Step::Constant(value)) => Some(*value),
            _ => None,
        }
    }

    /// Whether the value depends on time.
    #[must_use]
    pub fn uses_time(&self) -> bool {
        self.steps.contains(&Step::Time)
    }

    /// Whether the value depends on temperature.
    #[must_use]
    pub fn uses_temperature(&self) -> bool {
        self.steps.contains(&Step::Temperature)
    }

    /// Whether the value depends on the frequency of small signals.
    #[must_use]
    pub fn uses_frequency(&self) -> bool {
        self.steps.contains(&Step::Frequency)
    }

    /// Evaluates the expression.
    ///
    /// Poles are softened: a division by zero volts gives a large finite number.
    /// Outside the domain of a function, as in `sqrt(-1)`, the result is NaN.
    #[must_use]
    pub fn eval(&self, inputs: &Inputs<'_>) -> f64 {
        self.run(inputs).last().copied().unwrap_or_default()
    }

    /// Evaluates the expression and writes its exact partial derivative by each
    /// input to `derivatives`, which has one entry per input.
    ///
    /// Derivatives are carried from the result back to the inputs, so the cost
    /// does not grow with the number of inputs, and a branch of `?:` that was
    /// not taken contributes nothing even where it is infinite.
    pub fn eval_with_derivatives(&self, inputs: &Inputs<'_>, derivatives: &mut [f64]) -> f64 {
        derivatives.fill(0.0);
        let values = self.run(inputs);
        let mut slopes = vec![0.0; values.len()];
        if let Some(last) = slopes.last_mut() {
            *last = 1.0;
        }
        for (index, step) in self.steps.iter().enumerate().rev() {
            let slope = slopes[index];
            if slope == 0.0 {
                continue;
            }
            match step {
                Step::Constant(_) | Step::Time | Step::Temperature | Step::Frequency => {}
                Step::Input(input) => derivatives[*input] += slope,
                Step::Unary(function, a) => {
                    slopes[*a] += slope * function.derivative(values[*a], values[index]);
                }
                Step::Binary(operator, a, b) => {
                    let (by_a, by_b) = operator.derivatives(values[*a], values[*b], values[index]);
                    slopes[*a] += slope * by_a;
                    slopes[*b] += slope * by_b;
                }
                Step::Select(condition, yes, no) => {
                    slopes[if values[*condition] == 0.0 { *no } else { *yes }] += slope;
                }
                Step::Table(table, a) => slopes[*a] += slope * table.eval(values[*a]).1,
            }
        }
        values.last().copied().unwrap_or_default()
    }

    fn run(&self, inputs: &Inputs<'_>) -> Vec<f64> {
        let mut values: Vec<f64> = Vec::with_capacity(self.steps.len());
        for step in &self.steps {
            values.push(match step {
                Step::Constant(value) => *value,
                Step::Input(input) => inputs.values[*input],
                Step::Time => inputs.time,
                Step::Temperature => inputs.temperature,
                Step::Frequency => inputs.frequency,
                Step::Unary(function, a) => function.value(values[*a]),
                Step::Binary(operator, a, b) => operator.value(values[*a], values[*b]),
                Step::Select(condition, yes, no) => {
                    values[if values[*condition] == 0.0 { *no } else { *yes }]
                }
                Step::Table(table, a) => table.eval(values[*a]).0,
            });
        }
        values
    }
}

impl Table {
    /// The value and slope at `x`.
    pub(super) fn eval(&self, x: f64) -> (f64, f64) {
        if let [(_, only)] = self.points[..] {
            return (only, 0.0);
        }
        let last = self.points.len() - 1;
        if self.clamp && x < self.points[0].0 {
            return (self.points[0].1, 0.0);
        }
        if self.clamp && x > self.points[last].0 {
            return (self.points[last].1, 0.0);
        }
        let above = self.points.partition_point(|point| point.0 <= x).clamp(1, last);
        let ((x0, y0), (x1, y1)) = (self.points[above - 1], self.points[above]);
        let slope = (y1 - y0) / (x1 - x0);
        (y0 + slope * (x - x0), slope)
    }
}
