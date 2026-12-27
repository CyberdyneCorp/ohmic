//! `bidi_bridge`: between an analog and a digital node in both directions.
//!
//! Each channel is an analog-to-digital and a digital-to-analog bridge. As a pin of
//! a Verilog module, the second one does not listen to what the first one drives.

use std::sync::Arc;

use ohmic_base::{SimResult, Unknown};

use super::{Builder, CodeInstance};
use crate::analog::{Output, Terminal};
use crate::bridge::{Adc, Curve, Dac, Force, Pull, Ramp, Scale, Sense, Thresholds};
use crate::catalogue::Connection;
use crate::cell::{Cell, Row};
use crate::law::pull::Pulls;
use crate::logic::{Level, Strength};
use crate::params::{Reader, device_error};
use crate::ranges::Held;
use crate::timing::Timing;

/// What the channels of a bridge share.
struct Channels {
    /// Whether they lead to the analog and to the digital side.
    ways: [bool; 2],
    pulls: Arc<Pulls>,
    /// Of the analog output, from off to on.
    times: [f64; 2],
    thresholds: Thresholds,
    strength: Strength,
    timing: Timing,
}

impl Channels {
    fn read(reader: &mut Reader<'_>) -> SimResult<Self> {
        reader.ignore(&["input_load", "smooth"]);
        let direction = reader.number("direction", 2.0)?;
        let ways = match direction {
            0.0 => [true, false],
            1.0 => [false, true],
            2.0 => [true, true],
            _ => return reader.error(format!("`direction` is 0, 1 or 2, not {direction}")),
        };
        let strengths = [Strength::Strong, Strength::Resistive, Strength::HighImpedance];
        Ok(Self {
            ways,
            pulls: Arc::new(Pulls::read(reader)?),
            times: [reader.delay("t_rise")?, reader.delay("t_fall")?],
            thresholds: Thresholds {
                low: reader.number("in_low", 0.1)?,
                high: reader.number("in_high", 0.9)?,
            },
            strength: reader.choice("strength", strengths.map(Ok))?,
            timing: reader.timing(false)?,
        })
    }
}

impl Builder<'_> {
    pub(super) fn exchange(
        &mut self,
        instance: &CodeInstance,
        reader: &mut Reader<'_>,
    ) -> SimResult<()> {
        let channels = Channels::read(reader)?;
        let [analog, digital, directions] = &instance.ports[..] else { return Ok(()) };
        if analog.len() != digital.len() || directions.len() > digital.len() {
            let message = format!(
                "{} analog and {} digital nodes with {} directions do not fit; use one of each \
                 for a channel",
                analog.len(),
                digital.len(),
                directions.len()
            );
            return Err(device_error(&instance.name, message));
        }
        for (index, (analog, digital)) in analog.iter().zip(digital).enumerate() {
            let &Connection::Conductance(ends) = analog else { continue };
            let digital = self.input(&instance.name, digital)?;
            // A direction that is fixed by a parameter needs no node.
            let is_free = channels.ways == [true; 2];
            let direction = directions.get(index).filter(|_| is_free);
            let direction = direction.map(|node| self.input(&instance.name, node)).transpose()?;
            let gate = direction.map(|direction| (direction.node, direction.inverted));
            let own = channels.ways[1].then(|| {
                let driver = self.digital.kernel.add_driver(digital.node, digital.inverted);
                self.digital.adcs.push(Adc {
                    input: Sense { plus: ends[0], minus: ends[1] }.into(),
                    driver,
                    scale: Scale::Thresholds(channels.thresholds),
                    timing: channels.timing,
                    force: Force::Even(channels.strength),
                    gate,
                    value: 0.0,
                    held: Held::at(Level::Zero),
                });
                driver
            });
            if channels.ways[0] {
                let name = format!("{}#{index}", instance.name);
                let inputs = std::iter::once((digital.node, digital.inverted)).chain(gate);
                self.pulls((name, ends), &channels, &inputs.collect::<Vec<_>>(), own);
            }
        }
        Ok(())
    }

    /// The analog output of one channel.
    fn pulls(
        &mut self,
        (name, ends): (String, [Unknown; 2]),
        channels: &Channels,
        inputs: &[(usize, bool)],
        own: Option<usize>,
    ) {
        let drives = Pull::ALL.map(|pull| {
            let slot = self.drive(0.0);
            self.digital.dacs.push(Dac {
                inputs: inputs.to_vec(),
                slot,
                curve: Curve::Pull(pull, channels.times),
                ramp: Ramp::constant(0.0),
                own,
            });
            slot
        });
        let input = Sense { plus: ends[0], minus: ends[1] };
        let output = Row::Output(Output::new(self.layout, Terminal { ends, branch: None }));
        let law = Arc::clone(&channels.pulls);
        let (columns, rows) = (vec![input], vec![output]);
        self.cells.push(Cell::new(self.layout, name, law, columns, rows, drives.to_vec()));
    }
}
