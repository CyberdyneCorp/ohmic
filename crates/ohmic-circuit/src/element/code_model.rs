//! `A`: code models. `aname ports model`, where a port is a node, a list of
//! nodes in brackets, or `null`.
//!
//! `~` inverts a digital node. `%d`, `%v`, `%vd`, `%i`, `%id` and `%vnam` say
//! what the following nodes mean, up to the end of the port.

use ohmic_base::{Span, Unknown};
use ohmic_event::{CodeInstance, Connection, PortInfo};
use ohmic_syntax::{Value, Word};

use super::Parts;
use crate::code;
use crate::elaborate::{CodeDraft, Elaborator, ElementInfo};
use crate::scope::ScopeId;

/// The meaning of the nodes of a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Digital,
    Voltage,
    VoltageDifference,
    Current,
    CurrentDifference,
    SourceCurrent,
}

impl Kind {
    /// The kind called `name`, without its `%`.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "d" => Self::Digital,
            "v" => Self::Voltage,
            "vd" => Self::VoltageDifference,
            "i" => Self::Current,
            "id" => Self::CurrentDifference,
            "vnam" => Self::SourceCurrent,
            _ => return None,
        })
    }
}

/// A piece of the text between the name and the model.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Invert,
    Null,
    Kind(Kind),
    Name(Word),
}

/// Splits the words of the ports. Brackets inside a name, as in `bus[3]`,
/// belong to it.
fn tokens(word: &Word) -> Result<Vec<(Token, Span)>, Span> {
    let (mut text, mut at) = (word.text.as_str(), word.span.start);
    let span =
        |start: u32, length: usize| Span::new(word.span.source, start, start + length as u32);
    let mut found = Vec::new();
    while let Some(first) = text.chars().next() {
        let token = match first {
            '[' => Token::Open,
            ']' => Token::Close,
            '~' => Token::Invert,
            '%' => {
                // `%vd[a b]` needs no space before the bracket.
                let length = text[1..].find(['[', ']', '~', '%']).map_or(text.len(), |end| end + 1);
                let kind = Kind::named(&text[1..length]).ok_or(span(at, length))?;
                found.push((Token::Kind(kind), span(at, length)));
                (text, at) = (&text[length..], at + length as u32);
                continue;
            }
            _ => break,
        };
        found.push((token, span(at, 1)));
        (text, at) = (&text[1..], at + 1);
    }
    let count = |bracket: char| text.matches(bracket).count();
    let closing = count(']').saturating_sub(count('['));
    let ends = text.len() - text.trim_end_matches(']').len();
    let name = &text[..text.len() - closing.min(ends)];
    if !name.is_empty() {
        let word = Word { text: name.to_owned(), span: span(at, name.len()) };
        let token = if name == "null" { Token::Null } else { Token::Name(word) };
        found.push((token, span(at, name.len())));
    }
    for index in name.len()..text.len() {
        found.push((Token::Close, span(at + index as u32, 1)));
    }
    Ok(found)
}

/// Reads the tokens of one element in order.
struct Reader {
    scope: ScopeId,
    /// The whole element.
    span: Span,
    tokens: std::iter::Peekable<std::vec::IntoIter<(Token, Span)>>,
    /// Sources whose current is read.
    sources: Vec<(usize, usize, Word)>,
}

impl Reader {
    fn take(&mut self, wanted: &Token) -> bool {
        self.tokens.next_if(|(token, _)| token == wanted).is_some()
    }

    /// The place of the next token, or the whole element at its end.
    fn place(&mut self) -> Span {
        self.tokens.peek().map_or(self.span, |(_, span)| *span)
    }
}

