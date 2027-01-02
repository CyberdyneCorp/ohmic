//! Layouts compared with their schematics, and the result as JSON.

use std::path::Path;

use ohmic_base::{Dialect, SourceId};
use ohmic_extract::spice_name;
use ohmic_lvs::{
    ClassReport, DeviceName, Drawn, Kind, Netlist, Origin, Parsed, RepeatedCell, Report, Rules,
    Side, Size, Verdict, WrongNet, compare_cells, compare_flat, is_verilog, read_verilog,
};
use ohmic_session::{Changes, LoadContext, SourceFile, decode};

use crate::json::Json;
use crate::layout::{Content, Extracted, Input, Note, Process, Refusal, Subject, Watch, content};

/// What to compare, and how.
#[derive(Clone, Debug)]
pub struct Job {
    /// A layout, or a netlist that a program extracted from one.
    pub layout: Input,
    /// The netlist of the schematic in SPICE or Verilog, or a schematic of KiCad.
    pub schematic: Input,
    /// The subcircuits to compare. Without a name it is the main circuit, or the only subcircuit
    /// that no other one uses.
    pub cells: [Option<String>; 2],
    /// What devices are and how to compare them. Later rules win.
    pub rules: Vec<Input>,
    /// Files with the cells that the schematic uses.
    pub libraries: Vec<Input>,
    /// The program that both netlists were written for.
    pub dialect: Option<Dialect>,
    /// Whether to compare every device of the whole circuit, also in cells that both netlists
    /// repeat. The verdict is the same, and takes longer.
    pub flat: bool,
    /// Only for a layout.
    pub process: Process,
    /// The variables that names of files may have, as in [`LoadContext`].
    pub variable: fn(&str) -> Option<String>,
}

/// The result of a comparison.
#[derive(Clone, Debug)]
pub struct Compared {
    /// The differences.
    pub report: Report,
    /// The cells that were compared once for all their calls.
    pub once: Vec<RepeatedCell>,
    /// The circuit of the layout, unless a netlist was given.
    pub extracted: Option<Extracted>,
}

/// Compares a layout with its schematic.
pub fn compared(job: &Job, watch: &mut Watch<'_>) -> Result<Compared, Refusal> {
    watch.step(0.0)?;
    let text = job.schematic.text()?;
    let libraries = job.libraries.iter().map(source).collect::<Result<Vec<_>, _>>()?;
    let mut given = Rules::default();
    given.add_black_boxes(job.process.black_boxes.iter().map(|name| spice_name(name)));
    read_rules(&mut given, &job.rules, watch)?;
    // Those of the rules count for the layout, too.
    let process = Process { black_boxes: given.black_boxes().to_vec(), ..job.process.clone() };
    let mut rules = Rules::default();
    let layout = content(&job.layout, job.cells[0].as_deref(), &process, watch)?;
    let (layout, cell, extracted) = match layout {
        Content::Layout(found, own) => {
            rules.read(SourceId(0), &own);
            // The netlist has other names for those with a sign that means something in SPICE.
            let boxes = found.found.devices_of_boxes();
            rules.add_black_boxes(boxes);
            // The netlist has this cell only.
            (job.parse(&job.layout, found.netlist.clone(), None, &[]), None, Some(*found))
        }
        Content::Netlist(bytes) => {
            if job.process.is_given() {
                (watch.tell)(Note::NoLayout);
            }
            let text = decode(bytes);
            if is_verilog(&job.layout.path, &text) {
                let message =
                    "a netlist in Verilog can only be the schematic, which is the second file";
                return Err(Refusal::Content(Some(job.layout.path.clone()), message.to_owned()));
            }
            let netlist = job.parse(&job.layout, text, job.dialect, &[]);
            (netlist, job.cells[0].as_deref(), None)
        }
    };
    watch.step(0.6)?;
    rules.extend(given);
    let (schematic, origin) = job.schematic(text, &libraries, &rules, watch)?;
    watch.step(0.7)?;
    let labels = extracted.as_ref().map(labels_of).unwrap_or_default();
    let netlists = [
        Netlist::new(&layout, cell).with_origin(&labels),
        Netlist::new(&schematic, job.cells[1].as_deref()).with_origin(&origin),
    ];
    let found = if job.flat {
        compare_flat(netlists, &rules).map(|report| (report, Vec::new()))
    } else {
        compare_cells(netlists, &rules)
    };
    let (report, once) = found.map_err(|refusal| match refusal {
        ohmic_lvs::Refusal::Devices(message) => Refusal::Content(None, message),
        ohmic_lvs::Refusal::Netlist(side, found) => {
            let (subject, parsed) = match side {
                Side::Layout => (Subject::Layout, &layout),
                Side::Schematic => (Subject::Schematic, &schematic),
            };
            watch.tell_all(subject, &found, parsed.files());
            Refusal::Invalid
        }
    })?;
    let sides = [(Subject::Layout, &layout), (Subject::Schematic, &schematic)];
    for ((subject, parsed), more) in sides.into_iter().zip(&report.warnings) {
        let found = parsed.diagnostics();
        watch.tell_all(subject, found.iter().chain(more), parsed.files());
    }
    watch.step(1.0)?;
    Ok(Compared { report, once, extracted })
}

