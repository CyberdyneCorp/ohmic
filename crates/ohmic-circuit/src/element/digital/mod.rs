//! `U` of `PSpice`: digital devices.
//!
//! `uname type(parameters) power ground nodes... timing-model io-model
//! [mntymxdly=n] [io_level=n]`. The devices themselves are in `ohmic_event`,
//! which also names the sources.
//!
//! - `behavior` reads the sections of `LOGICEXP`, `PINDLY` and `CONSTRAINT`.
//! - `bridge` reads `N` and `O`, the devices between digital and analog nodes.
//! - `stimulus` reads the commands of `STIM`, `file_stimulus` the file of `FSTIM`.
//! - `contents` reads the data of memories and logic arrays, with the files in
//!   `formats`.
//! - `module` has the modules of digital Verilog, which `N` places in any dialect.
//! - `interface` adds such devices where a pin of a `U` is on an analog node, and
//!   `transfer` replaces a transfer gate there.

mod behavior;
mod bridge;
mod contents;
mod file_stimulus;
mod formats;
mod interface;
mod module;
mod stimulus;
mod transfer;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, SourceId, Span, Unknown};
use ohmic_device::{
    ElementKind, ElementSpec, Layout as _, ModelCard, ParamSet, ParamValue, SourceSpec,
};
use ohmic_event::{
    DelayChoice, DigitalInput, DigitalOptions, DigitalOutput, Level, NumberOutput, Primitive,
    Primitives, Shape, VerilogInstance,
};
use ohmic_syntax::{Arg, Element, Value, Word};

use super::Parts;
use crate::args::Flat;
use crate::code;
use crate::elaborate::{Elaborator, ElementInfo};
use crate::link::Link;
use crate::scope::ScopeId;

use module::ModulePlace;
pub(super) use module::Supply;

/// Digital nodes whose level never changes.
const CONSTANTS: [(&str, Level); 3] =
    [("$d_hi", Level::One), ("$d_lo", Level::Zero), ("$d_x", Level::Unknown)];
/// The supply of digital parts that name no other one, in volts.
const SUPPLIES: [(&str, f64); 2] = [("$g_dpwr", 5.0), ("$g_dgnd", 0.0)];
/// So many nodes of a digital device count as one more element.
const PINS_PER_ELEMENT: usize = 8;
/// Stands for no connection.
const OPEN: &str = "$d_nc";

/// All digital devices, and what `.options` say about them.
#[derive(Default)]
pub(crate) struct Digital {
    devices: Vec<Primitive>,
    /// Where each of the devices is.
    places: Vec<Place>,
    /// The Verilog modules.
    modules: Vec<VerilogInstance>,
    module_places: Vec<ModulePlace>,
    /// The voltages that follow real numbers of modules.
    numbers: Vec<NumberOutput>,
    pub(in crate::element) inputs: Vec<DigitalInput>,
    pub(in crate::element) outputs: Vec<DigitalOutput>,
    options: Options,
    constants: Vec<(Unknown, Level)>,
    /// How many digital nodes got their names from the same analog one.
    interfaces: HashMap<String, usize>,
    open: Vec<Unknown>,
    supplies: contents::Supplies,
    /// What the netlist lacks and a warning told of: models of the library of `PSpice`, and the
    /// voltage of automatic bridges.
    pub(in crate::element) assumed: HashSet<String>,
}

/// What a device needs where one of its pins is on an analog node.
#[derive(Clone)]
struct Place {
    scope: ScopeId,
    span: Span,
    /// The power and the ground node.
    supply: [Word; 2],
    /// `IO_LEVEL`, unless it is the one of the options.
    level: Option<u8>,
}

/// The options whose names begin with `DIG`.
struct Options {
    shared: DigitalOptions,
    /// The delays of devices without `MNTYMXDLY`.
    choice: DelayChoice,
    /// The interfaces of devices without `IO_LEVEL`.
    level: u8,
}

impl Default for Options {
    fn default() -> Self {
        let (shared, choice) = (DigitalOptions::default(), DelayChoice::Typical);
        Self { shared, choice, level: 1 }
    }
}

