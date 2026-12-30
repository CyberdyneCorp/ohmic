//! From element descriptions to batches of devices.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    Batch, BuildWarning, DeviceBatch, DeviceModel, ElementKind, ElementSpec, Layout, ModelCard,
    Options, ParamSet, ParamValue,
};

use crate::behavioral::{Behavioral, Gives};
use crate::bjt::{self, Bjt, BjtCard};
use crate::controlled::{Control, Controlled};
use crate::diode::{self, Diode, DiodeCard, WarmDiode};
use crate::gasfet::{self, Gasfet, GasfetCard};
use crate::igbt::{self, Igbt, IgbtCard};
use crate::jfet::{self, Jfet, JfetCard};
use crate::laplace::Laplace;
use crate::memory::Memory;
use crate::mesfet::{self, Mesfet, MesfetCard};
use crate::mosfet::{self, MosCard, Mosfet};
use crate::params::{Reader, check_kind, device_error, forbid_card, required_card, why_ignored};
use crate::parker::{self, Parker, ParkerCard, is_parker};
use crate::resistor::{self, Resistor, ResistorModel};
use crate::response::Response;
use crate::smooth_switch::{self, SmoothSwitch};
use crate::source::Source;
use crate::storage::{Capacitor, CapacitorModel, Coupling, Inductor};
use crate::switch::Switch;
use crate::tune::Written;
use crate::unified::{self, Unified, UnifiedCard, is_unified};
use crate::vbic::{self, Vbic, VbicCard, is_vbic};
use crate::vdmos::{self, Terminals, Vdmos, VdmosCard};

/// Builds every element, grouped by model, and sets its temperature.
///
/// The order of the elements within a group, and the order in which they
/// reserve equations, is that of `elements`. Element parameters and model
/// parameters that are unknown or not supported are errors that name the element.
/// Those that cannot change the result, such as ratings, add to `warnings`, once
/// for each model card.
pub fn build(
    elements: &[ElementSpec],
    options: &Options,
    layout: &mut dyn Layout,
    warnings: &mut Vec<BuildWarning>,
) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
    let mut builder = Builder { elements, options, layout, cards: Cards::default() };
    let mut devices = Devices::default();
    let mut seen: HashSet<*const ModelCard> = HashSet::new();
    for spec in elements {
        builder.add(spec, &mut devices)?;
        note_ignored(spec, None, &spec.params, warnings);
        if let Some(card) = spec.model.as_ref().filter(|card| seen.insert(Arc::as_ptr(card))) {
            note_ignored(spec, Some(&card.name), &card.params, warnings);
        }
    }
    devices.finish(options)
}

/// The capacitance or inductance that an element has in the simulation: with its
/// model, temperature, scale and multiplier. Other elements have none.
///
/// `scratch` must know the nodes of the element. It gets entries that nobody uses.
pub fn storage_size(
    element: &ElementSpec,
    options: &Options,
    scratch: &mut dyn Layout,
) -> SimResult<Option<f64>> {
    let elements = std::slice::from_ref(element);
    let mut builder = Builder { elements, options, layout: scratch, cards: Cards::default() };
    match element.kind {
        ElementKind::Capacitor { value } => {
            let mut capacitor = builder.capacitor(element, value)?;
            capacitor.set_temperature(options)?;
            Ok(Some(capacitor.farads()))
        }
        ElementKind::Inductor { value } => {
            let mut inductor = Inductor::new(element, terminals(element)?, value, scratch)?;
            inductor.set_temperature(options)?;
            Ok(Some(inductor.henries()))
        }
        _ => Ok(None),
    }
}

