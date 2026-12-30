//! From the fields of a symbol to the lines of a netlist.

use crate::code;
use crate::device::{self, Kind};
use crate::sheet::{Field, field};
use crate::source;
use crate::spice::{self, Found};
use crate::value;

/// A symbol with the nets that its pins are on.
pub(crate) struct Part {
    pub(crate) reference: String,
    pub(crate) fields: Vec<Field>,
    /// The number of each pin and the name of its net, in the order of the numbers.
    pub(crate) pins: Vec<(String, String)>,
}

/// Why a symbol cannot be simulated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Trouble {
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) help: Option<String>,
}

impl Trouble {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self { code: code::BAD_SYMBOL, message: message.into(), help: None }
    }

    pub(crate) fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

/// What a symbol adds to the netlist.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Lines {
    /// The library to include.
    pub(crate) library: Option<String>,
    pub(crate) lines: Vec<String>,
    /// What is odd but can be simulated.
    pub(crate) warnings: Vec<String>,
}

/// Reads the text of a library by its name in the drawing.
pub(crate) trait Libraries {
    /// The name for the netlist and the text.
    fn library(&mut self, name: &str) -> Result<(String, std::rc::Rc<str>), Trouble>;
}

/// The parameters of `Sim.Params`, with the values as a netlist writes them.
#[derive(Default)]
pub(crate) struct Params(pub(crate) Vec<(String, String)>);

impl Params {
    fn of(part: &Part) -> Result<Self, Trouble> {
        let text = field(&part.fields, "Sim.Params").unwrap_or_default();
        let (pairs, others) = value::pairs(text);
        if let Some(other) = others.first() {
            let message = format!("`{other}` in `Sim.Params` is no `name=value`");
            return Err(Trouble::new(message));
        }
        let plain = |(name, text): (String, String)| {
            let value = value::in_netlist(&text).unwrap_or(text);
            (name, value)
        };
        Ok(Self(pairs.into_iter().map(plain).collect()))
    }

    pub(crate) fn take(&mut self, name: &str) -> Option<String> {
        let index = self.0.iter().position(|(known, _)| known.eq_ignore_ascii_case(name))?;
        let (_, value) = self.0.remove(index);
        (!value.is_empty()).then_some(value)
    }

    fn text(&self) -> String {
        self.0.iter().fold(String::new(), |text, (name, value)| {
            // Only an expression has spaces.
            let is_expression =
                value.contains(char::is_whitespace) && !value.starts_with(['{', '\'', '"']);
            if is_expression {
                format!("{text} {name}={{{value}}}")
            } else {
                format!("{text} {name}={value}")
            }
        })
    }

    /// Everything must have been used.
    pub(crate) fn finish(&self) -> Result<(), Trouble> {
        self.0.first().map_or(Ok(()), |(name, _)| {
            Err(Trouble::new(format!("this kind of model has no parameter `{name}`")))
        })
    }
}

impl Part {
    fn value(&self) -> &str {
        field(&self.fields, "Value").unwrap_or_default().trim()
    }

    /// The value of the drawing as a netlist writes it.
    pub(crate) fn number(&self) -> Result<String, Trouble> {
        let text = self.value();
        if text.is_empty() || text == "~" {
            return Err(Trouble::new("the symbol has no value"));
        }
        let number = value::in_netlist(&value::without_thousands(text));
        Ok(number.unwrap_or_else(|| text.to_owned()))
    }

    /// The name of the element, which begins with the letter of its kind.
    pub(crate) fn named(&self, letter: char) -> String {
        let is_named = self.reference.starts_with(letter);
        if is_named { self.reference.clone() } else { format!("{letter}{}", self.reference) }
    }

    /// Names of the pins of a model that has only numbers.
    fn numbered(&self) -> Vec<String> {
        (1..=self.pins.len()).map(|number| number.to_string()).collect()
    }

