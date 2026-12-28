//! Files that a netlist takes numbers from.

use ohmic_base::Span;

use crate::code;
use crate::scope::Scopes;

impl Scopes {
    /// Reads a file that has nothing but numbers and comments after a `*`.
    pub(crate) fn numbers_of_file(&mut self, name: &str, span: Span) -> Option<Vec<f64>> {
        let path = self.folder.join(name);
        let text = match self.context.read_text(&path) {
            Ok(text) => text,
            Err(error) => {
                self.error(code::UNREADABLE, format!("cannot read `{name}`: {error}"), span);
                return None;
            }
        };
        let lines = text.lines().map(|line| line.split('*').next().unwrap_or(""));
        let is_between = |c: char| c.is_whitespace() || ",;()[]{}".contains(c);
        let words = lines.flat_map(|line| line.split(is_between)).filter(|word| !word.is_empty());
        let mut values = Vec::new();
        for word in words {
            let number = self.dialect.parse_number(&word.to_ascii_lowercase());
            let Some(number) = number.filter(|number| number.is_finite()) else {
                let message = format!("`{name}` has `{word}` in place of a number");
                self.error(code::REJECTED_ELEMENT, message, span);
                return None;
            };
            values.push(number);
        }
        Some(values)
    }
}
