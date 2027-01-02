//! The file that says what the layers of a process mean.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use ohmic_base::{Diagnostic, Severity, SourceId, Span, parse_number};

use crate::code::BAD_RULE;
use crate::layout::{LayerNumber, Text};
use crate::parts::{Parts, bits};

/// A set of layers, written with `&`, `|`, `!` and parentheses.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Layer(u8),
    Not(Box<Self>),
    And(Vec<Self>),
    Or(Vec<Self>),
}

impl Expr {
    /// Whether a place belongs to it that has these drawn layers.
    pub(crate) fn holds(&self, drawn: u64) -> bool {
        match self {
            Self::Layer(layer) => drawn >> layer & 1 == 1,
            Self::Not(inner) => !inner.holds(drawn),
            Self::And(parts) => parts.iter().all(|part| part.holds(drawn)),
            Self::Or(parts) => parts.iter().any(|part| part.holds(drawn)),
        }
    }
}

/// Something that conducts. Pieces that touch are one.
#[derive(Clone, Debug)]
pub(crate) struct Wire {
    pub(crate) name: String,
    pub(crate) place: Expr,
}

/// Places of a wire that all belong to one net, as the substrate of a chip does.
#[derive(Clone, Debug)]
pub(crate) struct Ground {
    pub(crate) wire: u8,
    pub(crate) name: String,
    pub(crate) place: Expr,
}

/// How a device is measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Measure {
    /// The width is half of the edges that touch its two ends, the length the area by the width.
    Edges,
    /// It is a rectangle, or as good as one: width and length have its area and perimeter.
    Rectangle,
    /// It is a coil with its ends on one side.
    Coil,
    /// It has two gates whose fingers reach between each other.
    Fingers,
}

/// What a pin is connected to. A wire with islands is several parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pin {
    /// A wire that touches the device from outside.
    Edge(Parts),
    /// A wire at the place of the device.
    Over(Parts),
    /// A net that a `ground` names.
    Ground(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quantity {
    Width,
    Length,
    Area,
    Perimeter,
    Count,
}

/// A quantity of the device itself, or `w:emitter` of the pieces of a wire that lie in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Measured {
    pub(crate) quantity: Quantity,
    /// The parts of the wire, or none.
    pub(crate) of: Parts,
}

/// `w>=0.42`: a limit in the units of the netlist.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Limit {
    pub(crate) measured: Measured,
    pub(crate) least: Option<f64>,
    pub(crate) below: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Device {
    pub(crate) name: String,
    /// What a comparison has to know about this kind of device.
    kind: &'static str,
    pub(crate) measure: Measure,
    pub(crate) pins: Vec<Pin>,
    pub(crate) limits: Vec<Limit>,
    /// A text that the zone around the device must have.
    pub(crate) mark: Option<Mark>,
    /// Wires that the device must not touch. If it does, there is no device.
    pub(crate) unless: Parts,
    /// A text that the zone around the device must not have.
    pub(crate) unless_mark: Option<Mark>,
    /// A wire or zone that must lie in the device. If none does, there is no device.
    pub(crate) within: Parts,
    /// Where the lines of a coil or the fingers of a gate are.
    pub(crate) lines: Option<Expr>,
    /// The parameters to write, by name.
    pub(crate) sizes: Vec<(String, Measured)>,
}

/// `marked ring rfnmos`: a zone, and the text that it or a wire beside it has.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) zone: Parts,
    /// In small letters. A `*` at the end stands for any text.
    pub(crate) text: String,
}

impl Mark {
    pub(crate) fn fits(&self, text: &str) -> bool {
        self.text.strip_suffix('*').map_or(self.text == text, |start| text.starts_with(start))
    }
}

/// A place where a device is, of which the first one that fits counts, or a zone without devices.
#[derive(Clone, Debug)]
pub(crate) struct Body {
    pub(crate) name: String,
    pub(crate) place: Expr,
    pub(crate) devices: Vec<Device>,
    /// The wires whose touching edges matter.
    pub(crate) beside: Parts,
    /// The wires and zones at its place that matter.
    pub(crate) over: Parts,
    /// What is wrong with such a place.
    pub(crate) complaint: Option<Complaint>,
}

/// What `forbid ... unless marked` and `warn` say about each piece of a place.
#[derive(Clone, Debug)]
pub(crate) struct Complaint {
    pub(crate) severity: Severity,
    pub(crate) message: String,
    /// With this mark nothing is wrong.
    pub(crate) unless: Option<Mark>,
}

impl Body {
    /// Whether it is the place of a device, or one that something is said about.
    pub(crate) const fn is_checked(&self) -> bool {
        !self.devices.is_empty() || self.complaint.is_some()
    }

    /// Adds a device, and notes which wires matter for it.
    fn add(&mut self, device: Device) {
        for pin in &device.pins {
            match pin {
                Pin::Edge(wire) => self.beside |= wire,
                Pin::Over(wire) => self.over |= wire,
                Pin::Ground(_) => {}
            }
        }
        self.beside |= device.unless;
        self.over |= device.within;
        let marks = device.mark.iter().chain(&device.unless_mark);
        self.over |= marks.fold(0, |zones, mark| zones | mark.zone);
        self.over |= device.measured().fold(0, |all, measured| all | measured.of);
        self.devices.push(device);
    }
}

