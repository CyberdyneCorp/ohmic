//! Voltages and currents over time, and what is read from them.

use super::file::{Thresholds, time_at};

/// So often the time between two rows is halved to find a crossing.
const HALVINGS: usize = 30;

/// Columns over time.
#[derive(Clone, Debug, Default)]
pub(super) struct Trace {
    pub(super) times: Vec<f64>,
    pub(super) columns: Vec<Vec<f64>>,
    /// The corners of the inputs. A current into a capacitance jumps there, so the first point
    /// after one stands for the whole step.
    pub(super) corners: Vec<f64>,
}

/// One edge of an input: when it begins, and its slope as the file has it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ramp {
    pub(super) start: f64,
    pub(super) slope: f64,
    pub(super) rises: bool,
}

/// How a trace is read.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scale<'a> {
    pub(super) thresholds: Thresholds,
    pub(super) waveform: &'a [(f64, f64)],
    /// The voltages of a low and a high level.
    pub(super) low: f64,
    pub(super) high: f64,
}

/// Delay and slope of an output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Timing {
    pub(super) delay: f64,
    pub(super) slope: f64,
}

impl Scale<'_> {
    pub(super) fn swing(&self) -> f64 {
        self.high - self.low
    }

    /// The voltage of a level.
    pub(super) const fn volts(&self, level: bool) -> f64 {
        if level { self.high } else { self.low }
    }

    fn at(&self, share: f64) -> f64 {
        self.low + share * self.swing()
    }

    /// How long the whole edge of an input takes.
    pub(super) fn duration(&self, slope: f64) -> f64 {
        slope * self.waveform.last().map_or(0.0, |last| last.0)
    }

    /// The points that an input follows.
    pub(super) fn points(&self, ramp: Ramp) -> Vec<(f64, f64)> {
        let point = |(time, level): &(f64, f64)| {
            let share = if ramp.rises { *level } else { 1.0 - level };
            (ramp.start + ramp.slope * time, self.at(share))
        };
        self.waveform.iter().map(point).collect()
    }

    /// When an input crosses the threshold of delays.
    pub(super) fn middle(&self, ramp: Ramp) -> f64 {
        let delay = self.thresholds.delay;
        let level = if ramp.rises { delay } else { 1.0 - delay };
        ramp.start + ramp.slope * time_at(self.waveform, level)
    }

    /// Delay and slope of the edge with which an output reaches its last level after `from`.
    pub(super) fn timing(
        &self,
        trace: &Trace,
        column: usize,
        rises: bool,
        from: usize,
        input: f64,
    ) -> Option<Timing> {
        let Thresholds { delay, low, high, derate } = self.thresholds;
        let (first, second) = if rises { (low, high) } else { (high, low) };
        let (middle, _) = trace.last_crossing(column, self.at(delay), rises, from..trace.len())?;
        let end = trace.index_after(middle);
        let (begin, _) = trace.last_crossing(column, self.at(first), rises, from..end + 1)?;
        let finish = trace.first_crossing(column, self.at(second), rises, end - 1)?;
        Some(Timing { delay: middle - input, slope: (finish - begin) / derate })
    }
}

impl Trace {
    pub(super) fn new(columns: usize) -> Self {
        Self { times: Vec::new(), columns: vec![Vec::new(); columns], corners: Vec::new() }
    }

    pub(super) const fn len(&self) -> usize {
        self.times.len()
    }

