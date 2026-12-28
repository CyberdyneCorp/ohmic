//! Sources that play a waveform: `pwlts` and `filesource`.

use std::sync::Arc;

use ohmic_base::{MatrixSlot, SimResult, parse_number};
use ohmic_device::{DeviceModel, EvalContext, Layout, Stamps};

use crate::analog::{Output, Terminal};
use crate::params::Reader;
use crate::smooth::{Corners, Curve};

/// Most numbers of one file.
const MOST_NUMBERS: usize = 1 << 21;

/// A value over time.
#[derive(Clone, Debug)]
pub(crate) enum Wave {
    /// Lines, with rounded corners or without.
    Lines(Curve),
    /// Each value stays until the time of the next one, first times, then values.
    Steps(Arc<[f64]>, Vec<f64>),
}

impl Wave {
    fn at(&self, time: f64) -> f64 {
        match self {
            Self::Lines(curve) => curve.at(time).0,
            Self::Steps(times, values) => {
                // At the time itself it is still the old value, so that a time
                // step ends there and the next one begins with the new value.
                let passed = times.partition_point(|&at| at < time);
                values[passed.saturating_sub(1)]
            }
        }
    }

    fn next_corner(&self, time: f64) -> Option<f64> {
        match self {
            Self::Lines(curve) => curve.next_corner(time),
            Self::Steps(times, _) => times.get(times.partition_point(|&at| at <= time)).copied(),
        }
    }

    /// Reads the parameters of `pwlts`.
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        let is_flat = reader.flag("limit")?;
        let corners = Corners::read(reader)?;
        let curve = Curve::read(reader, ["x_array", "y_array"], None, corners, is_flat)?;
        if curve.start() < 0.0 {
            return reader.error("`x_array` has times, which must not be negative");
        }
        Ok(Self::Lines(curve))
    }
}

/// How `filesource` changes what its file says.
#[derive(Clone, Debug)]
pub(crate) struct Scaling {
    /// Offset and factor of the time.
    time: [f64; 2],
    /// Whether the file has the time since the line before.
    is_relative: bool,
    is_stepped: bool,
    offsets: Vec<f64>,
    factors: Vec<f64>,
}

impl Scaling {
    /// Reads the parameters for `outputs` outputs.
    pub(crate) fn read(reader: &mut Reader<'_>, outputs: usize) -> SimResult<Self> {
        Ok(Self {
            time: [reader.number("timeoffset", 0.0)?, reader.positive("timescale", 1.0)?],
            is_relative: reader.flag("timerelative")?,
            is_stepped: reader.flag("amplstep")?,
            offsets: reader.each_or("amploffset", outputs, 0.0)?,
            factors: reader.each_or("amplscale", outputs, 1.0)?,
        })
    }

    /// Reads lines of a time and a value for each output. Returns the waves, and
    /// whether there are more values than outputs.
    pub(crate) fn parse(&self, text: &str) -> Result<(Vec<Wave>, bool), String> {
        let outputs = self.offsets.len();
        let mut times: Vec<f64> = Vec::new();
        let mut columns = vec![Vec::new(); outputs];
        let mut sum = 0.0;
        let mut has_more = false;
        for (number, line) in text.lines().enumerate() {
            let fail = |message: String| Err(format!("line {}: {message}", number + 1));
            if line.trim_start().starts_with('*') {
                continue;
            }
            let line = line.split(['#', ';']).next().unwrap_or_default();
            let mut row = Vec::with_capacity(outputs + 1);
            for word in line.split_whitespace() {
                match parse_number(word).filter(|value| value.is_finite()) {
                    Some(value) => row.push(value),
                    None => return fail(format!("`{word}` is not a number")),
                }
            }
            let Some((&first, values)) = row.split_first() else { continue };
            if values.len() < outputs {
                return fail(format!("{} values are given for {outputs} outputs", values.len()));
            }
            has_more |= values.len() > outputs;
            sum = if self.is_relative { sum + first } else { first };
            let time = self.time[0] + self.time[1] * sum;
            if times.last().is_some_and(|&last| time <= last) || (self.is_relative && first < 0.0) {
                return fail(format!("the time {first} does not go forward"));
            }
            times.push(time);
            for (index, (column, value)) in columns.iter_mut().zip(values).enumerate() {
                column.push(self.offsets[index] + self.factors[index] * value);
            }
            if times.len() * (outputs + 1) > MOST_NUMBERS {
                return Err(format!("a waveform has up to {MOST_NUMBERS} numbers"));
            }
        }
        if times.is_empty() {
            return Err("there is no line with a time and values".to_owned());
        }
        let shared: Arc<[f64]> = times.into();
        let waves = columns.into_iter().map(|values| {
            if self.is_stepped || values.len() == 1 {
                Wave::Steps(Arc::clone(&shared), values)
            } else {
                Wave::Lines(Curve::new(&shared, &values, Corners::Sharp, true))
            }
        });
        Ok((waves.collect(), has_more))
    }
}

