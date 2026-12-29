//! `show`, `showmod`, `devhelp` and `inventory`: tables of devices and of their models.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;

use ohmic_circuit::device_name;
use ohmic_device::{ModelCard, ParamValue};

use super::{Done, Interpreter};
use crate::lexer::words;
use crate::number::general;
use crate::simulator::DeviceInfo;

/// Elements of one kind, and the quantities that they may have.
struct Family {
    /// The first letters of their names.
    letters: &'static str,
    /// A name for `devhelp`, besides the letters.
    name: &'static str,
    title: &'static str,
    /// What `show` lists unless told otherwise.
    usual: &'static str,
    /// What `all` adds.
    others: &'static str,
}

const fn family(
    letters: &'static str,
    name: &'static str,
    title: &'static str,
    usual: &'static str,
    others: &'static str,
) -> Family {
    Family { letters, name, title, usual, others }
}

const FAMILIES: [Family; 19] = [
    family("r", "resistor", "Resistor", "resistance ac i p", "v g m temp"),
    family("c", "capacitor", "Capacitor", "capacitance", "v q ic m temp"),
    family("l", "inductor", "Inductor", "inductance i", "v flux ic m temp"),
    family("k", "coupling", "Coupled inductors", "k", "mutual"),
    family("v", "vsource", "Voltage source", "dc acmag i p", "acphase v portnum z0"),
    family("i", "isource", "Current source", "dc acmag v p current", "acphase i"),
    family("e", "vcvs", "Voltage-controlled voltage source", "gain i v p", ""),
    family("g", "vccs", "Voltage-controlled current source", "gain i v p", ""),
    family("f", "cccs", "Current-controlled current source", "gain i v p", ""),
    family("h", "ccvs", "Current-controlled voltage source", "gain i v p", ""),
    family("b", "asrc", "Behavioral source", "i v p", "q flux ic"),
    family("sw", "switch", "Switch", "i p", "v g ron roff"),
    family("d", "diode", "Diode", "vd id gd cd", "p charge area pj m ic temp"),
    family(
        "q",
        "bjt",
        "Bipolar transistor",
        "ic ib ie vbe vbc gm gpi gmu gx go cpi cmu cbx csub",
        "isub vce cbe cbex cbc cbcx cbep cbcp p area m icvbe icvce temp",
    ),
    family(
        "j",
        "jfet",
        "Junction field-effect transistor",
        "vgs vgd ig id is igd gm gds ggs ggd",
        "vds igs cgs cgd p area m ic-vds ic-vgs temp",
    ),
    family(
        "z",
        "mes",
        "MESFET",
        "vgs vgd ig id is igd gm gds ggs ggd",
        "vds igs cgs cgd p area l w m icvds icvgs ts td temp",
    ),
    family(
        "m",
        "mosfet",
        "MOSFET",
        "id is ig ib vgs vds vbs von vdsat rs rd gm gds gmb cbd cbs cgs cgd cgb",
        "ibs ibd vbd gbs gbd p w l ad as pd ps nrd nrs m icvds icvgs icvbs temp deltemp ves \
         vgsteff vdseff isub igs igd igcs igcd igb igisl igidl idio qgs qgd qdio cds \
         qg qb qd qs cgg cbg cbb cdg cdd cdb csg csd css csb \
         capbs capbd leff weff",
    ),
    family("tyopu", "line", "Transmission line", "", ""),
    family("a", "xspice", "Code model", "", ""),
];