impl Device {
    fn measured(&self) -> impl Iterator<Item = &Measured> {
        let limits = self.limits.iter().map(|limit| &limit.measured);
        limits.chain(self.sizes.iter().map(|(_, measured)| measured))
    }
}

/// What the layers of a process are, and what makes a device.
#[derive(Clone, Debug)]
pub struct Rules {
    /// What a drawn layer sets in the numbers that [`Expr::holds`] reads.
    pub(crate) layers: HashMap<LayerNumber, u64>,
    /// The parts that the texts of a layer name.
    pub(crate) labels: HashMap<LayerNumber, Parts>,
    /// The parts whose places the texts of a layer mark, in all cells.
    marks: HashMap<LayerNumber, Parts>,
    ignored: HashSet<(u16, Option<u16>)>,
    pub(crate) wires: Vec<Wire>,
    pub(crate) bodies: Vec<Body>,
    /// Wires that are connected where they lie over each other.
    pub(crate) joins: Vec<[u8; 2]>,
    /// Wires that are connected where they touch side by side.
    pub(crate) abuts: Vec<[u8; 2]>,
    /// Wires, and others whose net their pieces have that touch them. Those are no pins.
    pub(crate) rims: Vec<[Parts; 2]>,
    /// Wires with a high resistance. A net that only they hold together is a warning.
    pub(crate) weak: Parts,
    pub(crate) grounds: Vec<Ground>,
    pub(crate) forbidden: Vec<(Expr, String)>,
    /// What lengths in the netlist are multiples of, in metres.
    pub(crate) unit: f64,
}

/// How far apart the sizes of coils may be, as the rules of IHP have it: the edges of a coil are at
/// odd angles and end on a grid.
const COIL_TOLERANCES: &str = "s=5% d=5%";

/// The kinds of devices: what `.device` of `ohmic-lvs` says about them, how many pins are edges, and the sizes to
/// write.
const KINDS: [(&str, &str, usize, &[&str]); 9] = [
    ("transistor", "kind=transistor", 2, &["w", "l"]),
    ("resistor", "kind=resistor", 2, &["w", "l"]),
    ("varactor", "kind=cell", 1, &["w", "l"]),
    // Two gates in one well, which can be exchanged as the ends of a transistor can.
    ("twin-varactor", "kind=transistor compare=(w l nx)", 0, &[]),
    // The third pin of four is the other end, and the second one the tap.
    ("inductor", "kind=inductor compare=(w s d nr_r) parallel=no series=no", 2, &[]),
    ("tapped-inductor", "kind=transistor compare=(w s d nr_r) parallel=no", 3, &[]),
    ("capacitor", "kind=capacitor", 0, &["w", "l"]),
    ("diode", "kind=diode", 0, &["area", "perimeter"]),
    ("bipolar", "kind=bipolar", 0, &[]),
];

/// The processes that Ohmic knows, with their files.
const BUILT_IN: [(&str, &str); 3] = [
    ("sky130", include_str!("../rules/sky130.layers")),
    ("gf180mcu", include_str!("../rules/gf180mcu.layers")),
    ("sg13g2", include_str!("../rules/sg13g2.layers")),
];

impl Rules {
    /// The names of the processes that need no file.
    pub fn built_in() -> impl Iterator<Item = &'static str> {
        BUILT_IN.iter().map(|(name, _)| *name)
    }

    /// The rules of a process that needs no file, as text.
    pub fn text_of(process: &str) -> Option<&'static str> {
        BUILT_IN.iter().find(|(name, _)| *name == process).map(|(_, text)| *text)
    }

    /// Reads the rules in `text`, whose number in messages is `source`. `choices` are the values of
    /// what the layers do not tell, as the names of an `option` and of its value.
    pub fn read(
        source: SourceId,
        text: &str,
        choices: &[(String, String)],
    ) -> Result<Self, Vec<Diagnostic>> {
        let mut reader = Reader {
            rules: Self {
                layers: HashMap::new(),
                labels: HashMap::new(),
                marks: HashMap::new(),
                ignored: HashSet::new(),
                wires: Vec::new(),
                bodies: Vec::new(),
                joins: Vec::new(),
                abuts: Vec::new(),
                rims: Vec::new(),
                weak: 0,
                grounds: Vec::new(),
                forbidden: Vec::new(),
                unit: 1.0,
            },
            names: HashMap::new(),
            drawn: 0,
            options: HashMap::new(),
            choices: choices.iter().cloned().collect(),
        };
        let mut problems = Vec::new();
        for statement in statements(source, text) {
            problems.extend(reader.statement(&statement, text).err());
        }
        if problems.is_empty()
            && let Err(message) = reader.check_choices()
        {
            problems.push(Diagnostic::error(BAD_RULE, message, Span::new(source, 0, 0)));
        }
        if problems.is_empty() && reader.rules.wires.is_empty() {
            let message = "the file has no `wire`, so nothing can be connected";
            problems.push(Diagnostic::error(BAD_RULE, message, Span::new(source, 0, 0)));
        }
        if problems.is_empty() { Ok(reader.rules) } else { Err(problems) }
    }

    /// What a comparison has to know about the devices, as rules of `ohmic-lvs`.
    pub fn for_comparison(&self) -> String {
        let mut rules = String::new();
        for device in self.bodies.iter().flat_map(|body| &body.devices) {
            let Device { name, kind, .. } = device;
            let _ = writeln!(rules, ".device {name} {kind}");
            if device.measure == Measure::Coil {
                let _ = writeln!(rules, ".tolerance {name} {COIL_TOLERANCES}");
            }
        }
        rules
    }

    /// The parts whose places a text marks, if it means a device.
    pub(crate) fn marked(&self, text: &Text) -> Option<Parts> {
        let parts = *self.marks.get(&text.layer)?;
        let text = text.text.trim().to_lowercase();
        let devices = self.bodies.iter().flat_map(|body| &body.devices);
        let mut marks = devices.filter_map(|device| device.mark.as_ref());
        marks.any(|mark| mark.fits(&text)).then_some(parts)
    }

    /// The parts whose area and outline some device needs.
    pub(crate) fn measured(&self) -> Parts {
        let devices = self.bodies.iter().flat_map(|body| &body.devices);
        let measured = devices.flat_map(Device::measured);
        measured.fold(self.device_places(), |all, measured| all | measured.of)
    }

    /// The parts that are places of devices.
    pub(crate) fn device_places(&self) -> Parts {
        let bodies = self.bodies.iter().enumerate();
        let places = bodies.filter(|(_, body)| !body.devices.is_empty());
        places.fold(0, |all, (at, _)| all | 1 << (self.wires.len() + at))
    }

    /// The name of the first of these parts.
    pub(crate) fn name_of(&self, parts: Parts) -> &str {
        let at = parts.trailing_zeros() as usize;
        let body = || self.bodies.get(at - self.wires.len()).map_or("", |body| &body.name);
        self.wires.get(at).map_or_else(body, |wire| &wire.name)
    }

    /// Whether the rules say what a layer is, or that it does not matter.
    pub(crate) fn knows(&self, layer: LayerNumber) -> bool {
        self.layers.contains_key(&layer)
            || self.labels.contains_key(&layer)
            || self.marks.contains_key(&layer)
            || self.ignored.contains(&(layer.0, None))
            || self.ignored.contains(&(layer.0, Some(layer.1)))
    }
}

