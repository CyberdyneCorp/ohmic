//! The noise of `gain` and `ota`.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{DeviceModel, EvalContext, NoiseSource, Stamps};

use crate::analog::Terminal;
use crate::bridge::Sense;
use crate::catalogue::Connection;
use crate::params::Reader;

/// The generators of one amplifier. Their spectral density is
/// `level^2 * (1 + (corner / frequency)^exponent)`.
#[derive(Clone, Debug)]
pub(crate) struct Noise {
    name: String,
    sources: Vec<NoiseSource>,
}

impl Noise {
    /// Reads the noise parameters. Returns nothing without noise.
    pub(crate) fn read(
        reader: &mut Reader<'_>,
        name: &str,
        inputs: &[Connection],
        senses: &[Sense],
        output: Terminal,
    ) -> SimResult<Option<Self>> {
        let voltage = reader.number("noise_voltage", 0.0)?;
        let current = reader.number("noise_current", 0.0)?;
        let corner = reader.number("noise_corner", 0.0)?;
        let exponent = reader.number("noise_exponent", 1.0)?;
        if [voltage, current, corner].iter().any(|value| *value < 0.0) {
            return reader
                .error("`noise_voltage`, `noise_current` and `noise_corner` must not be negative");
        }
        let source = |suffix: &str, ends: [Unknown; 2], level: f64| {
            generator(format!("{name}.{suffix}"), ends, level, corner, exponent)
        };
        let mut sources = Vec::new();
        if voltage > 0.0 {
            // It adds to the equation that sets the output voltage.
            match output.branch {
                Some(branch) => {
                    sources.push(source("noise_voltage", [Unknown::GROUND, branch], voltage));
                }
                None => reader.warn("`noise_voltage` needs a voltage output and has no effect"),
            }
        }
        if current > 0.0 {
            match (inputs.first(), senses.first()) {
                (Some(Connection::Voltage(ends) | Connection::Current(ends)), Some(_)) => {
                    sources.push(source("noise_current", *ends, current));
                }
                _ => reader.warn("`noise_current` has no effect at an input of the type `%vnam`"),
            }
        }
        Ok(Self::of(name, sources))
    }

    /// Reads those of `ota`, whose voltage noise becomes a current by `gain`.
    /// Its currents are one through the input and one from each input node.
    pub(crate) fn read_transconductor(
        reader: &mut Reader<'_>,
        name: &str,
        input: [Unknown; 2],
        output: [Unknown; 2],
        gain: f64,
    ) -> SimResult<Option<Self>> {
        let is_on = reader.flag_or("noise_programmatic", true)?;
        let mut sources = Vec::new();
        for (level_name, corner_name, ends, factor) in [
            ("en", "enk", vec![output], gain),
            ("in_noise", "ink", vec![input], 1.0),
            ("incm", "incmk", input.map(|node| [node, Unknown::GROUND]).to_vec(), 1.0),
        ] {
            let (level, corner) =
                (reader.number(level_name, 0.0)?, reader.number(corner_name, 0.0)?);
            if level < 0.0 || corner < 0.0 {
                return reader
                    .error(format!("`{level_name}` and `{corner_name}` must not be negative"));
            }
            for (index, ends) in ends.iter().enumerate().filter(|_| is_on && level > 0.0) {
                let suffix = if index == 0 { "" } else { "_minus" };
                let source_name = format!("{name}.{level_name}{suffix}");
                sources.push(generator(source_name, *ends, factor * level, corner, 1.0));
            }
        }
        Ok(Self::of(name, sources))
    }

    fn of(name: &str, sources: Vec<NoiseSource>) -> Option<Self> {
        (!sources.is_empty()).then(|| Self { name: name.to_owned(), sources })
    }
}

/// `level` is a voltage or current for the root of a hertz.
fn generator(
    name: String,
    [from, to]: [Unknown; 2],
    level: f64,
    corner: f64,
    exponent: f64,
) -> NoiseSource {
    let white = level * level;
    let flicker = if corner > 0.0 { white * corner.powf(exponent) } else { 0.0 };
    NoiseSource { name, from, to, white, flicker, exponent, induced: None }
}

impl DeviceModel for Noise {
    fn name(&self) -> &str {
        &self.name
    }

    fn eval(&self, _cx: &EvalContext<'_>, _out: &mut Stamps<'_>) {}

    fn is_linear(&self) -> bool {
        true
    }

    fn is_proportional(&self) -> bool {
        true
    }

    fn noise(&self, _cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        out.extend_from_slice(&self.sources);
    }
}