/// What the quantities mean.
const MEANINGS: [(&str, &str); 57] = [
    ("resistance", "Resistance in ohms"),
    ("capacitance", "Capacitance in farads"),
    ("inductance", "Inductance in henries"),
    ("ac", "Resistance in `.ac`"),
    ("k", "Coupling coefficient"),
    ("mutual", "Mutual inductance"),
    ("gain", "Gain"),
    ("dc", "Value at rest"),
    ("acmag", "Magnitude in `.ac`"),
    ("acphase", "Phase in `.ac`, in degrees"),
    ("portnum", "Number of the port"),
    ("z0", "Impedance of the port"),
    ("i", "Current"),
    ("current", "Current"),
    ("v", "Voltage"),
    ("p", "Power"),
    ("g", "Conductance"),
    ("q", "Charge"),
    ("charge", "Charge"),
    ("flux", "Flux"),
    ("ic", "Current of the collector, or the value at the start"),
    ("m", "Number in parallel"),
    ("temp", "Temperature in degrees Celsius"),
    ("deltemp", "Heating of itself in degrees"),
    ("ts", "Heating of itself in degrees"),
    ("ron", "Resistance when on"),
    ("roff", "Resistance when off"),
    ("area", "Factor of the area"),
    ("pj", "Perimeter of the junction"),
    ("w", "Width"),
    ("l", "Length"),
    ("ad", "Area of the drain"),
    ("as", "Area of the source"),
    ("pd", "Perimeter of the drain"),
    ("ps", "Perimeter of the source"),
    ("nrd", "Squares of the drain"),
    ("nrs", "Squares of the source"),
    ("von", "Threshold voltage"),
    ("vdsat", "Drain voltage of saturation"),
    ("vgsteff", "Effective gate voltage above threshold"),
    ("vdseff", "Effective drain voltage"),
    ("gm", "Transconductance"),
    ("gds", "Conductance from drain to source"),
    ("gmb", "Transconductance of the bulk"),
    ("go", "Output conductance"),
    ("rs", "Resistance of the source"),
    ("rd", "Resistance of the drain"),
    ("td", "Delay"),
    ("capbs", "Capacitance of the source junction"),
    ("capbd", "Capacitance of the drain junction"),
    ("leff", "Effective length"),
    ("weff", "Effective width"),
    ("isub", "Current of the substrate"),
    ("idio", "Current of the body diode"),
    ("qdio", "Charge of the body diode"),
    ("igisl", "Leakage at the source by the gate"),
    ("igidl", "Leakage at the drain by the gate"),
];

fn meaning(name: &str) -> String {
    let known = MEANINGS.iter().find(|(known, _)| *known == name);
    if let Some((_, meaning)) = known {
        return (*meaning).to_owned();
    }
    let kind = match name.chars().next() {
        Some('i') if name.starts_with("ic-") || name.starts_with("icv") => "Voltage at the start",
        Some('i') => "Current",
        Some('v') => "Voltage",
        Some('g') => "Conductance",
        Some('c') => "Capacitance",
        Some('q') => "Charge",
        _ => "Value",
    };
    let ends = name.trim_start_matches("ic-").trim_start_matches("ic");
    let ends = if ends.len() > 1 && kind != "Voltage at the start" { &ends[1..] } else { ends };
    format!("{kind} `{ends}`")
}

/// The first letter of the own name of a device.
fn letter(name: &str) -> char {
    name.rsplit('.').next().and_then(|own| own.chars().next()).unwrap_or_default()
}

fn family_of(name: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| family.letters.contains(letter(name)))
}

/// The heading of the table that a device is in.
fn title_of(device: &DeviceInfo) -> String {
    let title = match family_of(&device.name) {
        Some(family) => family.title.to_owned(),
        None => format!("Element `{}`", letter(&device.name)),
    };
    let level = device.model.as_ref().and_then(|card| card.params.number("level"));
    match level {
        Some(level) => format!("{title}, level {level}"),
        None => title,
    }
}

/// A list of devices or models with the names of what to show of them.
struct Request {
    wanted: Vec<String>,
    /// `None` without a colon.
    parameters: Option<Vec<String>>,
}

/// Splits `r1 q1 : ic , m : gm`.
fn requests(text: &str) -> Vec<Request> {
    let spaced = text.to_ascii_lowercase().replace(',', " , ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let owned = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    let request = |words: &[&str]| match words.iter().position(|word| *word == ":") {
        Some(at) => {
            Request { wanted: owned(&words[..at]), parameters: Some(owned(&words[at + 1..])) }
        }
        None => Request { wanted: owned(words), parameters: None },
    };
    words.split(|word| *word == ",").map(request).collect()
}

impl Request {
    /// Whether a device is meant: by `all`, its letter, its name or `#` and its model.
    fn fits(&self, device: &DeviceInfo) -> bool {
        let model = device.model.as_ref().map(|card| card.name.as_str());
        self.wanted.is_empty()
            || self.wanted.iter().any(|wanted| match wanted.strip_prefix('#') {
                Some(name) => model == Some(name.replace(':', ".").as_str()),
                None if wanted.len() == 1 => wanted.starts_with(letter(&device.name)),
                None => wanted == "all" || device_name(wanted) == device.name,
            })
    }
}

/// Room for a name and for a value, as in ngspice.
const NAME: usize = 11;
const VALUE: usize = 22;

