//! Physical simulation of semiconductor devices.
//!
//! A `.model` of the type `numd` describes a diode or a resistor, one of the type `nbjt` a
//! bipolar transistor, and one of the type `numos` a MOSFET, by its mesh, its doping and its materials, in the format of
//! CIDER, in one or in two dimensions. The equations of its inside are solved with those of
//! the circuit. `DESIGN.md` has the equations, the decisions
//! and what is still missing.
//!
//! The crate lies above [`ohmic_models`]. [`KINDS`] are the types of model cards
//! that belong here, [`check`] reads one such card, and [`build`] makes devices.

mod card;
mod description;
mod device;
mod doping;
mod field;
mod flux;
mod local;
mod material;
mod mesh;
mod mobility;
mod names;
mod plane;
mod regions;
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
use description::{Description, Shape};
use device::Device;
use names::FILE_NUMBERS;
use plane::{Kind, Section};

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

/// Parameters of elements that change nothing, and why.
const WITHOUT_EFFECT: [(&str, &str); 2] = [
    ("off", "a numerical device always starts at equilibrium"),
    ("l", "the mesh of the model has the length of the channel"),
];

/// A device that a card describes.
#[derive(Clone)]
enum Reading {
    Line(Shape, Arc<Description>),
    Plane(Kind, Arc<Section>),
}

/// Returns also what has no effect.
fn read(card: &ModelCard) -> Result<(Reading, Vec<Problem>), Problem> {
    let whole = |message: String| Problem { card: None, message };
    let (shape, kind) = match card.kind.as_str() {
        "numd" => (Some(Shape::Diode), Kind::Diode),
        "nbjt" => (Some(Shape::Transistor), Kind::Transistor),
        _ => (None, Kind::FieldEffect),
    };
    let texts = card.params.iter().filter_map(|(_, value)| match value {
        ParamValue::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let level = card.params.number("level").unwrap_or(1.0);
    // A MOSFET always has two dimensions. As in ngspice, its level is of no interest.
    if let Some(shape) = shape.filter(|_| level == 1.0) {
        let (description, remarks) = Description::read(shape, texts)?;
        Ok((Reading::Line(shape, Arc::new(description)), remarks))
    } else if shape.is_none() || level == 2.0 {
        let (section, remarks) = Section::read(kind.contacts(), texts)?;
        Ok((Reading::Plane(kind, Arc::new(section)), remarks))
    } else {
        Err(whole(format!(
            "`level` = {level} is not supported; a `{}` has level 1 for one dimension or 2 for two",
            card.kind
        )))
    }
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
    let mut known: HashMap<*const ModelCard, Reading> = HashMap::new();
    let (mut lines, mut planes) = (Vec::new(), Vec::new());
    for spec in elements {
        layout.begin_device();
        let card = required_card(spec, &KINDS)?;
        let reading = if let Some(known) = known.get(&Arc::as_ptr(card)) {
            known.clone()
        } else {
            let fail = |problem: Problem| {
                device_error(&spec.name, format!("model `{}`: {}", card.name, problem.message))
            };
            let (reading, _) = read(card).map_err(fail)?;
            known.insert(Arc::as_ptr(card), reading.clone());
            reading
        };
        for (name, reason) in WITHOUT_EFFECT {
            if spec.params.get(name).is_some() {
                warnings.push(BuildWarning {
                    instance: spec.name.clone(),
                    model: None,
                    parameter: name.to_owned(),
                    message: format!("`{name}` has no effect: {reason}"),
                });
            }
        }
        match reading {
            Reading::Line(shape, description) => {
                lines.push(Device::new(spec, shape, description, options, layout)?);
            }
            Reading::Plane(kind, section) => {
                planes.push(plane::Device::new(spec, kind, section, options, layout)?);
            }
        }
    }
    let mut batches: Vec<Box<dyn DeviceBatch>> = Vec::new();
    if !lines.is_empty() {
        batches.push(Box::new(Batch(lines)));
    }
    if !planes.is_empty() {
        batches.push(Box::new(Batch(planes)));
    }
    Ok(batches)
}
