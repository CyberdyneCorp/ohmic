//! A netlist between its text and a circuit.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect};
use ohmic_syntax::{Node, Tree, parse_blocks};

use crate::report::Reports;
use crate::source::{self, Sources};
use crate::{Changes, LoadContext, Loaded, SourceFile, compile};

/// The path of the source with the statements in [`Changes::statements`].
pub const SCRIPT: &str = "<script>";

/// A netlist and its includes, divided into statements. It can be compiled many times with
/// other values, which is much faster than reading the text again if there are large
/// libraries of models:
///
/// ```
/// use ohmic_circuit::{Changes, LoadContext, Parsed};
///
/// let netlist = "Load\n.param r=1k\nV1 a 0 5\nR1 a 0 {2*r}\n.op\n.end\n".to_owned();
/// let (changes, context) = (Changes::default(), LoadContext::default());
/// let parsed = Parsed::read("load.cir".into(), netlist, &changes, &context);
/// for value in [1e3, 2e3] {
///     let loaded = parsed.compile(&[("r".to_owned(), value)], &changes, &context);
///     assert_eq!(loaded.deck.map(|deck| deck.parameters["r"]), Some(value));
/// }
/// ```
pub struct Parsed {
    pub(crate) sources: Sources,
    /// About the text so far.
    pub(crate) reports: Reports,
    pub(crate) tree: Tree,
    /// See [`Loaded::shows_results`]. An analysis that is replaced counts.
    pub(crate) shows_results: bool,
}

impl Parsed {
    /// Reads the text of a netlist, which came from `path`, and the files that it includes. Of
    /// `changes`, those that change statements count here: `alteration`,
    /// `replace_analyses`, `sections` and `statements`.
    #[must_use]
    pub fn read(
        path: PathBuf,
        text: impl Into<Arc<str>>,
        changes: &Changes,
        context: &LoadContext,
    ) -> Self {
        Self::read_with_libraries(path, text, &[], changes, context)
    }

    /// The same with files that have subcircuits for it, as if it ended with an `.include` of each. Elements
    /// outside of the subcircuits of these files do not count, and are a warning.
    #[must_use]
    pub fn read_with_libraries(
        path: PathBuf,
        text: impl Into<Arc<str>>,
        libraries: &[SourceFile],
        changes: &Changes,
        context: &LoadContext,
    ) -> Self {
        let mut reports = Reports::default();
        let (text, sections) = (text.into(), &changes.sections);
        let mut sources = source::read(path, text, libraries, sections, context, &mut reports);
        if !context.statements.is_empty() {
            sources.append("<added>", &context.statements, &mut reports);
        }
        let shows_results = sources.shows_results();
        sources.alter(changes.alteration);
        if changes.replace_analyses {
            sources.remove_analyses();
        }
        if !changes.statements.is_empty() {
            sources.append(SCRIPT, &changes.statements, &mut reports);
        }
        let tree = parse_blocks(sources.cards());
        sources.forget_statements();
        Self { sources, reports, tree, shows_results }
    }

    /// The statements, for a program that does something else with them than to simulate.
    #[must_use]
    pub const fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Every file that was read, the netlist first.
    #[must_use]
    pub fn files(&self) -> &[SourceFile] {
        &self.sources.files
    }

    /// Adds statements that were made from a text in another language. `main` is the text that the
    /// netlist stands for, and `files` come behind all others: these statements refer to them.
    pub fn translate(&mut self, main: Arc<str>, files: Vec<SourceFile>, nodes: Vec<Node>) {
        if let Some(first) = self.sources.files.first_mut() {
            first.text = main;
        }
        self.sources.files.extend(files);
        self.tree.nodes.extend(nodes);
    }

    /// The program that the netlist was written for.
    #[must_use]
    pub const fn dialect(&self) -> Dialect {
        self.sources.dialect
    }

    /// What there is to say about the text, before anything is compiled.
    #[must_use]
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.reports.clone().finish().into_iter().chain(self.tree.diagnostics.clone()).collect()
    }

    /// Compiles the netlist with these values in place of top-level `.param` values. `changes` must have
    /// the same statements as in [`read`](Self::read), and `context` the same files.
    #[must_use]
    pub fn compile(
        &self,
        overrides: &[(String, f64)],
        changes: &Changes,
        context: &LoadContext,
    ) -> Loaded {
        let Self { sources, reports, tree, shows_results } = self;
        let (deck, diagnostics) =
            compile(sources, reports.clone(), Cow::Borrowed(tree), overrides, changes, context);
        Loaded {
            deck,
            diagnostics,
            notes: sources.notes.clone(),
            sources: sources.files.clone(),
            script: sources.script.clone(),
            shows_results: *shows_results,
            dialect: sources.dialect,
            context: context.clone(),
        }
    }
}