/// Writes one column for each device below a common title.
fn table(out: &mut String, title: &str, columns: &[Vec<String>], names: &[String], width: usize) {
    let across = (width.saturating_sub(NAME) / VALUE).max(1);
    let _ = writeln!(out, " {title}");
    for part in columns.chunks(across) {
        for (row, name) in names.iter().enumerate() {
            let _ = write!(out, "{name:>NAME$}");
            for column in part {
                let _ = write!(out, " {:>1$}", column[row], VALUE - 1);
            }
            out.push('\n');
        }
        out.push('\n');
    }
}

impl Interpreter<'_> {
    pub(super) fn show_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "show" => self.show(text),
            "showmod" => self.show_models(text),
            "devhelp" => self.help_with_devices(text),
            "inventory" => self.count_devices(),
            _ => return None,
        })
    }

    /// `show devices : quantities , ...`.
    fn show(&mut self, text: &str) -> Done {
        let devices = self.simulator.devices()?;
        let mut out = String::new();
        for request in requests(text) {
            let mut groups: BTreeMap<String, Vec<&DeviceInfo>> = BTreeMap::new();
            for device in devices.iter().filter(|device| request.fits(device)) {
                groups.entry(title_of(device)).or_default().push(device);
            }
            if groups.is_empty() {
                return Err(nothing(&request));
            }
            for (title, group) in groups {
                self.show_group(&mut out, &title, &group, &request)?;
            }
        }
        self.print(&out);
        Ok(())
    }

    fn show_group(
        &mut self,
        out: &mut String,
        title: &str,
        group: &[&DeviceInfo],
        request: &Request,
    ) -> Done {
        let family = group.first().and_then(|device| family_of(&device.name));
        let (names, asked) = quantities(family, request.parameters.as_deref());
        let wanted: Vec<(String, Vec<String>)> =
            group.iter().map(|device| (device.name.clone(), names.clone())).collect();
        let values = self.simulator.device_values(&wanted)?;
        // What no device of the group has is left out, unless somebody asks for it.
        let is_shown = |at: usize| {
            asked.contains(&names[at]) || values.iter().any(|values| values[at].is_some())
        };
        let shown: Vec<usize> = (0..names.len()).filter(|at| is_shown(*at)).collect();
        let column = |(device, values): (&&DeviceInfo, &Vec<Option<f64>>)| {
            let model = device.model.as_ref().map_or_else(|| "-".to_owned(), |m| m.name.clone());
            let value = |at: &usize| match values[*at] {
                Some(value) => general(value, 6),
                None if asked.contains(&names[*at]) => "?????????".to_owned(),
                None => "-".to_owned(),
            };
            [device.name.clone(), model].into_iter().chain(shown.iter().map(value)).collect()
        };
        let columns: Vec<Vec<String>> = group.iter().zip(&values).map(column).collect();
        let rows = ["device", "model"].map(str::to_owned).into_iter();
        let rows: Vec<String> = rows.chain(shown.iter().map(|at| names[*at].clone())).collect();
        table(out, title, &columns, &rows, self.page().width);
        Ok(())
    }

    /// `showmod models : parameters , ...`. The parameters are those that the netlist gives.
    fn show_models(&mut self, text: &str) -> Done {
        let devices = self.simulator.devices()?;
        let mut out = String::new();
        for request in requests(text) {
            let mut seen = BTreeSet::new();
            let mut groups: BTreeMap<String, Vec<Arc<ModelCard>>> = BTreeMap::new();
            for device in devices.iter().filter(|device| request.fits(device)) {
                if let Some(card) = &device.model
                    && seen.insert(card.name.clone())
                {
                    let title = format!("Models of {}", title_of(device));
                    groups.entry(title).or_default().push(Arc::clone(card));
                }
            }
            if groups.is_empty() {
                return Err(nothing(&request));
            }
            for (title, cards) in groups {
                let names = parameters_of(&cards, request.parameters.as_deref());
                let columns: Vec<Vec<String>> =
                    cards.iter().map(|card| model_column(card, &names)).collect();
                let rows = ["model", "type"].map(str::to_owned).into_iter();
                let rows: Vec<String> = rows.chain(names).collect();
                table(&mut out, &title, &columns, &rows, self.page().width);
            }
        }
        self.print(&out);
        Ok(())
    }

    /// `devhelp`, `devhelp resistor` or `devhelp resistor i`.
    fn help_with_devices(&mut self, text: &str) -> Done {
        let words = words(&text.to_ascii_lowercase());
        let (flags, words): (Vec<&String>, Vec<&String>) =
            words.iter().partition(|word| word.starts_with('-'));
        let has_commas = flags.iter().any(|flag| *flag == "-csv");
        if let Some(flag) = flags.iter().find(|flag| !matches!(flag.as_str(), "-csv" | "-type")) {
            return Err(format!("`devhelp` knows `-csv` and `-type`, but not `{flag}`"));
        }
        let mut out = String::new();
        let mut line = |cells: &[&str]| {
            let _ = if has_commas {
                writeln!(out, "{}", cells.join(","))
            } else {
                let [first, rest @ ..] = cells else { return };
                writeln!(out, "{first:<12} {}", rest.join("  "))
            };
        };
        let Some(wanted) = words.first() else {
            for family in &FAMILIES {
                line(&[family.name, family.title]);
            }
            self.print(&out);
            return Ok(());
        };
        let is_wanted = |family: &&Family| {
            family.name == wanted.as_str()
                || wanted.len() == 1 && family.letters.contains(&***wanted)
        };
        let family = FAMILIES.iter().find(is_wanted);
        let family = family.ok_or_else(|| {
            format!("`devhelp` knows no device `{wanted}`; without a name it lists them")
        })?;
        let known = family.usual.split_whitespace().chain(family.others.split_whitespace());
        let only = words.get(1);
        let known: Vec<&str> =
            known.filter(|name| only.is_none_or(|only| only.as_str() == *name)).collect();
        if let (Some(only), true) = (only, known.is_empty()) {
            return Err(format!("`show` knows no `{only}` of a device `{wanted}`"));
        }
        line(&[family.name, family.title]);
        for name in known {
            let meaning = meaning(name);
            match flags.iter().any(|flag| *flag == "-type") {
                true => line(&[name, "real", &meaning]),
                false => line(&[name, &meaning]),
            }
        }
        self.print(&out);
        Ok(())
    }

    fn count_devices(&mut self) -> Done {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for device in self.simulator.devices()? {
            *counts.entry(title_of(&device)).or_default() += 1;
        }
        let mut out = "Circuit Inventory\n".to_owned();
        for (title, count) in counts {
            let _ = writeln!(out, "{title}: {count}");
        }
        self.print(&out);
        Ok(())
    }
}

