//! From the converters of `PSpice` to the event side and the equations.

use ohmic_base::SimResult;

use super::Builder;
use super::primitive::{Common, Placed};
use crate::analog::{Block, Law, Terminal};
use crate::bridge::{Curve, Dac, Ramp, Sense};
use crate::converter::{Converter, Times};
use crate::logic::{Level, State};
use crate::params::Reader;
use crate::primitive::{Drive, Load, Rules, conversion_times, settling_time};

impl Builder<'_> {
    /// `ADC`: samples a share of a voltage when its input rises.
    pub(super) fn analog_to_digital(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (bits, drive): (usize, Drive),
        (reader, rules): (&mut Reader<'_>, Rules<'_>),
    ) -> SimResult<()> {
        let times = conversion_times(reader, rules)?;
        // As for gates, a load has no effect without a delay.
        let loaded = |time: f64, load: f64| if time > 0.0 { (time + load).max(0.0) } else { 0.0 };
        let load = |output| placed.load(common, output);
        let status: Load = load(0);
        let data = (1..2 + bits).map(|output| {
            let Load { rise, fall } = load(output);
            [loaded(times.data, rise), loaded(times.data, fall)]
        });
        let times = Times {
            status: loaded(times.status, status.rise),
            data: data.collect(),
            has_gap: times.data > 0.0,
            end: times.data + loaded(times.end, status.fall),
        };
        let kernel = &mut self.digital.kernel;
        let outputs = placed.outputs.iter().enumerate().map(|(index, &node)| {
            // The status comes first. Nothing is known before a conversion.
            let start = if index == 0 { Level::Zero } else { Level::Unknown };
            let state: State = drive.state(start);
            (!common.open.contains(&node)).then(|| kernel.add_fresh_driver(node, state))
        });
        let outputs = outputs.collect();
        let device = placed.device;
        let &[input, reference, ground] = &device.analog[..] else { return Ok(()) };
        self.digital.converters.push(Converter::new(
            (device.name.clone(), [input, reference, ground], placed.inputs[0]),
            outputs,
            (drive, times, common.options.violations),
        ));
        Ok(())
    }

    /// `DAC`: a source of a share of the reference voltage.
    pub(super) fn digital_to_analog(
        &mut self,
        placed: &Placed<'_>,
        (reader, rules): (&mut Reader<'_>, Rules<'_>),
    ) -> SimResult<()> {
        let duration = settling_time(reader, rules)?;
        let device = placed.device;
        let &[output, reference, ground] = &device.analog[..] else { return Ok(()) };
        let slot = self.drive(0.0);
        self.digital.dacs.push(Dac {
            inputs: placed.inputs.iter().map(|&node| (node, false)).collect(),
            slot,
            curve: Curve::Share(duration),
            ramp: Ramp::constant(0.0),
            own: None,
        });
        let branch = Some(self.layout.branch(&device.name));
        let terminal = Terminal { ends: [output, ground], branch };
        let inputs = vec![Sense { plus: reference, minus: ground }];
        let name = device.name.clone();
        self.blocks.push(Block::new(self.layout, name, Law::Share(slot), inputs, terminal));
        Ok(())
    }
}