/// Adds rules, which win over those before them.
fn read_rules(rules: &mut Rules, given: &[Input], watch: &mut Watch<'_>) -> Result<(), Refusal> {
    let mut sources = Vec::new();
    let mut is_good = true;
    for input in given {
        let text = input.text()?;
        let found = rules.read(SourceId(sources.len() as u32), &text);
        sources.push(SourceFile { path: input.path.clone(), text: text.into() });
        is_good &= found.iter().all(|problem| problem.severity == ohmic_base::Severity::Warning);
        watch.tell_all(Subject::Rules, &found, &sources);
    }
    if is_good { Ok(()) } else { Err(Refusal::Invalid) }
}

/// The nets of a layout with more labels than one, which its netlist cannot say.
fn labels_of(Extracted { found, .. }: &Extracted) -> Origin {
    let nets = found.further.iter();
    let nets = nets.map(|(net, labels)| (found.nets[*net].clone(), labels.clone()));
    let origin = Origin::of_labels(&found.subcircuit(), nets);
    origin.with_unchecked(found.unchecked.iter().cloned())
}

fn source(input: &Input) -> Result<SourceFile, Refusal> {
    Ok(SourceFile { path: input.path.clone(), text: input.text()?.into() })
}

impl Job {
    fn context(&self, dialect: Option<Dialect>) -> LoadContext {
        LoadContext { dialect, variable: self.variable, ..LoadContext::default() }
    }

    fn parse(
        &self,
        input: &Input,
        text: String,
        dialect: Option<Dialect>,
        libraries: &[SourceFile],
    ) -> Parsed {
        let context = self.context(dialect);
        let path = input.path.clone();
        Parsed::read_with_libraries(path, text, libraries, &Changes::default(), &context)
    }

    /// Reads the schematic in the language that it has.
    fn schematic(
        &self,
        text: String,
        libraries: &[SourceFile],
        rules: &Rules,
        watch: &mut Watch<'_>,
    ) -> Result<(Parsed, Origin), Refusal> {
        let path = &self.schematic.path;
        if !is_verilog(path, &text) {
            if let Some(library) = libraries.iter().find(|file| is_verilog(&file.path, &file.text))
            {
                let message = "a library in Verilog needs a schematic in Verilog";
                return Err(Refusal::Content(Some(library.path.clone()), message.to_owned()));
            }
            let parsed = self.parse(&self.schematic, text, self.dialect, libraries);
            return Ok((parsed, Origin::default()));
        }
        let main = SourceFile { path: path.clone(), text: text.into() };
        match read_verilog(main, libraries, rules, &self.context(self.dialect)) {
            Ok(Drawn { parsed, origin }) => Ok((parsed, origin)),
            Err(mistakes) => {
                watch.tell_all(Subject::Schematic, &mistakes.found, &mistakes.files);
                Err(Refusal::Invalid)
            }
        }
    }
}