impl Digital {
    /// The names of the devices and modules.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let modules = self.modules.iter().map(|module| module.name.as_str());
        self.devices.iter().map(|device| device.name.as_str()).chain(modules)
    }

    /// Whether any device has a name that starts with this path.
    pub(crate) fn is_inside(&self, path: &str) -> bool {
        let devices = self.devices.iter().map(|device| &device.name);
        let modules = self.modules.iter().map(|module| &module.name);
        let numbers = self.numbers.iter().map(|number| &number.name);
        let inputs = self.inputs.iter().map(|input| &input.name);
        let outputs = self.outputs.iter().map(|output| &output.name);
        let mut names = devices.chain(modules).chain(numbers).chain(inputs).chain(outputs);
        names.any(|name| name.starts_with(path))
    }

    /// Everything that the network is built from.
    pub(crate) fn take(&mut self) -> Primitives {
        Primitives {
            devices: std::mem::take(&mut self.devices),
            modules: std::mem::take(&mut self.modules),
            numbers: std::mem::take(&mut self.numbers),
            inputs: std::mem::take(&mut self.inputs),
            outputs: std::mem::take(&mut self.outputs),
            constants: std::mem::take(&mut self.constants),
            open: std::mem::take(&mut self.open),
            options: self.options.shared,
        }
    }
}

/// What a model that comes with `PSpice` is without its definition: `None` for a name that is
/// not one of them. Parts of its library use these, but do not contain them.
fn library_model(name: &str, kind: &str) -> Option<&'static str> {
    match kind {
        "uio" if name.starts_with("io_") => {
            Some("its loads and resistances are those of an empty `.model` of type `uio`")
        }
        "ugate" | "utgate" | "ueff" | "ugff" | "udly" if name.starts_with("d0_") => {
            Some("it has no delays there and here")
        }
        _ => None,
    }
}

/// The delays that `MNTYMXDLY` or `DIGMNTYMX` selects.
fn delay_choice(number: f64) -> Result<DelayChoice, &'static str> {
    match number {
        1.0 => Ok(DelayChoice::Minimum),
        2.0 => Ok(DelayChoice::Typical),
        3.0 => Ok(DelayChoice::Maximum),
        4.0 => Err("the worst case of all delays, 4, is not supported"),
        _ => Err("choose 1 for the minimum, 2 for typical or 3 for the maximum delays"),
    }
}

/// Whether `PSpice` keeps this name for a supply of digital parts.
pub(crate) fn is_supply(name: &str) -> bool {
    name.starts_with("$g_")
}

impl Elaborator {
    /// `U` of `PSpice`.
    pub(super) fn digital_device(
        &mut self,
        scope: ScopeId,
        element: &Element,
        usage: &'static str,
    ) -> Option<()> {
        if element.args.first().and_then(Arg::first_word).is_some_and(|name| name.text == "stim") {
            return self.stimulus(scope, element);
        }
        let (shape, args) = self.digital_type(scope, element, usage)?;
        if shape.is_stimulus() {
            return self.file_stimulus(scope, element, (shape, args));
        }
        let (args, data) = self.cut_data(args)?;
        let mut parts = Parts {
            scope,
            span: element.span,
            letter: 'u',
            name: format!("{}{}", self.scopes[scope].path, element.name.text),
            args: self.scopes.arguments(&args),
            usage,
        };
        let choice = self.delay_choice(&mut parts)?;
        let level = self.interface_level(&mut parts)?;
        let file = match shape.program() {
            Some(_) => self.file_of_device(&mut parts)?,
            None => None,
        };
        self.no_parameter_left(&parts)?;
        self.count_names(&parts, &shape)?;
        // The supply is not a node of the circuit before something needs it.
        let supply = [self.next_word(&mut parts)?, self.next_word(&mut parts)?];
        self.note_supply(scope, &supply);
        let analog = self.analog_terminals(&mut parts, &shape)?;
        let nodes = shape.inputs() + shape.outputs();
        let names = (0..nodes).filter_map(|index| parts.args.positional.word(index));
        let names: Vec<String> = names.map(str::to_owned).collect();
        let nodes = self.digital_terminals(&mut parts, &shape)?;
        let timing = match shape.timing() {
            Some(kind) => Some(self.digital_model(&mut parts, kind)?),
            None => None,
        };
        let io = self.digital_model(&mut parts, "uio")?;
        let contents = self.contents(&parts, &shape, (data, file, timing.as_deref()))?;
        self.converter_loads(&parts, &analog, &shape)?;
        let device = Primitive {
            name: parts.name,
            shape,
            nodes,
            timing,
            io,
            choice,
            copies: self.scopes[scope].multiplier,
            stimulus: None,
            behavior: self.behavior(scope, element, &shape, &names)?,
            analog,
            contents,
            leads: vec![None; shape.outputs()],
        };
        self.add_digital(device, Place { scope, span: element.span, supply, level })
    }

