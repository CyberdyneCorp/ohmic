//! Physical simulation of semiconductor devices.
//!
//! A `.model` of the type `numd` describes a diode or a resistor by its mesh, its
//! doping and its material, in the format of CIDER. The equations of its inside are
//! solved with those of the circuit. `DESIGN.md` has the equations, the decisions
//! and what is still missing.
//!
//! The crate lies above [`ohmic_models`]. [`KINDS`] are the types of model cards
//! that belong here, [`check`] reads one such card, and [`build`] makes devices.

mod card;
mod description;
mod doping;
mod field;
mod flux;
mod material;
mod mesh;
mod mobility;
mod names;
mod numd;
mod solve;
mod spacing;
mod structure;

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::{
    Batch, BuildWarning, DeviceBatch, ElementSpec, Layout, ModelCard, Options, ParamValue,
};
use ohmic_models::kit::{device_error, required_card};

use card::Card;
use description::Description;
use names::FILE_NUMBERS;
use numd::Numd;

/// The types of model cards with a physical description.
pub const KINDS: [&str; 3] = ["numd", "nbjt", "numos"];

/// Whether elements with this card belong here.
#[must_use]
pub fn is_numerical(card: &ModelCard) -> bool {
    KINDS.contains(&card.kind.as_str())
}

/// Something wrong with a card of a description, or worth to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Which card it is about, counted from 0; `None` for the whole model.
    pub card: Option<usize>,
    /// One sentence.
    pub message: String,
}

/// The file that a card of a description takes numbers from. Text that is no card has none.
#[must_use]
pub fn file_of(card: &str) -> Option<String> {
    Card::parse(card).ok().filter(|card| card.name() == "doping")?.word("infile")
}

/// The card with the numbers of that file.
#[must_use]
pub fn with_file(card: &str, numbers: &[f64]) -> String {
    let numbers: Vec<String> = numbers.iter().map(|number| format!("{number:e}")).collect();
    format!("{card} {FILE_NUMBERS} {}", numbers.join(" "))
}

/// Reads a card with a physical description. Every parameter whose value is a text is
/// one card of it, in order. Returns what has no effect.
pub fn check(card: &ModelCard) -> Result<Vec<Problem>, Problem> {
    read(card).map(|(_, remarks)| remarks)
}

fn read(card: &ModelCard) -> Result<(Description, Vec<Problem>), Problem> {
    let whole = |message: String| Problem { card: None, message };
    if card.kind != "numd" {
        return Err(whole(format!(
            "numerical models of the type `{}` are not supported yet",
            card.kind
        )));
    }
    if let Some(level) = card.params.number("level").filter(|level| *level != 1.0) {
        return Err(whole(format!(
            "`level` = {level} is not supported yet; a `numd` has one dimension, which is level 1"
        )));
    }
    let texts = card.params.iter().filter_map(|(_, value)| match value {
        ParamValue::Text(text) => Some(text.as_str()),
        _ => None,
    });
    Description::read(texts)
}

/// Builds elements whose card [`is_numerical`], and sets their temperature.
///
/// Their inner unknowns are hidden. What is created after them is hidden, too, so
/// that they have to be the last devices of a circuit.
pub fn build(
    elements: &[ElementSpec],
    options: &Options,
    layout: &mut dyn Layout,
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    if elements.is_empty() {
        return Ok(Vec::new());
    }
    layout.hide_the_rest();
    let mut known: HashMap<*const ModelCard, Arc<Description>> = HashMap::new();
    let mut devices = Vec::with_capacity(elements.len());
    for spec in elements {
        layout.begin_device();
        let card = required_card(spec, &KINDS)?;
        let description = if let Some(description) = known.get(&Arc::as_ptr(card)) {
            Arc::clone(description)
        } else {
            let fail = |problem: Problem| {
                device_error(&spec.name, format!("model `{}`: {}", card.name, problem.message))
            };
            let (description, _) = read(card).map_err(fail)?;
            let description = Arc::new(description);
            known.insert(Arc::as_ptr(card), Arc::clone(&description));
            description
        };
        if spec.params.get("off").is_some() {
            warnings.push(BuildWarning {
                instance: spec.name.clone(),
                model: None,
                parameter: "off".to_owned(),
                message: "`off` has no effect: a numerical device always starts at equilibrium"
                    .to_owned(),
            });
        }
        devices.push(Numd::new(spec, description, options, layout)?);
    }
    Ok(vec![Box::new(Batch(devices))])
}