fn nothing(request: &Request) -> String {
    match &request.wanted[..] {
        [] => "the circuit has nothing to show".to_owned(),
        wanted => format!("no device or model fits `{}`", wanted.join(" ")),
    }
}

/// The quantities to look up, and those among them that were asked for by name.
fn quantities(family: Option<&Family>, asked: Option<&[String]>) -> (Vec<String>, Vec<String>) {
    let list = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    let (usual, others) =
        family.map_or_else(Default::default, |family| (list(family.usual), list(family.others)));
    let Some(asked) = asked.filter(|asked| !asked.is_empty()) else { return (usual, Vec::new()) };
    let mut names = Vec::new();
    let mut explicit = Vec::new();
    for word in asked {
        let more = match word.as_str() {
            "all" => usual.iter().chain(&others).cloned().collect(),
            "+" => usual.clone(),
            _ => {
                explicit.push(word.clone());
                vec![word.clone()]
            }
        };
        for name in more {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    (names, explicit)
}

/// The parameters to list of some models: all that any of them has, or those asked for.
fn parameters_of(cards: &[Arc<ModelCard>], asked: Option<&[String]>) -> Vec<String> {
    let every = || {
        let mut names: Vec<String> = Vec::new();
        for (name, _) in cards.iter().flat_map(|card| card.params.iter()) {
            if !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
        }
        names
    };
    match asked {
        None | Some([]) => every(),
        Some(asked) if asked.iter().any(|word| word == "all" || word == "+") => {
            let mut names = every();
            let more = asked.iter().filter(|word| *word != "all" && *word != "+");
            for name in more {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            names
        }
        Some(asked) => asked.to_vec(),
    }
}

fn model_column(card: &ModelCard, names: &[String]) -> Vec<String> {
    let numbers = |list: &[f64]| {
        let texts: Vec<String> = list.iter().map(|value| general(*value, 6)).collect();
        texts.join(" ")
    };
    let value = |name: &String| match card.params.get(name) {
        Some(ParamValue::Number(value)) => general(*value, 6),
        Some(ParamValue::List(list)) => numbers(list),
        Some(ParamValue::Text(text)) => text.clone(),
        None => "-".to_owned(),
    };
    [card.name.clone(), card.kind.clone()].into_iter().chain(names.iter().map(value)).collect()
}
