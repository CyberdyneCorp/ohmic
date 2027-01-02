//! What the comparison has to know about devices, from a file or built in.

use ohmic_base::{Diagnostic, Dialect, SourceId, Span, fits};
use ohmic_syntax::settings::{assignments, command_of, number, refuse, share, single};
use ohmic_syntax::{Arg, Command, Value, Word, split_cards};

use crate::Side;
use crate::code::BAD_RULE;
use crate::compare::pin_name;
use crate::kind::Kind;

/// Sizes may differ by this share unless a rule says otherwise.
const TOLERANCE: f64 = 0.01;

/// What a statement `.device` says. What it leaves open stays as it is.
#[derive(Clone, Debug, Default)]
struct DeviceRule {
    names: Vec<String>,
    kind: Option<Kind>,
    swap: Option<bool>,
    parallel: Option<bool>,
    series: Option<bool>,
    compare: Option<Vec<String>>,
    ignore: Vec<String>,
}

/// `.tolerance`: how far sizes may be apart, for all devices or some.
#[derive(Clone, Debug)]
struct ToleranceRule {
    names: Vec<String>,
    shares: Vec<(String, f64)>,
}

/// `.permute`: pins of a device that can be exchanged, by number or name.
#[derive(Clone, Debug)]
struct PermuteRule {
    name: String,
    pins: Vec<String>,
}

/// `.supply`: a net, and the pins that are at it where Verilog does not mention them.
#[derive(Clone, Debug)]
struct SupplyRule {
    net: String,
    pins: Vec<String>,
    /// The constant that it stands for.
    level: Option<bool>,
}

/// How devices of one class are compared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Traits {
    pub(crate) kind: Kind,
    pub(crate) swap: bool,
    pub(crate) parallel: bool,
    pub(crate) series: bool,
    compare: Option<Vec<String>>,
    ignore: Vec<String>,
    tolerances: Vec<(String, f64)>,
    /// Groups of pins that can be exchanged, as the rules name them.
    pub(crate) permuted: Vec<Vec<String>>,
    /// Whether a rule says that only its pins and sizes count.
    pub(crate) is_black_box: bool,
}

impl Traits {
    pub(crate) fn new(kind: Kind) -> Self {
        Self {
            kind,
            swap: kind.swaps(),
            parallel: true,
            series: kind.joins_series(),
            compare: None,
            ignore: Vec::new(),
            tolerances: Vec::new(),
            permuted: Vec::new(),
            is_black_box: false,
        }
    }

    /// Whether a size counts.
    pub(crate) fn compares(&self, size: &str) -> bool {
        let is_named = |names: &[String]| names.iter().any(|name| name == size);
        !self.ignores(size)
            && self.compare.as_deref().map_or_else(|| self.kind.compares(size), is_named)
    }

    /// Whether a rule leaves a parameter out.
    pub(crate) fn ignores(&self, size: &str) -> bool {
        self.ignore.iter().any(|name| name == size)
    }

    /// How far apart a size may be, as a share of the larger one.
    pub(crate) fn tolerance(&self, size: &str) -> f64 {
        let found = self.tolerances.iter().rev().find(|(name, _)| name == size);
        found.map_or(TOLERANCE, |(_, share)| *share)
    }
}

/// The rules of a comparison. [`Rules::default`] has those for the elements of SPICE and for
/// devices of the open PDKs; [`read`](Self::read) adds others.
#[derive(Clone, Debug, Default)]
pub struct Rules {
    devices: Vec<DeviceRule>,
    tolerances: Vec<ToleranceRule>,
    permuted: Vec<PermuteRule>,
    /// Names in the layout, and what the schematic calls the same.
    equal: Vec<(String, String)>,
    /// Classes to leave out, on one side or on both.
    left_out: Vec<(Option<Side>, String)>,
    /// What to multiply lengths by.
    scales: [Option<f64>; 2],
    supplies: Vec<SupplyRule>,
    /// Cells whose inside is not compared.
    black_boxes: Vec<String>,
}

