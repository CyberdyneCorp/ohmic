//! What a drawing of a netlist needs: the elements of the main circuit as they
//! are written, and all other lines.
//!
//! Compiling the netlist decides which words are nodes, so a drawing always
//! connects what the simulator connects. The text stays as it was typed: `4.7k`
//! and `{r1*2}` rather than numbers.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use ohmic_base::{SourceId, Span};
use ohmic_syntax::{Card, Element, Node, Statement, Word, parse_blocks, split_cards};

use crate::{Deck, SourceFile};

/// An element of the main circuit, as compiling found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainElement {
    /// Its name in lower case.
    pub name: Word,
    /// The whole statement.
    pub span: Span,
    /// The nodes in the order of the statement, each with the port of the
    /// subcircuit or code model that it belongs to.
    pub nodes: Vec<(Word, Option<String>)>,
    /// The name and type of its model, such as `npn`.
    pub model: Option<(String, String)>,
}

impl MainElement {
    pub(crate) fn new(element: &Element) -> Self {
        Self { name: element.name.clone(), span: element.span, nodes: Vec::new(), model: None }
    }
}

/// A netlist, taken apart for a drawing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    /// The first line.
    pub title: String,
    /// The elements that can be drawn, in order.
    pub elements: Vec<OutlineElement>,
    /// Elements that depend on an `.if` or are in an included file. They stay in
    /// the text.
    pub hidden: Vec<HiddenElement>,
    /// All other lines as written, comments included.
    pub rest: Vec<String>,
}

/// An element with its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineElement {
    /// The name as written.
    pub name: String,
    /// The line of the netlist where it starts.
    pub line: usize,
    /// The text around the nodes: one more than there are nodes. The first one
    /// starts with the name. Continuation lines are joined.
    pub pieces: Vec<String>,
    /// The nodes between the pieces.
    pub nodes: Vec<OutlineNode>,
    /// The name and type of its model, in lower case.
    pub model: Option<(String, String)>,
    /// Comments in its lines, as written.
    pub comments: Vec<String>,
}

/// A node of an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineNode {
    /// Its name in lower case.
    pub name: String,
    /// The port of the subcircuit or code model.
    pub port: Option<String>,
}

/// An element that cannot be drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HiddenElement {
    /// The name in lower case.
    pub name: String,
    /// The included file that contains it, if any.
    pub file: Option<String>,
}

/// Takes the netlist of a deck apart. `sources` are those of
/// [`Loaded`](crate::Loaded).
#[must_use]
pub fn outline(deck: &Deck, sources: &[SourceFile]) -> Outline {
    let Some(main) = sources.first() else { return Outline::default() };
    let cards = split_cards(SourceId(0), &main.text, true, deck.dialect);
    let plain = plain_elements(&cards.cards);
    let by_start: HashMap<u32, &Card> =
        cards.cards.iter().map(|card| (card.whole().start, card)).collect();
    let mut outline = Outline { title: cards.title, ..Outline::default() };
    let mut taken = Vec::new();
    for element in &deck.main {
        let is_plain = element.span.source == SourceId(0) && plain.contains(&element.span.start);
        match by_start.get(&element.span.start).filter(|_| is_plain) {
            Some(card) => {
                taken.push(element.span.start as usize..element.span.end as usize);
                outline.elements.push(written(card, element, &main.text));
            }
            None => outline.hidden.push(hidden(element, sources)),
        }
    }
    outline.rest = other_lines(&main.text, &taken);
    outline
}

/// Where the elements start that depend on no condition.
fn plain_elements(cards: &[Card]) -> HashSet<u32> {
    let nodes = parse_blocks(cards).nodes;
    let element = |node: &Node| match node {
        Node::Statement(Statement::Element(element)) => Some(element.span.start),
        _ => None,
    };
    nodes.iter().filter_map(element).collect()
}

fn hidden(element: &MainElement, sources: &[SourceFile]) -> HiddenElement {
    let source = element.span.source.0 as usize;
    let file = sources.get(source).filter(|_| source > 0);
    HiddenElement {
        name: element.name.text.clone(),
        file: file.map(|file| file.path.display().to_string()),
    }
}

fn written(card: &Card, element: &MainElement, source: &str) -> OutlineElement {
    let text = card.text();
    let mut places: Vec<(Range<usize>, OutlineNode)> = Vec::new();
    for (word, port) in &element.nodes {
        let start = card.offset(word.span.start);
        let end = card.offset(word.span.end.saturating_sub(1));
        let (Some(start), Some(end)) = (start, end) else { continue };
        let node = OutlineNode { name: word.text.clone(), port: port.clone() };
        places.push((start..end + 1, node));
    }
    places.sort_by_key(|(range, _)| range.start);
    places.dedup_by_key(|(range, _)| range.start);
    let mut pieces = Vec::with_capacity(places.len() + 1);
    let mut at = 0;
    for (range, _) in &places {
        pieces.push(text[at..range.start].to_owned());
        at = range.end;
    }
    pieces.push(text[at..].to_owned());
    let name = element.name.span;
    OutlineElement {
        name: source[name.start as usize..name.end as usize].to_owned(),
        line: element.span.line_column(source).0,
        pieces,
        nodes: places.into_iter().map(|(_, node)| node).collect(),
        model: element.model.clone(),
        comments: card.comments(source).into_iter().map(str::to_owned).collect(),
    }
}

/// The lines that belong to none of the `taken` ranges, up to `.end`. What
/// follows it is not read, so it becomes comments.
fn other_lines(text: &str, taken: &[Range<usize>]) -> Vec<String> {
    let mut rest: Vec<String> = Vec::new();
    let (mut offset, mut has_ended) = (0, false);
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let (start, end) = (offset, offset + line.len());
        offset = end;
        // The ranges are in the order of the text.
        let next = taken.partition_point(|range| range.end <= start);
        let is_taken = taken.get(next).is_some_and(|range| range.start < end);
        let shown = line.trim_end();
        let word = shown.split_whitespace().next().unwrap_or_default();
        if index == 0 || is_taken {
            continue;
        }
        if !has_ended && word.eq_ignore_ascii_case(".end") {
            has_ended = true;
        } else if word.is_empty() {
            // One empty line is enough where elements were.
            if rest.last().is_some_and(|last| !last.is_empty()) {
                rest.push(String::new());
            }
        } else if has_ended && !word.starts_with('*') {
            rest.push(format!("* {shown}"));
        } else {
            rest.push(shown.to_owned());
        }
    }
    while rest.last().is_some_and(String::is_empty) {
        rest.pop();
    }
    rest
}
