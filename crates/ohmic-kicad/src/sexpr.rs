//! The brackets of KiCad's files: `(name "text" word (name ...))`.
//!
//! A file is somebody else's text, so nothing here calls itself: a file of brackets only is read
//! like any other.

use std::borrow::Cow;
use std::ops::Range;

/// The largest number of words and brackets of one file. A drawing has some hundred thousand.
pub(crate) const MAX_NODES: usize = 8_000_000;

/// Says that there is no such node.
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    List,
    Word,
    Text,
}

struct Entry {
    kind: Kind,
    start: u32,
    end: u32,
    first: u32,
    next: u32,
}

/// The nodes of a file. The first one is the whole of it.
pub(crate) struct Tree<'a> {
    source: &'a str,
    entries: Vec<Entry>,
}

/// What is wrong with the brackets, and where.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Broken {
    pub(crate) message: &'static str,
    pub(crate) place: usize,
}

const fn broken<T>(message: &'static str, place: usize) -> Result<T, Broken> {
    Err(Broken { message, place })
}

struct Open {
    list: u32,
    last: u32,
}

struct Reader<'a> {
    source: &'a str,
    entries: Vec<Entry>,
    open: Vec<Open>,
}

impl Reader<'_> {
    /// Adds a node behind the last one of the open list.
    fn add(&mut self, kind: Kind, start: usize, end: usize) -> Result<u32, Broken> {
        if self.entries.len() == MAX_NODES {
            return broken("the file has too many parts", start);
        }
        let index = self.entries.len() as u32;
        let (start, end) = (start as u32, end as u32);
        self.entries.push(Entry { kind, start, end, first: NONE, next: NONE });
        if let Some(open) = self.open.last_mut() {
            let entry = if open.last == NONE { open.list } else { open.last };
            let place = &mut self.entries[entry as usize];
            *(if open.last == NONE { &mut place.first } else { &mut place.next }) = index;
            open.last = index;
        }
        Ok(index)
    }

    /// Reads what begins at `at`, and returns where it ends.
    fn step(&mut self, at: usize) -> Result<usize, Broken> {
        let bytes = self.source.as_bytes();
        match bytes[at] {
            b'(' => {
                let list = self.add(Kind::List, at, at + 1)?;
                self.open.push(Open { list, last: NONE });
                Ok(at + 1)
            }
            b')' => {
                let Some(open) = self.open.pop() else { return broken("`)` closes nothing", at) };
                self.entries[open.list as usize].end = at as u32 + 1;
                Ok(at + 1)
            }
            b'"' => {
                let end = end_of_text(bytes, at)?;
                self.add(Kind::Text, at + 1, end)?;
                Ok(end + 1)
            }
            _ => {
                let is_end = |c: &u8| c.is_ascii_whitespace() || matches!(c, b'(' | b')' | b'"');
                let end = bytes[at..].iter().position(is_end).map_or(bytes.len(), |n| at + n);
                self.add(Kind::Word, at, end)?;
                Ok(end)
            }
        }
    }
}

/// Where the text that begins with the quote at `start` ends.
fn end_of_text(bytes: &[u8], start: usize) -> Result<usize, Broken> {
    let mut at = start + 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'"' => return Ok(at),
            b'\\' => at += 2,
            _ => at += 1,
        }
    }
    broken("this text has no end", start)
}

impl<'a> Tree<'a> {
    pub(crate) fn read(source: &'a str) -> Result<Self, Broken> {
        let bytes = source.as_bytes();
        let mut reader = Reader { source, entries: Vec::new(), open: Vec::new() };
        let mut at = 0;
        loop {
            while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            if at >= bytes.len() {
                break;
            }
            if reader.open.is_empty() && (bytes[at] != b'(' || !reader.entries.is_empty()) {
                return broken("expected one pair of brackets around everything", at);
            }
            at = reader.step(at)?;
        }
        if let Some(open) = reader.open.last() {
            let start = reader.entries[open.list as usize].start as usize;
            return broken("this bracket is never closed; the file ends too early", start);
        }
        if reader.entries.is_empty() {
            return broken("the file is empty", 0);
        }
        Ok(Self { source, entries: reader.entries })
    }

    pub(crate) const fn root(&self) -> Node<'_> {
        Node { tree: self, index: 0 }
    }
}

/// A word, a text or a list.
#[derive(Clone, Copy)]
pub(crate) struct Node<'t> {
    tree: &'t Tree<'t>,
    index: u32,
}