/// Devices of the open PDKs that are subcircuits there. The transistors, resistors, diodes and
/// capacitors of SKY130 are those that its rules for Netgen name.
const BUILT_IN: [(Kind, bool, &[&str]); 11] = [
    // The drain of these is not like their source, which must win over the patterns below.
    (Kind::Transistor, false, &["sky130_fd_pr__?fet_20v0*", "sky130_fd_pr__?fet_g5v0d16v0"]),
    (
        Kind::Transistor,
        true,
        &[
            "sky130_fd_pr__?fet_01v8*",
            "sky130_fd_pr__?fet_g5v0d10v5",
            "sky130_fd_pr__nfet_0?v?_nvt",
            "sky130_fd_pr__special_?fet_*",
            "sky130_fd_pr__esd_?fet_g5v0d10v5",
        ],
    ),
    // GF180MCU, without those whose drain has a resistor of its own.
    (Kind::Transistor, true, &["?fet_03v3", "?fet_05v0", "?fet_06v0", "nfet_06v0_nvt"]),
    // IHP SG13G2.
    (Kind::Transistor, true, &["sg13_?v_?mos"]),
    (Kind::Resistor, true, &["rsil", "rppd", "rhigh"]),
    (Kind::Capacitor, false, &["cap_cmim"]),
    (Kind::Resistor, true, &["sky130_fd_pr__res_*"]),
    (Kind::Diode, false, &["sky130_fd_pr__diode_*"]),
    (Kind::Capacitor, false, &["sky130_fd_pr__cap_mim_*"]),
    (Kind::Bipolar, false, &["sky130_fd_pr__?np_*", "sky130_fd_pr__rf_?np_*"]),
    (Kind::Cell, false, &["sky130_fd_pr__cap_v*", "sky130_fd_pr__ind_*"]),
];

/// Resistors of the open PDKs whose models multiply the length: the parameter that tells by how
/// much, and how many strips there are without it.
const STRIPS: [(&str, usize, &[&str]); 2] = [
    // GF180MCU, also with the suffix `_dw` that its LVS tests have.
    ("s", 0, &["?plus_?*", "?polyf_?*", "?well", "rm?", "tm*k"]),
    // IHP SG13G2, which counts the bends between the strips.
    ("b", 1, &["rsil", "rppd", "rhigh"]),
];

/// How many strips a resistor has beyond the value of this parameter, if that counts them.
pub(crate) fn strips(name: &str, parameter: &str) -> Option<usize> {
    let is_meant = |(own, _, patterns): &&(&str, usize, &[&str])| {
        *own == parameter && patterns.iter().any(|pattern| fits(pattern, name))
    };
    STRIPS.iter().find(is_meant).map(|(_, more, _)| *more)
}

fn any_fits(patterns: &[String], name: &str) -> bool {
    patterns.iter().any(|pattern| fits(pattern, name))
}

