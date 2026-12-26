//! BSIM3: `level` 8 or 49, versions 3.2 to 3.3.

mod card;
mod channel;
mod charge;
mod checks;
mod delay;
mod device;
mod diffusion;
mod instance;
mod junction;
mod noise;
mod parameters;
mod size;

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options};
use ohmic_models::kit::{Reader, Shared, push, required_card, terminals};

use crate::common::{Told, note_card};
use crate::version::Bsim3;
use card::Card;
use device::Transistor;

/// Collects the BSIM3 transistors of a circuit.
#[derive(Default)]
pub(crate) struct Builder {
    cards: Shared<Card>,
    seen: HashSet<*const ModelCard>,
    told: Told,
    transistors: Vec<Transistor>,
}

impl Builder {
    /// Builds one element, whose card asks for `release`.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        release: Bsim3,
        options: &Options,
        layout: &mut dyn Layout,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        let source = required_card(spec, &["nmos", "pmos"])?;
        let nodes = terminals::<4>(spec)?;
        let card = self.cards.get(source, |card| Card::read(&spec.name, card, release))?;
        let transistor = Transistor::new(spec, nodes, card, options, layout)?;
        if self.seen.insert(Arc::as_ptr(source)) {
            let mut reader = Reader::model(&spec.name, source);
            Card::parse(&mut reader, &source.kind, release)?;
            note_card(spec, source, &reader, warnings);
        }
        transistor.notes()?.warn(spec, source, &mut self.told, warnings);
        self.transistors.push(transistor);
        Ok(())
    }

    /// Adds the batch of all elements, if there are any.
    pub(crate) fn finish(
        self,
        options: &Options,
        batches: &mut Vec<Box<dyn DeviceBatch>>,
    ) -> SimResult<()> {
        push(batches, self.transistors, options)
    }
}
