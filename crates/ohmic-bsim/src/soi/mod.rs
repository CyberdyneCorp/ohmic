//! Transistors on an insulator: BSIMSOI 4 and its predecessors.

mod device;
mod instance;
mod law;
mod maths;
mod nodes;
mod v4;
mod web;
mod wiring;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::{Reader, Shared, push, required_card};

use crate::common::{Notes, Told, note_card};
use crate::version::Soi;
use device::Transistor;
use law::Law;

/// Collects the transistors on an insulator of a circuit.
#[derive(Default)]
pub(crate) struct Builder {
    v4: Group<v4::Model>,
}

impl Builder {
    /// Builds one element, whose card asks for `model`.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        model: Soi,
        options: &Options,
        layout: &mut dyn Layout,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        match model {
            Soi::V4 => self.v4.add(spec, options, layout, warnings),
        }
    }

    /// Adds the batches of all elements.
    pub(crate) fn finish(
        self,
        options: &Options,
        batches: &mut Vec<Box<dyn DeviceBatch>>,
    ) -> SimResult<()> {
        push(batches, self.v4.transistors, options)
    }
}

/// The transistors with the model `L`.
struct Group<L: Law> {
    cards: Shared<L::Card>,
    told: Told,
    transistors: Vec<Transistor<L>>,
}

impl<L: Law> Default for Group<L> {
    fn default() -> Self {
        Self { cards: Shared::default(), told: Told::default(), transistors: Vec::new() }
    }
}

impl<L: Law> Group<L> {
    fn add(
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
            L::read(&spec.name, card)
        })?;
        let mut notes = Notes::default();
        let transistor = Transistor::new(spec, card, options, layout, &mut notes)?;
        if is_new {
            let mut reader = Reader::model(&spec.name, source);
            L::parse(&mut reader, &source.kind)?;
            let mut remarks = Vec::new();
            note_card(spec, source, &reader, &mut remarks);
            // Unlike other models these ones heat themselves.
            remarks.retain(|remark| !matches!(remark.parameter.as_str(), "rth0" | "cth0"));
            warnings.append(&mut remarks);
        }
        notes.warn(spec, source, &mut self.told, warnings);
        self.transistors.push(transistor);
        Ok(())
    }
}
