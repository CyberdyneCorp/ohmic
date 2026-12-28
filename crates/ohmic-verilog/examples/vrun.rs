//! Runs a module without ports and prints what it writes, like `iverilog` and `vvp` do.
//!
//!     cargo run --release -p ohmic-verilog --example vrun -- file.v [module]
//!
//! A file that ends in `.sv` is SystemVerilog.
//! `tools/compare_iverilog.py` compares the two.

#![allow(clippy::print_stdout, reason = "this is what the program is for")]

use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_verilog::{FileText, Library, Limits, Machine, Notice};
use ohmic_veriloga::{IncludedFile, Options, SourceFiles};

/// Files beside the one that asks for them.
#[derive(Debug)]
struct Beside;

impl SourceFiles for Beside {
    fn read(&self, path: &str, from: &str) -> Result<Option<IncludedFile>, String> {
        let path = Path::new(from).parent().unwrap_or(Path::new("")).join(path);
        let text = match std::fs::read_to_string(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            text => text.map_err(|error| error.to_string())?,
        };
        Ok(Some(IncludedFile { name: path.display().to_string(), text }))
    }
}

fn run(path: &str, module: Option<&str>) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}\n"))?;
    let is_system = Path::new(path).extension().is_some_and(|end| end == "sv");
    let parse = if is_system { Library::parse_system } else { Library::parse };
    let library =
        parse(path, &text, &Beside, &Options::default()).map_err(|failure| failure.to_string())?;
    let last = library.modules().last().unwrap_or_default().to_owned();
    let module = module.unwrap_or(&last);
    let limits = Limits { work: 2_000_000_000, ..Limits::default() };
    let built = library.build(module, &[], &Beside, limits, &CancelToken::default());
    let (design, warnings) = built.map_err(|problems| {
        problems.iter().map(|problem| problem.render(&library.sources)).collect::<String>()
    })?;
    for warning in warnings {
        eprint!("{}", warning.render(&library.sources));
    }
    let mut machine = Machine::new(Arc::new(design));
    machine.start(&[]);
    let mut is_over = false;
    let mut has_failed = false;
    loop {
        for notice in machine.take_notices() {
            match notice {
                Notice::Text(text) => println!("{text}"),
                Notice::Warning(text) => eprintln!("{text}"),
                Notice::File(FileText { name, is_first, text }) => {
                    let mut options = std::fs::OpenOptions::new();
                    options.create(true).write(true).truncate(is_first).append(!is_first);
                    let file = options.open(&*name);
                    let written = file.and_then(|mut file| file.write_all(text.as_bytes()));
                    written.map_err(|error| format!("{name}: {error}\n"))?;
                }
                Notice::Failure(text) => {
                    has_failed = true;
                    eprintln!("{text}");
                }
                Notice::Finish => is_over = true,
                Notice::Fault(message, _) => return Err(format!("{message}\n")),
            }
        }
        if is_over {
            let message = "the module says that it has failed\n";
            return if has_failed { Err(message.to_owned()) } else { Ok(()) };
        }
        if let Some(tick) = machine.next() {
            machine.run(tick, &[]);
        } else {
            machine.end();
            is_over = true;
        }
        machine.commit();
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = arguments.first() else {
        eprintln!("usage: vrun file.v [module]");
        return ExitCode::FAILURE;
    };
    match run(path, arguments.get(1).map(String::as_str)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprint!("{message}");
            ExitCode::FAILURE
        }
    }
}
