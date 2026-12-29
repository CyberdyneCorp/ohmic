//! Models with charges or fluxes, which the engine integrates.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;
use crate::smooth::{Corners, Curve, Limited, Range, limit};

/// Optional limits on an output.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    lower: f64,
    upper: f64,
    range: f64,
}

impl Bounds {
    /// Reads `out_lower_limit`, `out_upper_limit` and `limit_range`.
    fn read(reader: &mut Reader<'_>) -> SimResult<Option<Self>> {
        let lower = reader.optional("out_lower_limit")?;
        let upper = reader.optional("out_upper_limit")?;
        let range = reader.positive("limit_range", 1e-6)?;
        match (lower, upper) {
            (None, None) => Ok(None),
            (Some(lower), Some(upper)) if lower + 2.0 * range <= upper => {
                Ok(Some(Self { lower, upper, range }))
            }
            (Some(lower), Some(upper)) => reader.error(format!(
                "the limits {lower} and {upper} must be at least twice the range {range} apart"
            )),
            _ => reader.error("`out_lower_limit` and `out_upper_limit` belong together"),
        }
    }

    fn apply(bounds: Option<Self>, value: f64) -> (f64, f64) {
        bounds.map_or((value, 1.0), |Self { lower, upper, range }| {
            let Limited { value, slope, .. } = limit(value, lower, upper, Range::Fixed(range));
            (value, slope)
        })
    }
}

/// `int`: the integral of the input.
///
/// The columns are the input and the integral. The first row is the output and
/// the second belongs to the integral. This stops where the rounded limit
/// becomes flat, so that the output leaves the limit as soon as the input
/// changes its sign. The event side ends a time step there, as a corner:
/// otherwise the next step would still carry the rate of the last one.
#[derive(Clone, Debug)]
pub(crate) struct Integrator {
    offset: f64,
    gain: f64,
    bounds: Option<Bounds>,
    initial: f64,
}

/// Where an integral stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ends {
    pub(crate) lower: f64,
    pub(crate) upper: f64,
    /// An end this close has been reached.
    pub(crate) reach: f64,
}

impl Integrator {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let bounds = Bounds::read(reader)?;
        let mut initial = reader.number("out_ic", 0.0)?;
        if let Some(Bounds { lower, upper, .. }) = bounds {
            initial = initial.clamp(lower, upper);
        }
        Ok(Self {
            offset: reader.number("in_offset", 0.0)?,
            gain: reader.number("gain", 1.0)?,
            bounds,
            initial,
        })
    }

    pub(crate) fn ends(&self) -> Option<Ends> {
        self.bounds.map(|Bounds { lower, upper, range }| Ends {
            lower: lower - range,
            upper: upper + range,
            reach: range / 1000.0,
        })
    }

    /// Whether the integral was at an end already, and `rate` drives it further.
    fn is_stopped(&self, at: &At<'_>, rate: f64) -> bool {
        self.ends().zip(at.accepted(0)).is_some_and(|(ends, integral)| {
            (rate > 0.0 && integral >= ends.upper - ends.reach)
                || (rate < 0.0 && integral <= ends.lower + ends.reach)
        })
    }
}

impl Law for Integrator {
    fn memory(&self) -> usize {
        1
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        const INTEGRAL: usize = 1;
        let (value, slope) = Bounds::apply(self.bounds, at.columns[INTEGRAL]);
        out.value(0, value);
        out.slope(0, INTEGRAL, slope);
        out.save(0, at.columns[INTEGRAL]);

        out.proportional_charge(at, INTEGRAL, INTEGRAL, 1.0);
        if at.cx.from_initial_conditions {
            out.charge(INTEGRAL, self.initial);
        }
        let rate = self.gain * (at.columns[0] + self.offset);
        if at.is_held() {
            out.hold(at, INTEGRAL, INTEGRAL, self.initial);
        } else if !self.is_stopped(at, rate) {
            out.value(INTEGRAL, -rate);
            out.slope(INTEGRAL, 0, -self.gain);
        }
    }
}