#[derive(Clone, Copy, Debug)]
struct Token<'a> {
    text: &'a str,
    span: Span,
}

/// Splits a file into statements. A line that begins with a space continues the one before.
fn statements(source: SourceId, text: &str) -> Vec<Vec<Token<'_>>> {
    let mut found: Vec<Vec<Token>> = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let code = line.split('#').next().unwrap_or("");
        let tokens = tokens(code).map(|(at, text)| {
            let first = (start + at) as u32;
            Token { text, span: Span::new(source, first, first + text.len() as u32) }
        });
        let tokens: Vec<Token> = tokens.collect();
        match found.last_mut() {
            Some(last) if code.starts_with([' ', '\t']) => last.extend(tokens),
            _ if tokens.is_empty() => {}
            _ => found.push(tokens),
        }
        start += line.len();
    }
    found
}

fn tokens(line: &str) -> impl Iterator<Item = (usize, &str)> {
    const SIGNS: &str = "&|!()=:<>";
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = &line[at..];
        at += rest.len() - rest.trim_start().len();
        let rest = &line[at..];
        let first = rest.chars().next()?;
        let is_part = |letter: char| !letter.is_whitespace() && !SIGNS.contains(letter);
        let length = if [">=", "<="].iter().any(|sign| rest.starts_with(sign)) {
            2
        } else if is_part(first) {
            rest.find(|letter| !is_part(letter)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let start = at;
        at += length;
        Some((start, &line[start..at]))
    })
}

fn refuse<T>(message: impl Into<String>, span: Span) -> Result<T, Diagnostic> {
    Err(Diagnostic::error(BAD_RULE, message, span))
}

/// What a name stands for.
#[derive(Clone)]
struct Name {
    place: Expr,
    /// The wires or the zone that it is, if any.
    parts: Parts,
}

struct Reader {
    rules: Rules,
    names: HashMap<String, Name>,
    /// How many layers there are.
    drawn: u8,
    /// What the layers do not tell, with the values that it can have.
    options: HashMap<String, Vec<String>>,
    choices: HashMap<String, String>,
}

/// The tokens of a statement that are still to be read.
struct Rest<'a, 'b> {
    tokens: &'a [Token<'b>],
    /// Where to point if something is missing at the end.
    end: Span,
}

impl<'b> Rest<'_, 'b> {
    fn peek(&self) -> &'b str {
        self.tokens.first().map_or("", |token| token.text)
    }

    fn next(&mut self, wanted: &str) -> Result<Token<'b>, Diagnostic> {
        let Some((first, rest)) = self.tokens.split_first() else {
            return refuse(format!("expected {wanted}"), self.end);
        };
        self.tokens = rest;
        Ok(*first)
    }

    fn sign(&mut self, sign: &str) -> Result<(), Diagnostic> {
        let token = self.next(&format!("`{sign}`"))?;
        if token.text == sign {
            Ok(())
        } else {
            refuse(format!("expected `{sign}` and not `{}`", token.text), token.span)
        }
    }

    fn done(&self) -> Result<(), Diagnostic> {
        self.tokens.first().map_or(Ok(()), |token| {
            refuse(format!("`{}` is not expected here", token.text), token.span)
        })
    }
}

/// Each wire of one set with each of the other.
fn pairs(one: u128, other: u128) -> impl Iterator<Item = [u8; 2]> {
    bits(one).flat_map(move |a| bits(other).map(move |b| [a, b]))
}

