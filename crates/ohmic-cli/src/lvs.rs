//! `ohmic lvs`.

use std::fmt::Write as _;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use ohmic_base::{Dialect, SourceId};
use ohmic_extract::Layout;
use ohmic_lvs::{
    ClassReport, DeviceName, Netlist, Parsed, PinDifference, Refusal, RepeatedCell, Report, Rules,
    Side, Size, Verdict, WrongNet, compare_cells, compare_flat,
};
use ohmic_session::{Changes, LoadContext, SourceFile, decode};

use crate::args::Messages;
use crate::commands::{counted, unreadable};
use crate::console::Console;
use crate::extract::{LayoutArgs, circuit, netlist, process_rules, read};
use crate::failure::{Failure, INVALID, MISSED, SUCCESS};
use crate::json::Json;

#[derive(Debug, Args)]
pub(crate) struct LvsArgs {
    /// Layout in GDSII or OASIS, or a netlist that a program extracted from one.
    layout: PathBuf,
    /// Netlist of the schematic, or a schematic of KiCad.
    schematic: PathBuf,
    /// Subcircuit to compare, in both netlists. Without it this is the main circuit, or the
    /// only subcircuit that no other one uses.
    #[arg(short, long, value_name = "NAME")]
    cell: Option<String>,
    /// Subcircuit of the layout, if it has another name there.
    #[arg(long, value_name = "NAME")]
    layout_cell: Option<String>,
    /// Subcircuit of the schematic, if it has another name there.
    #[arg(long, value_name = "NAME")]
    schematic_cell: Option<String>,
    /// File that says what devices are and how to compare them. Repeat for several files.
    #[arg(short, long, value_name = "FILE")]
    rules: Vec<PathBuf>,
    /// Compare every device of the whole circuit, also in cells that both netlists repeat. The
    /// verdict is the same without this, and comes sooner.
    #[arg(long)]
    flat: bool,
    /// The program that both netlists were written for [default: as `ohmic run` finds it].
    #[arg(short, long, value_name = "PROGRAM")]
    dialect: Option<Dialect>,
    /// How many differences of each sort to show.
    #[arg(long, default_value_t = 20, value_name = "N")]
    limit: usize,
    /// Print the results in JSON on standard output instead of text, with all differences.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    how: LayoutArgs,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

pub(crate) fn lvs(args: &LvsArgs, console: &mut Console) -> Result<u8, Failure> {
    let schematic = read_netlist(&args.schematic, args.dialect)?;
    let cell = |own: &'_ Option<String>| own.clone().or_else(|| args.cell.clone());
    let cells = [cell(&args.layout_cell), cell(&args.schematic_cell)];
    let bytes = read(&args.layout)?;
    let mut rules = Rules::default();
    let (layout, layout_cell) = if Layout::is_layout(&bytes) {
        let process = process_rules(&args.how, console)?;
        rules.read(SourceId(0), &process.for_comparison());
        let cell = cells[0].as_deref();
        let found = circuit(&args.layout, &bytes, cell, &args.how, &process, console)?;
        // The netlist has this cell only.
        (parse(args.layout.clone(), netlist(&args.layout, &found), None), None)
    } else {
        let LayoutArgs { process, join, option } = &args.how;
        if process.is_some() || !join.is_empty() || !option.is_empty() {
            console.warning("`--process`, `--join` and `--option` are only for a layout");
        }
        (parse(args.layout.clone(), decode(bytes), args.dialect), cells[0].as_deref())
    };
    read_rules(&mut rules, &args.rules, console)?;
    let netlists = [
        Netlist { parsed: &layout, cell: layout_cell },
        Netlist { parsed: &schematic, cell: cells[1].as_deref() },
    ];
    let compared = if args.flat {
        compare_flat(netlists, &rules).map(|report| (report, Vec::new()))
    } else {
        compare_cells(netlists, &rules)
    };
    let (report, cells) = compared.map_err(|refusal| match refusal {
        Refusal::Devices(message) => Failure::usage(message),
        Refusal::Netlist(side, found) => {
            let parsed = if side == Side::Layout { &layout } else { &schematic };
            found.iter().for_each(|problem| console.diagnostic(problem, parsed.files()));
            console.note(&format!("nothing was compared: {}", counted(console.errors, "error")));
            Failure::reported(INVALID)
        }
    })?;
    for (parsed, more) in [&layout, &schematic].into_iter().zip(&report.warnings) {
        let found = parsed.diagnostics();
        let found = found.iter().chain(more);
        found.for_each(|warning| console.diagnostic(warning, parsed.files()));
    }
    if console.strict_failure() {
        return Err(Failure::reported(INVALID));
    }
    let out = if args.json {
        format!("{}\n", json(args, &report, &cells))
    } else {
        text(args, &report, &cells)
    };
    std::io::stdout().write_all(out.as_bytes())?;
    Ok(if report.verdict == Verdict::Match { SUCCESS } else { MISSED })
}

fn read_text(path: &Path) -> Result<String, Failure> {
    std::fs::read(path).map(decode).map_err(|error| unreadable(path, &error))
}

/// Adds the rules of files, which win over those before them.
fn read_rules(rules: &mut Rules, paths: &[PathBuf], console: &mut Console) -> Result<(), Failure> {
    let mut sources = Vec::new();
    for path in paths {
        let text = read_text(path)?;
        let found = rules.read(SourceId(sources.len() as u32), &text);
        sources.push(SourceFile { path: path.clone(), text: text.into() });
        found.iter().for_each(|problem| console.diagnostic(problem, &sources));
    }
    if console.errors > 0 { Err(Failure::reported(INVALID)) } else { Ok(()) }
}

fn read_netlist(path: &Path, dialect: Option<Dialect>) -> Result<Parsed, Failure> {
    Ok(parse(path.to_owned(), read_text(path)?, dialect))
}

fn parse(path: PathBuf, text: String, dialect: Option<Dialect>) -> Parsed {
    let variable = |name: &str| std::env::var(name).ok();
    let context = LoadContext { dialect, variable, ..LoadContext::default() };
    Parsed::read(path, text, &Changes::default(), &context)
}

const fn word(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Match => "match",
        Verdict::Mismatch => "mismatch",
        Verdict::Undecided => "undecided",
    }
}

