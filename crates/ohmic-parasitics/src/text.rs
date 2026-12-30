//! What the readers share: places, names and messages.

use std::borrow::Cow;
use std::ops::Range;

use ohmic_base::{Diagnostic, SourceId, Span};

use crate::network::{Branch, Net, Network, NodeId, Pin, PinKind};
use crate::{LEFT_OUT, MALFORMED, TOO_LARGE};

/// The largest file. Places are numbers of 32 bits.
const MOST_BYTES: usize = u32::MAX as usize;
/// So many messages about one file, so that a file of another kind does not give millions.
const MOST_MESSAGES: usize = 20;
/// A longer name is an error.
const LONGEST_NAME: usize = 4096;
/// Names from a map can be far longer than the numbers that stand for them. All names
/// together may have so many bytes for each byte of the file, and so many beyond that.
const NAME_BYTES: usize = 32;
const FREE_NAME_BYTES: usize = 1 << 20;

/// The network being read, and the messages so far.
pub(crate) struct Reader {
    source: SourceId,
    pub(crate) network: Network,
    pub(crate) messages: Vec<Diagnostic>,
    /// How many bytes names may still have.
    room: usize,
    /// Set after too many errors, or one that makes the rest useless.
    pub(crate) stopped: bool,
}

impl Reader {
    pub(crate) fn new(text: &str, source: SourceId) -> Self {
        let room = text.len().saturating_mul(NAME_BYTES).saturating_add(FREE_NAME_BYTES);
        let network = Network::default();
        let mut reader = Self { source, network, messages: Vec::new(), room, stopped: false };
        if text.len() > MOST_BYTES {
            reader.error(TOO_LARGE, "the file is larger than 4 GiB", 0..0);
            reader.stopped = true;
        }
        reader
    }

    pub(crate) fn span(&self, range: &Range<usize>) -> Span {
        Span::new(self.source, range.start as u32, range.end as u32)
    }

    pub(crate) fn error(
        &mut self,
        code: &'static str,
        message: impl Into<String>,
        at: Range<usize>,
    ) {
        let span = self.span(&at);
        self.push(Diagnostic::error(code, message, span));
    }

    pub(crate) fn warn(&mut self, message: impl Into<String>, at: Range<usize>) {
        let span = self.span(&at);
        self.push(Diagnostic::warning(LEFT_OUT, message, span));
    }

    /// Adds a message. The last one that fits says that there are more.
    fn push(&mut self, message: Diagnostic) {
        let is_error = message.severity == ohmic_base::Severity::Error;
        if self.messages.len() < MOST_MESSAGES {
            self.messages.push(message);
        } else if is_error && !self.stopped {
            let end = "there are more errors in this file; reading stops here";
            self.messages.push(Diagnostic::error(message.code, end, message.span));
            self.stopped = true;
        }
    }

    /// The node with the name that is written at `at`.
    pub(crate) fn node(&mut self, name: &str, at: Range<usize>) -> NodeId {
        let name = plain(name);
        if name.len() > LONGEST_NAME {
            let message = format!("this name has more than {LONGEST_NAME} characters");
            self.error(TOO_LARGE, message, at);
            return NodeId::GROUND;
        }
        let before = self.network.node_count();
        let node = self.network.node(&name);
        if self.network.node_count() > before {
            self.take_room(name.len(), at);
        }
        node
    }

    /// Counts the bytes of a new name.
    pub(crate) fn take_room(&mut self, bytes: usize, at: Range<usize>) {
        match self.room.checked_sub(bytes) {
            Some(room) => self.room = room,
            None if self.stopped => {}
            None => {
                let message = "the names of this file are too long for its size";
                self.error(TOO_LARGE, message, at);
                self.stopped = true;
            }
        }
    }

    /// Begins a net and returns its number.
    pub(crate) fn net(&mut self, node: NodeId, at: Range<usize>) -> usize {
        let index = self.network.nets.len();
        let place = self.span(&at);
        self.network.nets.push(Net { node, pins: Vec::new(), place });
        if node == NodeId::GROUND {
            self.error(MALFORMED, "a net cannot be called `0`, which is ground", at);
        } else if self.network.assign(node, index).is_err() {
            let message = format!("there is already a net or node `{}`", self.network.name(node));
            self.error(MALFORMED, message, at);
        }
        index
    }

    /// Says that a node belongs to a net.
    pub(crate) fn belongs(&mut self, node: NodeId, net: usize, at: Range<usize>) {
        if node == NodeId::GROUND {
            let message = format!(
                "this connects the net `{}` with ground",
                self.network.name(self.network.nets[net].node)
            );
            return self.error(MALFORMED, message, at);
        }
        if let Err(other) = self.network.assign(node, net) {
            let name = |net: usize| self.network.name(self.network.nets[net].node);
            let message = format!(
                "the node `{}` of the net `{}` is also in the net `{}`",
                self.network.name(node),
                name(net),
                name(other)
            );
            self.error(MALFORMED, message, at);
        }
    }

    /// Adds a pin to a net.
    pub(crate) fn pin(
        &mut self,
        net: usize,
        (node, kind): (NodeId, PinKind),
        direction: &str,
        at: Range<usize>,
    ) {
        self.belongs(node, net, at.clone());
        let is_output = direction.eq_ignore_ascii_case("o");
        let place = self.span(&at);
        self.network.nets[net].pins.push(Pin { node, kind, is_output, place });
    }

    /// Adds a resistor of a net.
    pub(crate) fn resistor(&mut self, net: usize, ends: [NodeId; 2], value: f64, at: Range<usize>) {
        for node in ends {
            self.belongs(node, net, at.clone());
        }
        if value < 0.0 {
            return self.error(MALFORMED, format!("a resistance is {value}, below zero"), at);
        }
        self.network.add_resistor(Branch { ends, value });
    }
}

/// A name in lower case, without the backslashes before special characters.
pub(crate) fn plain(name: &str) -> Cow<'_, str> {
    if !name.contains('\\') && !name.chars().any(char::is_uppercase) {
        return Cow::Borrowed(name);
    }
    Cow::Owned(name.chars().filter(|c| *c != '\\').flat_map(char::to_lowercase).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names_have_no_backslashes() {
        assert_eq!(plain("A\\[3\\]/B"), "a[3]/b");
        assert_eq!(plain("net:7"), "net:7");
    }
}