impl Rules {
    /// What a device is. `kind` is what the letter of an element says, which a rule can
    /// change. `None` means that nobody knows.
    pub(crate) fn traits(&self, name: &str, kind: Option<Kind>) -> Option<Traits> {
        let own = self.devices.iter().filter(|rule| any_fits(&rule.names, name));
        let built_in = BUILT_IN.iter().find(|rule| rule.2.iter().any(|known| fits(known, name)));
        let named = own.clone().filter_map(|rule| rule.kind).next_back();
        // The letter of an element says more than a name.
        let known = named.or(built_in.map(|(kind, ..)| *kind));
        let is_device = known.is_some_and(|known| known != Kind::Cell);
        let is_black_box =
            kind.is_none_or(|kind| kind == Kind::Cell) && self.is_black_box(name, is_device);
        let mut traits = match (named, kind, built_in) {
            _ if is_black_box => Traits { is_black_box, ..Traits::new(Kind::Cell) },
            (Some(kind), _, _) => Traits::new(kind),
            (None, None, Some((kind, swap, _))) => Traits { swap: *swap, ..Traits::new(*kind) },
            (None, Some(kind), Some((known, swap, _))) if kind == *known => {
                Traits { swap: *swap, ..Traits::new(kind) }
            }
            (None, Some(kind), _) => Traits::new(kind),
            (None, None, None) => return None,
        };
        for rule in own {
            traits.swap = rule.swap.unwrap_or(traits.swap);
            traits.parallel = rule.parallel.unwrap_or(traits.parallel);
            traits.series = rule.series.unwrap_or(traits.series);
            traits.compare = rule.compare.clone().or(traits.compare);
            traits.ignore.extend(rule.ignore.iter().cloned());
        }
        for rule in &self.tolerances {
            if rule.names.is_empty() || any_fits(&rule.names, name) {
                traits.tolerances.extend(rule.shares.iter().cloned());
            }
        }
        let permuted = self.permuted.iter().filter(|rule| fits(&rule.name, name));
        traits.permuted.extend(permuted.map(|rule| rule.pins.clone()));
        Some(traits)
    }

    /// Whether a cell is a black box, by its name in the schematic or in the layout. A device is none
    /// because of a `*` or `?`, as `sky130_*` means the cells of a library and not its transistors.
    fn is_black_box(&self, name: &str, is_device: bool) -> bool {
        let layout = self.equal.iter().filter(|(_, other)| other == name).map(|(own, _)| &own[..]);
        layout.chain([name]).any(|name| {
            let mut boxes = self.black_boxes.iter();
            boxes.any(|pattern| if is_device { pattern == name } else { fits(pattern, name) })
        })
    }

    /// Makes cells black boxes, in which only pins and sizes count. In their names `*` stands for
    /// any text and `?` for one letter.
    pub fn add_black_boxes(&mut self, names: impl IntoIterator<Item = String>) {
        self.black_boxes.extend(names.into_iter().map(|name| name.to_lowercase()));
    }

    /// The names that [`add_black_boxes`](Self::add_black_boxes) and `.black_box` gave.
    pub fn black_boxes(&self) -> &[String] {
        &self.black_boxes
    }

