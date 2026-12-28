//! The bipolar transistor model HICUM Level 2, version 2.4.0.
//!
//! The model was developed by Michael Schroter and his team at the universities
//! of Dresden and San Diego. `NOTICE.md` has the copyright notice and terms, and
//! says what was changed.
//!
//! The equations are the Verilog-A file `model/hicum_l2.va`, which
//! [`ohmic_veriloga`] compiles when the first circuit needs them. [`is_hicum`]
//! tells which model cards belong here, and [`build`] makes devices of the
//! elements with such a card.

mod card;

use std::sync::OnceLock;

use card::Names;
use ohmic_base::{SimResult, Unknown};
use ohmic_device::outside::{Allowance, ModelLibrary};
use ohmic_device::{BuildWarning, DeviceBatch, ElementKind, ElementSpec, Layout, Options};
use ohmic_models::kit::device_error;
use ohmic_veriloga::{Models, NoFiles, compile};

pub use card::{NUMBERS, is_hicum};

/// The Verilog-A text of the model.
const SOURCE: &str = include_str!("../model/hicum_l2.va");

/// The model with its names, which all circuits share, or what the compiler said about it.
fn library() -> Result<&'static (Models, Names), &'static String> {
    static LIBRARY: OnceLock<Result<(Models, Names), String>> = OnceLock::new();
    let compiled = LIBRARY.get_or_init(|| {
        let options = ohmic_veriloga::Options::default();
        match compile("hicum_l2.va", SOURCE, &NoFiles, &options) {
            Ok(library) => {
                let names = Names::new(&library);
                Ok((Models::new(library, &options.limits), names))
            }
            Err(failure) => Err(failure.to_string()),
        }
    });
    compiled.as_ref()
}

/// Builds elements whose card [`is_hicum`], and sets their temperature.
///
/// Parameters without an effect add to `warnings`, once for each model card.
pub fn build(
    elements: &[ElementSpec],
    options: &Options,
    layout: &mut dyn Layout,
    allowance: &mut Allowance,
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    let Some(first) = elements.first() else { return Ok(Vec::new()) };
    let (library, names) = library().map_err(|message| device_error(&first.name, message))?;
    let mut cards = card::Cards::default();
    let mut translated = Vec::with_capacity(elements.len());
    for spec in elements {
        translated.push(ElementSpec {
            kind: ElementKind::Outside,
            model: Some(cards.translate(spec, names, warnings)?),
            params: card::element(spec, warnings),
            terminals: with_substrate(&spec.terminals),
            ..spec.clone()
        });
    }
    let batches = library.build(&translated, options, layout, allowance)?;
    warnings.extend(library.remarks(&translated));
    Ok(batches)
}

/// The nodes of a transistor, where a substrate that is not given is ground.
fn with_substrate(terminals: &[Unknown]) -> Vec<Unknown> {
    let mut terminals = terminals.to_vec();
    if terminals.len() == 3 {
        terminals.push(Unknown::GROUND);
    }
    terminals
}
