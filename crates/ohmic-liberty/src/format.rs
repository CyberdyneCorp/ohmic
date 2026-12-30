//! The text of a Liberty file as a tree of groups and attributes.
//!
//! ```
//! use ohmic_liberty::format::Group;
//!
//! let text = "library (demo) {\n  time_unit : \"1ns\";\n  cell (INV) { area : 1.5; }\n}\n";
//! let library = Group::parse(text)?;
//! assert_eq!(library.text("time_unit"), Some("1ns"));
//! let cell = library.groups("cell").next().ok_or("a cell")?;
//! assert_eq!((cell.first_argument(), cell.line), ("INV", 3));
//! assert_eq!(cell.number("area")?, Some(1.5));
//! assert_eq!(Group::parse(&library.to_string())?.to_string(), library.to_string());
//! assert_eq!(Group::parse("library (x) {\n a : ;\n}").unwrap_err().line, 2);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::fmt;

/// Groups in each other. The format needs six.
const MAX_DEPTH: usize = 32;

/// A mistake in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// The line, from 1.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for Error {}

/// A word, number or text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    /// Without its quotes.
    pub text: String,
    /// Whether it stands in quotes.
    pub is_quoted: bool,
}

impl Value {
    /// A word or number.
    pub fn word(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_quoted: false }
    }

    /// A text in quotes.
    pub fn quoted(text: impl Into<String>) -> Self {
        Self { text: text.into(), is_quoted: true }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.is_quoted {
            return f.write_str(&self.text);
        }
        f.write_str("\"")?;
        for c in self.text.chars() {
            match c {
                '"' | '\\' => write!(f, "\\{c}")?,
                _ => write!(f, "{c}")?,
            }
        }
        f.write_str("\"")
    }
}

/// One statement in a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// `name : value;`
    Attribute(Attribute),
    /// `name (value, ...);`
    List(Attribute),
    /// `name (value, ...) { ... }`
    Group(Group),
}

/// A name with its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    /// The name.
    pub name: String,
    /// One, or those in the parentheses of a list.
    pub values: Vec<Value>,
    /// The line, from 1, or 0 if it is from no file.
    pub line: usize,
}

/// A group with everything in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// Such as `cell`.
    pub name: String,
    /// The values in its parentheses.
    pub arguments: Vec<Value>,
    /// What stands in the braces.
    pub items: Vec<Item>,
    /// The line where it begins, from 1, or 0 if it is from no file.
    pub line: usize,
}

impl Group {
    /// An empty group with a name in its parentheses, or nothing there.
    pub fn new(name: &str, argument: &str) -> Self {
        let argument = Some(argument).filter(|text| !text.is_empty());
        let arguments = argument.into_iter().map(Value::quoted).collect();
        Self { name: name.to_owned(), arguments, ..Self::default() }
    }

    /// Reads a file, which has one group, that of its library.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut reader = Reader { text, at: 0, line: 1 };
        reader.space()?;
        let line = reader.line;
        let name = reader.word()?;
        if name != "library" {
            let found = if name.is_empty() { "something else" } else { name };
            return Err(reader.fail(format!("a Liberty file begins with `library`, not {found}")));
        }
        let name = name.to_owned();
        let arguments = reader.arguments()?;
        reader.expect('{')?;
        let library = reader.groups(Self { name, arguments, items: Vec::new(), line })?;
        reader.space()?;
        if reader.at < text.len() {
            return Err(reader.fail("there is more text after the library".to_owned()));
        }
        Ok(library)
    }

    /// Adds `name : value;`.
    pub fn set(&mut self, name: &str, value: Value) {
        self.items.push(Item::Attribute(Attribute {
            name: name.to_owned(),
            values: vec![value],
            line: 0,
        }));
    }

    /// Adds `name (value, ...);`.
    pub fn list(&mut self, name: &str, values: Vec<Value>) {
        self.items.push(Item::List(Attribute { name: name.to_owned(), values, line: 0 }));
    }

    /// Adds a group.
    pub fn push(&mut self, group: Self) {
        self.items.push(Item::Group(group));
    }

    /// The first text in the parentheses, such as the name of a cell, or nothing.
    #[must_use]
    pub fn first_argument(&self) -> &str {
        self.arguments.first().map_or("", |value| &value.text)
    }

    /// The groups in it with this name.
    pub fn groups<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.items.iter().filter_map(move |item| match item {
            Item::Group(group) if group.name == name => Some(group),
            _ => None,
        })
    }

    /// The attribute with this name, a list or not. The last one counts.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.items.iter().rev().find_map(|item| match item {
            Item::Attribute(own) | Item::List(own) if own.name == name => Some(own),
            _ => None,
        })
    }

    /// The first value of an attribute.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        self.attribute(name)?.values.first().map(|value| value.text.as_str())
    }

    /// The value of an attribute that has to be a number.
    pub fn number(&self, name: &str) -> Result<Option<f64>, Error> {
        let Some(attribute) = self.attribute(name) else { return Ok(None) };
        let text = attribute.values.first().map_or("", |value| value.text.trim());
        number(text, attribute.line).map(Some)
    }
}

