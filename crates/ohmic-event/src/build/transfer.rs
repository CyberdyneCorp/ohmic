//! From the transfer gates of `PSpice` to switches of the digital network.

use std::sync::Arc;

use super::Builder;
use super::primitive::{Common, Placed};
use crate::kernel::Input;
use crate::logic::{Level, State};
use crate::model::Model;
use crate::params::SHORTEST;
use crate::primitive::{Drive, Load, Logic, LogicOutput, Wire, constant};
use crate::switch::Switch;

impl Builder<'_> {
    /// `NBTG` and `PBTG`: joins two nodes while the gate has the level `closed`.
    pub(super) fn transfer_gate(
        &mut self,
        placed: &Placed<'_>,
        common: &Common<'_>,
        (closed, drive): (Level, Drive),
    ) {
        let gate = placed.inputs[0];
        let [first, second] = [placed.outputs[0], placed.outputs[1]];
        if first == second || common.open.contains(&first) || common.open.contains(&second) {
            return;
        }
        let is_constant = |node: usize| common.constants.contains(&node);
        let (mut inputs, output, enable) = match (is_constant(first), is_constant(second)) {
            (true, true) => return,
            // Nothing changes a constant, so this is a buffer that can be off. The
            // constant nodes would join all others if they were part of the network.
            (true, false) => (vec![(first, false)], second, Some(1)),
            (false, true) => (vec![(second, false)], first, Some(1)),
            (false, false) => {
                let control = self.hidden_node(gate);
                self.digital.kernel.add_switch(Switch {
                    control,
                    ends: [first, second],
                    most: drive,
                });
                (Vec::new(), control, None)
            }
        };
        inputs.push((gate, closed == Level::Zero));
        let switching = constant(SHORTEST, Load::default(), None);
        let outputs = vec![LogicOutput { source: Wire::Input(0), drive, switching }];
        let model = Model::Logic(Arc::new(Logic { steps: Vec::new(), outputs, enable }));
        let kernel = &mut self.digital.kernel;
        let inputs = inputs.into_iter().map(|(node, inverted)| Some(Input { node, inverted }));
        let driver = kernel.add_fresh_driver(output, State::UNKNOWN);
        kernel.add_instance(model, inputs.collect(), vec![Some(driver)]);
    }

    /// Adds a digital node that no result shows. Messages name the node `shown` in
    /// its place.
    fn hidden_node(&mut self, shown: usize) -> usize {
        self.digital.hidden.push(shown);
        self.digital.kernel.add_node(State::FLOATING)
    }
}