fn cell_name(cell: Option<&String>) -> String {
    cell.map_or_else(|| "main circuit".to_owned(), |name| format!("`{name}`"))
}

fn text(args: &LvsArgs, report: &Report, cells: &[RepeatedCell]) -> String {
    let mut out = String::new();
    let [layout, schematic] = [0, 1].map(|side: usize| cell_name(report.cells[side].as_ref()));
    let _ = writeln!(
        out,
        "Layout:    {layout} of {}\nSchematic: {schematic} of {}\n",
        args.layout.display(),
        args.schematic.display()
    );
    classes(&mut out, report);
    let once =
        cells.iter().map(|cell| format!("`{}`, called {}", cell.name, counted_calls(cell.calls)));
    section(&mut out, args.limit, "Cells compared once for all their calls", once);
    let sizes = report.sizes.iter().map(|found| {
        let [own, other] = &found.devices;
        let [here, there] = found.values.each_ref().map(|value| shown(value.as_ref()));
        format!("{own} and {other}: {} is {here}, not {there}", found.size)
    });
    section(&mut out, args.limit, "Sizes that differ, layout first", sizes);
    let pins = report.pins.iter().map(pin);
    section(&mut out, args.limit, "Pins of the cell that differ", pins);
    let nets = |nets: &[WrongNet], side: &str| -> Vec<String> {
        let parts = |net: &WrongNet| {
            let parts: Vec<_> = net.parts.iter().map(|part| format!("`{part}`")).collect();
            format!("`{}` is {} of the {side}", net.net, parts.join(" and "))
        };
        nets.iter().map(parts).collect()
    };
    let shorts = nets(&report.shorts, "schematic").into_iter();
    section(&mut out, args.limit, "Likely shorts: one net of the layout is several", shorts);
    let opens = nets(&report.opens, "layout").into_iter();
    section(&mut out, args.limit, "Likely opens: one net of the schematic is several", opens);
    let wrong = report.wrong_pins.iter().map(|found| {
        let ([own, other], [here, there]) = (&found.devices, &found.nets);
        format!("{own} and {other}: {} is at `{here}`, not at `{there}`", found.pin)
    });
    section(&mut out, args.limit, "Devices at other nets, layout first", wrong);
    for side in [Side::Layout, Side::Schematic] {
        let lonely = report.lonely(side).iter().map(device);
        let title = format!("Devices of the {side} without a partner");
        section(&mut out, args.limit, &title, lonely);
    }
    let devices: usize = report.classes.iter().map(|class| class.devices[0]).sum();
    let _ = match report.verdict {
        Verdict::Match => writeln!(
            out,
            "MATCH: {}, {} and {}",
            counted(devices, "device"),
            counted(report.nets[0], "net"),
            counted(report.named, "pin")
        ),
        Verdict::Mismatch if report.has_reason() => writeln!(out, "MISMATCH"),
        Verdict::Mismatch => {
            writeln!(out, "MISMATCH: the connections differ, but no single place stands out")
        }
        Verdict::Undecided => {
            writeln!(out, "UNDECIDED: too much looks alike; this counts as a mismatch")
        }
    };
    out
}

fn counted_calls([layout, schematic]: [usize; 2]) -> String {
    let times = counted(layout, "time");
    if layout == schematic {
        times
    } else {
        format!("{times} in the layout and {schematic} in the schematic")
    }
}

fn shown(size: Option<&Size>) -> String {
    size.map_or_else(|| "not given".to_owned(), ToString::to_string)
}

fn device(found: &DeviceName) -> String {
    let nets: Vec<_> = found.nets.iter().map(|(pin, net)| format!("{pin} `{net}`")).collect();
    format!("{found}, a `{}`: {}", found.class, nets.join(", "))
}

