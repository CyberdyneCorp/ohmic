//! BSIM4: `level` 14 or 54, versions 4.0 to 4.8.
//!
//! The equations are those of BSIM4 4.8.3, with the differences of 4.7.0, 4.6.5
//! and 4.5.0 where a card asks for such a version. [`card`] and [`instance`]
//! hold what a netlist gives, [`setup`] works out what follows from size and
//! temperature, and each law of the transistor keeps the constants it needs.
//!
//! Differences from ngspice:
//!
//! - `temp` and `dtemp` of an element work; ngspice ignores both.
//! - With `tnoimod=1` source and drain always have a node for their resistance,
//!   which is 1 mΩ when there is none. ngspice adds it only for `.noise`.
//! - With `diomod=0` the exponentials are straight above an exponent of 100.

mod card;
mod channel;
mod charge;
mod check;
mod device;
mod geometry;
mod instance;
mod junction;
mod laws;
mod maths;
mod mobility;
mod names;
mod nodes;
mod noise;
mod output;
mod oxide;
mod query;
mod resistance;
mod saturation;
mod setup;
mod size;
mod sized;
mod threshold;
mod tunnel;

use std::collections::HashSet;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options};
use ohmic_models::kit::{Shared, note_ignored, push, required_card, terminals};

use crate::common::{Notes, Told};
use crate::version::Bsim4;
use card::Card;
use device::Transistor;
use instance::Instance;

/// Collects the BSIM4 transistors of a circuit.
#[derive(Default)]
pub(crate) struct Builder {
    cards: Shared<Card>,
    seen: HashSet<*const ModelCard>,
    told: Told,
    devices: Vec<Transistor>,
}

impl Builder {
    /// Builds one element, whose card asks for `release`.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        release: Bsim4,
        options: &Options,
        layout: &mut dyn Layout,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        let instance = Instance::read(spec, release)?;
        note_ignored(spec, None, &spec.params, warnings);
        let source = required_card(spec, &["nmos", "pmos"])?;
        let mut notes = Notes::default();
        if self.seen.insert(std::sync::Arc::as_ptr(source)) {
            self.cards
                .get(source, |card| Card::read_first(spec, card, release, warnings, &mut notes))?;
        }
        let card = self.cards.get(source, |card| Card::read(&spec.name, card, release))?;
        let nodes = terminals::<4>(spec)?;
        let device = Transistor::new(spec, nodes, card, instance, options, layout, &mut notes)?;
        notes.warn(spec, source, &mut self.told, warnings);
        self.devices.push(device);
        Ok(())
    }

    /// Adds the batch of all elements, if there are any.
    pub(crate) fn finish(
        self,
        options: &Options,
        batches: &mut Vec<Box<dyn DeviceBatch>>,
    ) -> SimResult<()> {
        push(batches, self.devices, options)
    }
}