impl Reader {
    fn statement(&mut self, tokens: &[Token], text: &str) -> Result<(), Diagnostic> {
        let Some((first, tokens)) = tokens.split_first() else { return Ok(()) };
        let end = tokens.last().unwrap_or(first).span;
        let mut rest = Rest { tokens, end };
        match first.text {
            "unit" => {
                let token = rest.next("a length, such as `1u`")?;
                match parse_number(token.text) {
                    Some(unit) if unit > 0.0 => self.rules.unit = unit,
                    _ => return refuse("a unit is a positive length, such as `1u`", token.span),
                }
            }
            "layer" => self.layer(&mut rest)?,
            "ignore" => {
                while !rest.tokens.is_empty() {
                    let token = rest.next("a layer")?;
                    let (layer, kind) = layer_number(token)?;
                    self.rules.ignored.insert((layer, kind));
                }
            }
            "let" => {
                let name = self.new_name(&mut rest)?;
                rest.sign("=")?;
                let place = self.any(&mut rest)?;
                self.names.insert(name, Name { place, parts: 0 });
            }
            "option" => self.option(&mut rest)?,
            "when" => {
                if self.is_chosen(&mut rest)? {
                    return self.statement(rest.tokens, text);
                }
                rest.tokens = &[];
            }
            "zone" => self.zone(&mut rest, first.span)?,
            "island" => self.island(&mut rest, first.span)?,
            "mark" => self.mark(&mut rest)?,
            "wire" => {
                let name = self.new_name(&mut rest)?;
                rest.sign("=")?;
                let place = self.any(&mut rest)?;
                let parts = self.new_wire(&name, &place, first.span)?;
                self.names.insert(name, Name { place, parts });
            }
            "label" => self.label(&mut rest)?,
            "join" | "abut" => self.join(&mut rest, first.text == "join")?,
            "rim" => {
                let pair = [self.wire(&mut rest)?, self.wire(&mut rest)?];
                self.rules.rims.push(pair);
                self.rules.abuts.extend(pairs(pair[0], pair[1]));
            }
            "weak" => {
                self.rules.weak |= self.wire(&mut rest)?;
                while !rest.tokens.is_empty() {
                    self.rules.weak |= self.wire(&mut rest)?;
                }
            }
            "ground" => {
                // Islands are not part of it.
                let wire = self.wire(&mut rest)?.trailing_zeros() as u8;
                let name = rest.next("the name of the net")?.text.to_owned();
                rest.sign("=")?;
                let place = self.any(&mut rest)?;
                self.rules.grounds.push(Ground { wire, name, place });
            }
            "forbid" => self.complain(&mut rest, text, Severity::Error)?,
            "warn" => self.complain(&mut rest, text, Severity::Warning)?,
            "device" => self.device(&mut rest, first.span)?,
            other => {
                let message = format!(
                    "`{other}` is no rule; there are `unit`, `layer`, `ignore`, `let`, `wire`, \
                     `island`, `label`, `join`, `abut`, `rim`, `weak`, `ground`, `zone`, `mark`, \
                     `forbid`, `warn`, `device`, `option` and `when`"
                );
                return refuse(message, first.span);
            }
        }
        rest.done()
    }

    fn label(&mut self, rest: &mut Rest) -> Result<(), Diagnostic> {
        let wire = self.wire(rest)?;
        while !rest.tokens.is_empty() {
            let token = rest.next("a layer")?;
            if self.rules.labels.insert(whole_layer(token)?, wire).is_some() {
                return refuse("the texts of this layer already have a wire", token.span);
            }
        }
        Ok(())
    }

    /// Connects the first wire to each of the others: through its area, or else its edges.
    fn join(&mut self, rest: &mut Rest, through_area: bool) -> Result<(), Diagnostic> {
        let one = self.wire(rest)?;
        loop {
            let other = self.wire(rest)?;
            let list = if through_area { &mut self.rules.joins } else { &mut self.rules.abuts };
            list.extend(pairs(one, other));
            if rest.tokens.is_empty() {
                return Ok(());
            }
        }
    }

    /// The message is the text behind the colon, as it is written.
    fn complain(
        &mut self,
        rest: &mut Rest,
        text: &str,
        severity: Severity,
    ) -> Result<(), Diagnostic> {
        let span = rest.end;
        let place = self.any(rest)?;
        let mut unless = None;
        if rest.peek() == "unless" {
            rest.next("`unless`")?;
            rest.sign("marked")?;
            unless = Some(self.marked(rest)?);
        }
        rest.sign(":")?;
        let start = rest.next("a message")?.span.start as usize;
        let message = text[start..rest.end.end as usize].to_owned();
        rest.tokens = &[];
        if unless.is_none() && severity == Severity::Error {
            self.rules.forbidden.push((place, message));
            return Ok(());
        }
        self.count_part(span)?;
        let (name, over) = (String::new(), unless.as_ref().map_or(0, |mark| mark.zone));
        let complaint = Some(Complaint { severity, message, unless });
        let body = Body { name, place, devices: Vec::new(), beside: 0, over, complaint };
        self.rules.bodies.push(body);
        Ok(())
    }

    fn layer(&mut self, rest: &mut Rest) -> Result<(), Diagnostic> {
        let name = self.new_name(rest)?;
        if self.drawn == 64 {
            return refuse("there can be 64 layers", rest.end);
        }
        let place = Expr::Layer(self.drawn);
        loop {
            let layer = whole_layer(rest.next("a layer, such as `68/20`")?)?;
            *self.rules.layers.entry(layer).or_default() |= 1 << self.drawn;
            if rest.tokens.is_empty() {
                break;
            }
        }
        self.drawn += 1;
        self.names.insert(name, Name { place, parts: 0 });
        Ok(())
    }

