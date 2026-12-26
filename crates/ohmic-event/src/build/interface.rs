//! From `N` and `O` devices of `PSpice` to bridges.

use std::collections::{BTreeSet, HashMap};

use ohmic_base::SimResult;

use super::Builder;
use crate::bridge::{Adc, Curve, Dac, Probe, Ramp, Scale, Table, Thresholds};
use crate::logic::{Level, State};
use crate::params::{Reader, SHORTEST, device_error};
use crate::primitive::{DigitalInput, DigitalOutput, IoModel, Primitives, Reference, Resistance};
use crate::ranges::{Held, Ranges};
use crate::timing::Timing;

impl Builder<'_> {
    /// Adds all devices, and their capacitances to those of the digital nodes.
    pub(super) fn interfaces(
        &mut self,
        primitives: &Primitives,
        loads: &mut HashMap<usize, f64>,
    ) -> SimResult<()> {
        let least = primitives.options.strongest;
        for input in &primitives.inputs {
            let io = IoModel::read(&mut Reader::new(&input.name, &input.io), least)?;
            if input.model.is_some() {
                *loads.entry(self.nodes[&input.net]).or_default() += io.input_load * input.copies;
            }
            self.digital_input(input, &io)?;
        }
        for output in &primitives.outputs {
            let io = IoModel::read(&mut Reader::new(&output.name, &output.io), least)?;
            if matches!(output.reference, Reference::Model(..)) {
                *loads.entry(self.nodes[&output.net]).or_default() +=
                    io.output_load * output.copies;
            }
            self.digital_output(output, &io, primitives)?;
        }
        Ok(())
    }

    fn digital_input(&mut self, input: &DigitalInput, io: &IoModel) -> SimResult<()> {
        let start = input.start().map_err(|name| {
            let message = format!("there is no state `{name}`; use `0`, `1`, `X`, `R`, `F` or `Z`");
            device_error(&input.name, message)
        })?;
        let mut reader = input.model.as_deref().map(|model| Reader::new(&input.name, model));
        let tables = input.tables(reader.as_mut(), io, start)?;
        if let Some(mut reader) = reader {
            // Others have made elements of these.
            reader.know(&["clo", "chi"]);
            reader.ignore(&["format", "timestep"]);
            self.note(&input.name, reader.finish()?);
        }
        let node = self.nodes[&input.net];
        let [output, low, high] = input.nodes;
        for (table, (end, label)) in tables.into_iter().zip([(low, "lo"), (high, "hi")]) {
            let first = table.states[Table::place(State::FLOATING)].0;
            let slot = self.drive(first);
            self.digital.dacs.push(Dac {
                inputs: vec![(node, false)],
                slot,
                curve: Curve::Table(table),
                ramp: Ramp::constant(first),
            });
            let name = format!("{}#{label}", input.name);
            self.resistances.push(Resistance::new(self.layout, name, [output, end], slot));
        }
        Ok(())
    }

    fn digital_output(
        &mut self,
        output: &DigitalOutput,
        io: &IoModel,
        primitives: &Primitives,
    ) -> SimResult<()> {
        let (minus, scale, held, delay) = match &output.reference {
            Reference::Middle(rails) => {
                let middle = Thresholds { low: 0.0, high: 0.0 };
                (*rails, Scale::Thresholds(middle), Held::at(Level::Zero), SHORTEST)
            }
            Reference::Model(model, node) => {
                let mut reader = Reader::new(&output.name, model);
                let (ranges, delay): (Ranges, f64) = DigitalOutput::ranges(&mut reader)?;
                self.note(&output.name, reader.finish()?);
                let held = ranges.start();
                ([*node; 2], Scale::Ranges(ranges), held, delay)
            }
        };
        let driver = self.digital.kernel.add_driver(self.nodes[&output.net], false);
        self.digital.adcs.push(Adc {
            input: Probe { plus: output.node, minus },
            driver,
            scale,
            timing: Timing::same(delay, false),
            drive: Some(io.drive(&primitives.options)),
            value: 0.0,
            held,
        });
        Ok(())
    }

    /// Notes `N` devices whose digital node nothing drives.
    pub(super) fn warn_undriven_inputs(&mut self, primitives: &Primitives, open: &BTreeSet<usize>) {
        for input in &primitives.inputs {
            let node = self.nodes[&input.net];
            if !self.digital.kernel.is_driven(node) && !open.contains(&node) {
                let name = self.layout.name(input.net);
                let message =
                    format!("nothing drives the digital node `{name}`, so its level is unknown");
                self.warnings.push((input.name.clone(), message));
            }
        }
    }
}
