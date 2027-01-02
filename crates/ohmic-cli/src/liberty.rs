//! `ohmic characterize`.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Args;
use ohmic_base::{CancelToken, SimError};
use ohmic_liberty::characterize::{CellDone, Characterization, Selection, Settings};

use crate::args::{Language, Messages};
use crate::commands::{counted, stop_on_interrupt, unreadable};
use crate::console::Console;
use crate::failure::{Failure, INVALID, SIMULATION, SUCCESS};
use crate::output::{inputs, refuse_inputs, unwritable};
use crate::startup;
use crate::verify::create;

#[derive(Debug, Args)]
pub(crate) struct CharacterizeArgs {
    /// File with the netlist, the supplies, the tables and the functions of the cells.
    file: PathBuf,
    /// Write the Liberty file here instead of to standard output.
    #[arg(short, long, value_name = "FILE")]
    output: Option<PathBuf>,
    /// The corner to take, if the file has several.
    #[arg(long, value_name = "NAME")]
    corner: Option<String>,
    /// Only these cells, with commas between them.
    #[arg(long, value_name = "NAME", value_delimiter = ',')]
    cell: Vec<String>,
    /// Number of threads; 0 uses every core.
    #[arg(short, long, default_value_t = 0, value_name = "N")]
    jobs: usize,
    #[command(flatten)]
    language: Language,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

pub(crate) fn characterize(args: &CharacterizeArgs, console: &mut Console) -> Result<u8, Failure> {
    let path = &args.file;
    let read = Characterization::open(path).map_err(|error| unreadable(path, &error))?;
    let selection = Selection { corner: args.corner.clone(), cells: args.cell.clone() };
    let (cells, found, inputs) = match read {
        Ok(file) => {
            let context = startup::context(&args.language, Some(&file.netlist()), console)?;
            let files = Arc::clone(&context.files);
            let (cells, found) = file.load(context, &selection);
            let inputs = inputs(&found.sources, &*files);
            (cells, found, inputs)
        }
        Err(found) => (None, found, Vec::new()),
    };
    found.notes.iter().for_each(|note| console.note(note));
    for diagnostic in &found.diagnostics {
        console.diagnostic(diagnostic, &found.sources);
    }
    let Some(cells) = cells.filter(|_| !console.strict_failure()) else {
        let (errors, warnings) =
            (counted(console.errors, "error"), counted(console.warnings, "warning"));
        console.note(&format!("`{}` was not run: {errors}, {warnings}", path.display()));
        return Err(Failure::reported(INVALID));
    };
    if let Some(path) = &args.output {
        refuse_inputs([path], &inputs)?;
        check_output(path)?;
    }
    let cancel = CancelToken::default();
    stop_on_interrupt(&cancel)?;
    let watch = |cell: &CellDone<'_>| {
        console.note(&format!("cell {} of {}: {}", cell.done, cell.total, cell.name));
    };
    let settings = Settings { jobs: args.jobs, watch: Some(&watch), ..Settings::new(&cancel) };
    let outcome = cells.run(&settings).map_err(|error| match error {
        // The request made sense, but the cell does not do what it should.
        SimError::Request(message) => Failure { code: SIMULATION, message: Some(message) },
        other => other.into(),
    })?;
    for note in &outcome.notes {
        console.warning_once("", note);
    }
    match &args.output {
        Some(path) => {
            let mut file = create(path)?;
            write!(file, "{}", outcome.library)?;
            file.flush()?;
        }
        None => write!(std::io::stdout(), "{}", outcome.library)?,
    }
    Ok(if console.strict_failure() { SIMULATION } else { SUCCESS })
}

/// A file that cannot be written should not take an hour to find. What is in it stays until there
/// is something new, and a new one does not stay behind empty.
fn check_output(path: &Path) -> Result<(), Failure> {
    if path.exists() {
        let file = OpenOptions::new().append(true).open(path);
        return file.map(drop).map_err(|error| unwritable(path, &error));
    }
    drop(create(path)?);
    std::fs::remove_file(path).map_err(|error| unwritable(path, &error))
}
