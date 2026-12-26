//! The noise of `gain`.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{DeviceModel, EvalContext, NoiseSource, Stamps};

use crate::analog::Terminal;
use crate::bridge::Sense;
use crate::catalogue::Connection;
use crate::params::Reader;

/// The generators of one `gain`. Their spectral density is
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
        let source = |suffix: &str, [from, to]: [Unknown; 2], level: f64| NoiseSource {
            name: format!("{name}.{suffix}"),
            from,
            to,
            white: level * level,
            flicker: if corner > 0.0 { level * level * corner.powf(exponent) } else { 0.0 },
            exponent,
            induced: None,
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
        Ok((!sources.is_empty()).then(|| Self { name: name.to_owned(), sources }))
    }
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
