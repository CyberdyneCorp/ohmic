//! The texts of KiCad: marks for signs, variables, buses, and numbers in names.

use std::cmp::Ordering;
use std::collections::HashMap;

/// Most signals of one label of a bus.
const MOST_MEMBERS: usize = 4096;

/// A text that is longer than this takes no more variables: each could be as long.
const LONGEST_TEXT: usize = 100_000;

/// What KiCad writes for signs that have a meaning in its names, and what a netlist gets.
const MARKS: [(&str, &str); 14] = [
    ("slash", "/"),
    ("backslash", "\\"),
    ("colon", ":"),
    ("space", " "),
    ("brace", "{"),
    ("lt", "<"),
    ("gt", ">"),
    ("dblquote", "\""),
    ("quote", "'"),
    ("return", " "),
    ("tab", " "),
    ("bar", "|"),
    ("comma", ","),
    ("newline", " "),
];

/// Signs that separate words in a netlist, or mean something there.
const SEPARATORS: &str = "()[],~%<>{}'\"=; \n\r";

/// The name of a net in a netlist, as KiCad writes it. `~{RESET}` is `_RESET`.
pub(crate) fn in_netlist(name: &str) -> String {
    let mut done = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(sign) = rest.chars().next() {
        if let Some((mark, after)) = mark(rest) {
            done.extend(mark.chars().map(separated));
            rest = after;
            continue;
        }
        if let Some((inner, after)) = raised(rest) {
            // A line over a name is worth telling, a high or low letter is not.
            done.push_str(if sign == '~' { "_" } else { "" });
            done += &in_netlist(inner);
            rest = after;
            continue;
        }
        done.push(separated(sign));
        rest = &rest[sign.len_utf8()..];
    }
    // The name of a label can begin like the path of a sheet.
    match done.strip_prefix("//") {
        Some(rest) => format!("/root/{rest}"),
        None => done,
    }
}

fn separated(sign: char) -> char {
    if SEPARATORS.contains(sign) { '_' } else { sign }
}

/// A mark such as `{slash}` at the start, with the text behind it.
fn mark(text: &str) -> Option<(&'static str, &str)> {
    let (name, rest) = text.strip_prefix('{')?.split_once('}')?;
    MARKS.iter().find(|(known, _)| *known == name).map(|(_, sign)| (*sign, rest))
}

/// `~{x}`, `_{x}` or `^{x}` at the start, with the text behind it.
fn raised(text: &str) -> Option<(&str, &str)> {
    text.strip_prefix(['~', '_', '^'])?.strip_prefix('{')?.split_once('}')
}

/// Puts the variables of the project in their places. Others stay as they are.
pub(crate) fn with_variables(text: &str, variables: &HashMap<String, String>) -> String {
    let mut done = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        done += before;
        let value = after.split_once('}').and_then(|(name, end)| Some((variables.get(name)?, end)));
        match value {
            Some((value, end)) if done.len() < LONGEST_TEXT => {
                done += value;
                rest = end;
            }
            _ => {
                done += "${";
                rest = after;
            }
        }
    }
    done + rest
}

/// The text of a label with its variables, and with signs in place of their marks, so that
/// `a/b` and `a{slash}b` are the same name.
pub(crate) fn plain(text: &str, variables: &HashMap<String, String>) -> String {
    let text = with_variables(text, variables);
    if !text.contains('{') {
        return text;
    }
    let mut done = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(sign) = rest.chars().next() {
        // A bracket would begin a bus.
        match mark(rest).filter(|(mark, _)| *mark != "{") {
            Some((mark, after)) => {
                done += mark;
                rest = after;
            }
            None => {
                done.push(sign);
                rest = &rest[sign.len_utf8()..];
            }
        }
    }
    done
}

/// The signals of a bus.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bus {
    /// `D[0..7]`. Two of them meet signal by signal in this order.
    Row(Vec<String>),
    /// `NAME{SDA SCL}`: what each one is called in the bus, and its whole name. Two of them
    /// meet at the same names.
    Group(Vec<(String, String)>),
}

/// The signals that the label of a bus names. `None` if it names a single net.
pub(crate) fn bus(text: &str, aliases: &HashMap<String, Vec<String>>) -> Option<Bus> {
    if let Some(row) = row(text) {
        return Some(Bus::Row(row));
    }
    let (prefix, inner) = group(text)?;
    let mut members = Vec::new();
    for word in inner.split([' ', ',', '\t']).filter(|word| !word.is_empty()) {
        match aliases.get(word) {
            Some(known) => known.iter().for_each(|member| add(&mut members, member)),
            None => add(&mut members, word),
        }
    }
    let whole = |member: &String| {
        if prefix.is_empty() { member.clone() } else { format!("{prefix}.{member}") }
    };
    members.truncate(MOST_MEMBERS);
    Some(Bus::Group(members.into_iter().map(|member| (member.clone(), whole(&member))).collect()))
}

fn add(members: &mut Vec<String>, word: &str) {
    if members.len() < MOST_MEMBERS {
        members.extend(row(word).unwrap_or_else(|| vec![word.to_owned()]));
    }
}

