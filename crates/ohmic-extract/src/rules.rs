//! The file that says what the layers of a process mean.

use std::collections::{HashMap, HashSet};

use ohmic_base::{Diagnostic, SourceId, Span, parse_number};

use crate::code::BAD_RULE;
use crate::gds::LayerNumber;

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pin {
    /// A wire that touches the device from outside.
    Edge(u8),
    /// A wire at the place of the device.
    Over(u8),
    /// A net that a `ground` names.
    Ground(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quantity {
    Width,
    Length,
    Area,
    Perimeter,
}

/// `w>=0.42`: a limit in the units of the netlist.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Limit {
    pub(crate) quantity: Quantity,
    pub(crate) least: Option<f64>,
    pub(crate) below: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Device {
    pub(crate) name: String,
    /// What a comparison calls this kind of device.
    kind: &'static str,
    pub(crate) measure: Measure,
    pub(crate) pins: Vec<Pin>,
    pub(crate) limits: Vec<Limit>,
    /// The parameters to write, by name.
    pub(crate) sizes: Vec<(String, Quantity)>,
}

/// A place where a device is. The first one whose limits fit counts.
#[derive(Clone, Debug)]
pub(crate) struct Body {
    pub(crate) place: Expr,
    pub(crate) devices: Vec<Device>,
}

/// What the layers of a process are, and what makes a device.
#[derive(Clone, Debug)]
pub struct Rules {
    /// What a drawn layer sets in the numbers that [`Expr::holds`] reads.
    pub(crate) layers: HashMap<LayerNumber, u64>,
    /// The wire that the texts of a layer name.
    pub(crate) labels: HashMap<LayerNumber, u8>,
    ignored: HashSet<(u16, Option<u16>)>,
    pub(crate) wires: Vec<Wire>,
    pub(crate) bodies: Vec<Body>,
    /// Wires that are connected where they lie over each other.
    pub(crate) joins: Vec<[u8; 2]>,
    /// Wires that are connected where they touch side by side.
    pub(crate) abuts: Vec<[u8; 2]>,
    pub(crate) grounds: Vec<Ground>,
    pub(crate) forbidden: Vec<(Expr, String)>,
    /// What lengths in the netlist are multiples of, in metres.
    pub(crate) unit: f64,
}

/// The kinds of devices: what a comparison calls them, how many pins are edges, and the sizes to
/// write.
const KINDS: [(&str, &str, usize, &[&str]); 6] = [
    ("transistor", "transistor", 2, &["w", "l"]),
    ("resistor", "resistor", 2, &["w", "l"]),
    ("varactor", "cell", 1, &["w", "l"]),
    ("capacitor", "capacitor", 0, &["w", "l"]),
    ("diode", "diode", 0, &["area", "perimeter"]),
    ("bipolar", "bipolar", 0, &[]),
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

    /// Reads the rules in `text`, whose number in messages is `source`.
    pub fn read(source: SourceId, text: &str) -> Result<Self, Vec<Diagnostic>> {
        let mut reader = Reader {
            rules: Self {
                layers: HashMap::new(),
                labels: HashMap::new(),
                ignored: HashSet::new(),
                wires: Vec::new(),
                bodies: Vec::new(),
                joins: Vec::new(),
                abuts: Vec::new(),
                grounds: Vec::new(),
                forbidden: Vec::new(),
                unit: 1.0,
            },
            names: HashMap::new(),
            drawn: 0,
        };
        let mut problems = Vec::new();
        for statement in statements(source, text) {
            problems.extend(reader.statement(&statement, text).err());
        }
        if problems.is_empty() && reader.rules.wires.is_empty() {
            let message = "the file has no `wire`, so nothing can be connected";
            problems.push(Diagnostic::error(BAD_RULE, message, Span::new(source, 0, 0)));
        }
        if problems.is_empty() { Ok(reader.rules) } else { Err(problems) }
    }

    /// The names of all devices, each with the kind that `.device` of `ohmic-lvs` knows.
    pub fn devices(&self) -> impl Iterator<Item = (&str, &str)> {
        self.bodies
            .iter()
            .flat_map(|body| &body.devices)
            .map(|device| (&device.name[..], device.kind))
    }

    /// Whether the rules say what a layer is, or that it does not matter.
    pub(crate) fn knows(&self, layer: LayerNumber) -> bool {
        self.layers.contains_key(&layer)
            || self.labels.contains_key(&layer)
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
    wire: Option<u8>,
}

struct Reader {
    rules: Rules,
    names: HashMap<String, Name>,
    /// How many layers there are.
    drawn: u8,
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
                self.names.insert(name, Name { place, wire: None });
            }
            "wire" => {
                let name = self.new_name(&mut rest)?;
                rest.sign("=")?;
                let place = self.any(&mut rest)?;
                let wire = self.count_part(first.span)?;
                self.rules.wires.push(Wire { name: name.clone(), place: place.clone() });
                self.names.insert(name, Name { place, wire: Some(wire) });
            }
            "label" => {
                let wire = self.wire(&mut rest)?;
                while !rest.tokens.is_empty() {
                    let token = rest.next("a layer")?;
                    if self.rules.labels.insert(whole_layer(token)?, wire).is_some() {
                        return refuse("the texts of this layer already have a wire", token.span);
                    }
                }
            }
            "join" | "abut" => {
                let one = self.wire(&mut rest)?;
                loop {
                    let pair = [one, self.wire(&mut rest)?];
                    let list = if first.text == "join" {
                        &mut self.rules.joins
                    } else {
                        &mut self.rules.abuts
                    };
                    list.push(pair);
                    if rest.tokens.is_empty() {
                        break;
                    }
                }
            }
            "ground" => {
                let wire = self.wire(&mut rest)?;
                let name = rest.next("the name of the net")?.text.to_owned();
                rest.sign("=")?;
                let place = self.any(&mut rest)?;
                self.rules.grounds.push(Ground { wire, name, place });
            }
            "forbid" => self.forbid(&mut rest, text)?,
            "device" => self.device(&mut rest, first.span)?,
            other => {
                let message = format!(
                    "`{other}` is no rule; there are `unit`, `layer`, `ignore`, `let`, `wire`, \
                     `label`, `join`, `abut`, `ground`, `forbid` and `device`"
                );
                return refuse(message, first.span);
            }
        }
        rest.done()
    }

    /// The message is the text behind the colon, as it is written.
    fn forbid(&mut self, rest: &mut Rest, text: &str) -> Result<(), Diagnostic> {
        let place = self.any(rest)?;
        rest.sign(":")?;
        let start = rest.next("a message")?.span.start as usize;
        self.rules.forbidden.push((place, text[start..rest.end.end as usize].to_owned()));
        rest.tokens = &[];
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
        self.names.insert(name, Name { place, wire: None });
        Ok(())
    }

    /// Wires and bodies share the 128 bits of a number.
    fn count_part(&self, span: Span) -> Result<u8, Diagnostic> {
        let count = self.rules.wires.len() + self.rules.bodies.len();
        if count >= 128 {
            return refuse("there can be 128 wires and places of devices", span);
        }
        Ok(self.rules.wires.len() as u8)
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

    fn wire(&self, rest: &mut Rest) -> Result<u8, Diagnostic> {
        let token = rest.next("the name of a wire")?;
        match self.known(token)?.wire {
            Some(wire) => Ok(wire),
            None => refuse(format!("`{}` is no wire", token.text), token.span),
        }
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
        let Some(&(_, kind, ends, sizes)) = KINDS.iter().find(|known| known.0 == kind.text) else {
            let known: Vec<_> = KINDS.iter().map(|known| format!("`{}`", known.0)).collect();
            return refuse(format!("a device is one of {}", known.join(", ")), kind.span);
        };
        let measure = if ends > 0 { Measure::Edges } else { Measure::Rectangle };
        rest.sign("=")?;
        let place = self.any(rest)?;
        let size = |name: &&str| Some(((*name).to_owned(), quantity(name)?));
        let sizes = sizes.iter().filter_map(size).collect();
        let mut device =
            Device { name, kind, measure, pins: Vec::new(), limits: Vec::new(), sizes };
        while !rest.tokens.is_empty() {
            let clause = rest.next("a clause")?;
            match clause.text {
                "pins" => device.pins = self.pins(rest)?,
                "if" => device.limits = limits(rest)?,
                "sizes" => device.sizes = written_sizes(rest)?,
                other => {
                    let message = format!("expected `pins`, `if` or `sizes` and not `{other}`");
                    return refuse(message, clause.span);
                }
            }
        }
        if device.pins.is_empty() {
            return refuse("a device needs `pins`", span);
        }
        let edges = device.pins.iter().filter(|pin| matches!(pin, Pin::Edge(_))).count();
        if edges != ends {
            let message = "a transistor or resistor has two pins with `edge:`, a varactor one, and \
                           others have none";
            return refuse(message, span);
        }
        if let Some(body) = self.rules.bodies.iter_mut().find(|body| body.place == place) {
            body.devices.push(device);
            return Ok(());
        }
        self.count_part(span)?;
        self.rules.bodies.push(Body { place, devices: vec![device] });
        Ok(())
    }

    fn pins(&self, rest: &mut Rest) -> Result<Vec<Pin>, Diagnostic> {
        let mut pins = Vec::new();
        while !["", "if", "sizes"].contains(&rest.peek()) {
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
            let wire = self.wire(rest)?;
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
        _ => return None,
    })
}

fn next_quantity(rest: &mut Rest) -> Result<Quantity, Diagnostic> {
    let token = rest.next("a size")?;
    quantity(token.text)
        .map_or_else(|| refuse("a size is `w`, `l`, `area` or `perimeter`", token.span), Ok)
}

fn limits(rest: &mut Rest) -> Result<Vec<Limit>, Diagnostic> {
    let mut limits = Vec::new();
    while !["", "pins", "sizes"].contains(&rest.peek()) {
        let quantity = next_quantity(rest)?;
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
        limits.push(Limit { quantity, least, below });
    }
    Ok(limits)
}

/// `sizes w l`, `sizes a=area` or `sizes none`.
fn written_sizes(rest: &mut Rest) -> Result<Vec<(String, Quantity)>, Diagnostic> {
    let mut sizes = Vec::new();
    if rest.peek() == "none" {
        rest.next("a size")?;
        return Ok(sizes);
    }
    while !["", "pins", "if"].contains(&rest.peek()) {
        let name = rest.next("a size")?;
        let quantity = if rest.peek() == "=" {
            rest.sign("=")?;
            next_quantity(rest)?
        } else {
            next_quantity(&mut Rest { tokens: &[name], end: name.span })?
        };
        sizes.push((name.text.to_owned(), quantity));
    }
    Ok(sizes)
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

    #[test]
    fn sets_of_layers_have_the_usual_order() {
        let rules = Rules::read(
            SourceId(0),
            "layer a 1/0\nlayer b 2/0 2/1\nlayer c 3/0\nwire w = a | !b & (c | a)\n",
        );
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
        let rules = Rules::read(SourceId(0), &text).unwrap();
        assert_eq!(rules.bodies.len(), 1);
        let [narrow, wide] = &rules.bodies[0].devices[..] else { panic!() };
        assert_eq!((narrow.limits[0].least, narrow.limits[0].below), (None, Some(0.42)));
        assert_eq!(wide.pins, [Pin::Edge(2), Pin::Over(1), Pin::Edge(2)]);
        assert_eq!(wide.sizes[0], ("width".to_owned(), Quantity::Width));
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
            ("polygon", "is no rule"),
        ] {
            let found = Rules::read(SourceId(0), &format!("{BASE}{text}\n")).unwrap_err();
            assert_eq!(found.len(), 1, "{text}: {found:?}");
            assert!(found[0].message.contains(part), "{text}: {}", found[0].message);
            assert!(found[0].span.start as usize >= BASE.len());
        }
        assert!(Rules::read(SourceId(0), "").is_err());
    }

    #[test]
    fn the_built_in_rules_can_be_read() {
        for (name, text) in BUILT_IN {
            let rules = Rules::read(SourceId(0), text);
            assert!(rules.is_ok(), "{name}: {:?}", rules.err());
        }
    }
}