    /// The nets at the pins of a model: those that `Sim.Pins` names, and for the others the
    /// pins of the symbol in their order. `needed` are the pins that a netlist cannot leave out.
    pub(crate) fn nodes(
        &self,
        model: &[impl AsRef<str>],
        needed: usize,
        lines: &mut Lines,
    ) -> Result<Vec<String>, Trouble> {
        let usual = |index| (index < self.pins.len()).then_some(index);
        self.mapped(model, (0..model.len()).map(usual).collect(), needed, lines)
    }

    /// The nets for the nodes of a model. `nets` are the places of the pins that they get if
    /// `Sim.Pins` does not name them.
    fn mapped(
        &self,
        model: &[impl AsRef<str>],
        mut nets: Vec<Option<usize>>,
        needed: usize,
        lines: &mut Lines,
    ) -> Result<Vec<String>, Trouble> {
        let mut named = vec![false; model.len()];
        let text = field(&self.fields, "Sim.Pins").unwrap_or_default();
        for word in text.split_whitespace() {
            let Some((pin, target)) = word.split_once('=') else {
                return Err(Trouble::new(format!("`{word}` in `Sim.Pins` is no `pin=node`")));
            };
            // Not connected.
            if target == "~" {
                continue;
            }
            let Some(index) = position(model, target) else {
                let known: Vec<&str> = model.iter().map(AsRef::as_ref).collect();
                let message = format!("the model has no node `{target}`, which `Sim.Pins` names");
                let help = format!("its nodes are {}", known.join(", "));
                return Err(Trouble::new(message).with_help(help));
            };
            let Some(place) = self.pins.iter().position(|(number, _)| number == pin) else {
                let message = format!("the symbol has no pin `{pin}`, which `Sim.Pins` names");
                let help = "all units of the symbol must be on the drawing; or change the pins of \
                            the simulation model";
                return Err(Trouble::new(message).with_help(help));
            };
            nets[index] = Some(place);
            named[index] = true;
        }
        while nets.len() > needed && nets.last().is_some_and(Option::is_none) {
            nets.pop();
        }
        let mut missing = 0;
        let mut nodes = Vec::with_capacity(nets.len());
        for (index, net) in nets.iter().enumerate() {
            let name = model[index].as_ref();
            if let Some(place) = net {
                nodes.push(self.pins[*place].1.clone());
                if !named[index] && !text.is_empty() {
                    lines.warnings.push(format!(
                        "`Sim.Pins` leaves out the node `{name}` of the model, which gets the pin \
                         `{}`, as in KiCad",
                        self.pins[*place].0
                    ));
                }
                continue;
            }
            nodes.push(format!("NC-{}-{missing}", self.reference));
            missing += 1;
            lines.warnings.push(format!(
                "the symbol has no pin for the node `{name}` of its model, which is connected to \
                 nothing"
            ));
        }
        Ok(nodes)
    }

    /// The lines of the netlist.
    pub(crate) fn lines(&self, libraries: &mut dyn Libraries) -> Result<Lines, Trouble> {
        let has = |name: &str| field(&self.fields, name).is_some();
        if has("Spice_Primitive") && !has("Sim.Device") && !has("Sim.Library") {
            return self.of_old_fields(libraries);
        }
        if let Some(library) = field(&self.fields, "Sim.Library") {
            return self.of_library(library, libraries);
        }
        let Some(device) = field(&self.fields, "Sim.Device") else {
            return self.inferred(&Params::of(self)?);
        };
        if device == "SPICE" {
            return self.raw(libraries);
        }
        let mut params = Params::of(self)?;
        let variant = field(&self.fields, "Sim.Type").unwrap_or_default();
        let lines = match device {
            "R" | "C" | "L" if variant.is_empty() || variant == "=" => {
                self.passive(device, variant, &mut params)?
            }
            "R" if variant == "POT" => self.potentiometer(&mut params)?,
            "L" if variant == "MUTUAL" => self.coupling(&mut params)?,
            "K" => self.coupling(&mut params)?,
            "V" | "I" => {
                let mut lines = Lines::default();
                let nodes = self.nodes(device::TWO, 2, &mut lines)?;
                lines.lines.push(source::line(self, device, variant, &nodes, &mut params)?);
                params.finish()?;
                lines
            }
            "E" | "F" | "G" | "H" if variant.is_empty() => self.controlled(device, &mut params)?,
            "SW" if matches!(variant, "V" | "I") => self.switch(variant, &mut params)?,
            "TLINE" if matches!(variant, "" | "Z0" | "RLGC") => self.line(variant, &mut params)?,
            "SUBCKT" => {
                return Err(Trouble::new("the model has no library, which `Sim.Library` names"));
            }
            _ => match device::kind(device, variant) {
                Some(kind) => self.of_kind(&kind, params)?,
                None => return Err(no_such(device, variant)),
            },
        };
        Ok(lines)
    }

