//! Boolean functions in the notation of Liberty: `!A & (B + C')`.

use std::collections::BTreeSet;
use std::fmt;

/// Parentheses in each other. Functions come from files that nobody has to trust.
const MAX_DEPTH: usize = 64;
/// Names in one function.
const MAX_NAMES: usize = 256;
/// Up to so many names two functions are compared by their values.
const COMPARABLE: usize = 12;

/// A function of named signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    names: Vec<String>,
    tree: Tree,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tree {
    Constant(bool),
    Name(usize),
    Not(Box<Self>),
    /// Lists, so that long texts make no deep trees.
    And(Vec<Self>),
    Or(Vec<Self>),
    Xor(Vec<Self>),
}

impl Tree {
    fn value(&self, signal: &dyn Fn(usize) -> bool) -> bool {
        match self {
            Self::Constant(value) => *value,
            Self::Name(index) => signal(*index),
            Self::Not(inner) => !inner.value(signal),
            Self::And(parts) => parts.iter().all(|part| part.value(signal)),
            Self::Or(parts) => parts.iter().any(|part| part.value(signal)),
            Self::Xor(parts) => {
                parts.iter().fold(false, |before, part| before ^ part.value(signal))
            }
        }
    }
}

impl Tree {
    /// Puts the inverse of a signal in the place of each that `is_inverse` names.
    fn invert(&mut self, is_inverse: &dyn Fn(usize) -> bool) {
        match self {
            Self::Constant(_) => {}
            Self::Name(index) => {
                if is_inverse(*index) {
                    *self = Self::Not(Box::new(Self::Name(*index)));
                }
            }
            Self::Not(inner) => inner.invert(is_inverse),
            Self::And(parts) | Self::Or(parts) | Self::Xor(parts) => {
                parts.iter_mut().for_each(|part| part.invert(is_inverse));
            }
        }
    }
}

impl Function {
    /// Reads a function. From the strongest to the weakest, the operators are `'` after a name and
    /// `!` before it, `^`, then `&`, `*` or only a space, then `|` or `+`.
    ///
    /// ```
    /// use ohmic_liberty::logic::Function;
    ///
    /// let function = Function::parse("!(A & B) + C'")?;
    /// assert_eq!(function.names(), ["A", "B", "C"]);
    /// assert!(function.value(|name| name != "B"));
    /// assert!(!function.value(|_| true));
    /// # Ok::<(), String>(())
    /// ```
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser { rest: text, names: Vec::new(), depth: 0 };
        let tree = parser.sum()?;
        parser.space();
        if let Some(c) = parser.rest.chars().next() {
            return Err(format!("`{c}` is not expected in the function `{text}`"));
        }
        Ok(Self { names: parser.names, tree })
    }

    /// The names in it, in the order in which they appear.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// Its value for these signals.
    #[must_use]
    pub fn value(&self, signal: impl Fn(&str) -> bool) -> bool {
        self.tree.value(&|index| signal(&self.names[index]))
    }

    /// Renames signals.
    pub fn rename(&mut self, new: impl Fn(&str) -> String) {
        for name in &mut self.names {
            *name = new(name);
        }
    }

    /// The function with the inverse of a signal in its place.
    #[must_use]
    pub fn with_inverse(mut self, name: &str) -> Self {
        let Self { names, tree } = &mut self;
        tree.invert(&|index| names[index] == name);
        self
    }

    /// The inverse of the function.
    #[must_use]
    pub fn inverse(self) -> Self {
        Self { tree: Tree::Not(Box::new(self.tree)), ..self }
    }

    /// A text that two functions share if they have the same values, however they are written.
    /// Those of very many names only share it if they are the same.
    #[must_use]
    pub fn key(&self) -> String {
        let names: Vec<&String> = self.names.iter().collect::<BTreeSet<_>>().into_iter().collect();
        if names.len() > COMPARABLE {
            return format!("{self:?}");
        }
        let value = |names: &[&String], row: usize| {
            let bit = |name: &str| {
                names.iter().position(|own| *own == name).is_some_and(|at| row >> at & 1 == 1)
            };
            self.value(bit)
        };
        // A name without an effect must not count.
        let matters = |at: &usize| {
            (0..1 << names.len()).any(|row| value(&names, row) != value(&names, row ^ 1 << at))
        };
        let used: Vec<&String> = (0..names.len()).filter(matters).map(|at| names[at]).collect();
        let mut key: String = used.iter().map(|name| format!("{name} ")).collect();
        key.extend((0..1 << used.len()).map(|row| if value(&used, row) { '1' } else { '0' }));
        key
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, &self.tree)
    }
}