    /// A name for black boxes that fits none of these cells.
    pub(crate) fn unused_black_box<'a>(
        &self,
        cells: impl Iterator<Item = &'a str> + Clone,
    ) -> Option<&str> {
        let is_used = |pattern: &String| {
            let mut renamed = self.equal.iter().filter(|(own, _)| fits(pattern, own));
            cells.clone().any(|cell| fits(pattern, cell))
                || renamed.any(|(_, other)| cells.clone().any(|cell| cell == other))
        };
        self.black_boxes.iter().find(|pattern| !is_used(pattern)).map(|pattern| &pattern[..])
    }

    /// Adds other rules, which win over these.
    pub fn extend(&mut self, others: Self) {
        let Self { devices, tolerances, permuted, equal, left_out, scales, supplies, black_boxes } =
            others;
        self.devices.extend(devices);
        self.tolerances.extend(tolerances);
        self.permuted.extend(permuted);
        self.equal.extend(equal);
        self.left_out.extend(left_out);
        self.supplies.extend(supplies);
        self.black_boxes.extend(black_boxes);
        for (own, other) in self.scales.iter_mut().zip(scales) {
            *own = other.or(*own);
        }
    }

    /// Whether `.permute` names pins of this device.
    pub(crate) fn permutes(&self, name: &str) -> bool {
        self.permuted.iter().any(|rule| fits(&rule.name, name))
    }

    /// What the schematic calls a device or cell of one side.
    pub(crate) fn common_name<'a>(&'a self, side: Side, name: &'a str) -> &'a str {
        let renamed = |(own, _): &&(String, String)| side == Side::Layout && own == name;
        self.equal.iter().rev().find(renamed).map_or(name, |(_, other)| other)
    }

    pub(crate) fn leaves_out(&self, side: Side, name: &str) -> bool {
        let fits = |(only, pattern): &(Option<Side>, String)| {
            only.is_none_or(|only| only == side) && fits(pattern, name)
        };
        self.left_out.iter().any(fits)
    }

    /// The supply at a pin that a netlist in Verilog does not mention.
    pub(crate) fn supply(&self, pin: &str) -> Option<&str> {
        let is_at = |rule: &&SupplyRule| any_fits(&rule.pins, pin);
        self.supplies.iter().rev().find(is_at).map(|rule| &rule.net[..])
    }

    /// The supply that a constant in Verilog stands for.
    pub(crate) fn level(&self, level: bool) -> Option<&str> {
        let is_meant = |rule: &&SupplyRule| rule.level == Some(level);
        self.supplies.iter().rev().find(is_meant).map(|rule| &rule.net[..])
    }

    pub(crate) fn supplies(&self) -> impl Iterator<Item = &str> {
        self.supplies.iter().map(|rule| &rule.net[..])
    }

    pub(crate) const fn scale(&self, side: Side) -> Option<f64> {
        self.scales[side as usize]
    }

    /// Adds the statements of a file. The last one that fits a device wins. The errors point
    /// into `text`, whose number is `source`.
    pub fn read(&mut self, source: SourceId, text: &str) -> Vec<Diagnostic> {
        let cards = split_cards(source, text, false, Dialect::Ngspice);
        let mut problems = cards.diagnostics;
        for card in &cards.cards {
            let (command, found) = command_of(card);
            let is_understood = found.is_empty();
            problems.extend(found);
            let read = match &command {
                Some(command) => self.statement(command),
                None if is_understood => refuse("rules are statements with a dot", card.whole()),
                None => Ok(()),
            };
            problems.extend(read.err().map(|error| Diagnostic { code: BAD_RULE, ..error }));
        }
        problems
    }

    fn statement(&mut self, command: &Command) -> Result<(), Diagnostic> {
        let span = command.name.span;
        let split = command.args.iter().position(|arg| matches!(arg, Arg::Assign(..)));
        let (names, settings) = command.args.split_at(split.unwrap_or(command.args.len()));
        let names = names.iter().map(name).collect::<Result<Vec<_>, _>>()?;
        let settings = assignments(settings)?;
        let is_bare = settings.is_empty();
        match command.name.text.as_str() {
            "device" if !names.is_empty() => {
                self.devices.push(device_rule(names, &settings)?);
            }
            "tolerance" if !is_bare => {
                let shares = settings.iter().map(|(size, values)| {
                    let word = single(size, values)?;
                    Ok((size.text.clone(), tolerance(word)?))
                });
                let shares = shares.collect::<Result<_, Diagnostic>>()?;
                self.tolerances.push(ToleranceRule { names, shares });
            }
            "permute" if is_bare && names.len() > 2 => {
                let pins = names[1..].to_vec();
                if let Some(pin) = (1..pins.len()).find(|&at| pins[..at].contains(&pins[at])) {
                    return refuse(format!("the pin `{}` is here twice", pins[pin]), span);
                }
                self.permuted.push(PermuteRule { name: names[0].clone(), pins });
            }
            "permute" => {
                return refuse("`.permute` needs a device and two or more of its pins", span);
            }
            "equal" if is_bare => {
                let Ok([layout, schematic]) = <[String; 2]>::try_from(names) else {
                    return refuse(
                        "`.equal` needs the names in the layout and in the schematic",
                        span,
                    );
                };
                self.equal.push((layout, schematic));
            }
            "black_box" if is_bare && !names.is_empty() => self.add_black_boxes(names),
            "leave_out" if is_bare && !names.is_empty() => {
                self.left_out.extend(names.into_iter().map(|name| (None, name)));
            }
            "leave_out" if names.is_empty() && !is_bare => {
                for (side, values) in settings {
                    let side = side_of(side)?;
                    for value in values {
                        let name = ohmic_syntax::settings::word(value)?.text.clone();
                        self.left_out.push((Some(side), name));
                    }
                }
            }
            "scale" if names.is_empty() && !is_bare => {
                for (side, values) in settings {
                    let word = single(side, values)?;
                    let value = number(word)?;
                    if value <= 0.0 {
                        return refuse("a scale must be positive", word.span);
                    }
                    self.scales[side_of(side)? as usize] = Some(value);
                }
            }
            "supply" if !names.is_empty() && !(is_bare && names.len() == 1) => {
                self.supplies.push(supply_rule(names, &settings)?);
            }
            "device" | "tolerance" | "equal" | "leave_out" | "scale" | "supply" | "black_box" => {
                return refuse(format!("`.{}` is incomplete", command.name.text), span);
            }
            other => {
                let message = format!(
                    "`.{other}` is no rule; there are `.device`, `.permute`, `.tolerance`, \
                     `.equal`, `.leave_out`, `.black_box`, `.scale` and `.supply`"
                );
                return refuse(message, span);
            }
        }
        Ok(())
    }
}