/// A finite number.
pub(crate) fn number(text: &str, line: usize) -> Result<f64, Error> {
    let value = text.parse::<f64>().ok().filter(|value| value.is_finite());
    value.ok_or_else(|| Error { line, message: format!("`{}` is not a number", shortened(text)) })
}

/// A text for a message, which must not be as long as the file.
fn shortened(text: &str) -> String {
    let mut short: String = text.chars().take(40).collect();
    if short.len() < text.len() {
        short += "...";
    }
    short
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    line: usize,
}

/// What follows the name of a statement.
enum Rest {
    Item(Item),
    /// The braces of a group are open.
    Open(Group),
}

impl<'a> Reader<'a> {
    const fn fail(&self, message: String) -> Error {
        Error { line: self.line, message }
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn next(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Goes on by so many bytes.
    fn skip(&mut self, count: usize) {
        let passed = &self.rest().as_bytes()[..count];
        self.line += passed.iter().filter(|byte| **byte == b'\n').count();
        self.at += count;
    }

    /// Passes blanks, comments, and backslashes at the end of a line.
    fn space(&mut self) -> Result<(), Error> {
        loop {
            let rest = self.rest();
            let blanks = rest.len() - rest.trim_start().len();
            if blanks > 0 {
                self.skip(blanks);
            } else if rest.starts_with("/*") {
                let end = rest.find("*/");
                let end = end.ok_or_else(|| self.fail("this comment has no end".to_owned()))?;
                self.skip(end + 2);
            } else if rest.starts_with("//") {
                self.skip(rest.find('\n').unwrap_or(rest.len()));
            } else if rest.starts_with('\\')
                && rest[1..].trim_start_matches(' ').starts_with(['\n', '\r'])
            {
                self.skip(1);
            } else {
                return Ok(());
            }
        }
    }

    /// The characters up to the next sign of the format. There may be none.
    fn word(&mut self) -> Result<&'a str, Error> {
        self.space()?;
        let rest = self.rest();
        let is_sign = |c: char| {
            c.is_whitespace() || matches!(c, '(' | ')' | '{' | '}' | ':' | ';' | ',' | '"' | '\\')
        };
        let end = rest.find(is_sign).unwrap_or(rest.len());
        self.skip(end);
        Ok(&rest[..end])
    }

    /// Takes the sign if it is next.
    fn take(&mut self, sign: char) -> Result<bool, Error> {
        self.space()?;
        let found = self.next() == Some(sign);
        if found {
            self.skip(sign.len_utf8());
        }
        Ok(found)
    }

    fn expect(&mut self, sign: char) -> Result<(), Error> {
        if self.take(sign)? {
            return Ok(());
        }
        let found = self.next().map_or("the end of the file".to_owned(), |c| format!("`{c}`"));
        Err(self.fail(format!("expected `{sign}`, but found {found}")))
    }

    fn quoted(&mut self) -> Result<Value, Error> {
        let begin = self.line;
        let mut text = String::new();
        let mut signs = self.rest().char_indices().skip(1);
        while let Some((at, c)) = signs.next() {
            match c {
                '"' => {
                    self.skip(at + 1);
                    return Ok(Value { text, is_quoted: true });
                }
                // It joins lines, or takes the meaning from a quote.
                '\\' => match signs.next() {
                    Some((_, '\n')) | None => {}
                    Some((_, next @ ('"' | '\\'))) => text.push(next),
                    Some((_, next)) => text.extend(['\\', next]),
                },
                _ => text.push(c),
            }
        }
        Err(Error { line: begin, message: "this text has no closing quote".to_owned() })
    }

    /// A text, or a word that is not empty.
    fn value(&mut self) -> Result<Value, Error> {
        self.space()?;
        if self.next() == Some('"') {
            return self.quoted();
        }
        let word = self.word()?;
        if word.is_empty() {
            let found = self.next().map_or("the end of the file".to_owned(), |c| format!("`{c}`"));
            return Err(self.fail(format!("expected a value, but found {found}")));
        }
        Ok(Value::word(word))
    }

    /// `(value, ...)`, where some leave out the commas.
    fn arguments(&mut self) -> Result<Vec<Value>, Error> {
        self.expect('(')?;
        let mut values = Vec::new();
        while !self.take(')')? {
            if !self.take(',')? {
                values.push(self.value()?);
            }
        }
        Ok(values)
    }

    /// The value of a simple attribute, which may be an expression such as `VDD + 0.5`.
    fn simple(&mut self) -> Result<Value, Error> {
        let mut value = self.value()?;
        loop {
            let line = self.line;
            self.space()?;
            // Some files have no semicolon at the end of a line.
            if matches!(self.next(), Some(';' | '}') | None) || self.line > line {
                self.take(';')?;
                return Ok(value);
            }
            let next = self.value()?;
            value.text += " ";
            value.text += &next.text;
            value.is_quoted |= next.is_quoted;
        }
    }

    fn statement(&mut self, name: &str, line: usize) -> Result<Rest, Error> {
        let name = name.to_owned();
        if self.take(':')? {
            let values = vec![self.simple()?];
            return Ok(Rest::Item(Item::Attribute(Attribute { name, values, line })));
        }
        if self.next() != Some('(') {
            return Err(self.fail(format!("`{}` needs `:` or `(` after it", shortened(&name))));
        }
        let values = self.arguments()?;
        if self.take('{')? {
            return Ok(Rest::Open(Group { name, arguments: values, items: Vec::new(), line }));
        }
        self.take(';')?;
        if name == "include_file" {
            return Err(Error { line, message: "`include_file` is not supported".to_owned() });
        }
        Ok(Rest::Item(Item::List(Attribute { name, values, line })))
    }

    /// Reads everything up to the end of `first`, whose brace is open. The groups that are open
    /// stand in a list, so that no file can exhaust the stack.
    fn groups(&mut self, first: Group) -> Result<Group, Error> {
        let mut open: Vec<Group> = Vec::new();
        let mut current = first;
        loop {
            if self.take('}')? {
                // Some write `};`.
                self.take(';')?;
                let Some(outer) = open.pop() else { return Ok(current) };
                let inner = std::mem::replace(&mut current, outer);
                current.items.push(Item::Group(inner));
                continue;
            }
            if self.take(';')? {
                continue;
            }
            let line = self.line;
            let name = self.word()?;
            if name.is_empty() {
                return Err(match self.next() {
                    Some(c) => self.fail(format!("`{c}` is not expected here")),
                    None => Error {
                        line: current.line,
                        message: format!("the group `{}` has no `}}`", shortened(&current.name)),
                    },
                });
            }
            match self.statement(name, line)? {
                Rest::Item(item) => current.items.push(item),
                Rest::Open(_) if open.len() == MAX_DEPTH => {
                    return Err(self.fail("too many groups in each other".to_owned()));
                }
                Rest::Open(group) => open.push(std::mem::replace(&mut current, group)),
            }
        }
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, 0)
    }
}