/// `d_dt`: the rate of change of the input, which is an unknown of its own.
#[derive(Clone, Debug)]
pub(crate) struct Differentiator {
    offset: f64,
    gain: f64,
    bounds: Option<Bounds>,
}

impl Differentiator {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            offset: reader.number("out_offset", 0.0)?,
            gain: reader.number("gain", 1.0)?,
            bounds: Bounds::read(reader)?,
        })
    }
}

impl Law for Differentiator {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let (value, slope) = Bounds::apply(self.bounds, at.columns[1] + self.offset);
        out.value(0, value);
        out.slope(0, 1, slope);
        out.hold(at, 1, 1, 0.0);
        out.proportional_charge(at, 1, 0, -self.gain);
    }
}

/// `lcouple`: a winding on a magnetic circuit.
///
/// The columns are the current of the winding and the flux, which flows into the
/// magnetic port like a current. The rows are the voltages of both ports. The
/// flux that the winding drives comes out of that port, hence the sign.
#[derive(Clone, Debug)]
pub(crate) struct Winding {
    pub(crate) turns: f64,
}

impl Law for Winding {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        out.proportional_charge(at, 0, 1, -self.turns);
        out.value(1, self.turns * at.columns[0]);
        out.slope(1, 0, self.turns);
    }
}

/// `capacitoric` and `inductoric`: at an operating point they hold their
/// starting value. The columns are the voltage and the current.
#[derive(Clone, Debug)]
pub(crate) struct Store {
    size: f64,
    initial: f64,
    /// Whether it holds a current instead of a voltage.
    inductive: bool,
    /// How long the starting value rises from zero after the start of a transient analysis:
    /// `.option ramptime`.
    ramp: f64,
}

impl Store {
    pub(crate) fn read(reader: &mut Reader<'_>, inductive: bool, ramp: f64) -> SimResult<Self> {
        let name = if inductive { "l" } else { "c" };
        Ok(Self {
            size: reader.required(name)?,
            initial: reader.number("ic", 0.0)?,
            inductive,
            ramp,
        })
    }

    /// The value that it is held at while it rises, or that it starts from.
    fn target(&self, at: &At<'_>) -> f64 {
        if at.cx.transient && self.ramp > 0.0 {
            self.initial * (at.cx.time / self.ramp).min(1.0)
        } else {
            self.initial
        }
    }
}

impl Law for Store {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        out.value(0, at.columns[1]);
        out.slope(0, 1, 1.0);
        // The quantity that is stored, and the one that changes it.
        let (stored, driving) = if self.inductive { (1, 0) } else { (0, 1) };
        let target = self.target(at);
        out.proportional_charge(at, 1, stored, -self.size);
        if at.cx.from_initial_conditions {
            out.charge(1, -self.size * target);
        }
        let is_ramped = at.cx.transient && self.ramp > 0.0;
        if is_ramped {
            // Counted from the target, the charge adds nothing while the value follows it.
            out.charge(1, -self.size * (at.columns[stored] - target));
        }
        if at.is_held() {
            out.hold(at, 1, stored, target);
        } else if is_ramped && at.cx.time <= self.ramp {
            out.value(1, target - at.columns[stored]);
            out.slope(1, stored, -1.0);
        } else {
            out.hold(at, 1, driving, 0.0);
        }
    }
}

/// The frequency of an oscillator by its input.
#[derive(Clone, Debug)]
pub(crate) struct Tuning(Curve);

impl Tuning {
    /// The frequencies are the defaults at the inputs 0 and 1.
    pub(crate) fn read(reader: &mut Reader<'_>, frequencies: [f64; 2]) -> SimResult<Self> {
        let names = ["cntl_array", "freq_array"];
        let default = Some([[0.0, 1.0], frequencies]);
        Ok(Self(Curve::read(reader, names, default, Corners::Sharp, false)?))
    }
}

/// The shape of a period.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    /// `sine`.
    Sine,
    /// `triangle`, with the share of the period in which it rises.
    Triangle(f64),
    /// `square`: the event side makes the output from the phase.
    None,
}