fn name(arg: &Arg) -> Result<String, Diagnostic> {
    match arg {
        Arg::Value(Value::Word(word)) => Ok(word.text.clone()),
        Arg::Value(Value::Text(text, _)) => Ok(text.to_lowercase()),
        other => refuse("a name is needed here", other.span()),
    }
}

fn side_of(word: &Word) -> Result<Side, Diagnostic> {
    match word.text.as_str() {
        "layout" => Ok(Side::Layout),
        "schematic" => Ok(Side::Schematic),
        _ => refuse("expected `layout=` or `schematic=`", word.span),
    }
}

fn tolerance(word: &Word) -> Result<f64, Diagnostic> {
    let value = match share(word) {
        Some(share) => share,
        None => number(word)?,
    };
    if (0.0..1.0).contains(&value) {
        Ok(value)
    } else {
        refuse("a tolerance is a share from 0 to 1, or a percentage below 100 %", word.span)
    }
}

fn supply_rule(
    mut names: Vec<String>,
    settings: &[(&Word, &[Value])],
) -> Result<SupplyRule, Diagnostic> {
    let pins = names.split_off(1).iter().map(|pin| pin_name(pin)).collect();
    let mut level = None;
    for (key, values) in settings {
        let word = single(key, values)?;
        level = match (&key.text[..], &word.text[..]) {
            ("constant", "0") => Some(false),
            ("constant", "1") => Some(true),
            _ => return refuse("expected `constant=0` or `constant=1`", key.span),
        };
    }
    Ok(SupplyRule { net: names.swap_remove(0), pins, level })
}

fn device_rule(
    names: Vec<String>,
    settings: &[(&Word, &[Value])],
) -> Result<DeviceRule, Diagnostic> {
    let mut rule = DeviceRule { names, ..DeviceRule::default() };
    let list = |values: &[Value]| -> Result<Vec<String>, Diagnostic> {
        values.iter().map(|value| Ok(ohmic_syntax::settings::word(value)?.text.clone())).collect()
    };
    for (key, values) in settings {
        match key.text.as_str() {
            "kind" => {
                let word = single(key, values)?;
                let Some(kind) = Kind::of_name(&word.text) else {
                    let message = "a kind is `transistor`, `resistor`, `capacitor`, `inductor`, \
                                   `diode`, `bipolar` or `cell`";
                    return refuse(message, word.span);
                };
                rule.kind = Some(kind);
            }
            "swap" => rule.swap = Some(switch(single(key, values)?)?),
            "parallel" => rule.parallel = Some(switch(single(key, values)?)?),
            "series" => rule.series = Some(switch(single(key, values)?)?),
            "compare" => rule.compare = Some(list(values)?),
            "ignore" => rule.ignore = list(values)?,
            _ => {
                let message =
                    "expected `kind`, `swap`, `parallel`, `series`, `compare` or `ignore`";
                return refuse(message, key.span);
            }
        }
    }
    let has_ends = rule.kind.is_none_or(|kind| kind.pair().is_some());
    if let Some((key, _)) = settings.iter().find(|(key, _)| key.text == "swap")
        && rule.swap == Some(true)
        && !has_ends
    {
        let message = "`swap=yes` has no effect on this kind, as nothing says which pins are meant; \
                       name them with `.permute`";
        return refuse(message, key.span);
    }
    Ok(rule)
}