impl Function {
    /// Writes a part, with parentheses around everything that has several parts itself.
    fn write(&self, f: &mut fmt::Formatter<'_>, tree: &Tree) -> fmt::Result {
        let (sign, parts) = match tree {
            Tree::Constant(value) => return write!(f, "{}", u8::from(*value)),
            Tree::Name(index) => return f.write_str(&self.names[*index]),
            Tree::Not(inner) => {
                f.write_str("!")?;
                return self.write_part(f, inner);
            }
            Tree::And(parts) => (" & ", parts),
            Tree::Or(parts) => (" | ", parts),
            Tree::Xor(parts) => (" ^ ", parts),
        };
        for (index, part) in parts.iter().enumerate() {
            f.write_str(if index > 0 { sign } else { "" })?;
            self.write_part(f, part)?;
        }
        Ok(())
    }

    fn write_part(&self, f: &mut fmt::Formatter<'_>, tree: &Tree) -> fmt::Result {
        if matches!(tree, Tree::Constant(_) | Tree::Name(_) | Tree::Not(_)) {
            return self.write(f, tree);
        }
        f.write_str("(")?;
        self.write(f, tree)?;
        f.write_str(")")
    }
}

struct Parser<'a> {
    rest: &'a str,
    names: Vec<String>,
    depth: usize,
}

const fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '[' | ']' | '.' | '$')
}

impl Parser<'_> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start();
    }

    /// Takes one of these signs if it is next.
    fn sign(&mut self, signs: &[char]) -> bool {
        self.space();
        let found = self.rest.strip_prefix(signs);
        self.rest = found.unwrap_or(self.rest);
        found.is_some()
    }

    fn sum(&mut self) -> Result<Tree, String> {
        let mut parts = vec![self.product()?];
        while self.sign(&['|', '+']) {
            // Some write `||`.
            self.rest = self.rest.strip_prefix('|').unwrap_or(self.rest);
            parts.push(self.product()?);
        }
        Ok(one_or(parts, Tree::Or))
    }

    fn product(&mut self) -> Result<Tree, String> {
        let mut parts = vec![self.exclusive()?];
        loop {
            let has_sign = self.sign(&['&', '*']);
            if has_sign {
                self.rest = self.rest.strip_prefix('&').unwrap_or(self.rest);
            }
            let starts = |c: char| is_name(c) || matches!(c, '(' | '!');
            if !has_sign && !self.rest.starts_with(starts) {
                return Ok(one_or(parts, Tree::And));
            }
            parts.push(self.exclusive()?);
        }
    }

    fn exclusive(&mut self) -> Result<Tree, String> {
        let mut parts = vec![self.factor()?];
        while self.sign(&['^']) {
            parts.push(self.factor()?);
        }
        Ok(one_or(parts, Tree::Xor))
    }

    fn factor(&mut self) -> Result<Tree, String> {
        let mut is_inverted = false;
        while self.sign(&['!']) {
            is_inverted = !is_inverted;
        }
        let tree = self.atom()?;
        while self.sign(&['\'']) {
            is_inverted = !is_inverted;
        }
        Ok(if is_inverted { Tree::Not(Box::new(tree)) } else { tree })
    }

    fn atom(&mut self) -> Result<Tree, String> {
        if self.sign(&['(']) {
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                return Err("the function has too many parentheses in each other".to_owned());
            }
            let inner = self.sum()?;
            self.depth -= 1;
            let is_closed = self.sign(&[')']);
            return if is_closed { Ok(inner) } else { Err("a `)` is missing".to_owned()) };
        }
        let end = self.rest.find(|c| !is_name(c)).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        self.rest = rest;
        match name {
            "" => Err(match rest.chars().next() {
                Some(c) => format!("`{c}` stands where the function needs a name"),
                None => "the function ends where it needs a name".to_owned(),
            }),
            "0" => Ok(Tree::Constant(false)),
            "1" => Ok(Tree::Constant(true)),
            _ => {
                let known = self.names.iter().position(|own| own == name);
                if known.is_none() && self.names.len() == MAX_NAMES {
                    return Err(format!("the function has more than {MAX_NAMES} names"));
                }
                Ok(Tree::Name(known.unwrap_or_else(|| {
                    self.names.push(name.to_owned());
                    self.names.len() - 1
                })))
            }
        }
    }
}

