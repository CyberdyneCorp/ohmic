//! Variables that a script sets with `pre_set`, before the statements of the netlist are read:
//! other bridges between digital and analog nodes, and the kind of digital delays.
//!
//! `pre_set auto_bridge_d_out = ( ".model m dac_bridge(out_high = %g)" "a%d [ %s ] [ %s ] m" )`
//! has the text of a model, or of a file with a subcircuit, and the element that is the bridge.
//! As ngspice names both sides alike, the text becomes a subcircuit with one port here, and the
//! node at this port is then divided like any other.

use std::collections::{HashMap, HashSet};

use ohmic_base::Span;

/// What a bridge is called by where nothing else is asked for.
const PREFIX: &str = "auto_bridge_";
/// The port and the parameter of the subcircuits that bridges become.
pub(crate) const PORT: &str = "ohmic_node";
pub(crate) const SUPPLY: &str = "ohmic_supply";

/// Commands before the netlist is read.
#[derive(Clone, Debug)]
pub(crate) struct Early {
    /// Whether a node with a digital and an analog side gets a bridge.
    pub(crate) has_bridges: bool,
    /// The parameter with the voltage of a 1.
    pub(crate) supply: String,
    /// What `digital_delay_type` chooses.
    pub(crate) delays: Delays,
    /// The names in the elements of other bridges, by the name of their subcircuit.
    pub(crate) bridges: HashMap<String, HashSet<String>>,
}

/// How gates treat pulses that are shorter than their delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delays {
    /// As their models say.
    AsWritten,
    /// The same, but models without `inertial_delay` swallow them.
    InertialByDefault,
    /// All pass them on.
    Transport,
    /// All swallow them.
    Inertial,
}

impl Default for Early {
    fn default() -> Self {
        Self {
            has_bridges: true,
            supply: "vcc".to_owned(),
            delays: Delays::AsWritten,
            bridges: HashMap::new(),
        }
    }
}

/// The name of the subcircuit for a direction, `in`, `out` or `inout`, and a family of parts.
pub(crate) fn bridge_name(family: Option<&str>, direction: &str) -> String {
    let family = family.map_or(String::new(), |family| format!("{family}_"));
    format!("ohmic_{PREFIX}{family}d_{direction}")
}

/// A text to be read like a file, and the command that it comes from.
pub(crate) struct Written {
    pub(crate) name: String,
    pub(crate) text: String,
}

/// Commands that say something else than what is known: a message and its place.
type Problems = Vec<(String, Span)>;

impl Early {
    /// Reads the commands among the lines of a script. Also returns the subcircuits.
    pub(crate) fn read(script: &[(String, Span)]) -> (Self, Vec<Written>, Problems) {
        let (mut early, mut texts, mut problems) = (Self::default(), Vec::new(), Vec::new());
        let mut lists: HashMap<String, Vec<String>> = HashMap::new();
        for (line, span) in joined(script) {
            let Some((command, rest)) = line.split_once(char::is_whitespace) else { continue };
            if !command.eq_ignore_ascii_case("pre_set") {
                continue;
            }
            let (name, value) = rest.split_once('=').unwrap_or((rest, "1"));
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            let result = match name.as_str() {
                "auto_bridge" => {
                    early.has_bridges = value != "0" && !value.eq_ignore_ascii_case("false");
                    Ok(())
                }
                "digital_delay_type" => early.set_delays(value),
                "auto_bridge_parm_d" => {
                    early.supply = unquoted(value).to_ascii_lowercase();
                    Ok(())
                }
                name if name.starts_with(PREFIX) => {
                    let items = items(value, &lists);
                    lists.insert(name.to_owned(), items.clone());
                    early.bridge(name, &items).map(|text| texts.push(text))
                }
                _ => Ok(()),
            };
            problems.extend(result.err().map(|message| (message, span)));
        }
        // Of a variable set twice the last one counts.
        let mut seen = HashSet::new();
        texts.reverse();
        texts.retain(|text| seen.insert(text.name.clone()));
        (early, texts, problems)
    }

    fn set_delays(&mut self, value: &str) -> Result<(), String> {
        self.delays = match value {
            "0" => Delays::AsWritten,
            "1" => Delays::InertialByDefault,
            "2" => Delays::Transport,
            "3" => Delays::Inertial,
            _ => return Err("`digital_delay_type` is 1, 2 or 3".to_owned()),
        };
        Ok(())
    }

    fn bridge(&mut self, name: &str, items: &[String]) -> Result<Written, String> {
        if !["d_in", "d_out", "d_inout"].iter().any(|end| name.ends_with(end)) {
            return Err(format!("`{name}` must end in `_d_in`, `_d_out` or `_d_inout`"));
        }
        let [definition, element, ..] = items else {
            return Err(format!(
                "`{name}` needs `( \"model\" \"element\" )`, two texts between parentheses"
            ));
        };
        let text = [filled(definition)?, filled(element)?].join("\n");
        Ok(self.add(format!("ohmic_{name}"), &text))
    }

