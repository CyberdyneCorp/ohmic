//! BSIM1 and BSIM2: `level` 4 and 5.

mod bsim1;
mod bsim2;
mod card;
mod device;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, DeviceBatch, ElementSpec, Layout, Options};
use ohmic_models::kit::{Reader, Shared, push, required_card, terminals};

use crate::common::{Told, note_card};
use crate::version::Early;
use card::Card;
use device::Transistor;

/// Collects the BSIM1 and BSIM2 transistors of a circuit.
#[derive(Default)]
pub(crate) struct Builder {
    cards: Shared<Card>,
    told: Told,
    transistors: Vec<Transistor>,
}

impl Builder {
    /// Builds one element, whose card asks for `model`.
    pub(crate) fn add(
        &mut self,
        spec: &ElementSpec,
        model: Early,
        options: &Options,
        layout: &mut dyn Layout,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<()> {
        let source = required_card(spec, &["nmos", "pmos"])?;
        let nodes = terminals::<4>(spec)?;
        let mut is_new = false;
        let card = self.cards.get(source, |card| {
            is_new = true;
            Card::read(&spec.name, card, model)
        })?;
        if is_new {
            let mut reader = Reader::model(&spec.name, source);
            Card::parse(&mut reader, &source.kind, model)?;
            note_card(spec, source, &reader, warnings);
        }
        card.notes(source).warn(spec, source, &mut self.told, warnings);
        warnings.extend(["temp", "dtemp"].into_iter().filter_map(|name| {
            spec.params.number(name)?;
            Some(BuildWarning {
                instance: spec.name.clone(),
                model: None,
                parameter: name.to_owned(),
                message: format!(
                    "`{name}` only changes the thermal noise: the equations of this level hold \
                     for the temperature of their card"
                ),
            })
        }));
        self.transistors.push(Transistor::new(spec, nodes, card, options, layout)?);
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