    /// A symbol without a model: KiCad takes those with two pins by their letter.
    fn inferred(&self, params: &Params) -> Result<Lines, Trouble> {
        let letter = self.reference.chars().next().unwrap_or(' ');
        if self.pins.len() != 2 || !matches!(letter, 'R' | 'C' | 'L' | 'V' | 'I') {
            return Err(Trouble {
                code: code::NO_MODEL,
                message: "the symbol has no model for the simulation".to_owned(),
                help: Some(
                    "in KiCad, give it a simulation model, or mark it with `Exclude from \
                     simulation` if the simulation does not need it"
                        .to_owned(),
                ),
            });
        }
        if !params.0.is_empty() {
            let message = "`Sim.Params` has no effect without `Sim.Device`";
            return Err(Trouble::new(message));
        }
        let mut lines = Lines::default();
        let nodes = self.nodes(device::TWO, 2, &mut lines)?.join(" ");
        let direct = if matches!(letter, 'V' | 'I') { "DC " } else { "" };
        lines.lines.push(format!("{} {nodes} {direct}{}", self.reference, self.number()?));
        Ok(lines)
    }

    fn passive(&self, device: &str, variant: &str, params: &mut Params) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        let nodes = self.nodes(device::TWO, 2, &mut lines)?.join(" ");
        let letter = device.chars().next().unwrap_or('R');
        let value = params.take(device).map_or_else(|| self.number(), Ok)?;
        let value = if variant == "=" { format!("{device}={{{value}}}") } else { value };
        lines.lines.push(format!("{} {nodes} {value}{}", self.named(letter), params.text()));
        Ok(lines)
    }

    /// A model with a name of its own: `.model __U1 type`.
    fn own_model(&self, kind: &str, fixed: &str, params: &Params) -> String {
        let fixed = if fixed.is_empty() { String::new() } else { format!(" {fixed}") };
        format!(".model __{} {kind}{fixed}{}", self.reference, params.text())
    }

    fn potentiometer(&self, params: &mut Params) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        // KiCad 9 calls the ends by a sign, too.
        let nodes = self.nodes(device::POTENTIOMETER, 3, &mut lines)?.join(" ");
        let resistance = params.take("r").map_or_else(|| self.number(), Ok)?;
        let position = params.take("pos").unwrap_or_else(|| "0.5".to_owned());
        params.finish()?;
        let name = &self.reference;
        lines
            .lines
            .push(format!(".model __{name} potentiometer( r={resistance} position={position} )"));
        lines.lines.push(format!("{} {nodes} __{name}", self.named('A')));
        Ok(lines)
    }

    fn coupling(&self, params: &mut Params) -> Result<Lines, Trouble> {
        let mut take = |name: &str| {
            params.take(name).ok_or_else(|| {
                Trouble::new(format!("a coupling of two inductors needs the parameter `{name}`"))
            })
        };
        let (first, second, factor) = (take("l1")?, take("l2")?, take("k")?);
        params.finish()?;
        let line = format!("{} {first} {second} {factor}", self.named('K'));
        Ok(Lines { lines: vec![line], ..Lines::default() })
    }

    /// A source that a voltage controls, or the current of the source that `control` names.
    fn controlled(&self, device: &str, params: &mut Params) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        let letter = device.chars().next().unwrap_or('E');
        let is_of_voltage = matches!(letter, 'E' | 'G');
        let ends = if is_of_voltage { device::CONTROLLED } else { device::TWO };
        let mut nodes = self.nodes(ends, ends.len(), &mut lines)?;
        if !is_of_voltage {
            let Some(control) = params.take("control") else {
                let message = "the source needs the parameter `control`, the name of a voltage \
                               source whose current it follows";
                return Err(Trouble::new(message));
            };
            nodes.push(control);
        }
        let gain = params.take("gain").unwrap_or_else(|| "1".to_owned());
        params.finish()?;
        lines.lines.push(format!("{} {} {gain}", self.named(letter), nodes.join(" ")));
        Ok(lines)
    }

    fn switch(&self, variant: &str, params: &mut Params) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        let nodes = self.nodes(device::SWITCH, 4, &mut lines)?;
        let [control, from, first, second] = &nodes[..] else {
            return Err(Trouble::new("a switch has four pins"));
        };
        let state = match params.take("ic").as_deref() {
            None => "",
            Some("1" | "on" | "ON" | "true") => " on",
            Some("0" | "off" | "OFF" | "false") => " off",
            Some(other) => {
                return Err(Trouble::new(format!(
                    "a switch is `on` or `off` at first, not `{other}`"
                )));
            }
        };
        let (kind, letter, prefix) =
            if variant == "V" { ("SW", 'S', "v") } else { ("CSW", 'W', "i") };
        for (name, _) in &mut params.0 {
            match name.as_str() {
                "thr" => *name = format!("{prefix}t"),
                "his" => *name = format!("{prefix}h"),
                _ => {}
            }
        }
        lines.lines.push(self.own_model(kind, "", params));
        let (element, name) = (self.named(letter), &self.reference);
        if variant == "V" {
            lines
                .lines
                .push(format!("{element} {first} {second} {control} {from} __{name}{state}"));
        } else {
            lines.lines.push(format!("V__{name} {control} {from} 0"));
            lines.lines.push(format!("{element} {first} {second} V__{name} __{name}{state}"));
        }
        Ok(lines)
    }

    fn line(&self, variant: &str, params: &mut Params) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        let nodes = self.nodes(device::LINE, 4, &mut lines)?.join(" ");
        let name = &self.reference;
        if variant == "RLGC" {
            lines.lines.push(self.own_model("LTRA", "", params));
            lines.lines.push(format!("{} {nodes} __{name}", self.named('O')));
            return Ok(lines);
        }
        let (Some(impedance), Some(delay)) = (params.take("z0"), params.take("td")) else {
            return Err(Trouble::new("a transmission line needs the parameters `z0` and `td`"));
        };
        params.finish()?;
        lines.lines.push(format!("{} {nodes} z0={impedance} td={delay}", self.named('T')));
        Ok(lines)
    }

    /// A line of a netlist with nets from the symbol: `type="X" model="amp gain=2"`.
    /// A model that is one number is written as on a drawing, `1M` for a million. Nothing else
    /// changes: `gain=1M` is a thousandth, as in a netlist.
    fn raw(&self, libraries: &mut dyn Libraries) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        let text = field(&self.fields, "Sim.Params").unwrap_or_default();
        let mut params = Params(value::pairs(text).0);
        if let Some(library) = params.take("lib") {
            lines.library = Some(libraries.library(&library)?.0);
        }
        let Some(kind) = params.take("type") else {
            let message = "a raw element needs the parameters `type`, its letter, and `model`";
            return Err(Trouble::new(message));
        };
        let model = raw_value(&kind, params.take("model").unwrap_or_default());
        params.finish()?;
        let nodes = self.raw_nodes(&mut lines)?.join(" ");
        let is_named = self.reference.to_lowercase().starts_with(&kind.to_lowercase());
        let name =
            if is_named { self.reference.clone() } else { format!("{kind}{}", self.reference) };
        lines.lines.push(format!("{name} {nodes} {model}").trim_end().to_owned());
        Ok(lines)
    }

    /// The nets at the nodes that `Sim.Pins` numbers, or at all pins in their order.
    fn raw_nodes(&self, lines: &mut Lines) -> Result<Vec<String>, Trouble> {
        let text = field(&self.fields, "Sim.Pins").unwrap_or_default();
        let targets = text.split_whitespace().filter_map(|word| word.split_once('='));
        let last = targets.filter_map(|(_, target)| target.parse::<usize>().ok()).max();
        let numbered = self.numbered();
        let Some(last) = last.filter(|last| (1..=numbered.len()).contains(last)) else {
            return self.nodes(&numbered, 0, lines);
        };
        self.mapped(&numbered[..last], vec![None; last], last, lines)
    }

    /// The fields that symbols had before KiCad 7, which KiCad still understands.
    fn of_old_fields(&self, libraries: &mut dyn Libraries) -> Result<Lines, Trouble> {
        let get = |name: &str| field(&self.fields, name).unwrap_or_default();
        let mut lines = Lines::default();
        if let Some(library) = field(&self.fields, "Spice_Lib_File") {
            lines.library = Some(libraries.library(library)?.0);
        }
        let kind = get("Spice_Primitive");
        let mut pins: Vec<String> = Vec::new();
        for number in get("Spice_Node_Sequence").split([' ', ',', '\t']).filter(|n| !n.is_empty()) {
            let Some((_, net)) = self.pins.iter().find(|(known, _)| known == number) else {
                let message = format!("the symbol has no pin `{number}`");
                return Err(Trouble::new(message));
            };
            pins.push(net.clone());
        }
        if pins.is_empty() {
            pins.extend(self.pins.iter().map(|(_, net)| net.clone()));
        }
        let name = if self.reference.starts_with(kind) {
            self.reference.clone()
        } else {
            format!("{kind}{}", self.reference)
        };
        let model = match field(&self.fields, "Spice_Model") {
            Some(model) => raw_value(kind, model.to_owned()),
            None => raw_value(kind, value::without_thousands(self.value())),
        };
        lines.lines.push(format!("{name} {} {model}", pins.join(" ")));
        Ok(lines)
    }

    fn of_kind(&self, kind: &Kind, mut params: Params) -> Result<Lines, Trouble> {
        let mut lines = Lines::default();
        let nodes = self.nodes(kind.pins, kind.needed, &mut lines)?.join(" ");
        let own = self.of_element(kind.letter, &mut params);
        lines.lines.push(self.own_model(kind.model, kind.fixed, &params));
        lines.lines.push(format!("{} {nodes} __{}{own}", self.named(kind.letter), self.reference));
        Ok(lines)
    }

    /// Takes the parameters that belong on the line of the element.
    fn of_element(&self, letter: char, params: &mut Params) -> String {
        let is_own = |(name, _): &(String, String)| {
            device::is_of_element(letter, &name.to_ascii_lowercase())
        };
        let (own, others) = std::mem::take(&mut params.0).into_iter().partition(is_own);
        params.0 = others;
        Params(own).text()
    }

    /// A model or a subcircuit from a file.
    fn of_library(&self, library: &str, libraries: &mut dyn Libraries) -> Result<Lines, Trouble> {
        let Some(name) = field(&self.fields, "Sim.Name") else {
            return Err(Trouble::new(format!(
                "the symbol names the library `{library}`, but no model"
            )));
        };
        if library.to_ascii_lowercase().ends_with(".ibs") {
            return crate::chip::lines(self, library, name, libraries);
        }
        let mut params = Params::of(self)?;
        let (path, text) = libraries.library(library)?;
        let mut lines = Lines { library: Some(path), ..Lines::default() };
        let Some(found) = spice::find(&text, name) else {
            return Err(Trouble {
                code: code::MISSING_MODEL,
                message: format!("the library `{library}` has no model or subcircuit `{name}`"),
                help: Some(
                    "the simulation model of the symbol names both; a model inside a subcircuit \
                     belongs to that alone"
                        .to_owned(),
                ),
            });
        };
        let (kind, body) = match found {
            Found::Subcircuit { ports } => {
                let nodes = self.nodes(&ports, ports.len(), &mut lines)?.join(" ");
                let line = format!("{} {nodes} {name}{}", self.named('X'), params.text());
                lines.lines.push(line);
                return Ok(lines);
            }
            Found::Model { kind, body } => (kind, body),
        };
        let Some((letter, pins)) = device::of_model(&kind) else {
            let message = format!("a model of the type `{kind}`, such as `{name}`, fits no symbol");
            return Err(Trouble::new(message));
        };
        let needed = if letter == 'Q' { 3 } else { pins.len() };
        let mut nodes = self.nodes(pins, needed, &mut lines)?;
        if matches!(letter, 'S' | 'W') {
            nodes.rotate_left(2);
        }
        let name_of_part = self.reference.clone();
        let mut element = self.named(letter);
        let own = self.of_element(letter, &mut params);
        let model = if params.0.is_empty() {
            name.to_owned()
        } else {
            let replaced: Vec<String> =
                params.0.iter().map(|(name, _)| name.to_ascii_lowercase()).collect();
            let replaced: Vec<&str> = replaced.iter().map(String::as_str).collect();
            let rest = spice::remaining(&body, &replaced);
            let model = format!("{name_of_part}.{name}");
            lines.lines.push(format!(".model {model} {kind} {rest}{}", params.text()));
            model
        };
        if letter == 'W' {
            lines.lines.push(format!("V__{name_of_part} {} {} 0", nodes[2], nodes[3]));
            nodes.truncate(2);
            nodes.push(format!("V__{name_of_part}"));
        }
        element += &format!(" {} {model}{own}", nodes.join(" "));
        lines.lines.push(element);
        Ok(lines)
    }
}