/// The outputs of one source.
#[derive(Clone, Debug)]
pub(crate) struct Waves {
    name: String,
    outputs: Vec<(Arc<Wave>, Output)>,
}

impl Waves {
    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: String,
        waves: Vec<Wave>,
        terminals: Vec<Terminal>,
    ) -> Self {
        let waves = waves.into_iter().map(Arc::new);
        let outputs = terminals.into_iter().map(|terminal| Output::new(layout, terminal));
        Self { name, outputs: waves.zip(outputs).collect() }
    }
}

impl DeviceModel for Waves {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_linear(&self) -> bool {
        true
    }

    fn controlled_slots(&self) -> Vec<MatrixSlot> {
        self.outputs.iter().flat_map(|(_, output)| output.branch).collect()
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        for (wave, output) in &self.outputs {
            output.stamp(cx, out, cx.source_scale * wave.at(cx.time));
        }
    }

    fn next_breakpoint(&self, time: f64) -> Option<f64> {
        let corners = self.outputs.iter().filter_map(|(wave, _)| wave.next_corner(time));
        corners.min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::test_card;
    use ohmic_device::ParamValue;

    fn scaling(values: &[(&str, f64)], outputs: usize) -> Scaling {
        let card = test_card("filesource", values);
        Scaling::read(&mut Reader::new("a1", &card), outputs).unwrap()
    }

    #[test]
    fn files_have_a_column_for_each_output() {
        let text = "# comment\n* another\n1 1 10\n\n2 2 20 ; more\n 3 -1 5\n";
        let (waves, has_more) = scaling(&[], 2).parse(text).unwrap();
        assert!(!has_more);
        assert_eq!([0.0, 1.0, 1.5, 2.5, 3.0, 9.0].map(|t| waves[0].at(t)), {
            [1.0, 1.0, 1.5, 0.5, -1.0, -1.0]
        });
        assert_eq!([0.0, 1.5, 9.0].map(|t| waves[1].at(t)), [10.0, 15.0, 5.0]);
        assert_eq!([0.0, 1.0, 3.0].map(|t| waves[1].next_corner(t)), [Some(1.0), Some(2.0), None]);
        assert!(scaling(&[], 1).parse(text).unwrap().1);
    }

    #[test]
    fn times_and_values_are_scaled() {
        let values = [("timeoffset", 1.0), ("timescale", 0.5), ("amplstep", 1.0)];
        let values = [&values[..], &[("amploffset", 1.0), ("amplscale", 2.0)]].concat();
        let (waves, _) = scaling(&values, 1).parse("1 1\n2 2\n3 -1").unwrap();
        assert_eq!([0.0, 1.5, 1.6, 2.0, 2.1, 2.5, 2.6].map(|t| waves[0].at(t)), {
            [3.0, 3.0, 3.0, 3.0, 5.0, 5.0, -1.0]
        });
        assert_eq!([1.0, 1.5, 2.5].map(|t| waves[0].next_corner(t)), [Some(1.5), Some(2.0), None]);
        let relative = scaling(&[("timerelative", 1.0), ("timeoffset", 0.5)], 1);
        let (waves, _) = relative.parse("1 1\n1 2\n0.5 -1").unwrap();
        assert_eq!([1.5, 2.0, 2.5, 3.0].map(|t| waves[0].at(t)), [1.0, 1.5, 2.0, -1.0]);
    }

    #[test]
    fn missing_factors_are_one() {
        let values = [
            ("amploffset", ParamValue::List(vec![1.0])),
            ("amplscale", ParamValue::List(vec![2.0, 3.0])),
        ];
        let mut card = test_card("filesource", &[]);
        for (name, value) in values {
            card.params.set(name, value);
        }
        // ngspice 47 has 7, 12 and 5.
        let scaling = Scaling::read(&mut Reader::new("a1", &card), 3).unwrap();
        let (waves, _) = scaling.parse("0 3 4 5").unwrap();
        assert_eq!([0, 1, 2].map(|index: usize| waves[index].at(0.0)), [7.0, 12.0, 5.0]);
        assert!(Scaling::read(&mut Reader::new("a1", &card), 1).is_err());
    }

    #[test]
    fn mistakes_are_located() {
        for (text, reason) in [
            ("", "there is no line with a time and values"),
            ("1 2\n1 3", "line 2: the time 1 does not go forward"),
            ("1", "line 1: 0 values are given for 1 outputs"),
            ("# a\n1 x", "line 2: `x` is not a number"),
        ] {
            assert_eq!(scaling(&[], 1).parse(text).unwrap_err(), reason);
        }
    }
}