/// The word for a kind of device, such as `transistor`.
#[must_use]
pub fn kind(kind: Kind) -> String {
    format!("{kind:?}").to_lowercase()
}

/// The word for a verdict.
#[must_use]
pub const fn word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Match => "match",
        Verdict::Mismatch => "mismatch",
        Verdict::Undecided => "undecided",
    }
}

/// What `ohmic lvs` finds, with the files of the layout and the schematic.
#[must_use]
pub fn json(files: [&Path; 2], Compared { report, once, .. }: &Compared) -> Json {
    let texts = |list: &[String]| Json::List(list.iter().map(|text| text[..].into()).collect());
    let pair = |[layout, schematic]: [Json; 2]| {
        Json::object([("layout", layout), ("schematic", schematic)])
    };
    let counts = |numbers: [usize; 2]| pair(numbers.map(Json::from));
    let names = |devices: &[DeviceName; 2]| pair(devices.each_ref().map(|d| d.name[..].into()));
    let class = |class: &ClassReport| {
        Json::object([
            ("name", class.name[..].into()),
            ("kind", kind(class.kind)[..].into()),
            ("drawn", counts(class.drawn)),
            ("devices", counts(class.devices)),
            ("left_out", counts(class.left_out)),
            ("compared", texts(&class.sizes)),
            ("not_compared", texts(&class.ignored)),
            ("only_pins", Json::Bool(class.is_only_pins)),
        ])
    };
    let size = |size: &Option<Size>| match size {
        Some(Size::Number(value)) => Json::Number(*value),
        Some(Size::Text(text)) => text[..].into(),
        None => Json::Null,
    };
    let nets = |nets: &[WrongNet]| {
        let net = |net: &WrongNet| {
            Json::object([("net", net.net[..].into()), ("parts", texts(&net.parts))])
        };
        Json::List(nets.iter().map(net).collect())
    };
    let lonely = |side: Side| {
        let device = |device: &DeviceName| {
            let nets = device.nets.iter().map(|(_, net)| net.clone()).collect::<Vec<_>>();
            Json::object([
                ("name", device.name[..].into()),
                ("class", device.class[..].into()),
                ("nets", texts(&nets)),
            ])
        };
        Json::List(report.lonely(side).iter().map(device).collect())
    };
    let sizes = report.sizes.iter().map(|found| {
        Json::object([
            ("devices", names(&found.devices)),
            ("size", found.size[..].into()),
            ("values", pair(found.values.each_ref().map(size))),
        ])
    });
    let pins = report.pins.iter().map(|found| {
        let nets = found.nets.each_ref().map(|net| Json::optional(net.as_ref()));
        Json::object([("pin", found.pin[..].into()), ("nets", pair(nets))])
    });
    let wrong = report.wrong_pins.iter().map(|found| {
        Json::object([
            ("devices", names(&found.devices)),
            ("pin", found.pin.replace('`', "")[..].into()),
            ("nets", pair(found.nets.each_ref().map(|net| net[..].into()))),
        ])
    });
    let once = once
        .iter()
        .map(|cell| Json::object([("name", cell.name[..].into()), ("calls", counts(cell.calls))]));
    let files = files.map(|path| Json::optional(Some(path.display())));
    Json::object([
        ("files", pair(files)),
        ("cells", pair(report.cells.each_ref().map(|cell| Json::optional(cell.as_ref())))),
        ("status", word(report.verdict).into()),
        ("nets", counts(report.nets)),
        ("named_nets", report.named.into()),
        ("devices", Json::List(report.classes.iter().map(class).collect())),
        ("compared_once", Json::List(once.collect())),
        ("not_checked", texts(&report.not_checked)),
        ("sizes", Json::List(sizes.collect())),
        ("pins", Json::List(pins.collect())),
        ("shorts", nets(&report.shorts)),
        ("opens", nets(&report.opens)),
        ("wrong_pins", Json::List(wrong.collect())),
        ("without_partner", pair([lonely(Side::Layout), lonely(Side::Schematic)])),
    ])
}