/// The value of a raw element. If the element has a value and not a model, one number is written
/// as a netlist needs it.
fn raw_value(kind: &str, text: String) -> String {
    let has_value = matches!(kind, "R" | "L" | "C" | "V" | "I" | "E" | "F" | "G" | "H");
    let number = if has_value { value::in_netlist(&text) } else { None };
    number.unwrap_or(text)
}

/// The node of a model that `Sim.Pins` means: by its name, or else by its number.
fn position(model: &[impl AsRef<str>], target: &str) -> Option<usize> {
    let target = match target {
        // The names that KiCad 9 gives the ends of a potentiometer.
        "+" if model.get(1).is_some_and(|name| name.as_ref() == "wiper") => "r1",
        "-" if model.get(1).is_some_and(|name| name.as_ref() == "wiper") => "r0",
        other => other,
    };
    let by = |is_same: &dyn Fn(&str) -> bool| model.iter().position(|name| is_same(name.as_ref()));
    by(&|name| name == target).or_else(|| by(&|name| name.eq_ignore_ascii_case(target))).or_else(
        || {
            let number = target.parse::<usize>().ok()?;
            (1..=model.len()).contains(&number).then(|| number - 1)
        },
    )
}

fn no_such(device: &str, variant: &str) -> Trouble {
    let known = device::variants(device);
    if known.is_empty() {
        let message =
            format!("the simulation model has the device `{device}`, which does not exist here");
        let help = "a raw element, `Sim.Device` SPICE with `type` and `model`, can be anything";
        return Trouble::new(message).with_help(help);
    }
    let message = if variant.is_empty() {
        format!("the simulation model of the device `{device}` has no type")
    } else {
        format!("the device `{device}` has no type `{variant}`")
    };
    Trouble::new(message).with_help(format!("choose one of {}", known.join(", ")))
}
