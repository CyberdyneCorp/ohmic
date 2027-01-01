//! Which texts of a drawing are statements of the netlist.

/// The statements that KiCad takes from texts.
const OF_KICAD: [&str; 38] = [
    "tran", "ic", "nodeset", "probe", "meas", "func", "model", "subckt", "include", "lib",
    "global", "options", "param", "end", "if", "print", "plot", "four", "sens", "tf", "pz", "sp",
    "dec", "noise", "disto", "op", "save", "csparam", "title", "width", "temp", "dc", "ac",
    "control", "ends", "endif", "else", "elseif",
];

/// More of those that Ohmic knows. KiCad leaves them out without a word.
const OF_OHMIC: [&str; 19] = [
    "option",
    "measure",
    "step",
    "stb",
    "hb",
    "pss",
    "pnoise",
    "loadpull",
    "alter",
    "inc",
    "incl",
    "hdl",
    "parasitics",
    "data",
    "temperature",
    "fourier",
    "macro",
    "wave",
    "connect",
];

const ANALYSES: [&str; 15] = [
    "tran", "ac", "dc", "op", "noise", "sp", "pz", "tf", "disto", "sens", "stb", "hb", "pss",
    "pnoise", "loadpull",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
    /// Words for people.
    Note,
    Statements,
    /// Looks like a statement, but is none: it has another name, or a space before it.
    Unknown,
}

fn command(line: &str) -> Option<&str> {
    let word = line.strip_prefix('.')?.split_whitespace().next()?;
    line[1..].starts_with(|c: char| c.is_ascii_alphabetic()).then_some(word)
}

fn is_one_of(word: &str, names: &[&str]) -> bool {
    names.iter().any(|name| name.eq_ignore_ascii_case(word))
}

/// `K1 L1 L2 0.9`
fn is_coupling(line: &str) -> bool {
    let words: Vec<&str> = line.split_whitespace().collect();
    let begins = |word: &str, letter: char| {
        word.len() > 1 && word.starts_with(|c: char| c.eq_ignore_ascii_case(&letter))
    };
    words.len() >= 4
        && begins(words[0], 'k')
        && words[1..words.len() - 1].iter().all(|word| begins(word, 'l'))
}

/// What a text of the drawing is. One line decides about all of it, as in KiCad.
pub(crate) fn meaning(text: &str) -> Meaning {
    let mut found = Meaning::Note;
    let is_known = |word: &str| is_one_of(word, &OF_KICAD) || is_one_of(word, &OF_OHMIC);
    for line in text.lines() {
        if is_coupling(line) {
            return Meaning::Statements;
        }
        match command(line) {
            Some(word) if is_known(word) => return Meaning::Statements,
            Some(_) => found = Meaning::Unknown,
            None if command(line.trim_start()).is_some_and(is_known) => found = Meaning::Unknown,
            None => {}
        }
    }
    found
}

/// Whether the statements ask for an analysis.
pub(crate) fn has_analysis(text: &str) -> bool {
    text.lines().filter_map(command).any(|word| is_one_of(word, &ANALYSES))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_and_notes() {
        for (text, expected) in [
            (".tran 1u 1m", Meaning::Statements),
            (".TRAN 1u 1m", Meaning::Statements),
            ("Gain\n.param a=1", Meaning::Statements),
            ("K1 L1 L2 0.9", Meaning::Statements),
            ("Kab L1 L2 L3 {k}", Meaning::Statements),
            (".step param r 1 2 1", Meaning::Statements),
            (".foo", Meaning::Unknown),
            (".5 mm wide", Meaning::Note),
            ("... and so on", Meaning::Note),
            ("Keep L1 and L2 far apart", Meaning::Note),
            (" .tran 1u 1m", Meaning::Unknown),
            (" .5 mm or .foo", Meaning::Note),
            ("", Meaning::Note),
        ] {
            assert_eq!(meaning(text), expected, "{text}");
        }
        assert!(has_analysis("* a\n.AC dec 10 1 1k") && !has_analysis(".param tran=1"));
    }
}