    /// Reports a parameter that the device does not have.
    fn no_parameter_left(&mut self, parts: &Parts<'_>) -> Option<()> {
        let Some((key, _)) = parts.args.assigned.first() else { return Some(()) };
        let message = format!("a digital device has no parameter `{}`", key.name.text);
        self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
        None
    }

    /// Checks that there are as many nodes and models as the type needs.
    fn count_names(&mut self, parts: &Parts<'_>, shape: &Shape) -> Option<()> {
        let models = 1 + usize::from(shape.timing().is_some());
        let expected = 2 + shape.analog() + shape.inputs() + shape.outputs() + models;
        let found = parts.args.positional.len();
        if found == expected {
            return Some(());
        }
        let timing = if models == 2 { "a timing model and " } else { "" };
        let analog = if shape.analog() > 0 {
            "an analog node with its reference and its ground, "
        } else {
            ""
        };
        let message = format!(
            "this device needs a power and a ground node, {analog}{} inputs, {} outputs, {timing}an \
             I/O model, so {expected} names, but there are {found}",
            shape.inputs(),
            shape.outputs(),
        );
        self.scopes.error(code::WRONG_PORTS, message, parts.span);
        None
    }

    /// The analog nodes of a converter.
    fn analog_terminals(&mut self, parts: &mut Parts<'_>, shape: &Shape) -> Option<Vec<Unknown>> {
        let signal = if shape.outputs() > 0 { "in" } else { "out" };
        let mut nodes = Vec::with_capacity(shape.analog());
        for port in [signal, "ref", "gnd"].into_iter().take(shape.analog()) {
            let word = self.next_word(parts)?;
            nodes.push(self.terminal(parts.scope, &Value::Word(word))?);
            self.name_ports(parts.scope, port);
        }
        self.connected.extend(&nodes);
        Some(nodes)
    }

    /// The resistors of a converter, which keep its nodes from floating: from
    /// the reference to the ground, and from an input to it.
    fn converter_loads(
        &mut self,
        parts: &Parts<'_>,
        analog: &[Unknown],
        shape: &Shape,
    ) -> Option<()> {
        let &[signal, reference, ground] = analog else { return Some(()) };
        if self.options.gmin == 0.0 {
            return Some(());
        }
        let ohms = 1.0 / self.options.gmin;
        let input = (shape.outputs() > 0).then_some(("rin", signal));
        for (label, node) in input.into_iter().chain([("rref", reference)]) {
            let kind = ElementKind::Resistor { value: Some(ohms) };
            self.part_of(parts, label, kind, [node, ground])?;
        }
        Some(())
    }

    fn add_digital(&mut self, device: Primitive, place: Place) -> Option<()> {
        let info = ElementInfo {
            span: place.span,
            letter: 'u',
            branch: None,
            inductance: None,
            copies: self.scopes[place.scope].multiplier,
            terminals: 0,
        };
        // An array of gates is as much work as that many elements.
        self.states += device.nodes.len() / PINS_PER_ELEMENT;
        self.register(info, &device.name)?;
        self.primitives.devices.push(device);
        self.primitives.places.push(place);
        Some(())
    }

