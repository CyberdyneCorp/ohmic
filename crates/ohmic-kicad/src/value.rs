//! Values as KiCad reads them: `4k7`, `10uF`, `1M` for a million.

/// The prefixes, with the case that KiCad needs, and what they are in a netlist.
const PREFIXES: [(char, &str); 15] = [
    ('a', "a"),
    ('f', "f"),
    ('p', "p"),
    ('n', "n"),
    ('u', "u"),
    ('\u{b5}', "u"),
    ('\u{3bc}', "u"),
    ('m', "m"),
    ('k', "k"),
    ('K', "k"),
    ('M', "Meg"),
    ('G', "G"),
    ('T', "T"),
    // A netlist has no letter for it, and reads this one as a trillionth.
    ('P', "e15"),
    ('R', ""),
];

/// The units that may follow a number.
const UNITS: [&str; 11] = ["", "F", "H", "\u{3a9}", "\u{2126}", "Ohm", "ohm", "V", "A", "Hz", "s"];

/// `10uF` as a netlist writes it: `10u`. `None` if this is not one number.
pub(crate) fn in_netlist(text: &str) -> Option<String> {
    // What stands behind a `;` is a note, as in a netlist: `5k6;1W`.
    let text = text.split(';').next().unwrap_or_default().trim();
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", text.strip_prefix('+').unwrap_or(text)),
    };
    let (whole, rest) = digits(rest);
    let (fraction, rest) = match rest.strip_prefix(['.', ',']) {
        Some(rest) => digits(rest),
        None => ("", rest),
    };
    let had_point = !fraction.is_empty();
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let (exponent, rest) = exponent(rest);
    let rest = rest.trim_start_matches(' ');
    let (prefix, rest) = prefix(rest);
    // In `4k7` the letter stands for the point.
    let (after, rest) = if had_point || !exponent.is_empty() || prefix.is_none() {
        ("", rest)
    } else {
        digits(rest)
    };
    let has_two_powers = !exponent.is_empty() && prefix == Some("e15");
    if !UNITS.contains(&rest.trim()) || has_two_powers {
        return None;
    }
    let fraction = if after.is_empty() { fraction } else { after };
    let whole = if whole.is_empty() { "0" } else { whole };
    let point = if fraction.is_empty() { "" } else { "." };
    Some(format!("{sign}{whole}{point}{fraction}{exponent}{}", prefix.unwrap_or_default()))
}

/// The value of a symbol without the signs between its thousands: `10,000` and `1.000,5`. In
/// `Sim.Params`, KiCad takes such a comma for the point.
pub(crate) fn without_thousands(text: &str) -> String {
    let text = text.trim();
    for (sign, point) in [(',', '.'), ('.', ',')] {
        let end = text.find(|c: char| !c.is_ascii_digit() && c != sign).unwrap_or(text.len());
        let (number, rest) = text.split_at(end);
        let (first, groups) = number.split_once(sign).unwrap_or((number, ""));
        let is_grouped = (1..=3).contains(&first.len())
            && !first.starts_with('0')
            && groups.split(sign).all(|group| group.len() == 3);
        // `1.000` is one, and `1,000` a thousand.
        let is_sure = sign == ',' || groups.contains(sign) || rest.starts_with(point);
        if is_grouped && is_sure {
            return number.replace(sign, "") + &rest.replacen(point, ".", 1);
        }
    }
    text.to_owned()
}

fn digits(text: &str) -> (&str, &str) {
    text.split_at(text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len()))
}

/// `e-9` at the start, and the rest.
fn exponent(text: &str) -> (&str, &str) {
    let Some(rest) = text.strip_prefix(['e', 'E']) else { return ("", text) };
    let rest = rest.strip_prefix(['+', '-']).unwrap_or(rest);
    let (number, rest) = digits(rest);
    if number.is_empty() { ("", text) } else { text.split_at(text.len() - rest.len()) }
}

fn prefix(text: &str) -> (Option<&'static str>, &str) {
    let Some(letter) = text.chars().next() else { return (None, text) };
    match PREFIXES.iter().find(|(known, _)| *known == letter) {
        Some((_, name)) => (Some(name), &text[letter.len_utf8()..]),
        None => (None, text),
    }
}

/// `name=value` pairs, whose values can be in quotes. Also returns what is no pair.
pub(crate) fn pairs(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let (mut pairs, mut others) = (Vec::new(), Vec::new());
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        let Some(value) = after.trim_start().strip_prefix('=') else {
            others.push(name.to_owned());
            rest = after.trim_start();
            continue;
        };
        let value = value.trim_start();
        let (value, after) = quoted(value).unwrap_or_else(|| {
            let end = value.find(char::is_whitespace).unwrap_or(value.len());
            (value[..end].to_owned(), &value[end..])
        });
        pairs.push((name.to_owned(), value));
        rest = after.trim_start();
    }
    (pairs, others)
}

/// The text in the quotes at the start, and what follows.
fn quoted(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix('"')?;
    let mut done = String::new();
    let mut signs = rest.char_indices();
    while let Some((at, sign)) = signs.next() {
        match sign {
            '"' => return Some((done, &rest[at + 1..])),
            '\\' => done.extend(signs.next().map(|(_, sign)| sign)),
            _ => done.push(sign),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured in KiCad 9.
    #[test]
    fn numbers_as_on_a_drawing() {
        for (text, expected) in [
            ("1k", "1k"),
            ("4k7", "4.7k"),
            ("2M2", "2.2Meg"),
            ("1M", "1Meg"),
            ("10uF", "10u"),
            ("0.47 uF", "0.47u"),
            ("1mH", "1m"),
            ("10R", "10"),
            ("0R1", "0.1"),
            ("10k\u{3a9}", "10k"),
            ("1 k", "1k"),
            ("1,5k", "1.5k"),
            ("10\u{b5}", "10u"),
            ("1E3", "1E3"),
            ("3e-4k", "3e-4k"),
            ("2K", "2k"),
            ("-5", "-5"),
            (".5", "0.5"),
            ("3.3V", "3.3"),
            ("5k6;1W", "5.6k"),
            ("1P", "1e15"),
            ("2P2", "2.2e15"),
        ] {
            assert_eq!(in_netlist(text).as_deref(), Some(expected), "{text}");
        }
        for text in
            ["", "DNP", "R", "10uF 25V", "1k/1%", "{Rx}", "1meg", "1.5k7", "1k5k", "-", ".", "1e3P"]
        {
            assert_eq!(in_netlist(text), None, "{text}");
        }
    }

    /// Measured in KiCad 9, too.
    #[test]
    fn signs_between_thousands() {
        for (text, expected) in [
            ("10,000", "10000"),
            ("2,200k", "2200k"),
            ("1,000,000", "1000000"),
            ("1.000.000", "1000000"),
            ("1,000.5", "1000.5"),
            ("1.000,5", "1000.5"),
            ("1.000", "1.000"),
            ("0,001", "0,001"),
            ("4,70k", "4,70k"),
            ("1,2345", "1,2345"),
            ("10uF,16V", "10uF,16V"),
            ("4k7", "4k7"),
        ] {
            assert_eq!(without_thousands(text), expected, "{text}");
        }
    }

    #[test]
    fn pairs_with_and_without_quotes() {
        let (found, others) = pairs(r#"type="V" model="a \"b\" c" lib="" x = 1 ic r="open"#);
        let found: Vec<_> = found.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        let expected =
            [("type", "V"), ("model", "a \"b\" c"), ("lib", ""), ("x", "1"), ("r", "\"open")];
        assert_eq!(found, expected);
        assert_eq!(others, ["ic"]);
    }
}
