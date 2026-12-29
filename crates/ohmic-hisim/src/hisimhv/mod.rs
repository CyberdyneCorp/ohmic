//! HiSIM_HV 2.2.0, for transistors with a drift region that take high voltages.

mod card;
mod channel;
mod device;
mod doped;
mod evaluation;
mod instance;
mod junction;
mod law;
mod leakage;
mod noise;
mod overlap;
mod parameters;
mod query;
mod series;
mod size;
mod thermal;
mod threshold;
mod wiring;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::{Reader, Shared, push, required_card};

use card::{BY_ELEMENT, Card};
use device::Transistor;
pub(crate) use instance::NUMBERS;

use crate::notes::{Elements, note_card};

/// Collects the transistors of a circuit.
#[derive(Default)]
pub(crate) struct Builder {
    cards: Shared<Card>,
    transistors: Vec<Transistor>,
    elements: Elements<{ BY_ELEMENT.len() }>,
}

impl Builder {
    /// Builds one element.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        options: &Options,
        layout: &mut dyn Layout,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        let source = required_card(spec, &["nmos", "pmos"])?;
        let mut is_new = false;
        let card = self.cards.get(source, |card| {
            is_new = true;
            Card::read(&spec.name, card)
        })?;
        if is_new {
            let mut reader = Reader::model(&spec.name, source);
            Card::parse(&mut reader, source)?;
            note_card(spec, source, &reader, card.remarks(), warnings);
        }
        let transistor = Transistor::new(spec, card, options, layout)?;
        let (on, idle) = (transistor.switches(), transistor.idle_on_element());
        self.elements.add(spec, source, transistor.card(), on, &idle, warnings);
        self.transistors.push(transistor);
        Ok(())
    }

    /// Adds the batch of all elements.
    pub(crate) fn finish(
        self,
        options: &Options,
        batches: &mut Vec<Box<dyn DeviceBatch>>,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        self.elements.finish(BY_ELEMENT, warnings);
        push(batches, self.transistors, options)
    }
}
