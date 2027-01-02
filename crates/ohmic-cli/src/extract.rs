//! `ohmic extract`, and layouts for `ohmic lvs`.

use std::io::Write;
use std::path::PathBuf;

use clap::Args;
use ohmic_base::{CancelToken, Severity};
use ohmic_report::layout::{
    Extracted, Input, Note, Process, Refusal, Watch, extracted, known_processes,
};

use crate::args::Messages;
use crate::commands::{counted, unreadable};
use crate::console::Console;
use crate::failure::{Failure, INTERRUPTED, INVALID, SUCCESS};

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
    /// Cell whose inside is not read, such as `'sg13g2_IOPad*'`. Its texts are its pins. Repeat for
    /// several names.
    #[arg(long, value_name = "NAME")]
    pub(crate) black_box: Vec<String>,
}

impl LayoutArgs {
    pub(crate) fn process(&self) -> Process {
        Process {
            name: self.process.clone(),
            joined: self.join.clone(),
            options: self.option.clone(),
            black_boxes: self.black_box.clone(),
        }
    }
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
    let layout = Input { path: args.layout.clone(), content: None };
    let cell = args.cell.as_deref();
    let process = args.how.process();
    let Extracted { found, netlist } =
        watched(console, |watch| extracted(&layout, cell, &process, watch))?;
    if console.strict_failure() {
        return Err(Failure::reported(INVALID));
    }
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

/// Does something with a layout, and shows all messages about it.
pub(crate) fn watched<T>(
    console: &mut Console,
    work: impl FnOnce(&mut Watch<'_>) -> Result<T, Refusal>,
) -> Result<T, Failure> {
    let mut tell = |note: Note<'_>| show(note, console);
    // Ctrl+C ends the program at once, as there are no results to keep.
    let cancel = CancelToken::default();
    let mut watch = Watch { cancel: &cancel, progress: &mut |_| {}, tell: &mut tell };
    work(&mut watch).map_err(|refusal| match refusal {
        Refusal::File(path, error) => unreadable(&path, &error),
        Refusal::Message(message) | Refusal::Content(None, message) => Failure::usage(message),
        Refusal::Content(Some(path), message) => {
            Failure::usage(format!("{}: {message}", path.display()))
        }
        Refusal::NoProcess => Failure::usage(format!(
            "a layout needs `--process`: {} or a file with its layers",
            known_processes()
        )),
        Refusal::Invalid => Failure::reported(INVALID),
        Refusal::Cancelled => Failure::reported(INTERRUPTED),
    })
}

fn show(note: Note<'_>, console: &mut Console) {
    match note {
        Note::Text(_, found, sources) => console.diagnostic(found, sources),
        Note::NoLayout => {
            console.warning("`--process`, `--join` and `--option` are only for a layout");
        }
        Note::Layout(path, problem) => {
            let message = format!("{}: {problem}", path.display());
            match problem.severity {
                Severity::Error => console.error(&message),
                Severity::Warning => console.warning(&message),
            }
        }
    }
}
