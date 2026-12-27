//! From `A` elements to devices with real numbers.

use ohmic_base::SimResult;

use super::{Builder, CodeInstance};
use crate::catalogue::Connection;
use crate::params::{Reader, device_error};
use crate::reals::{Bridge, Device, End, Rule};

impl Builder<'_> {
    /// `d_to_real`, `real_delay`, `real_gain` and `real_to_v`.
    pub(super) fn real(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let digital = |port: usize| {
            let connection = instance.ports[port].first();
            connection.map(|connection| self.input(&instance.name, connection)).transpose()
        };
        let needed = |port: usize| {
            let missing = || device_error(&instance.name, "a digital input is missing");
            digital(port)?.ok_or_else(missing)
        };
        let (rule, delay, output) = match instance.model.kind.as_str() {
            "d_to_real" => {
                let (zero, one) = (reader.number("zero", 0.0)?, reader.number("one", 1.0)?);
                let rule = Rule::Convert { input: needed(0)?, enable: digital(1)?, zero, one };
                (rule, reader.delay("delay")?, 2)
            }
            "real_delay" => {
                let rule = Rule::Hold { input: self.end(instance, 0)?, clock: needed(1)? };
                (rule, reader.delay("delay")?, 2)
            }
            "real_gain" => {
                let rule = Rule::Gain {
                    input: self.end(instance, 0)?,
                    in_offset: reader.number("in_offset", 0.0)?,
                    gain: reader.number("gain", 1.0)?,
                    out_offset: reader.number("out_offset", 0.0)?,
                    initial: reader.number("ic", 0.0)?,
                };
                (rule, reader.delay("delay")?, 1)
            }
            _ => return self.real_to_analog(instance, reader),
        };
        if let Some(Connection::Real { node, .. }) = instance.ports[output].first() {
            let label = (instance.name.clone(), self.layout.name(*node).to_owned());
            self.digital.labels.entry(self.real_nodes[node]).or_insert(label);
        }
        let output = self.end(instance, output)?;
        self.digital.reals.devices.push(Device { rule, output, delay });
        Ok(())
    }

    fn real_to_analog(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let input = self.end(instance, 0)?;
        let (gain, duration) = (reader.number("gain", 1.0)?, reader.delay("transition_time")?);
        let slot = self.driven_output(instance, 1, 0.0)?;
        self.digital.reals.bridges.push(Bridge { input, gain, duration, slot });
        Ok(())
    }

    /// The real node at a port.
    fn end(&self, instance: &CodeInstance, port: usize) -> SimResult<End> {
        match instance.ports[port].first() {
            Some(Connection::Real { node, inverted }) => {
                let sign = if *inverted { -1.0 } else { 1.0 };
                Ok(End { node: self.real_nodes[node], sign })
            }
            _ => Err(device_error(&instance.name, "a port for real numbers needs a real node")),
        }
    }
}
