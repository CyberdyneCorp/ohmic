//! From `N` and `O` devices of `PSpice` to bridges.

use std::collections::{BTreeSet, HashMap};

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{ElementKind, ElementSpec};

use super::Builder;
use crate::bridge::{Adc, Curve, Dac, Force, Probe, Rails, Ramp, Scale, Sense, Supply, Table};
use crate::logic::{Level, State};
use crate::params::{Reader, SHORTEST, device_error};
use crate::primitive::{
    DigitalInput, DigitalOptions, DigitalOutput, IoModel, Primitives, Reference, Resistance,
};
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
        // The digital nodes that drive an analog one through interfaces of our own.
        let mut sources: HashMap<Unknown, Vec<usize>> = HashMap::new();
        for input in &primitives.inputs {
            let io = IoModel::read(&mut Reader::new(&input.name, &input.io), least)?;
            if input.model.is_some() {
                *loads.entry(self.nodes[&input.net]).or_default() += io.input_load * input.copies;
            }
            if input.model.is_none() {
                sources.entry(input.nodes[0]).or_default().push(self.nodes[&input.net]);
            }
            self.digital_input(input, &io)?;
        }
        let mut supplies: HashMap<[Unknown; 2], Rails> = HashMap::new();
        for output in &primitives.outputs {
            let io = IoModel::read(&mut Reader::new(&output.name, &output.io), least)?;
            if matches!(output.reference, Reference::Model(..)) {
                *loads.entry(self.nodes[&output.net]).or_default() +=
                    io.output_load * output.copies;
            }
            let sources = sources.get(&output.node).cloned().unwrap_or_default();
            let elements = self.surroundings.elements;
            let rails = match &output.reference {
                Reference::Supply(nodes) => {
                    Some(*supplies.entry(*nodes).or_insert_with(|| rails(elements, *nodes)))
                }
                Reference::Model(..) => None,
            };
            self.digital_output(output, &io, (&primitives.options, sources, rails))?;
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
                own: None,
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
        (options, sources, rails): (&DigitalOptions, Vec<usize>, Option<Rails>),
    ) -> SimResult<()> {
        let (input, scale, held, delay) = match &output.reference {
            Reference::Supply(nodes) => {
                let supply = Supply { sources, is_doubtful: false };
                let held = Held::at(Level::Zero);
                let rails = rails.unwrap_or(Rails { nodes: *nodes, given: [0.0; 2] });
                (Probe::Share(output.node, rails), Scale::Supply(supply), held, SHORTEST)
            }
            Reference::Model(model, node) => {
                let mut reader = Reader::new(&output.name, model);
                let (ranges, delay): (Ranges, f64) = DigitalOutput::ranges(&mut reader)?;
                self.note(&output.name, reader.finish()?);
                let held = ranges.start();
                (
                    Sense { plus: output.node, minus: *node }.into(),
                    Scale::Ranges(ranges),
                    held,
                    delay,
                )
            }
        };
        let driver = self.digital.kernel.add_driver(self.nodes[&output.net], false);
        self.digital.adcs.push(Adc {
            input,
            driver,
            scale,
            held,
            timing: Timing::same(delay, false),
            force: Force::Ranked(io.drive(options)),
            gate: None,
            value: 0.0,
        });
        Ok(())
    }

    /// Notes `N` devices and Verilog modules whose digital node nothing drives.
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
        let mut known = BTreeSet::new();
        for module in &primitives.modules {
            for (node, is_real) in
                module.pins.iter().filter_map(|pin| Some((pin.reads?, pin.is_real)))
            {
                if is_real {
                    let is_driven = self.digital.reals.is_driven(self.real_nodes[&node]);
                    if !is_driven && known.insert(node) {
                        let name = self.layout.name(node);
                        let message = format!("nothing drives the node `{name}`, so it stays 0");
                        self.warnings.push((module.name.clone(), message));
                    }
                    continue;
                }
                let index = self.nodes[&node];
                if !self.digital.kernel.is_driven(index)
                    && !open.contains(&index)
                    && known.insert(node)
                {
                    let name = self.layout.name(node);
                    let message = format!("nothing drives the digital node `{name}`, so it is `z`");
                    self.warnings.push((module.name.clone(), message));
                }
            }
        }
    }
}

/// The nodes of a supply with the voltages that sources give them, perhaps through each other. A
/// node that none reaches has 0 V.
fn rails(elements: &[ElementSpec], nodes: [Unknown; 2]) -> Rails {
    let mut held = HashMap::from([(Unknown::GROUND, 0.0)]);
    loop {
        let before = held.len();
        for element in elements {
            let (ElementKind::VoltageSource(source), &[plus, minus]) =
                (&element.kind, &element.terminals[..])
            else {
                continue;
            };
            let Some(volts) = source.dc else { continue };
            match (held.get(&plus).copied(), held.get(&minus).copied()) {
                (None, Some(low)) => held.insert(plus, low + volts),
                (Some(high), None) => held.insert(minus, high - volts),
                _ => None,
            };
        }
        if held.len() == before || nodes.iter().all(|node| held.contains_key(node)) {
            let given = nodes.map(|node| held.get(&node).copied().unwrap_or(0.0));
            return Rails { nodes, given };
        }
    }
}