/// Warns about the parameters among `params` that have no effect.
pub fn note_ignored(
    spec: &ElementSpec,
    model: Option<&String>,
    params: &ParamSet,
    warnings: &mut Vec<BuildWarning>,
) {
    for (name, _) in params.iter() {
        let by_card = || {
            let card = spec.model.as_ref()?;
            match (&spec.kind, model) {
                (ElementKind::Diode, None) => diode::why_ignored(card, params, name),
                (ElementKind::Diode, Some(_)) => diode::why_ignored_on_card(card, name),
                (ElementKind::Bjt, Some(_)) if is_vbic(card) => vbic::why_ignored(spec, card, name),
                (ElementKind::Bjt, Some(_)) => bjt::why_ignored(card, name),
                (ElementKind::Jfet, Some(_)) if is_parker(card) => parker::why_ignored(card, name),
                (ElementKind::Jfet, Some(_)) => jfet::why_ignored(name),
                (ElementKind::Mosfet, Some(_)) if is_vdmos(spec) => vdmos::why_ignored(card, name),
                (ElementKind::Mosfet, Some(_)) => mosfet::why_ignored(card, name),
                (ElementKind::Mesfet, Some(_)) if is_unified(card) => {
                    unified::why_ignored(card, name)
                }
                (ElementKind::Mesfet, Some(_)) => mesfet::why_ignored(name),
                (ElementKind::Gasfet, Some(_)) => gasfet::why_ignored(card, name),
                (ElementKind::Igbt, Some(_)) => igbt::why_ignored(name),
                (ElementKind::Resistor { .. }, Some(_)) => resistor::why_ignored(name),
                _ => None,
            }
        };
        let is_heated = matches!(spec.kind, ElementKind::Diode) && spec.terminals.len() == 3;
        if is_heated && matches!(name, "rth0" | "cth0") {
            continue;
        }
        let Some(reason) = by_card().or_else(|| why_ignored(name)) else { continue };
        warnings.push(BuildWarning {
            instance: spec.name.clone(),
            model: model.cloned(),
            parameter: name.to_owned(),
            message: format!("`{name}` has no effect: {reason}"),
        });
    }
}

/// [`note_ignored`] for a card that `reader` has read. What it was asked for has an
/// effect: some models heat themselves.
pub fn note_unread(
    spec: &ElementSpec,
    card: &ModelCard,
    reader: &Reader<'_>,
    warnings: &mut Vec<BuildWarning>,
) {
    let mut ignored = Vec::new();
    note_ignored(spec, Some(&card.name), &card.params, &mut ignored);
    warnings.extend(ignored.into_iter().filter(|note| !reader.was_asked_for(&note.parameter)));
}

/// Whether the element names a model of a vertical power MOSFET.
fn is_vdmos(spec: &ElementSpec) -> bool {
    spec.model.as_ref().is_some_and(|card| vdmos::KINDS.contains(&card.kind.as_str()))
}

/// A card and its parsed form.
type Parsed<T> = (Arc<ModelCard>, Arc<T>);

/// Parsed models, shared by the elements whose cards are equal but for the name.
///
/// In a foundry library every transistor is a subcircuit with cards of its own.
/// Reading one takes much longer than telling that it is the same again.
pub struct Shared<T> {
    by_card: HashMap<*const ModelCard, Arc<T>>,
    /// Cards by a hash of what they hold.
    by_content: HashMap<u64, Vec<Parsed<T>>>,
}

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self { by_card: HashMap::new(), by_content: HashMap::new() }
    }
}

impl<T> Shared<T> {
    /// The parsed form of `card`, which `read` makes the first time.
    pub fn get(
        &mut self,
        card: &Arc<ModelCard>,
        read: impl FnOnce(&ModelCard) -> SimResult<T>,
    ) -> SimResult<Written<T>> {
        let key = Arc::as_ptr(card);
        if let Some(parsed) = self.by_card.get(&key) {
            return Ok(Written::new(Arc::clone(parsed), Arc::clone(card)));
        }
        let alike = self.by_content.entry(content_hash(card)).or_default();
        let known = alike.iter().find(|(known, _)| {
            (&known.kind, &known.params, known.bin) == (&card.kind, &card.params, card.bin)
        });
        let parsed = match known {
            Some((_, parsed)) => Arc::clone(parsed),
            None => {
                let parsed = Arc::new(read(card)?);
                alike.push((Arc::clone(card), Arc::clone(&parsed)));
                parsed
            }
        };
        self.by_card.insert(key, Arc::clone(&parsed));
        Ok(Written::new(parsed, Arc::clone(card)))
    }
}