    /// The last time.
    pub(super) fn end(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.0)
    }

    /// The last value of a column.
    pub(super) fn last(&self, column: usize) -> f64 {
        self.columns[column].last().copied().unwrap_or(0.0)
    }

    /// The first row at or after a time.
    pub(super) fn index_after(&self, time: f64) -> usize {
        self.times.partition_point(|own| *own < time)
    }

    /// The time between two rows at which a column passes `level` in this direction, and the
    /// second of them.
    fn crossing(&self, column: usize, level: f64, rises: bool, row: usize) -> Option<(f64, usize)> {
        let values = &self.columns[column];
        let (before, after) = (values[row - 1], values[row]);
        let passes =
            if rises { before < level && after >= level } else { before > level && after <= level };
        passes.then(|| (self.time_of(column, level, row), row))
    }

    /// Where the cubic polynomial through four rows has a value that lies between those of `row` and
    /// of the one before. A straight line would need steps that are much shorter.
    fn time_of(&self, column: usize, level: f64, row: usize) -> f64 {
        let rows = row.saturating_sub(2)..(row + 2).min(self.len());
        let points = |skipped: usize| rows.clone().filter(move |other| *other != skipped);
        let value = |time: f64| -> f64 {
            let term = |own: usize| {
                let weights = points(own).map(|other| {
                    (time - self.times[other]) / (self.times[own] - self.times[other])
                });
                self.columns[column][own] * weights.product::<f64>()
            };
            rows.clone().map(term).sum()
        };
        let (mut before, mut after) = (self.times[row - 1], self.times[row]);
        let starts_below = self.columns[column][row - 1] < level;
        for _ in 0..HALVINGS {
            let middle = f64::midpoint(before, after);
            if (value(middle) < level) == starts_below {
                before = middle;
            } else {
                after = middle;
            }
        }
        f64::midpoint(before, after)
    }

    pub(super) fn last_crossing(
        &self,
        column: usize,
        level: f64,
        rises: bool,
        rows: std::ops::Range<usize>,
    ) -> Option<(f64, usize)> {
        let rows = rows.start.max(1)..rows.end.min(self.len());
        rows.rev().find_map(|row| self.crossing(column, level, rises, row))
    }

    fn first_crossing(&self, column: usize, level: f64, rises: bool, from: usize) -> Option<f64> {
        let mut rows = from.max(1)..self.len();
        rows.find_map(|row| self.crossing(column, level, rises, row)).map(|found| found.0)
    }

    /// The integral of a column from a row to the end without its values at rest: that of the
    /// first row counts until `middle`, and that of the last one after it.
    pub(super) fn charge(&self, column: usize, from: usize, middle: f64) -> f64 {
        let values = &self.columns[column];
        let mut sum = 0.0;
        for row in from + 1..self.len() {
            let mean = if self.corners.contains(&self.times[row - 1]) {
                values[row]
            } else {
                f64::midpoint(values[row], values[row - 1])
            };
            sum += mean * (self.times[row] - self.times[row - 1]);
        }
        let rest =
            (middle - self.times[from]) * values[from] + (self.end() - middle) * self.last(column);
        sum - rest
    }

    /// The mean of a column from a row to the end, over time.
    pub(super) fn mean(&self, column: usize, from: usize) -> f64 {
        let duration = self.end() - self.times.get(from).copied().unwrap_or(f64::INFINITY);
        if duration <= 0.0 {
            return self.last(column);
        }
        let values = &self.columns[column];
        let areas = (from + 1..self.len()).map(|row| {
            f64::midpoint(values[row], values[row - 1]) * (self.times[row] - self.times[row - 1])
        });
        areas.sum::<f64>() / duration
    }

    /// The least and the greatest value of a column from a row on.
    pub(super) fn range(&self, column: usize, from: usize) -> (f64, f64) {
        let values = self.columns[column][from..].iter();
        values.fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), value| {
            (least.min(*value), most.max(*value))
        })
    }

    /// Drops all rows but the last one.
    pub(super) fn forget(&mut self) {
        let last = self.len().saturating_sub(1);
        self.times.drain(..last);
        self.corners.clear();
        self.columns.iter_mut().for_each(|column| {
            column.drain(..last);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THRESHOLDS: Thresholds = Thresholds { delay: 0.5, low: 0.2, high: 0.8, derate: 0.5 };

    fn trace(points: &[(f64, f64)]) -> Trace {
        Trace {
            times: points.iter().map(|point| point.0).collect(),
            columns: vec![points.iter().map(|point| point.1).collect()],
            corners: Vec::new(),
        }
    }

    #[test]
    fn delays_count_to_the_last_edge() {
        let waveform = [(0.0, 0.0), (2.0, 1.0)];
        let scale = Scale { thresholds: THRESHOLDS, waveform: &waveform, low: 0.0, high: 2.0 };
        // A glitch, and then the edge from 5 to 9.
        let mut points = vec![(0.0, 2.0), (1.0, 0.5), (2.0, 2.0), (4.9, 2.0), (5.0, 2.0)];
        points.extend((51..=90).map(|time| (f64::from(time) / 10.0, f64::from(90 - time) / 20.0)));
        points.extend([(9.1, 0.0), (20.0, 0.0)]);
        let trace = trace(&points);
        let timing = scale.timing(&trace, 0, false, 0, 1.0).unwrap();
        assert!((timing.delay - 6.0).abs() < 1e-6, "{timing:?}");
        // 60 % of 4 s, and half of it in the file.
        assert!((timing.slope - 4.8).abs() < 1e-6);
        assert!(scale.timing(&trace, 0, true, 4, 1.0).is_none());
    }

    #[test]
    fn crossings_of_curves_need_no_short_steps() {
        let points: Vec<_> = (0..20).map(|k| f64::from(k) * 0.3).map(|t| (t, (-t).exp())).collect();
        let trace = trace(&points);
        let (time, _) = trace.last_crossing(0, 0.5, false, 0..20).unwrap();
        assert!((time - 2.0_f64.ln()).abs() < 3e-4, "{time}");
    }

    #[test]
    fn inputs_follow_the_waveform() {
        let waveform = [(0.0, 0.0), (1.0, 0.5), (4.0, 1.0)];
        let scale = Scale { thresholds: THRESHOLDS, waveform: &waveform, low: 0.0, high: 2.0 };
        let ramp = Ramp { start: 10.0, slope: 2.0, rises: false };
        assert_eq!(scale.points(ramp), [(10.0, 2.0), (12.0, 1.0), (18.0, 0.0)]);
        assert_eq!(scale.middle(ramp), 12.0);
        assert_eq!(scale.duration(2.0), 8.0);
    }

    #[test]
    fn charges_leave_out_what_flows_at_rest() {
        // 1 A before, 3 A after, and a pulse of 2 C on top.
        let trace =
            trace(&[(0.0, 1.0), (1.0, 1.0), (1.0, 5.0), (2.0, 5.0), (2.0, 3.0), (4.0, 3.0)]);
        assert!((trace.charge(0, 0, 1.0) - 2.0).abs() < 1e-12);
        // The current jumps at 1 s, and the first point after it knows.
        let mut jump = Trace::new(1);
        (jump.times, jump.columns[0]) = (vec![0.0, 1.0, 1.5, 2.0], vec![0.0, 0.0, 4.0, 0.0]);
        jump.corners.push(1.0);
        assert!((jump.charge(0, 0, 1.0) - 3.0).abs() < 1e-12);
    }
}