/// The names of `D[0..7]`, from the lowest number.
fn row(text: &str) -> Option<Vec<String>> {
    let (prefix, rest) = text.split_once('[')?;
    let (range, suffix) = rest.split_once(']')?;
    let (first, last) = range.split_once("..")?;
    let (first, last) = (first.parse::<usize>().ok()?, last.parse::<usize>().ok()?);
    let (low, high) = (first.min(last), first.max(last));
    let is_plain = !prefix.is_empty() && !prefix.contains(['{', ' ']) && !suffix.contains(' ');
    (is_plain && high - low < MOST_MEMBERS)
        .then(|| (low..=high).map(|number| format!("{prefix}{number}{suffix}")).collect())
}

/// The name and the inside of `NAME{...}`.
fn group(text: &str) -> Option<(&str, &str)> {
    let (prefix, inner) = text.strip_suffix('}')?.split_once('{')?;
    let is_mark = MARKS.iter().any(|(mark, _)| *mark == inner);
    // A name inside can have a line over it.
    let is_open = |at: usize| !inner[..at].ends_with(['~', '_', '^']);
    let is_nested = inner.match_indices('{').any(|(at, _)| is_open(at));
    let is_group = !is_mark && !prefix.ends_with(['~', '_', '^', '$']) && !is_nested;
    (is_group && !inner.trim().is_empty()).then_some((prefix, inner))
}

/// Compares names as people do: `R2` is before `R10`.
pub(crate) fn natural(first: &str, second: &str) -> Ordering {
    let (mut a, mut b) = (first, second);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len());
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (number, rest) = split_number(a);
            let (other, other_rest) = split_number(b);
            let order = number.len().cmp(&other.len()).then_with(|| number.cmp(other));
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (rest, other_rest);
        } else {
            if x != y {
                return x.cmp(&y);
            }
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
        }
    }
}

/// The digits at the start without zeros before them, and the rest.
fn split_number(text: &str) -> (&str, &str) {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    (text[..end].trim_start_matches('0'), &text[end..])
}

/// The letters of a unit: `A`, `B`, ... `Z`, `AA`.
pub(crate) fn unit_letters(unit: u32) -> String {
    let mut letters = Vec::new();
    let mut rest = unit;
    while rest > 0 {
        letters.push(char::from(b'A' + ((rest - 1) % 26) as u8));
        rest = (rest - 1) / 26;
    }
    letters.iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured in KiCad 9.
    #[test]
    fn names_become_those_of_a_netlist() {
        for (name, expected) in [
            ("/a b", "/a_b"),
            ("/a/b{slash}c", "/a/b/c"),
            ("/~{RST}", "/_RST"),
            ("/a_{b}", "/ab"),
            ("/a^{b}", "/ab"),
            ("/D[0]", "/D_0_"),
            ("/x(y)=1,2;3", "/x_y__1_2_3"),
            ("/a{colon}b", "/a:b"),
            ("/a{space}b", "/a_b"),
            ("//VCC", "/root/VCC"),
            ("Net-(U1-OUT/Q~{x})", "Net-_U1-OUT/Q_x_"),
            ("/a$'&b", "/a$_&b"),
            ("+3.3V", "+3.3V"),
            ("/\u{dc}n", "/\u{dc}n"),
            ("/a{", "/a_"),
        ] {
            assert_eq!(in_netlist(name), expected, "{name}");
        }
    }

    #[test]
    fn only_variables_of_the_project_are_replaced() {
        let variables = HashMap::from([("RATE".to_owned(), "1k".to_owned())]);
        let done = |text: &str| with_variables(text, &variables);
        assert_eq!(done("f=${RATE} ${X} ${RATE"), "f=1k ${X} ${RATE");
        assert_eq!(done("$RATE${RATE}"), "$RATE1k");
        let long = HashMap::from([("X".to_owned(), "x".repeat(60_000))]);
        let done = with_variables(&"${X}".repeat(1000), &long);
        assert!(done.len() < 130_000 && done.ends_with("${X}"), "{}", done.len());
    }

    #[test]
    fn labels_of_buses() {
        let aliases = HashMap::from([("USB".to_owned(), vec!["DP".to_owned(), "DM".to_owned()])]);
        let row = |names: &[&str]| Some(Bus::Row(names.iter().map(|n| (*n).to_owned()).collect()));
        let group = |names: &[[&str; 2]]| {
            let pair = |[a, b]: &[&str; 2]| ((*a).to_owned(), (*b).to_owned());
            Some(Bus::Group(names.iter().map(pair).collect()))
        };
        assert_eq!(bus("D[2..0]", &aliases), row(&["D0", "D1", "D2"]));
        assert_eq!(
            bus("N{A, B[1..0]}", &aliases),
            group(&[["A", "N.A"], ["B0", "N.B0"], ["B1", "N.B1"]])
        );
        assert_eq!(bus("{USB}", &aliases), group(&[["DP", "DP"], ["DM", "DM"]]));
        assert_eq!(bus("{~{A}}", &aliases), group(&[["~{A}", "~{A}"]]));
        for text in
            ["D", "D[0]", "a{slash}", "~{RST}", "a{}", "[0..1]", "D[0..99999]", "D[a..b]", "${X}"]
        {
            assert_eq!(bus(text, &aliases), None, "{text}");
        }
    }

    #[test]
    fn numbers_in_names_count_as_numbers() {
        let mut names = ["R10", "R2", "R2A", "R", "10", "9", "A1", "A01"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["9", "10", "A1", "A01", "R", "R2", "R2A", "R10"]);
        assert_eq!([1, 26, 27, 52, 53].map(unit_letters), ["A", "Z", "AA", "AZ", "BA"]);
    }
}