impl Elaborator {
    /// `A`.
    pub(super) fn code_model(&mut self, mut parts: Parts<'_>) -> Option<()> {
        if let Some((key, _)) = parts.args.assigned.first() {
            let message = "parameters of a code model belong into its `.model` statement";
            self.scopes.error(code::UNKNOWN_PARAMETER, message, key.name.span);
            return None;
        }
        let Some(Value::Word(model)) = parts.args.positional.pop_last() else {
            self.too_short(&parts);
            return None;
        };
        let kinds: Vec<_> = ohmic_event::models().collect();
        let card = self.scopes.model(parts.scope, &model, &kinds)?;
        let infos = ohmic_event::ports(&card.kind)?;
        let mut tokens = Vec::new();
        for value in parts.args.positional.by_ref() {
            let result = match &value {
                Value::Word(word) => self::tokens(word),
                other => Err(other.span()),
            };
            match result {
                Ok(more) => tokens.extend(more),
                Err(span) => {
                    let message = "expected a node, `null`, `[`, `]`, `~`, or one of `%d`, `%v`, \
                                   `%vd`, `%i`, `%id` and `%vnam`";
                    self.scopes.error(code::INCOMPLETE_ELEMENT, message, span);
                    return None;
                }
            }
        }
        let tokens = tokens.into_iter().peekable();
        let mut reader = Reader { scope: parts.scope, span: parts.span, tokens, sources: vec![] };
        let mut ports = Vec::with_capacity(infos.len());
        for (index, info) in infos.iter().enumerate() {
            // Ports at the end that may be open can be left out.
            let is_rest_open = infos[index..].iter().all(|info| info.optional);
            if reader.tokens.peek().is_none() && is_rest_open {
                ports.push(Vec::new());
                continue;
            }
            ports.push(self.connections(&mut reader, info, index)?);
        }
        if let Some((_, span)) = reader.tokens.next() {
            let names: Vec<_> = infos.iter().map(|info| format!("`{}`", info.name)).collect();
            let message = format!("`{}` has only the ports {}", card.kind, names.join(", "));
            self.scopes.error(code::TRAILING_TEXT, message, span);
            return None;
        }
        let info = ElementInfo {
            span: parts.span,
            letter: parts.letter,
            branch: None,
            inductance: None,
            copies: self.scopes[parts.scope].multiplier,
        };
        let is_current = |connection: &Connection| matches!(connection, Connection::Current(_));
        if info.copies != 1.0 && ports.iter().flatten().any(is_current) {
            let message = "a code model with a current port cannot be inside a subcircuit with `m`";
            self.scopes.error(code::UNSUPPORTED, message, parts.span);
            return None;
        }
        let instance = CodeInstance { name: parts.name, model: card, ports };
        let (scope, sources) = (reader.scope, reader.sources);
        self.add_code_model(info, CodeDraft { instance, scope, sources })
    }

    /// Reads one port.
    fn connections(
        &mut self,
        reader: &mut Reader,
        info: &PortInfo,
        index: usize,
    ) -> Option<Vec<Connection>> {
        let place = reader.place();
        if reader.take(&Token::Null) {
            if info.optional {
                return Some(Vec::new());
            }
            let message = format!("the port `{}` cannot be left open", info.name);
            self.scopes.error(code::WRONG_PORTS, message, place);
            return None;
        }
        let mut kind = if info.digital { Kind::Digital } else { Kind::Voltage };
        self.take_kind(reader, info, &mut kind)?;
        let mut connections = Vec::new();
        let has_bracket = reader.take(&Token::Open);
        if !has_bracket && !info.list {
            connections.push(self.connection(reader, info, kind, (index, 0))?);
            return Some(connections);
        }
        if has_bracket != info.list {
            let wanted = if info.list { "a list in brackets" } else { "one node, not a list" };
            let message = format!("the port `{}` takes {wanted}", info.name);
            self.scopes.error(code::WRONG_PORTS, message, place);
            return None;
        }
        loop {
            self.take_kind(reader, info, &mut kind)?;
            if reader.take(&Token::Close) {
                break;
            }
            let at = (index, connections.len());
            connections.push(self.connection(reader, info, kind, at)?);
        }
        if connections.is_empty() {
            let message = format!("the list for the port `{}` is empty", info.name);
            self.scopes.error(code::WRONG_PORTS, message, place);
            return None;
        }
        Some(connections)
    }

