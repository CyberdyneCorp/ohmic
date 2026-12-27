//! From memories and logic arrays of `PSpice` to the digital network.

use std::sync::Arc;

use ohmic_base::SimResult;

use super::Builder;
use super::digital::MOST_MEMORY;
use super::primitive::{Common, Placed};
use crate::logic::Level;
use crate::model::{Cells, Function, Model};
use crate::params::{Reader, device_error};
use crate::primitive::{
    Array, Checks, Drive, Logic, LogicOutput, Rules, Step, Store, Wire, gate_delays, limits,
    memory_delays, memory_limits,
};

/// Where the connections of a logic array are in a file. The compiler of the
/// netlist has used them.
const PLACES: [&str; 4] = ["offset", "compoffset", "inscale", "outscale"];

impl Builder<'_> {
    /// Keeps the bits of all memories and logic arrays within bounds.
    fn count_memory(&mut self, name: &str, bits: usize) -> SimResult<()> {
        self.memory_bits += bits;
        if self.memory_bits <= MOST_MEMORY {
            return Ok(());
        }
        let message =
            format!("all memories and logic arrays together have up to {MOST_MEMORY} bits");
        Err(device_error(name, message))
    }

    /// One digital device for a `ROM` or `RAM`, and one for its limits.
    pub(super) fn memory(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (lines, is_writable, drive): (usize, bool, Drive),
        (reader, rules): (&mut Reader<'_>, Rules<'_>),
    ) -> SimResult<()> {
        let device = placed.device;
        let width = placed.outputs.len();
        self.count_memory(&device.name, width << lines)?;
        let switching = memory_delays(reader, rules, is_writable)?;
        let outputs = (0..width)
            .map(|output| switching(placed.load(common, output), placed.io.narrowest))
            .collect();
        let contents = match &device.contents {
            Some(levels) => Cells::of(levels),
            None => Cells::new(width << lines, Level::Unknown),
        };
        let store = Store { lines, is_writable, contents: Arc::new(contents), drive, outputs };
        let model = Model::Store(Arc::new(store));
        self.place(model, placed.inputs.clone(), &placed.outputs, common);
        if is_writable {
            let most = common.options.violations;
            let checks = limits(&memory_limits(reader, rules)?, lines, width, most);
            if !checks.is_empty() {
                let nodes = self.names_of_inputs(placed);
                let name = device.name.clone();
                let checks = Checks { name, nodes, tests: Vec::new(), checks };
                self.place(Model::Checks(Arc::new(checks)), placed.inputs.clone(), &[], common);
            }
        }
        Ok(())
    }

    /// One digital device for each output of a logic array, with only the inputs
    /// that are connected.
    pub(super) fn array(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (array, drive): (Array, Drive),
        (reader, rules): (&mut Reader<'_>, Rules<'_>),
    ) -> SimResult<()> {
        reader.know(&PLACES);
        let switching = gate_delays(reader, rules, false)?;
        let columns = 1 + usize::from(array.has_complements);
        let row = columns * array.inputs;
        self.count_memory(&placed.device.name, row * array.outputs)?;
        for (index, output) in placed.outputs.iter().enumerate() {
            let own =
                placed.device.contents.as_ref().map(|contents| &contents[index * row..][..row]);
            let own = own.unwrap_or_default().chunks(columns).zip(&placed.inputs);
            let (steps, nodes) = connected(own, &array);
            let source = Wire::Step(steps.len() - 1);
            let switching = switching(placed.load(common, index), placed.io.narrowest);
            let outputs = vec![LogicOutput { source, drive, switching }];
            let logic = Logic { steps, outputs, enable: None };
            self.place(Model::Logic(Arc::new(logic)), nodes, &[*output], common);
        }
        Ok(())
    }
}

/// The gate for the inputs that are connected to an output, the last step, and
/// these inputs. Each comes with the connections of itself and its complement.
fn connected<'a>(
    inputs: impl Iterator<Item = (&'a [Level], &'a usize)>,
    array: &Array,
) -> (Vec<Step>, Vec<usize>) {
    let (mut steps, mut nodes, mut operands) = (Vec::new(), Vec::new(), Vec::new());
    for (connections, &node) in inputs {
        let input = Wire::Input(nodes.len());
        if !connections.contains(&Level::One) {
            continue;
        }
        nodes.push(node);
        if connections[0] == Level::One {
            operands.push(input);
        }
        if connections.get(1) == Some(&Level::One) {
            operands.push(Wire::Step(steps.len()));
            steps.push(Step { function: Function::Or, inverted: true, operands: vec![input] });
        }
    }
    steps.push(Step { function: array.function, inverted: array.inverted, operands });
    (steps, nodes)
}
