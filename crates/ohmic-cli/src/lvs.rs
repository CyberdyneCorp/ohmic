//! `ohmic lvs`.

use std::fmt::Write as _;
use std::io::Write;
use std::path::PathBuf;

use clap::Args;
use ohmic_base::Dialect;
use ohmic_lvs::{
    ClassReport, DeviceName, PinDifference, RepeatedCell, Report, Side, Size, Verdict, WrongNet,
};
use ohmic_report::layout::Input;
use ohmic_report::lvs::{Compared, Job, compared, json};

use crate::args::Messages;
use crate::commands::counted;
use crate::console::Console;
use crate::extract::{LayoutArgs, watched};
use crate::failure::{Failure, INVALID, MISSED, SUCCESS};

#[derive(Debug, Args)]
pub(crate) struct LvsArgs {
    /// Layout in GDSII or OASIS, or a netlist that a program extracted from one.
    layout: PathBuf,
    /// Netlist of the schematic in SPICE, or in Verilog as place and route writes it, or a schematic
    /// of KiCad.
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
    /// File with the cells that the schematic uses, in SPICE or CDL. For a netlist in Verilog it can
    /// also be in Verilog. Repeat for several files.
    #[arg(short, long, value_name = "FILE")]
    library: Vec<PathBuf>,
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

impl LvsArgs {
    fn job(&self) -> Job {
        let file = |path: &PathBuf| Input { path: path.clone(), content: None };
        let cell = |own: &Option<String>| own.clone().or_else(|| self.cell.clone());
        Job {
            layout: file(&self.layout),
            schematic: file(&self.schematic),
            cells: [cell(&self.layout_cell), cell(&self.schematic_cell)],
            rules: self.rules.iter().map(file).collect(),
            libraries: self.library.iter().map(file).collect(),
            dialect: self.dialect,
            flat: self.flat,
            process: self.how.process(),
            variable: |name| std::env::var(name).ok(),
        }
    }
}

pub(crate) fn lvs(args: &LvsArgs, console: &mut Console) -> Result<u8, Failure> {
    let found = watched(console, |watch| compared(&args.job(), watch));
    if console.errors > 0 {
        console.note(&format!("nothing was compared: {}", counted(console.errors, "error")));
    }
    let found = found?;
    if console.strict_failure() {
        return Err(Failure::reported(INVALID));
    }
    let out = if args.json {
        format!("{}\n", json([&args.layout, &args.schematic], &found))
    } else {
        text(args, &found)
    };
    std::io::stdout().write_all(out.as_bytes())?;
    Ok(if found.report.verdict == Verdict::Match { SUCCESS } else { MISSED })
}

fn cell_name(cell: Option<&String>) -> String {
    cell.map_or_else(|| "main circuit".to_owned(), |name| format!("`{name}`"))
}

fn text(args: &LvsArgs, Compared { report, once, .. }: &Compared) -> String {
    let mut out = String::new();
    let [layout, schematic] = [0, 1].map(|side: usize| cell_name(report.cells[side].as_ref()));
    let _ = writeln!(
        out,
        "Layout:    {layout} of {}\nSchematic: {schematic} of {}\n",
        args.layout.display(),
        args.schematic.display()
    );
    classes(&mut out, report);
    let once = once.iter().map(repeated);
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
    section(&mut out, args.limit, "Not checked", report.not_checked.iter().cloned());
    let devices: usize = report.classes.iter().map(|class| class.devices[0]).sum();
    let _ = match report.verdict {
        Verdict::Match => writeln!(
            out,
            "MATCH: {}, {} and {}{}",
            counted(devices, "device"),
            counted(report.nets[0], "net"),
            counted(report.named, "pin"),
            gaps(&report.not_checked)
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

/// The end of the verdict: what it does not cover.
fn gaps(gaps: &[String]) -> String {
    /// How many are named. All are in the list above the verdict.
    const MOST: usize = 3;
    if gaps.is_empty() {
        return String::new();
    }
    let more = gaps.len().saturating_sub(MOST);
    let named = gaps[..gaps.len().min(MOST)].join("; ");
    let rest = if more > 0 { format!("; and {more} more") } else { String::new() };
    format!(". Not checked: {named}{rest}")
}

fn repeated(cell: &RepeatedCell) -> String {
    let [layout, schematic] = cell.calls;
    let times = counted(layout, "time");
    if layout == schematic {
        format!("`{}`, called {times}", cell.name)
    } else {
        format!("`{}`, called {times} in the layout and {schematic} in the schematic", cell.name)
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
