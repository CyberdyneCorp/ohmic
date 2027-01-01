//! `ohmic extract`, and layouts for `ohmic lvs`.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use ohmic_base::{Severity, SourceId};
use ohmic_extract::{Extraction, Layout, Options, Problem, Rules, extract, unpacked};
use ohmic_session::{SourceFile, decode};

use crate::args::Messages;
use crate::commands::{counted, unreadable};
use crate::console::Console;
use crate::failure::{Failure, INVALID, SUCCESS};

/// What to know about a layout to find its devices.
#[derive(Clone, Debug, Default, Args)]
pub(crate) struct LayoutArgs {
    /// The process of a layout: `sky130`, `gf180mcu`, `sg13g2`, or a file that says
    /// what its layers are.
    #[arg(short, long, value_name = "NAME|FILE")]
    pub(crate) process: Option<String>,
    /// Net of a layout whose pieces will be connected outside the cell, such as a supply. Repeat
    /// for several nets.
    #[arg(long, value_name = "NET")]
    pub(crate) join: Vec<String>,
    /// What the layers do not tell, such as `mim=1p0`. Repeat for several options.
    #[arg(long, value_name = "NAME=VALUE", value_parser = choice)]
    pub(crate) option: Vec<(String, String)>,
}

/// Reads `mim=1p0`.
fn choice(text: &str) -> Result<(String, String), String> {
    let parts = text.split_once('=').filter(|(name, value)| !name.is_empty() && !value.is_empty());
    let (name, value) = parts.ok_or("an option is written as `NAME=VALUE`")?;
    Ok((name.to_owned(), value.to_owned()))
}

#[derive(Debug, Args)]
pub(crate) struct ExtractArgs {
    /// Layout in GDSII or OASIS, which may be compressed with gzip.
    layout: PathBuf,
    /// Cell to read, with all cells in it. Without it this is the only cell that no other one
    /// uses.
    #[arg(short, long, value_name = "NAME")]
    cell: Option<String>,
    #[command(flatten)]
    how: LayoutArgs,
    /// Write the netlist to this file and not to standard output.
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

pub(crate) fn run(args: &ExtractArgs, console: &mut Console) -> Result<u8, Failure> {
    let bytes = read(&args.layout)?;
    let rules = process_rules(&args.how, console)?;
    let cell = args.cell.as_deref();
    let found = circuit(&args.layout, &bytes, cell, &args.how, &rules, console)?;
    if console.strict_failure() {
        return Err(Failure::reported(INVALID));
    }
    let netlist = netlist(&args.layout, &found);
    match &args.output {
        Some(path) => {
            std::fs::write(path, netlist)?;
            let devices = counted(found.devices.len(), "device");
            let nets = counted(found.nets.len(), "net");
            console.note(&format!("{devices} and {nets} are in {}", path.display()));
        }
        None => std::io::stdout().write_all(netlist.as_bytes())?,
    }
    Ok(SUCCESS)
}

/// Reads a layout, or the netlist of one, which may be compressed with gzip.
pub(crate) fn read(path: &Path) -> Result<Vec<u8>, Failure> {
    let bytes = std::fs::read(path).map_err(|error| unreadable(path, &error))?;
    let fail = |message: &str| Failure::usage(format!("{}: {message}", path.display()));
    let bytes = unpacked(bytes).map_err(|message| fail(&message))?;
    if bytes.is_empty() {
        return Err(fail("the file is empty, and so neither a layout nor a netlist"));
    }
    if is_named_layout(path) && !Layout::is_layout(&bytes) {
        return Err(fail("by its name it is a layout, but its content is not GDSII or OASIS"));
    }
    Ok(bytes)
}

/// Whether the name of a file says that it is a layout.
fn is_named_layout(path: &Path) -> bool {
    let name = path.to_string_lossy().to_lowercase();
    let name = name.strip_suffix(".gz").unwrap_or(&name);
    [".gds", ".gds2", ".gdsii", ".oas", ".oasis"].iter().any(|end| name.ends_with(end))
}

/// The circuit of a layout as text.
pub(crate) fn netlist(path: &Path, found: &Extraction) -> String {
    found.netlist(&format!("`{}` of {}, by ohmic extract", found.cell, path.display()))
}

/// Finds the circuit of a layout, and shows what is wrong with it.
pub(crate) fn circuit(
    path: &Path,
    bytes: &[u8],
    cell: Option<&str>,
    how: &LayoutArgs,
    rules: &Rules,
    console: &mut Console,
) -> Result<Extraction, Failure> {
    let layout = Layout::read(bytes)
        .map_err(|message| Failure::usage(format!("{}: {message}", path.display())))?;
    let options = Options { cell: cell.map(str::to_owned), joined: how.join.clone() };
    let mut show = |problems: &[Problem]| {
        for problem in problems {
            let message = format!("{}: {problem}", path.display());
            match problem.severity {
                Severity::Error => console.error(&message),
                Severity::Warning => console.warning(&message),
            }
        }
    };
    extract(&layout, rules, &options).inspect(|found| show(&found.warnings)).map_err(|problems| {
        show(&problems);
        Failure::reported(INVALID)
    })
}

/// The rules of a process that Ohmic knows, or of a file.
pub(crate) fn process_rules(how: &LayoutArgs, console: &mut Console) -> Result<Rules, Failure> {
    let known = || Rules::built_in().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    let Some(process) = how.process.as_deref() else {
        let message = format!("a layout needs `--process`: {} or a file with its layers", known());
        return Err(Failure::usage(message));
    };
    let text = match Rules::text_of(&process.to_lowercase()) {
        Some(text) => text.to_owned(),
        None if Path::new(process).exists() => {
            let path = Path::new(process);
            decode(std::fs::read(path).map_err(|error| unreadable(path, &error))?)
        }
        None => {
            let message = format!("`{process}` is no file and none of {}", known());
            return Err(Failure::usage(message));
        }
    };
    Rules::read(SourceId(0), &text, &how.option).map_err(|problems| {
        let sources = [SourceFile { path: process.into(), text: text.into() }];
        problems.iter().for_each(|problem| console.diagnostic(problem, &sources));
        Failure::reported(INVALID)
    })
}