impl Shape {
    /// The value from -1 to 1 after `phase` periods, and its slope.
    fn at(self, phase: f64) -> (f64, f64) {
        use std::f64::consts::TAU;
        let share = phase - phase.floor();
        match self {
            Self::Sine => ((TAU * share).sin(), TAU * (TAU * share).cos()),
            Self::Triangle(duty) if share < duty => (2.0 * share / duty - 1.0, 2.0 / duty),
            Self::Triangle(duty) => {
                let rest = 1.0 - duty;
                (2.0 * (1.0 - share) / rest - 1.0, -2.0 / rest)
            }
            Self::None => (0.0, 0.0),
        }
    }
}

/// `sine`, `triangle` and `square`: oscillators.
///
/// The columns are the input and the phase in periods. The last row belongs to
/// the phase; the first is the output, if the shape gives one. At rest the phase
/// is zero, also for small signals.
#[derive(Clone, Debug)]
pub(crate) struct Oscillator {
    pub(crate) tuning: Tuning,
    pub(crate) shape: Shape,
    pub(crate) low: f64,
    pub(crate) high: f64,
}

impl Law for Oscillator {
    fn indicated(&self) -> Option<usize> {
        (self.shape == Shape::Sine).then_some(1)
    }

    /// The sine itself. The phase alone would allow any step while the
    /// frequency is constant.
    fn indicator(&self, value: f64) -> (f64, f64) {
        Shape::Sine.at(value)
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        const PHASE: usize = 1;
        let mut row = 0;
        if self.shape != Shape::None {
            let (value, slope) = self.shape.at(at.columns[PHASE]);
            let (middle, size) = (f64::midpoint(self.low, self.high), (self.high - self.low) / 2.0);
            // Like any source it is raised from zero where that helps.
            let scale = at.cx.source_scale;
            out.value(0, scale * (middle + size * value));
            out.slope(0, PHASE, scale * size * slope);
            row = 1;
        }
        out.proportional_charge(at, row, PHASE, 1.0);
        if at.cx.from_initial_conditions {
            out.charge(row, 0.0);
        }
        if at.is_rest() {
            out.hold(at, row, PHASE, 0.0);
        } else {
            let (frequency, slope) = self.tuning.0.at(at.columns[0]);
            // Time does not run backwards.
            if frequency > 0.0 {
                out.value(row, -frequency);
                out.slope(row, 0, -slope);
            }
        }
    }
}

/// `delay` as the analog part sees it.
///
/// The columns are the input and, for a controlled delay, the control. The event
/// side remembers the input and sets four numbers `a`, `b`, `s` and `d`; the
/// output is `a + b * input + s * (delay - d)`.
#[derive(Clone, Debug)]
pub(crate) struct Tap {
    pub(crate) time: DelayTime,
}

/// The delay in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DelayTime {
    Fixed(f64),
    /// From the first to the second while the control goes from 0 to 1.
    Controlled(f64, f64),
}

impl DelayTime {
    /// The delay for a control value, and its slope.
    pub(crate) fn at(self, control: f64) -> (f64, f64) {
        match self {
            Self::Fixed(time) => (time, 0.0),
            Self::Controlled(least, _) if control <= 0.0 => (least, 0.0),
            Self::Controlled(_, most) if control >= 1.0 => (most, 0.0),
            Self::Controlled(least, most) => (least + control * (most - least), most - least),
        }
    }

    pub(crate) fn longest(self) -> f64 {
        match self {
            Self::Fixed(time) => time,
            Self::Controlled(_, most) => most,
        }
    }
}