fn switch(word: &Word) -> Result<bool, Diagnostic> {
    match word.text.as_str() {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => refuse("expected `yes` or `no`", word.span),
    }
}

/// The start of a text, for messages about all of it.
pub(crate) const fn start_of(source: SourceId) -> Span {
    Span::new(source, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(text: &str) -> Rules {
        let mut rules = Rules::default();
        assert_eq!(rules.read(SourceId(0), text), []);
        rules
    }

    #[test]
    fn built_in_devices_know_their_pins() {
        let rules = Rules::default();
        let swap = |name: &str| rules.traits(name, None).map(|traits| traits.swap);
        assert_eq!(swap("sky130_fd_pr__nfet_01v8_lvt"), Some(true));
        assert_eq!(swap("sky130_fd_pr__nfet_03v3_nvt"), Some(true));
        // The drain of these is extended.
        assert_eq!(swap("sky130_fd_pr__pfet_g5v0d16v0"), Some(false));
        assert_eq!(swap("sky130_fd_pr__nfet_20v0_zvt"), Some(false));
        assert_eq!(swap("sg13_lv_nmos"), Some(true));
        assert_eq!(swap("sram_1k"), None);
    }

    #[test]
    fn the_last_statement_wins() {
        let rules = rules(
            "* comment\n.device *fet kind=transistor compare=w,l,nf\n.device nfet series=yes ignore=nf\n\
             .tolerance w=2%\n.tolerance nfet w=0 l=0.05\n",
        );
        let traits = rules.traits("nfet", None).unwrap();
        assert!(traits.series && traits.swap && !traits.compares("nf") && traits.compares("w"));
        assert_eq!((traits.tolerance("w"), traits.tolerance("l")), (0.0, 0.05));
        let traits = rules.traits("pfet", None).unwrap();
        assert!(!traits.series && traits.compares("nf"));
        assert_eq!((traits.tolerance("w"), traits.tolerance("l")), (0.02, 0.01));
    }

    #[test]
    fn mistakes_have_a_place() {
        for (text, part) in [
            (".device", "incomplete"),
            (".device a kind=fet", "a kind is"),
            (".device a colour=red", "expected `kind`"),
            (".device a swap=maybe", "`yes` or `no`"),
            (".tolerance nfet", "incomplete"),
            (".tolerance w=120%", "below 100 %"),
            (".equal a", "needs the names"),
            (".leave_out both=c", "`layout=`"),
            (".scale layout=0", "positive"),
            (".permute a 1", "two or more"),
            (".supply vdd", "incomplete"),
            (".black_box", "incomplete"),
            (".black_box a kind=cell", "incomplete"),
            (".supply vdd vpwr constant=2", "`constant=0`"),
            (".supply vdd vpwr level=1", "`constant=0`"),
            (".permute a 1 2 1", "`1` is here twice"),
            (".permute a 1 2 swap=yes", "two or more"),
            (".device a kind=cell swap=yes", "`.permute`"),
            (".device a kind=diode swap=yes", "`.permute`"),
            (".exchange a", "is no rule"),
            ("R1 a b 1k", "with a dot"),
        ] {
            let found = Rules::default().read(SourceId(0), text);
            assert_eq!(found.len(), 1, "{text}");
            assert!(found[0].message.contains(part), "{text}: {}", found[0].message);
        }
    }
}
