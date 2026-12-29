//! Compiles compact models in Verilog-A.
//!
//! The analog part of the Verilog-AMS standard, version 2.4, is read as far as annex C
//! asks for it in compact models. [`compile`] turns the text of a file into the
//! checked [`form`] of its modules. `DESIGN.md` in this crate describes the stages.

mod border;
mod check;
#[cfg(test)]
mod coverage;
mod device;
mod environment;
mod equations;
pub mod form;
mod graph;
mod hierarchy;
mod lexer;
mod library;
mod limits;
mod names;
pub mod numbers;
mod parse;
mod preprocess;
pub mod print;
mod problem;
mod program;
pub mod reference;
mod settings;
mod source;
mod structure;
pub mod text;
mod token;
mod trace;
mod tree;

use std::fmt;

use names::Names;
use ohmic_base::Severity;
use preprocess::Preprocessor;

pub use border::{Border, CHANGE, MOVED, PART, UNKNOWN, compile_tokens};
pub use device::Models;
pub use form::{Library, Module};
pub use limits::Limits;
pub use problem::{Problem, code};
pub use source::{IncludedFile, NoFiles, Place, SourceFiles, SourceText, Sources, Step};

/// Settings for the compiler.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Macros that exist before the first line, with their text.
    pub defines: Vec<(String, String)>,
    /// How large a model may be.
    pub limits: Limits,
}

/// Why a file cannot be used.
#[derive(Debug)]
pub struct Failure {
    /// The errors, and warnings that came up before them.
    pub problems: Vec<Problem>,
    /// The texts that the problems refer to.
    pub sources: Sources,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.problems.iter().try_for_each(|problem| f.write_str(&problem.render(&self.sources)))
    }
}

impl std::error::Error for Failure {}

/// Compiles the text of a file. `name` is what messages call it, and what `files` gets
/// to find the files that it includes.
///
/// The first mistake in the grammar ends the compiler. Mistakes in the meaning are
/// collected.
pub fn compile(
    name: &str,
    text: &str,
    files: &dyn SourceFiles,
    options: &Options,
) -> Result<Library, Box<Failure>> {
    let mut names = Names::new();
    let mut sources = Sources::default();
    let mut problems = Vec::new();
    let preprocessor = Preprocessor::new(files, options, &mut names, &mut sources, &mut problems);
    let tree = preprocessor
        .run(name, text, &options.defines)
        .and_then(|tokens| parse::parse(&tokens, &names));
    let modules = match tree {
        Ok(tree) => {
            let border = Border::default();
            check::check(tree, &mut names, &options.limits, &border, &mut problems)
        }
        Err(problem) => {
            problems.push(*problem);
            Vec::new()
        }
    };
    if problems.iter().any(|problem| problem.severity == Severity::Error) {
        return Err(Box::new(Failure { problems, sources }));
    }
    Ok(Library { modules, warnings: problems, sources })
}
