//! `ohmic netlist board.kicad_sch`: the netlist or the nets of a schematic.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::Diagnostic;
use ohmic_session::context::RememberedFiles;
use ohmic_session::schematic::{self, Net};
use ohmic_session::{LoadContext, NetlistFiles as _, SourceFile, decode};

use crate::args::NetlistArgs;
use crate::commands::counted;
use crate::console::Console;
use crate::failure::{Failure, INVALID, SUCCESS};
use crate::output::{refuse_inputs, unwritable};

pub(crate) fn netlist(args: &NetlistArgs, console: &mut Console) -> Result<u8, Failure> {
    let path = &args.schematic;
    if !schematic::is_schematic(path) {
        let message = format!("`{}` is no schematic of KiCad (`.kicad_sch`)", path.display());
        return Err(Failure::usage(message));
    }
    let variable = |name: &str| std::env::var(name).ok();
    let files = Arc::new(RememberedFiles::default());
    let context = LoadContext { variable, files: files.clone(), ..LoadContext::default() };
    let text = files.read(path);
    let text =
        text.map_err(|error| Failure::usage(format!("cannot read `{}`: {error}", path.display())))?;
    let made = if args.nets {
        match schematic::nets(path, decode(text), &context) {
            Ok(found) => {
                show(&found.diagnostics, found.files, console);
                Ok(listed(&found.nets))
            }
            Err(failed) => Err((failed.diagnostics, failed.files)),
        }
    } else {
        let is_elsewhere =
            args.output.as_ref().is_some_and(|output| folder(output) != folder(path));
        let made = schematic::netlist(path, decode(text), &context, is_elsewhere);
        show(&made.diagnostics, made.files, console);
        if console.errors == 0 { Ok(made.text) } else { Err((Vec::new(), Vec::new())) }
    };
    let text = match made {
        Ok(text) if !console.strict_failure() => text,
        made => {
            if let Err((diagnostics, files)) = made {
                show(&diagnostics, files, console);
            }
            let errors = counted(console.errors, "error");
            let warnings = counted(console.warnings, "warning");
            console.note(&format!("`{}` has no netlist: {errors}, {warnings}", path.display()));
            return Err(Failure::reported(INVALID));
        }
    };
    match &args.output {
        Some(output) => {
            refuse_inputs([output], &files.read_so_far())?;
            std::fs::write(output, text).map_err(|error| unwritable(output, &error))?;
        }
        None => std::io::stdout().write_all(text.as_bytes())?,
    }
    Ok(SUCCESS)
}

/// The folder of a file, which need not exist yet.
fn folder(path: &Path) -> PathBuf {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    let folder = folder.unwrap_or(Path::new("."));
    folder.canonicalize().unwrap_or_else(|_| folder.to_owned())
}

/// Shows messages about the files of a drawing, of which the first has the number 1.
fn show(diagnostics: &[Diagnostic], files: Vec<(PathBuf, String)>, console: &mut Console) {
    let netlist = SourceFile { path: PathBuf::new(), text: "".into() };
    let files = files.into_iter().map(|(path, text)| SourceFile { path, text: text.into() });
    let sources: Vec<_> = [netlist].into_iter().chain(files).collect();
    diagnostics.iter().for_each(|diagnostic| console.diagnostic(diagnostic, &sources));
}

/// One net in each line: its name, a tab, and pins such as `R1.2`.
fn listed(nets: &[Net]) -> String {
    let mut text = String::new();
    for net in nets {
        let pins: Vec<_> = net.pins.iter().map(|(part, pin)| format!("{part}.{pin}")).collect();
        let _ = writeln!(text, "{}\t{}", net.name, pins.join(" "));
    }
    text
}
