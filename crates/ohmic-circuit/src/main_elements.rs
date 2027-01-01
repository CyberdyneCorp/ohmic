//! The elements of the main circuit as they are written, for drawings.
//!
//! A netlist from a layout has a million of them, and most programs never ask. So they are not
//! kept as [`MainElement`]s, which take four times the memory, but in a few long lists.

use std::collections::HashMap;

use ohmic_base::Span;
use ohmic_device::ModelCard;
use ohmic_syntax::{Element, Word};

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

/// The elements of the main circuit in the order written.
#[derive(Clone, Debug, Default)]
pub struct MainElements {
    /// The names of all elements, nodes and ports, one after the other.
    text: String,
    elements: Vec<Entry>,
    /// The nodes of all elements.
    nodes: Vec<Node>,
    /// The names of ports, each once.
    ports: Vec<Piece>,
    /// Where they are in `ports`, until all elements are there.
    known_ports: HashMap<String, Position>,
    /// The name and type of each model.
    models: Vec<(String, String)>,
}

/// A part of [`MainElements::text`], which has no more bytes than the sources: it repeats only what
/// they repeat. A file has 256 MiB at most.
#[derive(Clone, Copy, Debug)]
struct Piece {
    start: u32,
    length: u32,
}

/// A position in a list, or nothing.
#[derive(Clone, Copy, Debug)]
struct Position(u32);

impl Position {
    const NONE: Self = Self(u32::MAX);

    fn of<T>(self, list: &[T]) -> Option<&T> {
        list.get(self.0 as usize)
    }
}

#[derive(Clone, Debug)]
struct Entry {
    name: Piece,
    /// Where the name is in the source.
    place: [u32; 2],
    span: Span,
    /// How many nodes there are up to the first one of this element.
    first_node: u32,
    model: Position,
}

#[derive(Clone, Debug)]
struct Node {
    name: Piece,
    /// Its place in the source of the element.
    place: [u32; 2],
    port: Position,
}