    /// A bridge for a family of parts from the subcircuit in a file of the same name.
    pub(crate) fn bridge_from(&mut self, family: &str, direction: &str) -> Written {
        let part = file_bridge(family, direction);
        let text = format!(".include \"{part}.subcir\"\nx1 {PORT} {PORT} {part} vcc={{{SUPPLY}}}");
        self.add(bridge_name(Some(family), direction), &text)
    }

    fn add(&mut self, name: String, body: &str) -> Written {
        let element = body.lines().last().unwrap_or_default().to_ascii_lowercase();
        let is_end = |c: char| c.is_whitespace() || "[](),=".contains(c);
        let words = element.split(is_end).filter(|word| !word.is_empty()).map(str::to_owned);
        self.bridges.insert(name.clone(), words.collect());
        let text = format!(".subckt {name} {PORT} {SUPPLY}=3.3\n{body}\n.ends\n");
        Written { name, text }
    }
}

/// The name of a subcircuit that ngspice looks for in a file, `bridge_ttl_d_in.subcir`.
pub(crate) fn file_bridge(family: &str, direction: &str) -> String {
    format!("bridge_{family}_d_{direction}")
}

/// Lines with those that continue them.
pub(crate) fn joined(script: &[(String, Span)]) -> Vec<(String, Span)> {
    let mut lines: Vec<(String, Span)> = Vec::new();
    for (text, span) in script {
        match (text.strip_prefix('+'), lines.last_mut()) {
            (Some(rest), Some((last, _))) => {
                last.push(' ');
                last.push_str(rest);
            }
            _ => lines.push((text.clone(), *span)),
        }
    }
    lines
}

fn unquoted(text: &str) -> &str {
    text.trim_matches('"')
}

/// The items of `( "a b" c $list )`.
fn items(value: &str, lists: &HashMap<String, Vec<String>>) -> Vec<String> {
    let inner = value.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')).unwrap_or(value);
    let mut items = Vec::new();
    // Every second part was between quotes.
    for (index, part) in inner.split('"').enumerate() {
        if index % 2 == 1 {
            items.push(part.to_owned());
            continue;
        }
        for word in part.split_whitespace() {
            match word.strip_prefix('$').and_then(|name| lists.get(&name.to_ascii_lowercase())) {
                Some(list) => items.extend(list.iter().cloned()),
                None => items.push(word.to_owned()),
            }
        }
    }
    items
}

/// Replaces `%d`, `%s` and `%g`: a number, the node and the voltage of a 1.
fn filled(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let (mut in_quotes, mut braces) = (false, 0_usize);
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        match c {
            '\'' => in_quotes = !in_quotes,
            '{' => braces += 1,
            '}' => braces = braces.saturating_sub(1),
            _ => {}
        }
        if c != '%' {
            out.push(c);
            continue;
        }
        match rest.next() {
            Some('d') => out.push('1'),
            Some('s') => out.push_str(PORT),
            Some('g') if in_quotes || braces > 0 => out.push_str(SUPPLY),
            Some('g') => out.push_str(&format!("{{{SUPPLY}}}")),
            Some('%') => out.push('%'),
            other => {
                let shown = other.map(String::from).unwrap_or_default();
                return Err(format!("only `%d`, `%s` and `%g` have a meaning, not `%{shown}`"));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &str) -> (Early, Vec<Written>, Problems) {
        let span = Span::new(ohmic_base::SourceId(0), 0, 0);
        let script: Vec<_> = lines.lines().map(|line| (line.trim().to_owned(), span)).collect();
        Early::read(&script)
    }

    #[test]
    fn bridges_become_subcircuits() {
        let lines = "pre_set auto_bridge_d_out =
            + ( \".model m dac_bridge(out_high = %g out_low='%g/9')\"
            +   \"a%d [ %s ] [ %s ] force m\" 1 )
            pre_set auto_bridge_ttl_d_in = ( $auto_bridge_d_out )";
        let (early, texts, problems) = read(lines);
        assert!(problems.is_empty());
        let body = ".model m dac_bridge(out_high = {ohmic_supply} out_low='ohmic_supply/9')
a1 [ ohmic_node ] [ ohmic_node ] force m\n.ends\n";
        for (name, text) in
            ["ohmic_auto_bridge_ttl_d_in", "ohmic_auto_bridge_d_out"].iter().zip(&texts)
        {
            assert_eq!(text.text, format!(".subckt {name} ohmic_node ohmic_supply=3.3\n{body}"));
        }
        assert!(early.bridges[&bridge_name(None, "out")].contains("force"));
    }

    #[test]
    fn wrong_values_are_reported() {
        for line in [
            "pre_set digital_delay_type = 7",
            "pre_set auto_bridge_d_up = ( \"a\" \"b\" )",
            "pre_set auto_bridge_d_in = ( \"a\" )",
            "pre_set auto_bridge_d_in = ( \"a\" \"%x\" )",
            "pre_set auto_bridge_d_in = \"%",
        ] {
            assert_eq!(read(line).2.len(), 1, "{line}");
        }
        assert!(read("set digital_delay_type = 7\npre_set other=1\npre_set").2.is_empty());
        assert!(!read("pre_set auto_bridge = 0").0.has_bridges);
    }
}