    /// `option mim 1p0 1p5`: a name, and the values that it can have.
    fn option(&mut self, rest: &mut Rest) -> Result<(), Diagnostic> {
        let name = rest.next("the name of the option")?;
        let mut values = vec![rest.next("a value")?.text.to_owned()];
        values.extend(rest.tokens.iter().map(|token| token.text.to_owned()));
        rest.tokens = &[];
        if self.options.insert(name.text.to_owned(), values).is_some() {
            return refuse(format!("there already is an option `{}`", name.text), name.span);
        }
        Ok(())
    }

    /// Reads `mim=1p0`, or `mim=none|1p0` with several values, and whether one of them is so.
    fn is_chosen(&self, rest: &mut Rest) -> Result<bool, Diagnostic> {
        let name = rest.next("the name of an option")?;
        let Some(values) = self.options.get(name.text) else {
            return refuse(format!("nothing above has the option `{}`", name.text), name.span);
        };
        rest.sign("=")?;
        let chosen = self.choices.get(name.text).map_or("none", |chosen| chosen);
        let mut is_chosen = false;
        loop {
            let value = rest.next("a value or `none`")?;
            if value.text != "none" && !values.iter().any(|known| known == value.text) {
                let message = format!("`{}` is no value of `{}`", value.text, name.text);
                return refuse(message, value.span);
            }
            is_chosen |= value.text == chosen;
            if rest.peek() != "|" {
                return Ok(is_chosen);
            }
            rest.sign("|")?;
        }
    }

    /// Whether all choices are among the options of the process.
    fn check_choices(&self) -> Result<(), String> {
        let list = |names: Vec<&String>| {
            let names: Vec<_> = names.into_iter().map(|name| format!("`{name}`")).collect();
            names.join(", ")
        };
        for (name, value) in &self.choices {
            let Some(values) = self.options.get(name) else {
                let mut known: Vec<&String> = self.options.keys().collect();
                known.sort_unstable();
                return Err(if known.is_empty() {
                    "this process has no options".to_owned()
                } else {
                    format!("there is no option `{name}`; this process has {}", list(known))
                });
            };
            if !values.contains(value) {
                let values = list(values.iter().collect());
                return Err(format!("the option `{name}` can be {values} and not `{value}`"));
            }
        }
        Ok(())
    }

    /// Adds a wire, or another place of one, and gives its bit.
    fn new_wire(&mut self, name: &str, place: &Expr, span: Span) -> Result<Parts, Diagnostic> {
        if !self.rules.bodies.is_empty() {
            return refuse("all wires come before the first `zone` and `device`", span);
        }
        self.count_part(span)?;
        self.rules.wires.push(Wire { name: name.to_owned(), place: place.clone() });
        Ok(1 << (self.rules.wires.len() - 1))
    }

    /// `island pwell = cut`: places of a wire that are cut off from the others beside them.
    fn island(&mut self, rest: &mut Rest, span: Span) -> Result<(), Diagnostic> {
        let name = rest.tokens.first().map_or("", |token| token.text).to_owned();
        self.wire(rest)?;
        rest.sign("=")?;
        let place = self.any(rest)?;
        let parts = self.new_wire(&name, &place, span)?;
        if let Some(known) = self.names.get_mut(&name) {
            known.parts |= parts;
            known.place = Expr::Or(vec![known.place.clone(), place]);
        }
        Ok(())
    }

    /// `zone hole = !ptap beside ptap`: a place that conducts nothing, but that texts can mark.
    fn zone(&mut self, rest: &mut Rest, span: Span) -> Result<(), Diagnostic> {
        let name = self.new_name(rest)?;
        rest.sign("=")?;
        let place = self.any(rest)?;
        let mut beside = 0;
        if rest.peek() == "beside" {
            rest.next("`beside`")?;
            beside = self.wire(rest)?;
        }
        self.count_part(span)?;
        let parts = 1 << (self.rules.wires.len() + self.rules.bodies.len());
        let body = Body {
            name: name.clone(),
            place: place.clone(),
            devices: Vec::new(),
            beside,
            over: 0,
            complaint: None,
        };
        self.rules.bodies.push(body);
        self.names.insert(name, Name { place, parts });
        Ok(())
    }

    fn mark(&mut self, rest: &mut Rest) -> Result<(), Diagnostic> {
        let parts = self.part(rest)?;
        while !rest.tokens.is_empty() {
            let layer = whole_layer(rest.next("a layer")?)?;
            *self.rules.marks.entry(layer).or_default() |= parts;
        }
        Ok(())
    }

    /// Wires and bodies share the 128 bits of a number.
    fn count_part(&self, span: Span) -> Result<(), Diagnostic> {
        let count = self.rules.wires.len() + self.rules.bodies.len();
        if count >= 128 {
            return refuse("there can be 128 wires and places of devices", span);
        }
        Ok(())
    }

    fn new_name(&self, rest: &mut Rest) -> Result<String, Diagnostic> {
        let token = rest.next("a name")?;
        if !token.text.starts_with(|letter: char| letter.is_ascii_alphabetic()) {
            return refuse("a name begins with a letter", token.span);
        }
        if self.names.contains_key(token.text) {
            return refuse(format!("`{}` already has a meaning", token.text), token.span);
        }
        Ok(token.text.to_owned())
    }