/// The only part, or all of them together.
fn one_or(mut parts: Vec<Tree>, all: fn(Vec<Tree>) -> Tree) -> Tree {
    match parts.pop() {
        Some(only) if parts.is_empty() => only,
        Some(last) => {
            parts.push(last);
            all(parts)
        }
        None => all(parts),
    }
}

/// `A & !B`, or `1` without any signal.
#[derive(Clone, Copy, Debug)]
pub struct State<'a>(pub &'a [(&'a str, bool)]);

impl fmt::Display for State<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("1");
        }
        for (index, (name, value)) in self.0.iter().enumerate() {
            let sign = if *value { "" } else { "!" };
            write!(f, "{}{sign}{name}", if index > 0 { " & " } else { "" })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> String {
        Function::parse(text).unwrap().key()
    }

    #[test]
    fn operators_have_the_order_of_liberty() {
        assert_eq!(table("A"), "A 01");
        assert_eq!(table("!(A)"), "A 10");
        assert_eq!(table("A B + C"), table("(A & B) | C"));
        assert_eq!(table("A & B ^ C"), table("A * (B ^ C)"));
        assert_eq!(table("!A' "), "A 01");
        assert_eq!(table("(A&B')|(!A&B)"), table("A^B"));
        assert_eq!(table("A || B && C"), table("A + B*C"));
        assert_eq!(table("D[0] & 1"), "D[0] 01");
    }

    #[test]
    fn functions_are_written_with_parentheses() {
        for (text, written) in
            [("!(A B)+C'", "!(A & B) | !C"), ("A^(B|0)", "A ^ (B | 0)"), ("!!A", "A")]
        {
            let function = Function::parse(text).unwrap();
            assert_eq!(function.to_string(), written);
            assert_eq!(table(written), function.key());
        }
    }

    #[test]
    fn names_without_effect_do_not_count() {
        assert_eq!(table("A & (B | !B)"), "A 01");
        assert_eq!(table("A & !A"), "0");
        assert_eq!(table("1"), "1");
        assert_ne!(table("A & B"), table("A & C"));
    }

    #[test]
    fn mistakes_are_named() {
        for (text, part) in [
            ("", "ends"),
            ("A &", "ends"),
            ("(A", "`)`"),
            ("A)", "`)`"),
            ("A # B", "`#`"),
            ("& A", "`&`"),
        ] {
            let error = Function::parse(text).unwrap_err();
            assert!(error.contains(part), "{text}: {error}");
        }
        assert!(Function::parse(&"(".repeat(100_000)).is_err());
        // Long ones are no deep ones.
        assert!(Function::parse(&"!".repeat(100_001)).is_err());
        let long = format!("A{}", " & A".repeat(100_000));
        assert_eq!(table(&long), "A 01");
    }

    #[test]
    fn a_state_reads_back() {
        let text = State(&[("A", true), ("B", false)]).to_string();
        assert_eq!(text, "A & !B");
        assert_eq!(table(&text), table("!B*A"));
        assert_eq!(State(&[]).to_string(), "1");
    }
}
