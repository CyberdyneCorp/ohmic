//! HiSIM2 2.8.0, for transistors in bulk silicon.

mod card;
mod channel;
mod device;
mod doped;
mod evaluation;
mod instance;
mod isolation;
mod junction;
mod law;
mod leakage;
mod noise;
mod overlap;
mod parameters;
mod potential;
mod query;
mod size;
mod thermal;
mod threshold;
mod voltages;
mod wiring;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options};
use ohmic_models::kit::{Reader, Shared, note_ignored, push, required_card};

use card::Card;
use device::Transistor;
pub(crate) use instance::NUMBERS;

/// Collects the transistors of a circuit.
#[derive(Default)]
pub(crate) struct Builder {
    cards: Shared<Card>,
    transistors: Vec<Transistor>,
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
            note_card(spec, source, card.idle(), warnings)?;
        }
        self.transistors.push(Transistor::new(spec, card, options, layout)?);
        Ok(())
    }

    /// Adds the batch of all elements.
    pub(crate) fn finish(
        self,
        options: &Options,
        batches: &mut Vec<Box<dyn DeviceBatch>>,
    ) -> SimResult<()> {
        push(batches, self.transistors, options)
    }
}

/// Adds the warnings about one card: parameters that the model does not have, and
/// those without an effect.
fn note_card(
    spec: &ElementSpec,
    card: &ModelCard,
    idle: &[(&'static str, &'static str)],
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<()> {
    let mut reader = Reader::model(&spec.name, card);
    Card::parse(&mut reader, card)?;
    note_ignored(spec, Some(&card.name), &card.params, warnings);
    let mut add = |name: &str, message: String| {
        warnings.push(BuildWarning {
            instance: spec.name.clone(),
            model: Some(card.name.clone()),
            parameter: name.to_owned(),
            message,
        });
    };
    for name in reader.leftover() {
        add(name, format!("`{name}` has no effect: the model has no such parameter"));
    }
    for (name, why) in idle {
        add(name, format!("`{name}` has no effect: {why}"));
    }
    Ok(())
}