    fn known(&self, token: Token) -> Result<&Name, Diagnostic> {
        self.names.get(token.text).map_or_else(
            || refuse(format!("nothing above has the name `{}`", token.text), token.span),
            Ok,
        )
    }

    /// The parts of a wire or zone.
    fn part(&self, rest: &mut Rest) -> Result<Parts, Diagnostic> {
        let token = rest.next("the name of a wire or zone")?;
        match self.known(token)?.parts {
            0 => refuse(format!("`{}` is no wire or zone", token.text), token.span),
            parts => Ok(parts),
        }
    }

    /// The parts of a wire.
    fn wire(&self, rest: &mut Rest) -> Result<Parts, Diagnostic> {
        let token = rest.next("the name of a wire")?;
        let parts = self.known(token)?.parts;
        if parts == 0 || parts.trailing_zeros() as usize >= self.rules.wires.len() {
            return refuse(format!("`{}` is no wire", token.text), token.span);
        }
        Ok(parts)
    }

    /// `marked hole rfnmos`, behind its first word.
    fn marked(&self, rest: &mut Rest) -> Result<Mark, Diagnostic> {
        let token = rest.next("the name of a zone")?;
        let zone = self.known(token)?.parts;
        if zone == 0 || (zone.trailing_zeros() as usize) < self.rules.wires.len() {
            return refuse(format!("`{}` is no zone", token.text), token.span);
        }
        Ok(Mark { zone, text: rest.next("a text")?.text.to_lowercase() })
    }

    fn any(&self, rest: &mut Rest) -> Result<Expr, Diagnostic> {
        let mut parts = vec![self.all(rest)?];
        while rest.peek() == "|" {
            rest.sign("|")?;
            parts.push(self.all(rest)?);
        }
        Ok(if parts.len() == 1 { parts.remove(0) } else { Expr::Or(parts) })
    }

    fn all(&self, rest: &mut Rest) -> Result<Expr, Diagnostic> {
        let mut parts = vec![self.one(rest)?];
        while rest.peek() == "&" {
            rest.sign("&")?;
            parts.push(self.one(rest)?);
        }
        Ok(if parts.len() == 1 { parts.remove(0) } else { Expr::And(parts) })
    }

    fn one(&self, rest: &mut Rest) -> Result<Expr, Diagnostic> {
        let token = rest.next("a layer")?;
        match token.text {
            "!" => Ok(Expr::Not(Box::new(self.one(rest)?))),
            "(" => {
                let inner = self.any(rest)?;
                rest.sign(")")?;
                Ok(inner)
            }
            _ => Ok(self.known(token)?.place.clone()),
        }
    }

    fn device(&mut self, rest: &mut Rest, span: Span) -> Result<(), Diagnostic> {
        let name = rest.next("the name of the device")?.text.to_owned();
        let kind = rest.next("a kind of device")?;
        let Some(&(_, traits, ends, sizes)) = KINDS.iter().find(|known| known.0 == kind.text)
        else {
            let known: Vec<_> = KINDS.iter().map(|known| format!("`{}`", known.0)).collect();
            return refuse(format!("a device is one of {}", known.join(", ")), kind.span);
        };
        let measure = match kind.text {
            "inductor" | "tapped-inductor" => Measure::Coil,
            "twin-varactor" => Measure::Fingers,
            _ if ends > 0 => Measure::Edges,
            _ => Measure::Rectangle,
        };
        rest.sign("=")?;
        let place = self.any(rest)?;
        let size =
            |name: &&str| Some(((*name).to_owned(), Measured { quantity: quantity(name)?, of: 0 }));
        let sizes = sizes.iter().filter_map(size).collect();
        let (pins, limits) = (Vec::new(), Vec::new());
        let mut device = Device {
            name,
            kind: traits,
            measure,
            pins,
            limits,
            mark: None,
            unless: 0,
            unless_mark: None,
            within: 0,
            lines: None,
            sizes,
        };
        while !rest.tokens.is_empty() {
            let clause = rest.next("a clause")?;
            match clause.text {
                "pins" => device.pins = self.pins(rest)?,
                "if" => device.limits = self.limits(rest)?,
                "sizes" => device.sizes = self.written_sizes(rest)?,
                "marked" => device.mark = Some(self.marked(rest)?),
                "unless" if rest.peek() == "marked" => {
                    rest.next("`marked`")?;
                    device.unless_mark = Some(self.marked(rest)?);
                }
                "unless" => device.unless |= self.wire(rest)?,
                "lines" => device.lines = Some(self.any(rest)?),
                "where" => device.within |= self.part(rest)?,
                other => {
                    let message = format!(
                        "expected `pins`, `if`, `marked`, `unless`, `where`, `lines` or `sizes` and not \
                         `{other}`"
                    );
                    return refuse(message, clause.span);
                }
            }
        }
        if device.pins.is_empty() {
            return refuse("a device needs `pins`", span);
        }
        if matches!(measure, Measure::Coil | Measure::Fingers) && device.lines.is_none() {
            return refuse(format!("a {} needs `lines`", kind.text), span);
        }
        let edges = device.pins.iter().filter(|pin| matches!(pin, Pin::Edge(_))).count();
        // The plate of a capacitor under a gate lies beside it.
        if edges != ends && (edges, kind.text) != (1, "capacitor") {
            let message = "a transistor, resistor or inductor has two pins with `edge:`, a tapped \
                           inductor three, a varactor one, a capacitor one or none, and others \
                           have none";
            return refuse(message, span);
        }
        let mut bodies = self.rules.bodies.iter_mut();
        if let Some(body) = bodies.find(|body| !body.devices.is_empty() && body.place == place) {
            body.add(device);
            return Ok(());
        }
        self.count_part(span)?;
        let name = device.name.clone();
        let mut body =
            Body { name, place, devices: Vec::new(), beside: 0, over: 0, complaint: None };
        body.add(device);
        self.rules.bodies.push(body);
        Ok(())
    }

