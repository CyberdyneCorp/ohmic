//! Turns the card and the parameters of a transistor into those of the Verilog-A module.

use std::sync::Arc;

use ohmic_base::SimResult;
use ohmic_device::{BuildWarning, ElementSpec, ModelCard, ParamSet, ParamValue};
use ohmic_models::is_informational;
use ohmic_models::kit::{device_error, required_card};
use ohmic_veriloga::Library;

/// The level of the model in ngspice.
const LEVEL: f64 = 8.0;

/// The release that the equations are of, as cards write it.
const VERSION: f64 = 2.4;

/// The parameters that an element may give, each one number.
pub const NUMBERS: &[&str] = &["area", "m", "icvbe", "icvce", "temp", "dtemp", "dt"];

/// Whether the card of a bipolar transistor is for this model.
#[must_use]
pub fn is_hicum(card: &ModelCard) -> bool {
    matches!(card.kind.as_str(), "npn" | "pnp") && card.params.number("level") == Some(LEVEL)
}

/// The names of the module, in lower case.
#[derive(Debug)]
pub(crate) struct Names {
    module: String,
    parameters: Vec<String>,
}

impl Names {
    pub(crate) fn new(library: &Library) -> Self {
        let modules = || library.modules.iter();
        let parameters = modules().flat_map(|module| &module.parameters);
        let names = parameters.flat_map(|parameter| {
            std::iter::once(&parameter.name)
                .chain(&parameter.aliases)
                .map(|name| name.to_lowercase())
        });
        Self {
            module: modules().map(|module| module.name.to_lowercase()).collect(),
            parameters: names.collect(),
        }
    }
}

/// The cards of a circuit that were translated already.
#[derive(Default)]
pub(crate) struct Cards(Vec<(Arc<ModelCard>, Arc<ModelCard>)>);

impl Cards {
    /// The card for the module, which elements with the same card share.
    pub(crate) fn translate(
        &mut self,
        spec: &ElementSpec,
        names: &Names,
        warnings: &mut Vec<BuildWarning>,
    ) -> SimResult<Arc<ModelCard>> {
        required_card(spec, &["npn", "pnp"])?;
        let Some(card) = &spec.model else {
            return Err(device_error(&spec.name, "a bipolar transistor needs a model"));
        };
        if let Some((_, known)) = self.0.iter().find(|(known, _)| Arc::ptr_eq(known, card)) {
            return Ok(Arc::clone(known));
        }
        let translated = Arc::new(translate(spec, card, names, warnings));
        self.0.push((Arc::clone(card), Arc::clone(&translated)));
        Ok(translated)
    }
}

fn translate(
    spec: &ElementSpec,
    card: &ModelCard,
    names: &Names,
    warnings: &mut Vec<BuildWarning>,
) -> ModelCard {
    let mut params = ParamSet::default();
    let polarity = if card.kind == "pnp" { -1.0 } else { 1.0 };
    params.set("type", ParamValue::Number(polarity));
    let mut warn = |name: &str, message: &str| {
        warnings.push(BuildWarning {
            instance: spec.name.clone(),
            model: Some(card.name.clone()),
            parameter: name.to_owned(),
            message: format!("`{name}` {message}"),
        });
    };
    for (name, value) in card.params.iter() {
        match name {
            "level" => {}
            "type" => warn(name, "has no effect: `npn` or `pnp` says it"),
            "version" if is_version(value) => {}
            "version" => warn(name, "has no effect: the equations are those of version 2.4.0"),
            // Its temperature belongs to the element, as in ngspice.
            _ if name != "dt" && names.parameters.iter().any(|known| known == name) => {
                params.set(name, value.clone());
            }
            _ if name.ends_with("_max") => warn(
                name,
                "has no effect: only some ratings are checked, and only with `.option warn=1` or `.ratings`",
            ),
            _ if is_informational(name) => {
                warn(name, "has no effect: it describes the part and not the model")
            }
            _ => warn(name, "has no effect: the model has no such parameter"),
        }
    }
    ModelCard { name: card.name.clone(), kind: names.module.clone(), params, bin: card.bin }
}

/// Whether this is how cards write version 2.4.0.
fn is_version(value: &ParamValue) -> bool {
    match value {
        ParamValue::Number(number) => *number == VERSION,
        ParamValue::Text(text) => matches!(text.as_str(), "2.4" | "2.40" | "2.4.0"),
        _ => false,
    }
}

/// The parameters of an element for the module. The model has no area, because its cards are
/// for one size, so `area` transistors in parallel take its place.
pub(crate) fn element(spec: &ElementSpec, warnings: &mut Vec<BuildWarning>) -> ParamSet {
    let mut params = ParamSet::default();
    let mut warn = |name: &str, message: &str| {
        warnings.push(BuildWarning {
            instance: spec.name.clone(),
            model: None,
            parameter: name.to_owned(),
            message: format!("`{name}` {message}"),
        });
    };
    for (name, value) in spec.params.iter() {
        match name {
            "off" | "ic" | "icvbe" | "icvce" => {
                warn(name, "has no effect: HICUM does not use initial voltages")
            }
            "area" => {}
            _ => params.set(name, value.clone()),
        }
    }
    if let Some(area) = spec.params.number("area").filter(|area| *area != 1.0) {
        warn("area", "counts as a number of parallel transistors, like `m`: HICUM has no area");
        let copies = params.number("m").unwrap_or(1.0);
        params.set("m", ParamValue::Number(area * copies));
    }
    params
}