fn pin(found: &PinDifference) -> String {
    let name = &found.pin;
    match &found.nets {
        [Some(own), Some(other)] => {
            format!(
                "`{name}` of the layout is at the net `{own}` of the schematic, not at `{other}`"
            )
        }
        [Some(_), None] => format!("`{name}` is connected only in the layout"),
        [None, Some(_)] => format!("`{name}` is connected only in the schematic"),
        [None, None] => format!("`{name}` differs"),
    }
}

fn section(
    out: &mut String,
    limit: usize,
    title: &str,
    lines: impl ExactSizeIterator<Item = String>,
) {
    let count = lines.len();
    if count == 0 {
        return;
    }
    let _ = writeln!(out, "{title}:");
    for line in lines.take(limit) {
        let _ = writeln!(out, "  {line}");
    }
    if count > limit {
        let _ = writeln!(out, "  ... and {} more", count - limit);
    }
    out.push('\n');
}

/// The table of all sorts of devices.
fn classes(out: &mut String, report: &Report) {
    let number = |class: &ClassReport, side: usize| {
        let (drawn, joined) = (class.drawn[side], class.devices[side]);
        if drawn == joined { joined.to_string() } else { format!("{drawn} -> {joined}") }
    };
    let list = |names: &[String]| if names.is_empty() { "-".to_owned() } else { names.join(" ") };
    let head = ["  Device", "Layout", "Schematic", "Compared", "Not compared"].map(str::to_owned);
    let mut rows = vec![head];
    let mut notes = Vec::new();
    for class in &report.classes {
        for (side, name) in ["layout", "schematic"].into_iter().enumerate() {
            if class.left_out[side] > 0 {
                let count = class.left_out[side];
                notes.push(format!("A rule leaves out {count} `{}` of the {name}.", class.name));
            }
        }
        if class.is_only_pins {
            notes.push(format!("Only the pins and sizes of `{}` were compared.", class.name));
        }
        if class.drawn == [0, 0] {
            continue;
        }
        if class.sizes.is_empty() && !class.ignored.is_empty() {
            notes.push(format!("No size of `{}` was compared.", class.name));
        }
        let mark = if class.devices[0] == class.devices[1] { ' ' } else { '*' };
        rows.push([
            format!("{mark} {}", class.name),
            number(class, 0),
            number(class, 1),
            list(&class.sizes),
            list(&class.ignored),
        ]);
    }
    if report.named == 0 {
        notes.push("No pin has the same name on both sides, so names were not compared.".into());
    }
    let mark = if report.nets[0] == report.nets[1] { ' ' } else { '*' };
    let [layout, schematic] = report.nets.map(|count| count.to_string());
    rows.push([format!("{mark} nets"), layout, schematic, String::new(), String::new()]);
    let width = |at: usize| rows.iter().map(|row| row[at].chars().count()).max().unwrap_or(0);
    let widths = [0, 1, 2, 3].map(width);
    for row in &rows {
        let cells: String =
            row.iter().zip(widths).map(|(cell, width)| format!("{cell:<width$}  ")).collect();
        let _ = writeln!(out, "{}", format!("{cells}{}", row[4]).trim_end());
    }
    out.push('\n');
    notes.iter().for_each(|note| {
        let _ = writeln!(out, "{note}");
    });
    if !notes.is_empty() {
        out.push('\n');
    }
}

fn json(args: &LvsArgs, report: &Report, cells: &[RepeatedCell]) -> Json {
    let texts = |list: &[String]| Json::List(list.iter().map(|text| text[..].into()).collect());
    let pair = |[layout, schematic]: [Json; 2]| {
        Json::object([("layout", layout), ("schematic", schematic)])
    };
    let counts = |numbers: [usize; 2]| pair(numbers.map(Json::from));
    let names = |devices: &[DeviceName; 2]| pair(devices.each_ref().map(|d| d.name[..].into()));
    let class = |class: &ClassReport| {
        Json::object([
            ("name", class.name[..].into()),
            ("kind", format!("{:?}", class.kind).to_lowercase()[..].into()),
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
    let once = |cell: &RepeatedCell| {
        Json::object([("name", cell.name[..].into()), ("calls", counts(cell.calls))])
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
    let files = [&args.layout, &args.schematic].map(|path| Json::optional(Some(path.display())));
    Json::object([
        ("files", pair(files)),
        ("cells", pair(report.cells.each_ref().map(|cell| Json::optional(cell.as_ref())))),
        ("status", word(report.verdict).into()),
        ("nets", counts(report.nets)),
        ("named_nets", report.named.into()),
        ("devices", Json::List(report.classes.iter().map(class).collect())),
        ("compared_once", Json::List(cells.iter().map(once).collect())),
        ("sizes", Json::List(sizes.collect())),
        ("pins", Json::List(pins.collect())),
        ("shorts", nets(&report.shorts)),
        ("opens", nets(&report.opens)),
        ("wrong_pins", Json::List(wrong.collect())),
        ("without_partner", pair([lonely(Side::Layout), lonely(Side::Schematic)])),
    ])
}