    fn pins(&self, rest: &mut Rest) -> Result<Vec<Pin>, Diagnostic> {
        let mut pins = Vec::new();
        while !is_clause(rest.peek()) {
            if rest.peek() == "net" {
                rest.next("a pin")?;
                rest.sign(":")?;
                pins.push(Pin::Ground(self.ground(rest)?));
                continue;
            }
            let is_edge = rest.peek() == "edge";
            if is_edge {
                rest.next("a pin")?;
                rest.sign(":")?;
            }
            let mut wire = self.wire(rest)?;
            while rest.peek() == "|" {
                rest.sign("|")?;
                wire |= self.wire(rest)?;
            }
            pins.push(if is_edge { Pin::Edge(wire) } else { Pin::Over(wire) });
        }
        Ok(pins)
    }
}

impl Reader {
    fn ground(&self, rest: &mut Rest) -> Result<u8, Diagnostic> {
        let token = rest.next("the net of a `ground`")?;
        let place = self.rules.grounds.iter().position(|ground| ground.name == token.text);
        place.map_or_else(
            || refuse(format!("no `ground` above has the net `{}`", token.text), token.span),
            |at| Ok(at as u8),
        )
    }
}

fn quantity(name: &str) -> Option<Quantity> {
    Some(match name {
        "w" => Quantity::Width,
        "l" => Quantity::Length,
        "area" => Quantity::Area,
        "perimeter" => Quantity::Perimeter,
        "count" => Quantity::Count,
        _ => return None,
    })
}

/// Whether a clause of a device begins here, or nothing is left.
fn is_clause(word: &str) -> bool {
    ["", "pins", "if", "sizes", "marked", "unless", "where", "lines"].contains(&word)
}

impl Reader {
    /// `w`, or `w:emitter` for a wire in the device.
    fn measured(&self, rest: &mut Rest) -> Result<Measured, Diagnostic> {
        let token = rest.next("a size")?;
        let Some(quantity) = quantity(token.text) else {
            return refuse("a size is `w`, `l`, `area`, `perimeter` or `count`", token.span);
        };
        if rest.peek() == ":" {
            rest.sign(":")?;
            return Ok(Measured { quantity, of: self.part(rest)? });
        }
        if quantity == Quantity::Count {
            return refuse("only pieces of a wire are counted, as in `count:emitter`", token.span);
        }
        Ok(Measured { quantity, of: 0 })
    }

    fn limits(&self, rest: &mut Rest) -> Result<Vec<Limit>, Diagnostic> {
        let mut limits = Vec::new();
        while !is_clause(rest.peek()) {
            let measured = self.measured(rest)?;
            let sign = rest.next("`<` or `>=`")?;
            let number = rest.next("a number")?;
            let Some(value) = parse_number(number.text) else {
                return refuse(format!("`{}` is no number", number.text), number.span);
            };
            let (least, below) = match sign.text {
                ">=" => (Some(value), None),
                "<" => (None, Some(value)),
                _ => return refuse("a limit is written with `<` or `>=`", sign.span),
            };
            limits.push(Limit { measured, least, below });
        }
        Ok(limits)
    }

    /// `sizes w l`, `sizes a=area`, `sizes we=w:emitter` or `sizes none`.
    fn written_sizes(&self, rest: &mut Rest) -> Result<Vec<(String, Measured)>, Diagnostic> {
        let mut sizes = Vec::new();
        if rest.peek() == "none" {
            rest.next("a size")?;
            return Ok(sizes);
        }
        while !is_clause(rest.peek()) {
            let name = rest.next("a size")?;
            let measured = if rest.peek() == "=" {
                rest.sign("=")?;
                self.measured(rest)?
            } else {
                self.measured(&mut Rest { tokens: &[name], end: name.span })?
            };
            sizes.push((name.text.to_owned(), measured));
        }
        Ok(sizes)
    }
}

/// `68/20`, or `68/*` for all types of the layer.
fn layer_number(token: Token) -> Result<(u16, Option<u16>), Diagnostic> {
    let parts = token.text.split_once('/').and_then(|(layer, kind)| {
        let kind = if kind == "*" { None } else { Some(kind.parse().ok()?) };
        Some((layer.parse().ok()?, kind))
    });
    parts.map_or_else(
        || refuse("a layer is written as number and type, such as `68/20`", token.span),
        Ok,
    )
}