fn joined(values: &[Value], separator: &str) -> String {
    values.iter().map(ToString::to_string).collect::<Vec<_>>().join(separator)
}

impl Group {
    fn write(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        let margin = "  ".repeat(depth);
        writeln!(f, "{margin}{} ({}) {{", self.name, joined(&self.arguments, ", "))?;
        for item in &self.items {
            match item {
                Item::Attribute(Attribute { name, values, .. }) => {
                    writeln!(f, "{margin}  {name} : {};", joined(values, " "))?;
                }
                // The rows of a table stand below each other.
                Item::List(Attribute { name, values, .. }) if name == "values" => {
                    let rows = joined(values, &format!(", \\\n{margin}    "));
                    writeln!(f, "{margin}  {name} ( \\\n{margin}    {rows} \\\n{margin}  );")?;
                }
                Item::List(Attribute { name, values, .. }) => {
                    writeln!(f, "{margin}  {name} ({});", joined(values, ", "))?;
                }
                Item::Group(group) => group.write(f, depth + 1)?,
            }
        }
        writeln!(f, "{margin}}}")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const SAMPLE: &str = r#"/* A file as others
write it */
library ("demo") {
  define(my_option, library, string);
  capacitive_load_unit(1.0, "pf");
  voltage : VDD + 0.5 ;
  revision : 1.0
  // A comment.
  cell(INV) {
    pin ("Y") { function : "(!A)" ;
      timing () {
        values("1, 2", \
               "3, 4");
      };
    }
  }
}
"#;

    #[test]
    fn files_of_others_are_read() {
        let library = Group::parse(SAMPLE).unwrap();
        assert_eq!(library.first_argument(), "demo");
        assert_eq!(library.line, 3);
        assert_eq!(library.attribute("capacitive_load_unit").unwrap().values[1].text, "pf");
        assert_eq!(library.text("voltage"), Some("VDD + 0.5"));
        assert_eq!(library.number("revision"), Ok(Some(1.0)));
        let cell = library.groups("cell").next().unwrap();
        let pin = cell.groups("pin").next().unwrap();
        assert_eq!(pin.text("function"), Some("(!A)"));
        let timing = pin.groups("timing").next().unwrap();
        let values = timing.attribute("values").unwrap();
        assert_eq!((values.values.len(), values.line), (2, 12));
        let again = Group::parse(&library.to_string()).unwrap();
        assert_eq!(again.to_string(), library.to_string());
    }

    #[test]
    fn damaged_files_name_the_line() {
        for (text, line, part) in [
            ("", 1, "begins with `library`"),
            ("cell (a) { }", 1, "not cell"),
            ("library (a)", 1, "expected `{`"),
            ("library (a) {\n\n", 1, "`library` has no `}`"),
            ("library (a) {\n cell (b) {\n x : 1;\n", 2, "`cell` has no `}`"),
            ("library (a) {\n x\n}", 3, "needs `:` or `(`"),
            ("library (a) {\n x : ;\n}", 2, "expected a value"),
            ("library (a) {\n x (1, 2;\n}", 2, "found `;`"),
            ("library (a) {\n x : \"abc;\n}\n", 2, "no closing quote"),
            ("library (a) {\n /* x\n}\n", 2, "no end"),
            ("library (a) {\n}\n}\n", 3, "more text"),
            ("library (a) {\n \"x\" : 1;\n}\n", 2, "not expected"),
            ("library (a) {\n include_file (b.lib);\n}\n", 2, "not supported"),
        ] {
            let error = Group::parse(text).unwrap_err();
            assert!(error.line == line && error.message.contains(part), "{text}: {error}");
        }
        let deep = format!("library (a) {{\n{}", "x () {".repeat(1_000_000));
        assert!(Group::parse(&deep).unwrap_err().message.contains("too many groups"));
    }

    proptest! {
        #[test]
        fn no_text_makes_it_panic(text in "\\PC*") {
            let _ = Group::parse(&text);
            let _ = Group::parse(&format!("library (a) {{ {text} }}"));
        }

        #[test]
        fn a_damaged_sample_gives_a_line_or_a_tree(
            at in 0..SAMPLE.len(), length in 0..40_usize, new in "[ a:;(){}\",\\\\/*\n]{0,4}",
        ) {
            let text = format!("{}{new}{}", &SAMPLE[..at], &SAMPLE[(at + length).min(SAMPLE.len())..]);
            match Group::parse(&text) {
                Ok(library) => prop_assert_eq!(
                    Group::parse(&library.to_string()).unwrap().to_string(), library.to_string()),
                Err(error) => prop_assert!(error.line >= 1 && error.line <= text.lines().count() + 1),
            }
        }
    }
}