    /// The type of the device with its parameters, and the arguments after it.
    fn digital_type<'a>(
        &mut self,
        scope: ScopeId,
        element: &'a Element,
        usage: &str,
    ) -> Option<(Shape, &'a [Arg])> {
        let Some(name) = element.args.first().and_then(Arg::first_word) else {
            let message = format!("this element is not complete; it needs {usage}");
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, element.span);
            return None;
        };
        let (group, rest) = match &element.args[..] {
            [Arg::Group(group), rest @ ..] => (Some(group), rest),
            [_, Arg::Group(group), rest @ ..] if group.name.is_none() => (Some(group), rest),
            args => (None, &args[1..]),
        };
        let mut params = Vec::new();
        for value in group.map(|group| Flat::new(&group.args).positional).into_iter().flatten() {
            params.push(self.scopes.number(scope, &value)?);
        }
        match Shape::new(&name.text, &params) {
            Ok(shape) => Some((shape, rest)),
            Err(message) => {
                self.scopes.error(code::UNKNOWN_ELEMENT, message, name.span);
                None
            }
        }
    }

    /// The model of the next argument.
    fn digital_model(&mut self, parts: &mut Parts<'_>, kind: &str) -> Option<Arc<ModelCard>> {
        let word = self.next_word(parts)?;
        if self.scopes.model_scope(parts.scope, &word.text).is_none()
            && let Some(what) = library_model(&word.text, kind)
        {
            let message =
                format!("the model `{}` of the PSpice library is not defined; {what}", word.text);
            if self.primitives.assumed.insert(word.text.clone()) {
                self.scopes.warn(code::OTHER_DEFAULT, message, word.span);
            }
            let (name, kind) = (word.text, kind.to_owned());
            let params = ParamSet::default();
            return Some(Arc::new(ModelCard { name, kind, params, bin: None }));
        }
        self.scopes.model(parts.scope, &word, &[kind])
    }

    /// Names the supply in a drawing, unless it is the usual one.
    fn note_supply(&mut self, scope: ScopeId, supply: &[Word; 2]) {
        for (word, port) in supply.iter().zip(["vcc", "gnd"]) {
            if !is_supply(&word.text) {
                self.note_node(scope, word);
                self.name_ports(scope, port);
            }
        }
    }

    fn digital_terminals(&mut self, parts: &mut Parts<'_>, shape: &Shape) -> Option<Vec<Unknown>> {
        let mut nodes = Vec::with_capacity(shape.inputs() + shape.outputs());
        for (count, port) in [(shape.inputs(), "in"), (shape.outputs(), "out")] {
            for _ in 0..count {
                nodes.push(self.digital_terminal(parts)?);
            }
            self.name_ports(parts.scope, port);
        }
        Some(nodes)
    }

    fn digital_terminal(&mut self, parts: &mut Parts<'_>) -> Option<Unknown> {
        let word = self.next_word(parts)?;
        self.note_node(parts.scope, &word);
        Some(self.node(parts.scope, &word.text))
    }

    /// Reads `mntymxdly`.
    fn delay_choice(&mut self, parts: &mut Parts<'_>) -> Option<DelayChoice> {
        let Some((word, number)) = self.digital_number(parts, "mntymxdly")? else {
            return Some(self.primitives.options.choice);
        };
        if number == 0.0 {
            return Some(self.primitives.options.choice);
        }
        self.valid(&word, delay_choice(number))
    }

    /// Reads `io_level`, from 1 to 4. Zero, inside, stands for that of the options.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn interface_level(&mut self, parts: &mut Parts<'_>) -> Option<Option<u8>> {
        let Some((word, number)) = self.digital_number(parts, "io_level")? else {
            return Some(None);
        };
        let is_good = number.fract() == 0.0 && (0.0..=4.0).contains(&number);
        self.valid(&word, is_good.then_some(()).ok_or("the interface level is 0 to 4"))?;
        Some((number > 0.0).then_some(number as u8))
    }

    /// The number assigned to `name`. The outer `None` means that an error was
    /// reported.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    fn digital_number(&mut self, parts: &mut Parts<'_>, name: &str) -> Option<Option<(Word, f64)>> {
        let Some((key, values)) = self.take(parts, &[name]) else { return Some(None) };
        let [value] = values else {
            let message = format!("`{name}` takes one value");
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        };
        let number = self.scopes.number(parts.scope, value)?;
        Some(Some((key.name.clone(), number)))
    }

    fn valid<T>(&mut self, word: &Word, value: Result<T, &str>) -> Option<T> {
        value
            .map_err(|message| {
                let message = format!("`{}`: {message}", word.text);
                self.scopes.error(code::BAD_VALUE, message, word.span);
            })
            .ok()
    }

    /// The parameters of a part of a digital device that there is so many times.
    fn copied(copies: f64) -> ParamSet {
        let mut params = ParamSet::default();
        if copies != 1.0 {
            params.set("m", ParamValue::Number(copies));
        }
        params
    }

    /// Whether `PSpice` gives this name to the same node everywhere.
    pub(crate) fn is_digital_global(&self, name: &str) -> bool {
        self.scopes.dialect == Dialect::Pspice
            && (name == OPEN
                || is_supply(name)
                || CONSTANTS.iter().any(|(constant, _)| *constant == name))
    }

    /// Whether a node is a level such as `$D_HI`, or `$D_NC`. A device that takes
    /// the level itself leaves the node without connections.
    pub(crate) fn is_fixed_level(&self, node: Unknown) -> bool {
        self.primitives.open.contains(&node)
            || self.primitives.constants.iter().any(|(constant, _)| *constant == node)
    }

    /// Completes the network once all statements are read. The supplies of
    /// digital parts get their usual voltages if nothing else drives them.
    pub(crate) fn finish_digital(&mut self) {
        self.named.clear();
        self.add_automatic_bridges();
        self.connect_controls();
        self.warn_of_weak_supply();
        self.add_module_interfaces();
        let is_complete = self.add_interfaces();
        self.usual_supplies();
        for (name, level) in CONSTANTS {
            let node = self.nodes.get(name).copied();
            self.primitives.constants.extend(node.map(|node| (node, level)));
        }
        self.primitives.open.extend(self.nodes.get(OPEN));
        let of_devices = self.primitives.devices.iter().zip(&self.primitives.places);
        for (device, place) in of_devices.filter(|_| is_complete) {
            for node in &device.nodes {
                self.digital.entry(*node).or_insert(place.span);
            }
        }
        self.mark_module_nodes();
        // These cannot be analog, even if no device uses them.
        for (node, _) in &self.primitives.constants {
            if self.connected.contains(node) {
                let span = self.connected_at(*node);
                self.digital.entry(*node).or_insert(span);
            }
        }
    }

    /// A resistor from another supply does not keep the usual source away, but
    /// may have been meant to.
    fn warn_of_weak_supply(&mut self) {
        let (name, _) = SUPPLIES[0];
        let Some(&supply) = self.nodes.get(name) else { return };
        let fed = self.fed_nodes();
        let is_other = |node: &Unknown| !node.is_ground() && fed.contains(node);
        let is_weak = self.drafts.iter().any(|draft| {
            let (kind, ends) = (&draft.spec.kind, &draft.spec.terminals);
            matches!(kind, ElementKind::Resistor { .. } | ElementKind::Inductor { .. })
                && ends.contains(&supply)
                && ends.iter().any(is_other)
        });
        if is_weak && !fed.contains(&supply) {
            let message = format!("`{name}` still gets its usual voltage source");
            let help = "only a voltage source from the node to ground replaces it";
            let warning =
                Diagnostic::warning(code::OTHER_DEFAULT, message, self.connected_at(supply));
            self.scopes.reports.push(warning.with_help(help));
        }
    }

    /// The controlling nodes of `E`, `G` and `S` are pins of analog elements, too.
    fn connect_controls(&mut self) {
        let pins = self.primitives.devices.iter().flat_map(|device| &device.nodes);
        let of_modules = self.primitives.modules.iter().flat_map(|module| &module.pins);
        let of_modules = of_modules.flat_map(|pin| [pin.reads, pin.drives]).flatten();
        let pins: HashSet<Unknown> = pins.copied().chain(of_modules).collect();
        for draft in &self.drafts {
            if let Link::Nodes(controls) = &draft.link {
                let controls = controls.iter().map(|(node, _)| node);
                self.connected.extend(controls.filter(|node| pins.contains(node)));
            }
        }
    }

    /// Where an element is that has this node.
    fn connected_at(&self, node: Unknown) -> Span {
        let draft = self.drafts.iter().find(|draft| draft.spec.terminals.contains(&node));
        let info = draft.and_then(|draft| self.elements.get(&draft.spec.name));
        info.map_or(Span::new(SourceId(0), 0, 0), |info| info.span)
    }

    fn usual_supplies(&mut self) {
        let fed = self.fed_nodes();
        for (name, volts) in SUPPLIES {
            if let Some(&node) = self.nodes.get(name)
                && !fed.contains(&node)
            {
                self.supply(&format!("v{name}"), node, volts);
            }
        }
    }

    /// Adds a voltage source to ground.
    fn supply(&mut self, name: &str, node: Unknown, volts: f64) {
        let info = ElementInfo {
            span: Span::new(SourceId(0), 0, 0),
            letter: 'v',
            branch: Some(self.layout.branch(name)),
            inductance: None,
            copies: 1.0,
            terminals: 0,
        };
        let spec = ElementSpec {
            name: name.to_owned(),
            kind: ElementKind::VoltageSource(Box::new(SourceSpec {
                dc: Some(volts),
                ..Default::default()
            })),
            terminals: vec![node, Unknown::GROUND],
            model: None,
            params: ParamSet::default(),
        };
        self.add(info, spec, Link::None);
    }

    /// Sets one of the options that begin with `DIG`.
    pub(crate) fn set_digital_option(&mut self, scope: ScopeId, name: &Word, values: &[Value]) {
        let option = name.text.as_str();
        if matches!(option, "digerrlimit" | "digfreq") {
            let message = format!("the option `{option}` has no effect here");
            return self.scopes.warn(code::OPTION_IGNORED, message, name.span);
        }
        let number = match values {
            [value] => self.scopes.number(scope, value),
            _ => {
                let message = format!("the option `{option}` needs one value");
                return self.scopes.error(code::BAD_VALUE, message, name.span);
            }
        };
        let Some(number) = number else { return };
        let options = &mut self.primitives.options;
        let shared = &mut options.shared;
        let set = |place: &mut f64, is_good: bool, rule| {
            *place = number;
            is_good.then_some(()).ok_or(rule)
        };
        let result = match option {
            "digmntymx" => delay_choice(number).map(|choice| options.choice = choice),
            "digmntyscale" => {
                let is_good = number > 0.0 && number <= 1.0;
                set(&mut shared.minimum_scale, is_good, "this is a share between 0 and 1")
            }
            "digtymxscale" => {
                set(&mut shared.maximum_scale, number >= 1.0, "this must be 1 or more")
            }
            "digerrdefault" => {
                shared.violations = Some(number as usize).filter(|most| *most > 0);
                let is_good = number >= 0.0 && number.fract() == 0.0;
                is_good.then_some(()).ok_or("this is a whole number from 0")
            }
            "digdrvf" => set(&mut shared.strongest, number > 0.0, "this must be above zero"),
            "digdrvz" => set(&mut shared.weakest, number > 0.0, "this must be above zero"),
            "digovrdrv" => {
                let is_good = number.fract() == 0.0 && (0.0..=63.0).contains(&number);
                shared.overdrive = number as u8;
                is_good.then_some(()).ok_or("this is a whole number from 0 to 63")
            }
            "diginitstate" => {
                shared.initial = match number {
                    0.0 => Level::Zero,
                    1.0 => Level::One,
                    _ => Level::Unknown,
                };
                Ok(())
            }
            "digiolvl" => {
                options.level = number as u8;
                (number.fract() == 0.0 && (1.0..=4.0).contains(&number))
                    .then_some(())
                    .ok_or("the interface level is 1 to 4")
            }
            _ => {
                let message = format!("there is no option `{option}`");
                return self.scopes.warn(code::UNKNOWN_OPTION, message, name.span);
            }
        };
        self.valid(name, result);
    }
}