impl MainElements {
    /// How many there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.elements.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// The elements in order.
    pub fn iter(&self) -> impl Iterator<Item = MainElement> + '_ {
        let ends = self.elements.iter().skip(1).map(|next| next.first_node as usize);
        let ends = ends.chain([self.nodes.len()]);
        self.elements.iter().zip(ends).map(|(element, end)| self.element(element, end))
    }

    /// The names of the elements in lower case.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.elements.iter().map(|element| self.read(element.name))
    }

    /// Adds an element, whose nodes follow.
    pub(crate) fn push(&mut self, element: &Element) {
        let name = self.write(&element.name.text);
        let first_node = self.nodes.len() as u32;
        let Word { span: Span { start, end, .. }, .. } = element.name;
        let (place, model) = ([start, end], Position::NONE);
        self.elements.push(Entry { name, place, span: element.span, first_node, model });
    }

    /// Adds a node to the last element.
    pub(crate) fn add_node(&mut self, word: &Word) {
        if !self.is_empty() {
            let name = self.write(&word.text);
            let place = [word.span.start, word.span.end];
            self.nodes.push(Node { name, place, port: Position::NONE });
        }
    }

    /// Says which port the newest nodes of the last element belong to.
    pub(crate) fn name_ports(&mut self, port: &str) {
        let Some(element) = self.elements.last() else { return };
        let own = &self.nodes[element.first_node as usize..];
        let new = own.iter().rev().take_while(|node| node.port.of(&self.ports).is_none()).count();
        if new > 0 {
            let position = self.port(port);
            self.nodes.iter_mut().rev().take(new).for_each(|node| node.port = position);
        }
    }

    /// Adds the models of the elements, by their names, and gives back the memory that is left.
    pub(crate) fn finish(mut self, cards: &HashMap<&str, &ModelCard>) -> Self {
        let mut known: HashMap<*const ModelCard, Position> = HashMap::new();
        for index in 0..self.elements.len() {
            let Some(card) = cards.get(self.read(self.elements[index].name)) else { continue };
            self.elements[index].model = *known.entry(*card).or_insert_with(|| {
                self.models.push((card.name.clone(), card.kind.clone()));
                Position(self.models.len() as u32 - 1)
            });
        }
        self.known_ports = HashMap::new();
        self.text.shrink_to_fit();
        self.elements.shrink_to_fit();
        self.nodes.shrink_to_fit();
        self.ports.shrink_to_fit();
        self
    }

    fn port(&mut self, name: &str) -> Position {
        if let Some(position) = self.known_ports.get(name) {
            return *position;
        }
        let position = Position(self.ports.len() as u32);
        let piece = self.write(name);
        self.ports.push(piece);
        self.known_ports.insert(name.to_owned(), position);
        position
    }

    fn write(&mut self, text: &str) -> Piece {
        let start = self.text.len() as u32;
        self.text.push_str(text);
        Piece { start, length: text.len() as u32 }
    }

    fn read(&self, piece: Piece) -> &str {
        let start = piece.start as usize;
        &self.text[start..start + piece.length as usize]
    }

    /// The nodes of `entry` go up to `end`.
    fn element(&self, entry: &Entry, end: usize) -> MainElement {
        let word = |piece, [start, end]: [u32; 2]| Word {
            text: self.read(piece).to_owned(),
            span: Span { start, end, ..entry.span },
        };
        let nodes = self.nodes[entry.first_node as usize..end].iter().map(|node| {
            let port = node.port.of(&self.ports).map(|port| self.read(*port).to_owned());
            (word(node.name, node.place), port)
        });
        MainElement {
            name: word(entry.name, entry.place),
            span: entry.span,
            nodes: nodes.collect(),
            model: entry.model.of(&self.models).cloned(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

    use super::*;

    #[test]
    fn every_element_comes_back_as_it_was_written() {
        let text = "title\nR1 In out 1k\n.model n npn\nQ1 out b 0 n\n.subckt s p q\nR9 p q 1\n.ends\n\
                    X1 in out s\n";
        let deck = crate::load("a.cir".into(), text.to_owned(), &[]).deck.unwrap();
        let of = |span: Span| &text[span.start as usize..span.end as usize];
        let show = |element: MainElement| {
            assert_eq!(of(element.name.span).to_lowercase(), element.name.text);
            let nodes = element.nodes.iter().map(|(word, port)| {
                assert_eq!(of(word.span).to_lowercase(), word.text);
                format!("{}:{}", word.text, port.as_deref().unwrap_or("-"))
            });
            let nodes: Vec<String> = nodes.collect();
            let model = element.model.map(|(name, kind)| format!(" {name} {kind}"));
            format!("{} | {}{}", of(element.span), nodes.join(" "), model.unwrap_or_default())
        };
        let elements: Vec<String> = deck.main.iter().map(show).collect();
        assert_eq!(
            elements,
            [
                "R1 In out 1k | in:- out:-",
                "Q1 out b 0 n | out:- b:- 0:- n npn",
                "X1 in out s | in:p out:q",
            ]
        );
        assert_eq!((deck.main.len(), deck.main.is_empty()), (3, false));
    }

    /// Otherwise many instances with few letters could need more text than the positions reach.
    #[test]
    fn instances_share_the_names_of_their_ports() {
        let instances: String = (0..100).map(|k| format!("X{k} a 0 s\n")).collect();
        let text = format!("title\n.subckt s first second\nR1 first second 1\n.ends\n{instances}");
        let main = crate::load("a.cir".into(), text, &[]).deck.unwrap().main;
        assert_eq!(main.ports.len(), 2);
        for element in main.iter() {
            let ports: Vec<_> = element.nodes.iter().map(|(_, port)| port.as_deref()).collect();
            assert_eq!(ports, [Some("first"), Some("second")]);
        }
    }

    /// A netlist from a layout has a million of these.
    #[test]
    fn the_lists_stay_small() {
        assert_eq!([size_of::<Entry>(), size_of::<Node>()], [36, 20]);
    }
}