impl<'t> Node<'t> {
    const fn entry(self) -> &'t Entry {
        &self.tree.entries.as_slice()[self.index as usize]
    }

    /// Where this stands in the file.
    pub(crate) fn place(self) -> Range<usize> {
        self.entry().start as usize..self.entry().end as usize
    }

    /// The first line of this, for messages.
    pub(crate) fn head(self) -> Range<usize> {
        let place = self.place();
        let text = &self.tree.source[place.clone()];
        let length = text.find('\n').unwrap_or(text.len());
        place.start..place.start + text[..length].trim_end().len()
    }

    /// All that is in the brackets, the name included.
    pub(crate) fn children(self) -> impl Iterator<Item = Self> {
        let tree = self.tree;
        let first = self.entry().first;
        std::iter::successors((first != NONE).then_some(Self { tree, index: first }), move |node| {
            let next = node.entry().next;
            (next != NONE).then_some(Self { tree, index: next })
        })
    }

    /// The word that a list begins with, or nothing.
    pub(crate) fn name(self) -> &'t str {
        self.children().next().and_then(Self::word).unwrap_or_default()
    }

    /// A word without quotes.
    pub(crate) fn word(self) -> Option<&'t str> {
        (self.entry().kind == Kind::Word).then(|| &self.tree.source[self.place()])
    }

    /// A word or a text.
    pub(crate) fn text(self) -> Option<Cow<'t, str>> {
        let written = &self.tree.source[self.place()];
        match self.entry().kind {
            Kind::List => None,
            Kind::Word => Some(Cow::Borrowed(written)),
            Kind::Text if written.contains('\\') => Some(Cow::Owned(without_escapes(written))),
            Kind::Text => Some(Cow::Borrowed(written)),
        }
    }

    /// The first list with this name.
    pub(crate) fn list(self, name: &str) -> Option<Self> {
        self.lists(name).next()
    }

    pub(crate) fn lists(self, name: &str) -> impl Iterator<Item = Self> {
        self.children().filter(move |node| node.entry().kind == Kind::List && node.name() == name)
    }

    /// The value at `position` behind the name.
    pub(crate) fn value(self, position: usize) -> Option<Cow<'t, str>> {
        self.children().nth(position + 1).and_then(Self::text)
    }

    /// The value in the list `name`, as in `(uuid "...")`.
    pub(crate) fn text_of(self, name: &str) -> Option<Cow<'t, str>> {
        self.list(name)?.value(0)
    }

    /// Whether there is `(name yes)`, `(name)` or the word `name`, as older versions write it.
    pub(crate) fn flag(self, name: &str) -> bool {
        self.children().any(|node| match node.entry().kind {
            Kind::Word => node.word() == Some(name),
            Kind::List => node.name() == name && node.value(0).is_none_or(|value| value == "yes"),
            Kind::Text => false,
        })
    }
}

fn without_escapes(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut signs = text.chars();
    while let Some(sign) = signs.next() {
        let next = if sign == '\\' { signs.next() } else { None };
        plain.push(match next {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some(other) => other,
            None => sign,
        });
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_words_and_texts() {
        let tree = Tree::read("(a 1 \"b \\\"c\\\"\\n\" (d yes) (e) (d no) f)\n").unwrap();
        let root = tree.root();
        assert_eq!((root.name(), root.value(0).unwrap().as_ref()), ("a", "1"));
        assert_eq!(root.value(1).unwrap(), "b \"c\"\n");
        assert_eq!(root.lists("d").count(), 2);
        assert_eq!(root.text_of("d").unwrap(), "yes");
        for (name, expected) in [("d", true), ("e", true), ("f", true), ("g", false)] {
            assert_eq!(root.flag(name), expected, "{name}");
        }
    }

    #[test]
    fn broken_files_have_a_place() {
        let place = |text: &str| Tree::read(text).err().map(|broken| broken.place);
        for (text, expected) in [
            ("", 0),
            ("abc", 0),
            ("(a", 0),
            ("(a (b)", 0),
            ("(a (b", 3),
            ("(a) b", 4),
            ("(a))", 3),
            ("(a \"b", 3),
            ("(a \"b\\", 3),
        ] {
            assert_eq!(place(text), Some(expected), "{text}");
        }
        let deep = "(".repeat(1_000_000);
        assert_eq!(place(&deep), Some(deep.len() - 1));
        let deep = format!("{deep}{}", ")".repeat(1_000_000));
        assert_eq!(place(&deep), None);
    }
}
