//! Lines and words of a script.

use std::fmt;
use std::rc::Rc;

/// Commands whose arguments keep their capitals: file names and free text.
const KEEPS_CASE: [&str; 20] = [
    "alias",
    "wrnodev",
    "echo",
    "write",
    "wrdata",
    "wrs2p",
    "eprvcd",
    "source",
    "circbyline",
    "shell",
    "system",
    "cd",
    "load",
    "snload",
    "snsave",
    "setcs",
    "gnuplot",
    "hardcopy",
    "osdi",
    "pre_osdi",
];

/// Where a line of a script was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The file.
    pub file: Rc<str>,
    /// The line, counted from 1.
    pub line: usize,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

/// One line of a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The text.
    pub text: String,
    /// Where it is.
    pub place: Place,
}

impl Line {
    /// The first word: the name of the command.
    pub(crate) fn keyword(&self) -> &str {
        self.text.split_whitespace().next().unwrap_or_default()
    }

    /// What follows the first word.
    pub(crate) fn arguments(&self) -> &str {
        self.text[self.keyword().len()..].trim()
    }
}

/// Removes comments, joins continuation lines and puts everything but file
/// names and text to be printed in lower case.
pub(crate) fn clean(lines: &[Line]) -> Vec<Line> {
    let mut cleaned: Vec<Line> = Vec::new();
    for line in lines {
        let text = strip_comment(line.text.trim()).trim();
        if text.is_empty() || text.starts_with(['*', '#']) {
            continue;
        }
        if let Some(rest) = text.strip_prefix('+')
            && let Some(last) = cleaned.last_mut()
        {
            last.text.push(' ');
            last.text.push_str(rest.trim_start());
            continue;
        }
        cleaned.push(Line { text: text.to_owned(), place: line.place.clone() });
    }
    for line in &mut cleaned {
        let keyword = line.keyword().to_ascii_lowercase();
        if KEEPS_CASE.contains(&keyword.as_str()) || keyword.starts_with('!') {
            line.text.replace_range(..keyword.len(), &keyword);
        } else {
            let end = if keyword == "altermod" { file_name(&line.text) } else { None };
            let end = end.unwrap_or(line.text.len());
            line.text[..end].make_ascii_lowercase();
        }
    }
    cleaned
}

/// Where the name begins in `altermod model file = name`.
fn file_name(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let (at, word) = lower.match_indices("file").find(|(at, word)| {
        let is_space = |c: Option<char>| c.is_some_and(|c| c.is_whitespace() || c == '=');
        is_space(lower[..*at].chars().last()) && is_space(lower[at + word.len()..].chars().next())
    })?;
    Some(at + word.len())
}

/// Cuts a comment that starts with `;`, `//`, or a `$` before a space or on its own.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    // `//` occurs in web addresses and paths, so there it needs a space.
    let spaced = |at: usize| at == 0 || bytes[at - 1].is_ascii_whitespace();
    let mut quote = None;
    for (at, &byte) in bytes.iter().enumerate() {
        match (quote, byte) {
            (Some(open), _) if open == byte => quote = None,
            (Some(_), _) => {}
            (None, b'"') => quote = Some(byte),
            (None, b';') => return &line[..at],
            (None, b'/') if spaced(at) && bytes.get(at + 1) == Some(&b'/') => return &line[..at],
            (None, b'$') => match bytes.get(at + 1) {
                Some(b' ') => return &line[..at],
                None | Some(b'\t') if spaced(at) => return &line[..at],
                _ => {}
            },
            _ => {}
        }
    }
    line
}

/// Where a command sends its output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Redirect {
    pub(crate) path: String,
    pub(crate) append: bool,
}

/// Takes `> file` or `>> file` off the end of a command.
pub(crate) fn redirect(text: &str) -> Result<(&str, Option<Redirect>), String> {
    let mut quote = None;
    let mut found = None;
    for (at, byte) in text.bytes().enumerate() {
        match (quote, byte) {
            (Some(open), _) if open == byte => quote = None,
            (None, b'"' | b'\'') => quote = Some(byte),
            (None, b'>') => {
                found = Some(at);
                break;
            }
            _ => {}
        }
    }
    let Some(at) = found else { return Ok((text, None)) };
    let rest = &text[at + 1..];
    let (append, path) = match rest.strip_prefix('>') {
        Some(rest) => (true, rest),
        None => (false, rest),
    };
    let path = words(path);
    let [path] = &path[..] else {
        return Err("expected one file name after `>`".to_owned());
    };
    Ok((&text[..at], Some(Redirect { path: unquoted(path).to_owned(), append })))
}

/// Splits text into words at spaces and commas. Quotes keep text together, and
/// parentheses keep commas, as in `v(a,b)`. Single quotes are removed; double quotes stay, because `set`
/// and `echo` treat them differently.
pub(crate) fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut depth = 0_usize;
    let mut quote = None;
    let mut started = false;
    for letter in text.chars() {
        match (quote, letter) {
            (Some(open), _) if open == letter => {
                quote = None;
                if letter == '"' {
                    word.push(letter);
                }
            }
            (Some(_), _) => word.push(letter),
            (None, '\'' | '"') => {
                quote = Some(letter);
                started = true;
                if letter == '"' {
                    word.push(letter);
                }
            }
            (None, _) if letter.is_whitespace() || (letter == ',' && depth == 0) => {
                if started {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            (None, _) => {
                match letter {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                started = true;
                word.push(letter);
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// The word without the double quotes around it.
pub(crate) fn unquoted(word: &str) -> &str {
    word.strip_prefix('"').and_then(|rest| rest.strip_suffix('"')).unwrap_or(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cleaned(text: &str) -> Vec<String> {
        let file: Rc<str> = "t".into();
        let lines: Vec<Line> = text
            .lines()
            .enumerate()
            .map(|(at, text)| Line {
                text: text.to_owned(),
                place: Place { file: Rc::clone(&file), line: at + 1 },
            })
            .collect();
        clean(&lines).into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn comments_go_and_case_is_kept_where_it_matters() {
        let text = "ECHO One ; two\nLet A = V(Out) $ x\n* no\n  # no\necho $Foo http://x\n\
                    print a\n+ B // c\necho \"x ; y\"\nWrite Out.raw V(A)\n\
                    let b = unitvec(3)$ three ones\necho \"c$ d\" e$";
        assert_eq!(
            cleaned(text),
            [
                "echo One",
                "let a = v(out)",
                "echo $Foo http://x",
                "print a b",
                "echo \"x ; y\"",
                "write Out.raw V(A)",
                "let b = unitvec(3)",
                "echo \"c$ d\" e$"
            ]
        );
    }

    #[test]
    fn words_split_at_spaces_and_commas_outside_parentheses() {
        assert_eq!(words("a,b (c,d) 'e  f' \"g h\""), ["a", "b", "(c,d)", "e  f", "\"g h\""]);
        assert_eq!(words("''"), [""]);
        assert!(words("  ").is_empty());
    }

    #[test]
    fn output_can_go_to_a_file() {
        assert_eq!(redirect("a b"), Ok(("a b", None)));
        let to = |path: &str, append| Some(Redirect { path: path.to_owned(), append });
        assert_eq!(redirect("a > \"x y\""), Ok(("a ", to("x y", false))));
        assert_eq!(redirect("a>>x"), Ok(("a", to("x", true))));
        assert_eq!(redirect("\"a > b\""), Ok(("\"a > b\"", None)));
        assert!(redirect("a >").is_err());
    }
}
