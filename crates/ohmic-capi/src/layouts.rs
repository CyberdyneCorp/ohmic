//! Layouts: their circuits, and how these differ from schematics.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ohmic_base::{CancelToken, Dialect};
use ohmic_report::layout::{self, Extracted, Input, Process, Refusal, known_processes};
use ohmic_report::lvs::{self, Job};

use crate::document::Document;
use crate::failure::{Failure, Outcome};
use crate::inputs::of_environment;
use crate::messages::{Message, Messages, netlist_error};
use crate::records::{OhmicComparisonData, OhmicExtractionData};
use crate::specification::unreadable;
use crate::threads::sharing;
use crate::trees;
use crate::work::Watch;

/// A layout or a netlist, and the cell in it.
pub(crate) struct Given {
    pub(crate) input: Input,
    pub(crate) cell: Option<String>,
}

/// How to read and compare.
pub(crate) struct Ways {
    pub(crate) process: Process,
    pub(crate) rules: Vec<PathBuf>,
    pub(crate) libraries: Vec<PathBuf>,
    pub(crate) rules_text: Option<String>,
    pub(crate) dialect: Option<String>,
    pub(crate) flat: bool,
    pub(crate) watch: Watch,
}

/// A result or the reason for having none, and what there is to say in both cases.
pub(crate) type Made<T> = (Outcome<Arc<Document<T>>>, Messages);

/// The name in messages of rules without a path.
const RULES: &str = "<rules>";

/// Compares a layout with its schematic.
pub(crate) fn compare(
    layout: Given,
    schematic: Given,
    ways: Ways,
) -> Outcome<Made<OhmicComparisonData>> {
    let dialect = ways.dialect.as_deref().map(str::parse::<Dialect>).transpose();
    let files = |paths: Vec<PathBuf>| -> Vec<Input> {
        paths.into_iter().map(|path| Input { path, content: None }).collect()
    };
    let mut rules = files(ways.rules);
    rules.extend(
        ways.rules_text.map(|text| Input { path: RULES.into(), content: Some(text.into_bytes()) }),
    );
    let job = Job {
        layout: layout.input,
        schematic: schematic.input,
        cells: [layout.cell, schematic.cell],
        rules,
        libraries: files(ways.libraries),
        dialect: dialect.map_err(Failure::argument)?,
        flat: ways.flat,
        process: ways.process,
        variable: of_environment,
    };
    let (found, messages) = watched(&ways.watch, |watch| lvs::compared(&job, watch))?;
    Ok(made(found, messages, |found, messages| {
        let files = [&*job.layout.path, &*job.schematic.path];
        let json = lvs::json(files, &found);
        Document::new(None, messages.to_vec(), |arena| {
            trees::comparison(arena, &found, messages, &json)
        })
    }))
}

/// Finds the circuit of a layout.
pub(crate) fn extract(layout: &Given, ways: &Ways) -> Outcome<Made<OhmicExtractionData>> {
    let has_rules = !ways.rules.is_empty() || ways.rules_text.is_some();
    if has_rules || !ways.libraries.is_empty() || ways.dialect.is_some() || ways.flat {
        let message = "rules, libraries, a dialect and `flat` are for a comparison, and not for a layout \
                       alone";
        return Err(Failure::argument(message));
    }
    let (cell, process) = (layout.cell.as_deref(), &ways.process);
    let (found, messages) =
        watched(&ways.watch, |watch| layout::extracted(&layout.input, cell, process, watch))?;
    Ok(made(found, messages, |found: Extracted, messages| {
        Document::new(None, messages.to_vec(), |arena| trees::extraction(arena, &found))
    }))
}

fn made<S, T>(
    found: Outcome<S>,
    messages: Vec<Message>,
    make: impl FnOnce(S, &[Message]) -> Arc<Document<T>>,
) -> Made<T> {
    (found.map(|found| make(found, &messages)), Messages::new(messages))
}

/// Does something on another thread, and collects its messages.
fn watched<T: Send>(
    watch: &Watch,
    work: impl FnOnce(&mut layout::Watch<'_>) -> Result<T, Refusal> + Send,
) -> Outcome<(Outcome<T>, Vec<Message>)> {
    let cancel = CancelToken::default();
    let share = AtomicU64::new(0);
    let done = || f64::from_bits(share.load(Ordering::Relaxed));
    watch.run_told(&cancel, done, || {
        let mut messages = Vec::new();
        let found = sharing(|| {
            work(&mut layout::Watch {
                cancel: &cancel,
                progress: &mut |done| share.store(done.to_bits(), Ordering::Relaxed),
                tell: &mut |note| messages.push(Message::of_layout(note)),
            })
        })?;
        let found = found.map_err(|refusal| match refusal {
            Refusal::File(path, error) => unreadable(&path, &error),
            Refusal::Message(message) => Failure::argument(message),
            Refusal::Content(path, message) => {
                messages.push(Message::of_content(path.as_deref(), message));
                netlist_error(&messages)
            }
            Refusal::NoProcess => Failure::argument(format!(
                "a layout needs `process`: {} or a file with its layers",
                known_processes()
            )),
            Refusal::Invalid => netlist_error(&messages),
            Refusal::Cancelled => Failure::stopped(),
        });
        Ok((found, messages))
    })
}
