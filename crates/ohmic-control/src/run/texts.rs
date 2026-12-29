//! Commands about words: `alias`, `strstr`, `strslice`, `strcmp`, `shift`.

use std::fmt::Write;

use super::{Done, Interpreter};
use crate::lexer::{unquoted, words};
use crate::variables::Setting;

impl Interpreter<'_> {
    pub(super) fn text_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "alias" => self.alias(text),
            "unalias" if text == "*" => {
                self.aliases.clear();
                Ok(())
            }
            "unalias" => {
                for name in words(text) {
                    self.aliases.remove(&name);
                }
                Ok(())
            }
            "strcmp" => self.compare_texts(text),
            "strstr" => self.find_text(text),
            "strslice" => self.part_of_text(text),
            "shift" => self.shift(text),
            _ => return None,
        })
    }

    /// `alias name command ...`, `alias name` to show one, or `alias` for a list.
    fn alias(&mut self, text: &str) -> Done {
        let (name, meaning) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        if !meaning.is_empty() {
            self.aliases.insert(name.to_ascii_lowercase(), meaning.trim().to_owned());
            return Ok(());
        }
        let mut list = String::new();
        for (known, meaning) in &self.aliases {
            if name.is_empty() || known.eq_ignore_ascii_case(name) {
                let _ = writeln!(list, "{known}\t{meaning}");
            }
        }
        self.print(&list);
        Ok(())
    }

    /// `strcmp result a b`: 0 when the texts are equal, else which is larger.
    fn compare_texts(&mut self, text: &str) -> Done {
        let words = words(text);
        let [name, a, b] = &words[..] else {
            return Err("expected `strcmp variable text text`".to_owned());
        };
        let order = unquoted(a).cmp(unquoted(b)) as i8;
        self.variables.insert(name.clone(), Setting::Number(f64::from(order)));
        Ok(())
    }

    /// `strstr result text part`: where the part begins, or -1. The length of the text for an
    /// empty part, as in ngspice.
    fn find_text(&mut self, text: &str) -> Done {
        let words = words(text);
        let [name, text, part] = &words[..] else {
            return Err("expected `strstr variable text part`".to_owned());
        };
        let (text, part) = (unquoted(text), unquoted(part));
        let letters = |text: &str| text.chars().count() as f64;
        let place = match part {
            "" => letters(text),
            _ => text.find(part).map_or(-1.0, |at| letters(&text[..at])),
        };
        self.variables.insert(name.clone(), Setting::Number(place));
        Ok(())
    }

    /// `strslice result text start length`. A negative start counts from the end.
    fn part_of_text(&mut self, text: &str) -> Done {
        let usage = || "expected `strslice variable text start length`".to_owned();
        let words = words(text);
        let [name, text, start, length] = &words[..] else { return Err(usage()) };
        let letters: Vec<char> = unquoted(text).chars().collect();
        let start: isize = start.parse().map_err(|_| usage())?;
        let length: usize = length.parse().map_err(|_| usage())?;
        let start = if start < 0 {
            letters.len().checked_sub(start.unsigned_abs())
        } else {
            Some(start.unsigned_abs())
        };
        let start = start.filter(|start| *start <= letters.len());
        let start = start.ok_or_else(|| format!("the text has only {} letters", letters.len()))?;
        let part = letters[start..].iter().take(length).collect();
        self.variables.insert(name.clone(), Setting::Text(part));
        Ok(())
    }

    /// `shift list count`: removes the first words of a list.
    fn shift(&mut self, text: &str) -> Done {
        let words = words(text);
        let (name, count) = match &words[..] {
            [] => ("argv", Some(1)),
            [name] => (name.as_str(), Some(1)),
            [name, count] => (name.as_str(), count.parse().ok()),
            _ => return Err("expected `shift list count`".to_owned()),
        };
        let count: usize = count.ok_or("the count must be a whole number")?;
        let Some(Setting::List(list)) = self.variables.get_mut(name) else {
            return Err(format!("there is no list `{name}`"));
        };
        if count > list.len() {
            return Err(format!("`{name}` has only {} words", list.len()));
        }
        list.drain(..count);
        Ok(())
    }
}