    /// Takes a `%` specifier, which must suit the port.
    fn take_kind(&mut self, reader: &mut Reader, info: &PortInfo, kind: &mut Kind) -> Option<()> {
        let place = reader.place();
        while let Some((Token::Kind(found), _)) =
            reader.tokens.next_if(|(token, _)| matches!(token, Token::Kind(_)))
        {
            // Only inputs can follow the current of a source.
            let is_output = info.name == "out";
            let fits = (found == Kind::Digital) == info.digital
                && !(is_output && found == Kind::SourceCurrent);
            if !fits {
                let message = if info.digital {
                    format!("the port `{}` is digital; use an `adc_bridge` before it", info.name)
                } else {
                    format!("the port `{}` cannot be of this type", info.name)
                };
                self.scopes.error(code::WRONG_PORTS, message, place);
                return None;
            }
            *kind = found;
        }
        Some(())
    }

    /// Reads the nodes of one connection. `at` is its port and position.
    fn connection(
        &mut self,
        reader: &mut Reader,
        info: &PortInfo,
        kind: Kind,
        at: (usize, usize),
    ) -> Option<Connection> {
        let place = reader.place();
        let mut inverted = false;
        while reader.take(&Token::Invert) {
            inverted = !inverted;
        }
        if inverted && kind != Kind::Digital {
            let message = "`~` inverts digital nodes only";
            self.scopes.error(code::WRONG_PORTS, message, place);
            return None;
        }
        let first = self.port_name(reader, info)?;
        Some(match kind {
            Kind::Digital => {
                let node = self.terminal(reader.scope, &Value::Word(first.clone()))?;
                if node.is_ground() {
                    let message = "ground cannot be a digital node";
                    self.scopes.error(code::WRONG_PORTS, message, first.span);
                    return None;
                }
                self.digital.entry(node).or_insert(first.span);
                Connection::Digital { node, inverted }
            }
            Kind::SourceCurrent => {
                reader.sources.push((at.0, at.1, first));
                // Replaced once all elements are known.
                Connection::Branch(Unknown::GROUND)
            }
            _ => {
                let plus = self.terminal(reader.scope, &Value::Word(first))?;
                let minus = if matches!(kind, Kind::Voltage | Kind::Current) {
                    Unknown::GROUND
                } else {
                    let second = self.port_name(reader, info)?;
                    self.terminal(reader.scope, &Value::Word(second))?
                };
                self.connected.extend([plus, minus]);
                if matches!(kind, Kind::Voltage | Kind::VoltageDifference) {
                    Connection::Voltage([plus, minus])
                } else {
                    Connection::Current([plus, minus])
                }
            }
        })
    }

    fn port_name(&mut self, reader: &mut Reader, info: &PortInfo) -> Option<Word> {
        let place = reader.place();
        if let Some((Token::Name(word), _)) = reader.tokens.next() {
            return Some(word);
        }
        let message = format!("a node is missing for the port `{}`", info.name);
        self.scopes.error(code::WRONG_PORTS, message, place);
        None
    }
}

#[cfg(test)]
mod tests {
    use ohmic_base::SourceId;

    use super::*;

    /// The tokens of a word, separated by spaces.
    fn split(text: &str) -> String {
        let span = Span::new(SourceId(0), 10, 10 + text.len() as u32);
        let tokens = tokens(&Word { text: text.to_owned(), span }).unwrap();
        let mut at = 10;
        let mut show = |(token, span): &(Token, Span)| {
            assert_eq!(span.start, at, "{text}");
            at = span.end;
            text[span.start as usize - 10..span.end as usize - 10].to_owned()
                + if *token == Token::Null { "!" } else { "" }
        };
        tokens.iter().map(&mut show).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn words_split_at_brackets_and_marks() {
        for (text, expected) in [
            ("a", "a"),
            ("[a", "[ a"),
            ("b]", "b ]"),
            ("[~a]", "[ ~ a ]"),
            ("bus[3]", "bus[3]"),
            ("[bus[3]]", "[ bus[3] ]"),
            ("%vd[a", "%vd [ a"),
            ("[%d", "[ %d"),
            ("null", "null!"),
            ("]", "]"),
        ] {
            assert_eq!(split(text), expected);
        }
        let span = Span::new(SourceId(0), 0, 2);
        assert_eq!(tokens(&Word { text: "%x".to_owned(), span }), Err(span));
    }
}
