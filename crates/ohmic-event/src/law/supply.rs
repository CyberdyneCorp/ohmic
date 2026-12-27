//! Amplifiers with a current at each port: `ilimit`, which draws it from its
//! supplies, and `ota`.

use ohmic_base::SimResult;

use crate::cell::{At, Law, Rows};
use crate::params::Reader;
use crate::smooth::{Limited, Range, blend, limit, positive_part, round_off};

/// `ota`: a transconductance with an input and an output resistance. The columns
/// are the voltages of both ports, and the rows their currents.
#[derive(Clone, Debug)]
pub(crate) struct Transconductor {
    pub(crate) gain: f64,
    input: f64,
    output: f64,
}

impl Transconductor {
    pub(crate) fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        Ok(Self {
            gain: reader.positive("gm", 1e-3)?,
            input: 1.0 / reader.positive("rin", 1e12)?,
            output: 1.0 / reader.positive("rout", 1e12)?,
        })
    }
}

impl Law for Transconductor {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let (input, output) = (at.columns[0], at.columns[1]);
        out.value(0, self.input * input);
        out.slope(0, 0, self.input);
        // A positive input draws current out of the first node of the output.
        out.value(1, self.gain * input + self.output * output);
        out.slope(1, 0, self.gain);
        out.slope(1, 1, self.output);
    }
}

/// The columns are the input and the voltages of the positive supply, the
/// negative supply and the output. The rows are the currents into the last three.
#[derive(Clone, Debug)]
pub(crate) struct LimitedAmplifier {
    offset: f64,
    gain: f64,
    /// Whether each supply is connected, the positive one first.
    supplies: [bool; 2],
    /// Resistance, largest current and its rounding when current flows out.
    source: [f64; 3],
    /// The same when current flows in.
    sink: [f64; 3],
    voltage_range: f64,
    /// Voltage across the resistance over which it changes.
    resistance_range: f64,
}

impl LimitedAmplifier {
    pub(crate) fn read(reader: &mut Reader<'_>, supplies: [bool; 2]) -> SimResult<Self> {
        Ok(Self {
            offset: reader.number("in_offset", 0.0)?,
            gain: reader.number("gain", 1.0)?,
            supplies,
            source: [
                reader.positive("r_out_source", 1.0)?,
                reader.positive("i_limit_source", 10e-3)?,
                reader.positive("i_source_range", 1e-9)?,
            ],
            sink: [
                reader.positive("r_out_sink", 1.0)?,
                reader.positive("i_limit_sink", 10e-3)?,
                reader.positive("i_sink_range", 1e-9)?,
            ],
            voltage_range: reader.positive("v_pwr_range", 1e-6)?,
            resistance_range: reader.positive("r_out_domain", 1e-9)?,
        })
    }

    /// Keeps the wanted output between the supplies that are connected.
    fn between_supplies(&self, wanted: f64, positive: f64, negative: f64) -> Limited {
        let range = self.voltage_range;
        match self.supplies {
            [true, true] => limit(wanted, negative, positive, Range::Fixed(range)),
            [true, false] => {
                let (value, [slope, _]) = round_off(wanted, positive, range);
                Limited { value, slope, by_lower: 0.0, by_upper: 1.0 - slope }
            }
            [false, true] => {
                let (value, [slope, _]) = round_off(-wanted, -negative, range);
                Limited { value: -value, slope, by_lower: 1.0 - slope, by_upper: 0.0 }
            }
            [false, false] => Limited { value: wanted, slope: 1.0, by_lower: 0.0, by_upper: 0.0 },
        }
    }
}

impl Law for LimitedAmplifier {
    fn eval(&self, at: &At<'_>, out: &mut Rows<'_>) {
        let &[input, positive, negative, output] = at.columns else { return };
        let inner = self.between_supplies(self.gain * (input + self.offset), positive, negative);
        let by_column = [inner.slope * self.gain, inner.by_upper, inner.by_lower, -1.0];

        // The current through a resistance that depends on its direction.
        let across = inner.value - output;
        let (resistance, bend) = blend(across, self.resistance_range, self.sink[0], self.source[0]);
        let current = across / resistance;
        let conductance = (1.0 - current * bend) / resistance;

        let [_, largest, range] = if current > 0.0 { self.source } else { self.sink };
        let (size, [slope, _]) = round_off(current.abs(), largest, range.min(largest));
        let current = size.copysign(current);
        let conductance = conductance * slope;

        // Each supply carries the current of its direction.
        let (sourced, by_source) = positive_part(current, self.source[2].min(largest));
        let (sunk, by_sink) = positive_part(-current, self.sink[2].min(largest));
        let rows = [(sourced, by_source), (-sunk, by_sink), (-current, -1.0)];
        for (row, (value, by_current)) in rows.into_iter().enumerate() {
            out.value(row, value);
            for (column, slope) in by_column.into_iter().enumerate() {
                out.slope(row, column, by_current * conductance * slope);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::check::Bench;
    use crate::params::test_card;

    fn amplifier(supplies: [bool; 2]) -> LimitedAmplifier {
        let values = [
            ("in_offset", 0.1),
            ("r_out_source", 2.0),
            ("r_out_sink", 3.0),
            ("i_limit_source", 0.01),
            ("i_limit_sink", 0.02),
            ("v_pwr_range", 0.4),
            ("i_source_range", 2e-3),
            ("i_sink_range", 4e-3),
            ("r_out_domain", 1e-3),
        ];
        let card = test_card("ilimit", &values);
        LimitedAmplifier::read(&mut Reader::new("a", &card), supplies).unwrap()
    }

    /// The currents are those of ngspice 47.
    #[test]
    fn the_output_has_two_resistances_and_two_limits() {
        let bench = Bench::default();
        let law = amplifier([true, true]);
        for (output, expected) in [
            (0.4, 0.01),
            (0.485, 7.5e-3),
            (0.4996, 1.834_862e-4),
            (0.5002, -7.462_687e-5),
            (0.55, -0.016_638_89),
            (0.565, -0.019_659_72),
            (0.6, -0.02),
        ] {
            let found = bench.eval(&law, 3, &[0.4, 2.0, -3.0, output]).values;
            assert!((found[2] + expected).abs() < 1e-8, "{output}: {found:?}");
            if expected > 4e-3 {
                assert_eq!((found[0], found[1]), (-found[2], 0.0));
            } else if expected < -4e-3 {
                assert_eq!((found[0], found[1]), (0.0, -found[2]));
            }
        }
    }

    #[test]
    fn currents_have_slopes() {
        let bench = Bench::default();
        for supplies in [[true, true], [true, false], [false, true], [false, false]] {
            let law = amplifier(supplies);
            for input in [-3.3, -2.9, -0.3, 0.4, 1.7, 2.2] {
                let ideal: f64 = (input + 0.1_f64).clamp(-3.0, 2.0);
                for below in [0.03, 0.018, 5e-3, 3e-4, -2e-4, -4e-3, -0.055, -0.09] {
                    bench.assert_slopes(&law, 3, &[input, 2.0, -3.0, ideal - below], 1e-8);
                }
            }
        }
    }
}