fn whole_layer(token: Token) -> Result<LayerNumber, Diagnostic> {
    match layer_number(token)? {
        (layer, Some(kind)) => Ok((layer, kind)),
        _ => refuse("`*` can only be ignored", token.span),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "layer m 1/0\nlayer d 2/0\nlayer p 3/0\nlet gate = d & p\n\
                        wire metal = m\nwire poly = p\nwire sd = d & !p\n";

    fn read(text: &str) -> Result<Rules, Vec<Diagnostic>> {
        Rules::read(SourceId(0), text, &[])
    }

    #[test]
    fn sets_of_layers_have_the_usual_order() {
        let rules = read("layer a 1/0\nlayer b 2/0 2/1\nlayer c 3/0\nwire w = a | !b & (c | a)\n");
        let rules = rules.unwrap();
        let place = &rules.wires[0].place;
        for drawn in 0..8 {
            let [a, b, c] = [0, 1, 2].map(|layer| drawn >> layer & 1 == 1);
            assert_eq!(place.holds(drawn), a || !b && c, "{drawn}");
        }
        assert_eq!(rules.layers[&(2, 1)], 2);
    }

    #[test]
    fn devices_at_one_place_are_told_apart_by_size() {
        let text = format!(
            "{BASE}device narrow transistor = gate pins edge:sd poly edge:sd\n  if w<0.42\n\
             device wide transistor = gate # others\n  pins edge:sd poly edge:sd sizes width=w l\n"
        );
        let rules = read(&text).unwrap();
        assert_eq!(rules.bodies.len(), 1);
        let [narrow, wide] = &rules.bodies[0].devices[..] else { panic!() };
        assert_eq!((narrow.limits[0].least, narrow.limits[0].below), (None, Some(0.42)));
        assert_eq!(wide.pins, [Pin::Edge(4), Pin::Over(2), Pin::Edge(4)]);
        assert_eq!(
            wide.sizes[0],
            ("width".to_owned(), Measured { quantity: Quantity::Width, of: 0 })
        );
    }

    #[test]
    fn options_choose_rules() {
        let text = format!(
            "{BASE}option mim 1f 2f\nwhen mim=none|1f wire x = m & p\nwhen mim=2f wire y = m & p\n"
        );
        let wires = |choices: &[(&str, &str)]| {
            let choices: Vec<_> = choices
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            let rules = Rules::read(SourceId(0), &text, &choices);
            rules.map(|rules| rules.wires.last().unwrap().name.clone())
        };
        assert_eq!(wires(&[]).unwrap(), "x");
        assert_eq!(wires(&[("mim", "1f")]).unwrap(), "x");
        assert_eq!(wires(&[("mim", "2f")]).unwrap(), "y");
        for (choice, part) in
            [(("mim", "3f"), "can be `1f`, `2f`"), (("metal", "1f"), "this process has `mim`")]
        {
            let found = wires(&[choice]).unwrap_err();
            assert!(found[0].message.contains(part), "{}", found[0].message);
        }
    }

    #[test]
    fn a_comparison_learns_the_kinds_of_devices() {
        let text = format!(
            "{BASE}device coil inductor = m & !d pins edge:metal edge:metal lines m\n\
             device n transistor = gate pins edge:sd poly edge:sd\n"
        );
        let rules = read(&text).unwrap().for_comparison();
        assert!(rules.contains(".device coil kind=inductor compare=(w s d nr_r)"), "{rules}");
        assert!(rules.contains(".tolerance coil s=5% d=5%\n"), "{rules}");
        assert!(rules.contains(".device n kind=transistor\n"), "{rules}");
    }

    #[test]
    fn mistakes_have_a_place() {
        for (text, part) in [
            ("layer m 9/0", "already has a meaning"),
            ("layer n 9", "number and type"),
            ("layer n 9/*", "can only be ignored"),
            ("wire x = metal &", "expected a layer"),
            ("wire x = (m", "expected `)`"),
            ("wire x = nothing", "nothing above"),
            ("join metal gate", "is no wire"),
            ("label metal 5/0 5/0", "already have a wire"),
            ("device x wire = gate", "a device is"),
            ("device x varactor = gate pins edge:sd edge:sd", "a varactor one"),
            ("device x diode = gate", "needs `pins`"),
            ("device x diode = gate pins edge:sd", "two pins"),
            ("device x diode = gate pins sd if w=2", "`<` or `>=`"),
            ("device x diode = gate pins sd sizes depth", "a size is"),
            ("unit 0", "positive"),
            ("zone z = m\nwire x = m", "before the first `zone`"),
            ("zone z = m\nmark z 7/0\ndevice x diode = gate pins sd marked metal a", "is no zone"),
            ("device x inductor = m pins edge:metal edge:metal", "needs `lines`"),
            ("island gate = m", "is no wire"),
            ("option mim 1f 2f\nwhen mim=3f forbid m : no", "is no value of `mim`"),
            ("when mim=3f forbid m : no", "`mim`"),
            ("forbid m unless metal : no", "expected `marked`"),
            ("weak", "expected"),
            ("weak metal gate", "is no wire"),
            ("warn m", "expected `:`"),
            ("polygon", "is no rule"),
        ] {
            let found = read(&format!("{BASE}{text}\n")).unwrap_err();
            assert_eq!(found.len(), 1, "{text}: {found:?}");
            assert!(found[0].message.contains(part), "{text}: {}", found[0].message);
            assert!(found[0].span.start as usize >= BASE.len());
        }
        assert!(read("").is_err());
    }

    #[test]
    fn the_built_in_rules_can_be_read() {
        for (name, text) in BUILT_IN {
            let rules = read(text);
            assert!(rules.is_ok(), "{name}: {:?}", rules.err());
        }
    }
}