/// The same number for cards with the same type and parameters.
fn content_hash(card: &ModelCard) -> u64 {
    let mut hasher = DefaultHasher::new();
    card.kind.hash(&mut hasher);
    for (name, value) in card.params.iter() {
        name.hash(&mut hasher);
        if let ParamValue::Number(value) = value {
            // Zero equals negative zero, which has other bits.
            (value + 0.0).to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

#[derive(Default)]
struct Cards {
    resistors: Shared<ResistorModel>,
    capacitors: Shared<CapacitorModel>,
    diodes: Shared<DiodeCard>,
    bjts: Shared<BjtCard>,
    vbics: Shared<VbicCard>,
    jfets: Shared<JfetCard>,
    parkers: Shared<ParkerCard>,
    mesfets: Shared<MesfetCard>,
    unified: Shared<UnifiedCard>,
    gasfets: Shared<GasfetCard>,
    igbts: Shared<IgbtCard>,
    mosfets: Shared<MosCard>,
    vdmos: Shared<VdmosCard>,
}

/// The devices built so far, by type.
#[derive(Default)]
struct Devices {
    resistors: Vec<Resistor>,
    capacitors: Vec<Capacitor>,
    inductors: Vec<Inductor>,
    couplings: Vec<Coupling>,
    sources: Vec<Source>,
    controlled: Vec<Controlled>,
    behavioral: Vec<Behavioral>,
    laplace: Vec<Laplace>,
    memories: Vec<Memory>,
    responses: Vec<Response>,
    switches: Vec<Switch>,
    smooth_switches: Vec<SmoothSwitch>,
    diodes: Vec<Diode>,
    warm_diodes: Vec<WarmDiode>,
    bjts: Vec<Bjt>,
    vbics: Vec<Vbic>,
    jfets: Vec<Jfet>,
    parkers: Vec<Parker>,
    mesfets: Vec<Mesfet>,
    unified: Vec<Unified>,
    gasfets: Vec<Gasfet>,
    igbts: Vec<Igbt>,
    mosfets: Vec<Mosfet>,
    vdmos: Vec<Vdmos>,
}

impl Devices {
    fn finish(self, options: &Options) -> SimResult<Vec<Box<dyn DeviceBatch>>> {
        let mut batches = Vec::new();
        push(&mut batches, self.resistors, options)?;
        push(&mut batches, self.capacitors, options)?;
        push(&mut batches, self.inductors, options)?;
        push(&mut batches, self.couplings, options)?;
        push(&mut batches, self.sources, options)?;
        push(&mut batches, self.controlled, options)?;
        push(&mut batches, self.behavioral, options)?;
        push(&mut batches, self.laplace, options)?;
        push(&mut batches, self.memories, options)?;
        push(&mut batches, self.responses, options)?;
        push(&mut batches, self.switches, options)?;
        push(&mut batches, self.smooth_switches, options)?;
        push(&mut batches, self.diodes, options)?;
        push(&mut batches, self.warm_diodes, options)?;
        push(&mut batches, self.bjts, options)?;
        push(&mut batches, self.vbics, options)?;
        push(&mut batches, self.jfets, options)?;
        push(&mut batches, self.parkers, options)?;
        push(&mut batches, self.mesfets, options)?;
        push(&mut batches, self.unified, options)?;
        push(&mut batches, self.gasfets, options)?;
        push(&mut batches, self.igbts, options)?;
        push(&mut batches, self.mosfets, options)?;
        push(&mut batches, self.vdmos, options)?;
        Ok(batches)
    }
}

/// Sets the temperature of `devices` and appends them, unless there are none.
pub fn push<M: DeviceModel>(
    batches: &mut Vec<Box<dyn DeviceBatch>>,
    mut devices: Vec<M>,
    options: &Options,
) -> SimResult<()> {
    for device in &mut devices {
        device.set_temperature(options)?;
    }
    if !devices.is_empty() {
        // They stay for the whole simulation, and their number no longer grows.
        devices.shrink_to_fit();
        batches.push(Box::new(Batch(devices)));
    }
    Ok(())
}

/// The first `N` terminals of `spec`, which must have no others.
pub fn terminals<const N: usize>(spec: &ElementSpec) -> SimResult<[Unknown; N]> {
    <[Unknown; N]>::try_from(spec.terminals.as_slice()).map_err(|_| {
        let message = format!("this element has {N} terminals, not {}", spec.terminals.len());
        device_error(&spec.name, message)
    })
}

struct Builder<'a> {
    elements: &'a [ElementSpec],
    options: &'a Options,
    layout: &'a mut dyn Layout,
    cards: Cards,
}

impl Builder<'_> {
    fn add(&mut self, spec: &ElementSpec, devices: &mut Devices) -> SimResult<()> {
        self.layout.begin_device();
        match &spec.kind {
            ElementKind::Resistor { value } => devices.resistors.push(self.resistor(spec, *value)?),
            ElementKind::Capacitor { value } => {
                devices.capacitors.push(self.capacitor(spec, *value)?);
            }
            ElementKind::Inductor { value } => {
                devices.inductors.push(Inductor::new(spec, terminals(spec)?, *value, self.layout)?);
            }
            ElementKind::Coupling { branches, mutual } => {
                forbid_card(spec)?;
                let coupling = Coupling::new(spec, *branches, *mutual, self.elements, self.layout)?;
                devices.couplings.push(coupling);
            }
            ElementKind::VoltageSwitch { control } => {
                self.switch(spec, Control::Voltage(*control), devices)?;
            }
            ElementKind::CurrentSwitch { control } => {
                self.switch(spec, Control::Current(*control), devices)?;
            }
            ElementKind::Derivative(input) => {
                let [result] = terminals(spec)?;
                devices.memories.push(Memory::new(spec, result, input, None, self.layout)?);
            }
            ElementKind::Integral { input, initial } => {
                let ([result], initial) = (terminals(spec)?, Some(*initial));
                devices.memories.push(Memory::new(spec, result, input, initial, self.layout)?);
            }
            ElementKind::Diode => self.diode(spec, devices)?,
            ElementKind::Bjt if spec.model.as_deref().is_some_and(is_vbic) => {
                devices.vbics.push(self.vbic(spec)?);
            }
            ElementKind::Bjt => devices.bjts.push(self.bjt(spec)?),
            ElementKind::Jfet | ElementKind::Gasfet
                if spec.model.as_deref().is_some_and(is_parker) =>
            {
                devices.parkers.push(self.parker(spec)?);
            }
            ElementKind::Jfet => devices.jfets.push(self.jfet(spec)?),
            ElementKind::Mesfet if spec.model.as_deref().is_some_and(is_unified) => {
                devices.unified.push(self.unified(spec)?);
            }
            ElementKind::Mesfet => devices.mesfets.push(self.mesfet(spec)?),
            ElementKind::Gasfet => devices.gasfets.push(self.gasfet(spec)?),
            ElementKind::Igbt => devices.igbts.push(self.igbt(spec)?),
            ElementKind::Mosfet if is_vdmos(spec) => devices.vdmos.push(self.vdmos(spec)?),
            ElementKind::Mosfet => devices.mosfets.push(self.mosfet(spec)?),
            _ => self.source(spec, devices)?,
        }
        Ok(())
    }

    fn source(&mut self, spec: &ElementSpec, devices: &mut Devices) -> SimResult<()> {
        forbid_card(spec)?;
        let ends = terminals(spec)?;
        let layout = &mut *self.layout;
        let independent = &mut devices.sources;
        let controlled = &mut devices.controlled;
        match &spec.kind {
            ElementKind::VoltageSource(source) => {
                independent.push(Source::voltage(spec, ends, source, layout)?);
            }
            ElementKind::CurrentSource(source) => {
                independent.push(Source::current(spec, ends, source)?);
            }
            ElementKind::Vcvs { control, gain } => {
                let control = Control::Voltage(*control);
                controlled.push(Controlled::voltage(spec, ends, control, *gain, layout)?);
            }
            ElementKind::Vccs { control, gain } => {
                let control = Control::Voltage(*control);
                controlled.push(Controlled::current(spec, ends, control, *gain, layout)?);
            }
            ElementKind::Cccs { control, gain } => {
                let control = Control::Current(*control);
                controlled.push(Controlled::current(spec, ends, control, *gain, layout)?);
            }
            ElementKind::Ccvs { control, gain } => {
                let control = Control::Current(*control);
                controlled.push(Controlled::voltage(spec, ends, control, *gain, layout)?);
            }
            ElementKind::BehavioralVoltage(input) => {
                devices.behavioral.push(Behavioral::new(
                    spec,
                    ends,
                    input,
                    Gives::Voltage,
                    layout,
                )?);
            }
            ElementKind::BehavioralCurrent(input) => {
                devices.behavioral.push(Behavioral::new(
                    spec,
                    ends,
                    input,
                    Gives::Current,
                    layout,
                )?);
            }
            ElementKind::BehavioralCharge(input) => {
                devices.behavioral.push(Behavioral::new(spec, ends, input, Gives::Charge, layout)?);
            }
            ElementKind::BehavioralFlux(input) => {
                devices.behavioral.push(Behavioral::new(spec, ends, input, Gives::Flux, layout)?);
            }
            ElementKind::Laplace { input, function, current } => {
                devices.laplace.push(Laplace::new(spec, ends, input, function, *current, layout)?);
            }
            ElementKind::Response { input, table, current } => {
                devices.responses.push(Response::new(spec, ends, input, table, *current, layout)?);
            }
            other => {
                let message = format!("no device model for {other:?}");
                return Err(device_error(&spec.name, message));
            }
        }
        Ok(())
    }

    fn resistor(&mut self, spec: &ElementSpec, value: Option<f64>) -> SimResult<Resistor> {
        let cards = &mut self.cards.resistors;
        let model = spec.model.as_ref().map(|card| {
            check_kind(&spec.name, card, &["r"])?;
            cards.get(card, |card| ResistorModel::read(&spec.name, card))
        });
        Resistor::new(spec, terminals(spec)?, value, model.transpose()?, self.layout)
    }

    fn capacitor(&mut self, spec: &ElementSpec, value: Option<f64>) -> SimResult<Capacitor> {
        let cards = &mut self.cards.capacitors;
        let model = spec.model.as_ref().map(|card| {
            check_kind(&spec.name, card, &["c"])?;
            cards.get(card, |card| CapacitorModel::read(&spec.name, card))
        });
        Capacitor::new(spec, terminals(spec)?, value, model.transpose()?, self.layout)
    }

    fn switch(
        &mut self,
        spec: &ElementSpec,
        control: Control,
        devices: &mut Devices,
    ) -> SimResult<()> {
        let ends = terminals(spec)?;
        if smooth_switch::is_smooth(spec) {
            let switch = SmoothSwitch::new(spec, ends, control, self.layout)?;
            devices.smooth_switches.push(switch);
        } else {
            devices.switches.push(Switch::new(spec, ends, control, self.layout)?);
        }
        Ok(())
    }

    fn diode(&mut self, spec: &ElementSpec, devices: &mut Devices) -> SimResult<()> {
        let card = required_card(spec, &["d"])?;
        let card = self.cards.diodes.get(card, |card| DiodeCard::read(&spec.name, card))?;
        if spec.terminals.len() == 3 {
            let diode = WarmDiode::new(spec, terminals(spec)?, card, self.options, self.layout)?;
            devices.warm_diodes.push(diode);
        } else {
            let diode = Diode::new(spec, terminals(spec)?, card, self.options, self.layout)?;
            devices.diodes.push(diode);
        }
        Ok(())
    }

    fn bjt(&mut self, spec: &ElementSpec) -> SimResult<Bjt> {
        let card = required_card(spec, &["npn", "pnp"])?;
        let card = self.cards.bjts.get(card, |card| BjtCard::read(&spec.name, card))?;
        // Without a fourth terminal the substrate is grounded.
        let terminals = match terminals::<3>(spec) {
            Ok([collector, base, emitter]) => [collector, base, emitter, Unknown::GROUND],
            Err(_) => terminals::<4>(spec)?,
        };
        Bjt::new(spec, terminals, card, self.options, self.layout)
    }

    fn vbic(&mut self, spec: &ElementSpec) -> SimResult<Vbic> {
        let card = required_card(spec, &["npn", "pnp"])?;
        let card = self.cards.vbics.get(card, |card| VbicCard::read(&spec.name, card))?;
        let ([collector, base, emitter], substrate, warmth) = match *spec.terminals.as_slice() {
            [c, b, e] => ([c, b, e], Unknown::GROUND, None),
            [c, b, e, substrate] => ([c, b, e], substrate, None),
            [c, b, e, substrate, warmth] => ([c, b, e], substrate, Some(warmth)),
            _ => {
                let message = "a VBIC transistor has the nodes collector, base and emitter, \
                               then the substrate and the temperature if wanted";
                return Err(device_error(&spec.name, message));
            }
        };
        let terminals = vbic::Terminals { collector, base, emitter, substrate, warmth };
        Vbic::new(spec, terminals, card, self.options, self.layout)
    }

    fn mesfet(&mut self, spec: &ElementSpec) -> SimResult<Mesfet> {
        let card = required_card(spec, &["nmf", "pmf"])?;
        let card = self.cards.mesfets.get(card, |card| MesfetCard::read(&spec.name, card))?;
        Mesfet::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn unified(&mut self, spec: &ElementSpec) -> SimResult<Unified> {
        let card = required_card(spec, &unified::KINDS)?;
        let card = self.cards.unified.get(card, |card| UnifiedCard::read(&spec.name, card))?;
        Unified::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn gasfet(&mut self, spec: &ElementSpec) -> SimResult<Gasfet> {
        let card = required_card(spec, &[gasfet::KIND])?;
        let card = self.cards.gasfets.get(card, |card| GasfetCard::read(&spec.name, card))?;
        Gasfet::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn igbt(&mut self, spec: &ElementSpec) -> SimResult<Igbt> {
        let card = required_card(spec, &["nigbt"])?;
        let card = self.cards.igbts.get(card, |card| IgbtCard::read(&spec.name, card))?;
        Igbt::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn parker(&mut self, spec: &ElementSpec) -> SimResult<Parker> {
        let kinds: &[&str] = match spec.kind {
            ElementKind::Gasfet => &[gasfet::KIND],
            _ => &["njf", "pjf"],
        };
        let card = required_card(spec, kinds)?;
        let card = self.cards.parkers.get(card, |card| ParkerCard::read(&spec.name, card))?;
        Parker::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn jfet(&mut self, spec: &ElementSpec) -> SimResult<Jfet> {
        let card = required_card(spec, &["njf", "pjf"])?;
        let card = self.cards.jfets.get(card, |card| JfetCard::read(&spec.name, card))?;
        Jfet::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn mosfet(&mut self, spec: &ElementSpec) -> SimResult<Mosfet> {
        let card = required_card(spec, &["nmos", "pmos"])?;
        let nominal = self.options.nominal_temperature;
        let read = |card: &ModelCard| MosCard::read(&spec.name, card, nominal);
        let card = self.cards.mosfets.get(card, read)?;
        Mosfet::new(spec, terminals(spec)?, card, self.options, self.layout)
    }

    fn vdmos(&mut self, spec: &ElementSpec) -> SimResult<Vdmos> {
        let card = required_card(spec, &vdmos::KINDS)?;
        let card = self.cards.vdmos.get(card, |card| VdmosCard::read(&spec.name, card))?;
        let terminals = match *spec.terminals.as_slice() {
            [drain, gate, source] => Terminals { drain, gate, source, thermal: None },
            [drain, gate, source, junction, case] => {
                Terminals { drain, gate, source, thermal: Some([junction, case]) }
            }
            _ => {
                let message = "a VDMOS transistor has the three nodes drain, gate and source, \
                               and with `thermal` two more for the junction and case temperature";
                return Err(device_error(&spec.name, message));
            }
        };
        Vdmos::new(spec, terminals, card, self.options, self.layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each instance of a subcircuit has cards of its own, which are the same.
    #[test]
    fn equal_cards_are_read_once() {
        let card = |name: &str, kind: &str, width: f64| {
            let mut params = ParamSet::default();
            params.set("w", ParamValue::Number(width));
            Arc::new(ModelCard { name: name.into(), kind: kind.into(), params, bin: None })
        };
        let first = card("x1.n", "nmos", 1.0);
        let others =
            [card("x2.n", "nmos", 1.0), card("x3.n", "nmos", 2.0), card("x4.n", "pmos", 1.0)];
        let mut reads = 0;
        let mut shared = Shared::default();
        let mut width = |card: &Arc<ModelCard>| {
            let read = |card: &ModelCard| {
                reads += 1;
                Ok(card.params.number("w"))
            };
            *shared.get(card, read).ok().as_deref().unwrap_or(&None)
        };
        assert_eq!(width(&first), Some(1.0));
        assert_eq!(others.each_ref().map(&mut width), [Some(1.0), Some(2.0), Some(1.0)]);
        assert_eq!(width(&first), Some(1.0));
        assert_eq!(reads, 3);
    }
}