impl Law for Tap {
    fn latency(&self, columns: &[f64]) -> Option<(usize, f64)> {
        Some((0, self.time.at(columns.get(1).copied().unwrap_or(0.0)).0))
    }

    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let input = at.columns[0];
        if at.is_rest() {
            out.value(0, input);
            out.slope(0, 0, 1.0);
            return;
        }
        let [start, share, by_delay, usual] = [0, 1, 2, 3].map(|index| at.drive(index));
        let (delay, slope) = self.time.at(at.columns.get(1).copied().unwrap_or(0.0));
        out.value(0, start + share * input + by_delay * (delay - usual));
        out.slope(0, 0, share);
        if at.columns.len() > 1 {
            out.slope(0, 1, by_delay * slope);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;

    /// At rest, for small signals, and in a transient analysis.
    fn benches() -> [Bench; 3] {
        let rest = Bench { state: vec![0.0], ..Bench::default() };
        [Bench { small_signal: true, ..rest.clone() }, Bench { time: 1.0, ..rest.clone() }, rest]
    }

    #[test]
    fn charges_have_slopes() {
        let bounds = Some(Bounds { lower: -1.0, upper: 1.0, range: 0.2 });
        let integrator = Integrator { offset: 0.5, gain: 3.0, bounds, initial: 0.25 };
        let free = Integrator { bounds: None, ..integrator.clone() };
        let differentiator = Differentiator { offset: 0.3, gain: 2.0, bounds };
        for bench in benches() {
            for columns in [[1.0, 0.4, 0.0], [1.0, 1.1, 0.0], [2.0, 1.15, 5.0], [-2.0, -1.15, -5.0]]
            {
                bench.assert_slopes(&integrator, 2, &columns, 1e-6);
                bench.assert_slopes(&free, 2, &columns, 1e-6);
                bench.assert_slopes(&differentiator, 2, &columns, 1e-6);
            }
            bench.assert_slopes(&Winding { turns: 7.0 }, 2, &[2.0, 3.0], 1e-6);
            for inductive in [false, true] {
                let store = Store { size: 2.0, initial: 1.0, inductive, ramp: 0.0 };
                bench.assert_slopes(&store, 2, &[0.4, 0.7], 1e-6);
            }
            for shape in [Shape::Sine, Shape::Triangle(0.3)] {
                let curve = Curve::new(&[0.0, 1.0], &[1e3, 3e3], Corners::Sharp, false);
                let law = Oscillator { tuning: Tuning(curve), shape, low: 1.0, high: 4.0 };
                for columns in [[0.2, 5.1], [0.9, 0.7], [-2.0, 0.7]] {
                    bench.assert_slopes(&law, 2, &columns, 1e-7);
                }
            }
        }
    }

    #[test]
    fn an_integral_stops_at_a_limit() {
        let bounds = Some(Bounds { lower: -1.0, upper: 1.0, range: 0.2 });
        let law = Integrator { offset: 0.0, gain: 3.0, bounds, initial: 0.0 };
        // Only where the integral was before the step counts.
        for (before, input, rate) in [
            (1.0, 1.0, 3.0),
            (1.19, 1.0, 3.0),
            (1.1999, 1.0, 0.0),
            (1.1999, -1.0, -3.0),
            (-1.1999, -1.0, 0.0),
            (-1.1999, 1.0, 3.0),
        ] {
            let accepted = Some(vec![before]);
            let bench = Bench { time: 1.0, state: vec![0.0], accepted, ..Bench::default() };
            assert_eq!(bench.eval(&law, 2, &[input, 1.3]).values[1], -rate);
            bench.assert_slopes(&law, 2, &[input, 1.3], 1e-6);
        }
    }

    #[test]
    fn taps_have_slopes() {
        let law = Tap { time: DelayTime::Controlled(1.0, 3.0) };
        let bench = Bench { time: 1.0, drives: vec![5.0, 0.25, -2.0, 1.5], ..Bench::default() };
        assert_eq!(bench.eval(&law, 1, &[4.0, 0.5]).values[0], 5.0 + 1.0 - 2.0 * 0.5);
        for control in [-0.5, 0.5, 1.5] {
            bench.assert_slopes(&law, 1, &[4.0, control], 1e-6);
        }
        assert_eq!(Bench::default().eval(&law, 1, &[4.0, 0.5]).values[0], 4.0);
    }
}
