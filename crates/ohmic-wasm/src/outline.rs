//! A netlist, taken apart so that a page can draw it.
//! `web/src/contracts/outline.ts` repeats these types.

use ohmic_session::outline as session;
use serde::Serialize;

use crate::Request;
use crate::compile::{Read, read, refusal};
use crate::event::{Message, messages};

/// What there is to draw. With errors among the messages everything else is empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outline {
    /// Errors and warnings.
    pub diagnostics: Vec<Message>,
    /// The first line of the netlist.
    pub title: String,
    /// The elements of the main circuit, in order.
    pub elements: Vec<ElementText>,
    /// Elements that stay in the text: they depend on an `.if` or come from a file.
    pub hidden: Vec<HiddenElement>,
    /// All other lines but `.end` as written, comments included.
    pub rest: Vec<String>,
}

/// An element as written.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementText {
    /// Its name as written.
    pub name: String,
    /// The line where it starts.
    pub line: usize,
    /// The text around the nodes, one more than there are nodes. The first starts with the name.
    pub pieces: Vec<String>,
    /// The nodes between the pieces.
    pub nodes: Vec<NodeText>,
    /// The name of its model in lower case.
    pub model: Option<String>,
    /// The type of the model, such as `npn`.
    pub kind: Option<String>,
    /// Comments in its lines, as written.
    pub comments: Vec<String>,
}

/// A node of an element.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeText {
    /// Its name in lower case.
    pub name: String,
    /// The port of the subcircuit or code model that it is connected to.
    pub port: Option<String>,
}

/// An element that cannot be drawn.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenElement {
    /// Its name in lower case.
    pub name: String,
    /// The included file that has it, or nothing when it depends on an `.if`.
    pub file: Option<String>,
}

/// Compiles a netlist and tells what a drawing of it has to show.
#[must_use]
pub fn outline(request: &Request) -> Outline {
    let Read { session, diagnostics, sources, .. } = match read(request) {
        Ok(read) => read,
        Err(message) => {
            return Outline { diagnostics: vec![refusal(&message)], ..Outline::default() };
        }
    };
    let diagnostics = messages(&diagnostics, &sources);
    let is_wrong = diagnostics.iter().any(Message::is_error);
    let Some(session) = session.filter(|_| !is_wrong) else {
        return Outline { diagnostics, ..Outline::default() };
    };
    let session::Outline { title, elements, hidden, rest } =
        session::outline(session.deck(), &sources);
    let hidden = hidden.into_iter().map(|one| HiddenElement { name: one.name, file: one.file });
    Outline {
        diagnostics,
        title,
        elements: elements.into_iter().map(element).collect(),
        hidden: hidden.collect(),
        rest,
    }
}

fn element(from: session::OutlineElement) -> ElementText {
    let nodes = from.nodes.into_iter().map(|node| NodeText { name: node.name, port: node.port });
    let (model, kind) = from.model.unzip();
    ElementText {
        name: from.name,
        line: from.line,
        pieces: from.pieces,
        nodes: nodes.collect(),
        model,
        kind,
        comments: from.comments,
    }
}
