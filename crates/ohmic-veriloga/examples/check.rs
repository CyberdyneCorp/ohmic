//! Prints what is in Verilog-A files: `check [-DNAME[=TEXT]] file.va ...`
#![allow(clippy::print_stdout, reason = "this is a program for the command line")]

use std::error::Error;
use std::path::Path;

use ohmic_veriloga::form::{Module, Type};
use ohmic_veriloga::{IncludedFile, Options, SourceFiles, compile};

/// Finds files next to the one that includes them.
#[derive(Debug)]
struct Disk;

impl SourceFiles for Disk {
    fn read(&self, path: &str, from: &str) -> Result<Option<IncludedFile>, String> {
        let path = Path::new(from).with_file_name(path);
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Ok(Some(IncludedFile { name: path.display().to_string(), text }))
    }
}

fn describe(module: &Module) {
    let count = |found: usize, what: &str| println!("  {found} {what}");
    println!("{}", module.name);
    let names: Vec<_> = module.nodes.iter().map(|node| node.name.as_str()).collect();
    let (terminals, internal) = names.split_at(module.terminals);
    println!("  terminals {}", terminals.join(" "));
    println!("  internal nodes {}", internal.join(" "));
    count(module.branches.len(), "branches");
    count(module.parameters.len(), "parameters");
    count(module.variables.len(), "variables");
    let is_text = module.variables.iter().filter(|variable| variable.value_type == Type::Text);
    count(is_text.count(), "of them texts");
    count(module.variables.iter().filter(|variable| variable.is_output).count(), "outputs");
    count(module.functions.len(), "functions");
    count(module.noise.len(), "noise sources");
    count(module.exprs.len(), "expressions");
    let mut statements = 0;
    let functions = module.functions.iter().flat_map(|function| &function.body);
    for stmt in functions.chain(&module.initial).chain(&module.analog) {
        stmt.walk(&mut |_| statements += 1);
    }
    count(statements, "statements");
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut options = Options::default();
    for argument in std::env::args().skip(1) {
        if let Some(define) = argument.strip_prefix("-D") {
            let (name, text) = define.split_once('=').unwrap_or((define, "1"));
            options.defines.push((name.to_owned(), text.to_owned()));
            continue;
        }
        let text = String::from_utf8_lossy(&std::fs::read(&argument)?).into_owned();
        let library = compile(&argument, &text, &Disk, &options)?;
        for warning in &library.warnings {
            println!("{}", warning.render(&library.sources));
        }
        library.modules.iter().for_each(describe);
    }
    Ok(())
}
