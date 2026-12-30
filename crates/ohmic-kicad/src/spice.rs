//! Finds models and subcircuits in the text of a SPICE library.

/// A model that a library defines.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// The type in upper case, and what follows it.
    Model { kind: String, body: String },
    /// The names of the nodes.
    Subcircuit { ports: Vec<String> },
}

/// Finds `name`, which can be written in other letters of upper and lower case. What is inside
/// a subcircuit belongs to it alone.
pub(crate) fn find(library: &str, name: &str) -> Option<Found> {
    let mut depth = 0_usize;
    let mut lines = library.lines().peekable();
    while let Some(line) = lines.next() {
        let word = first_word(line);
        if word.eq_ignore_ascii_case(".ends") {
            depth = depth.saturating_sub(1);
            continue;
        }
        let is_subcircuit = word.eq_ignore_ascii_case(".subckt");
        let is_model = word.eq_ignore_ascii_case(".model");
        if !is_subcircuit && !is_model {
            continue;
        }
        let is_outside = depth == 0;
        depth += usize::from(is_subcircuit);
        let mut statement = without_comment(line).to_owned();
        while let Some(next) = lines.next_if(|next| {
            let next = next.trim_start();
            next.is_empty() || next.starts_with(['+', '*'])
        }) {
            if let Some(more) = next.trim_start().strip_prefix('+') {
                statement.push(' ');
                statement += without_comment(more);
            }
        }
        if is_outside && let Some(found) = definition(&statement, name, is_model) {
            return Some(found);
        }
    }
    None
}

fn first_word(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or_default()
}

fn without_comment(line: &str) -> &str {
    let line = line.split(';').next().unwrap_or_default();
    line.split(" $ ").next().unwrap_or_default().trim_end()
}

fn definition(statement: &str, name: &str, is_model: bool) -> Option<Found> {
    let mut rest = statement.trim_start().split_once(char::is_whitespace)?.1.trim_start();
    let end =
        rest.find(|c: char| c.is_whitespace() || (c == '(' && is_model)).unwrap_or(rest.len());
    if !rest[..end].eq_ignore_ascii_case(name) {
        return None;
    }
    rest = &rest[end..];
    if is_model {
        let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '(');
        let end = rest.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(rest.len());
        let kind = rest[..end].trim_end_matches(')').to_uppercase();
        return Some(Found::Model { kind, body: rest[end..].to_owned() });
    }
    let words = rest.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','));
    let mut ports = Vec::new();
    for word in words.filter(|word| !word.is_empty()) {
        // Parameters follow, or nodes that can be left out.
        if word.contains('=')
            || word.to_ascii_lowercase().starts_with("params:")
            || word.ends_with(':')
        {
            break;
        }
        ports.push(word.to_owned());
    }
    // `gain = 5` with spaces.
    if statement.contains(" =")
        && rest.split('=').next().is_some_and(|before| before.ends_with(' '))
    {
        let before = rest.split('=').next().unwrap_or_default();
        let is_last = before.split_whitespace().last() == ports.last().map(String::as_str);
        if is_last {
            ports.pop();
        }
    }
    Some(Found::Subcircuit { ports })
}

/// The parameters of a model, without those in `replaced`, which are in lower case.
pub(crate) fn remaining(body: &str, replaced: &[&str]) -> String {
    let body = body.trim();
    let inner = body.strip_prefix('(').map_or(body, |body| body.strip_suffix(')').unwrap_or(body));
    let mut done = Vec::new();
    for part in assignments(inner) {
        let name = part.split('=').next().unwrap_or_default().trim().to_ascii_lowercase();
        if !replaced.contains(&name.as_str()) {
            done.push(part);
        }
    }
    done.join(" ")
}

/// Splits `a=1 b = {x + 1} pmos` into its assignments and single words.
fn assignments(text: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut depth = 0_i32;
    let mut quote = None;
    let mut word = String::new();
    let mut words = Vec::new();
    for sign in text.chars() {
        match quote {
            Some(end) => quote = (sign != end).then_some(end),
            None if matches!(sign, '\'' | '"') => quote = Some(sign),
            None => {
                depth += i32::from(matches!(sign, '{' | '(')) - i32::from(matches!(sign, '}' | ')'))
            }
        }
        let is_inside = quote.is_some() || depth > 0;
        if !is_inside && (sign.is_whitespace() || sign == ',') {
            words.push(std::mem::take(&mut word));
        } else if !is_inside && sign == '=' {
            words.extend([std::mem::take(&mut word), "=".to_owned()]);
        } else {
            word.push(sign);
        }
    }
    words.push(word);
    let mut follows_equals = false;
    for word in words.into_iter().filter(|word| !word.is_empty()) {
        let is_equals = word == "=";
        match parts.last_mut().filter(|_| is_equals || follows_equals) {
            Some(last) => *last += &word,
            None => parts.push(word),
        }
        follows_equals = is_equals;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIBRARY: &str = "* parts\n.MODEL qx NPN (bf=100 ; gain\n+ is = 1e-15\n* note\n+ rb={a + 1})\n\
        .model mx VDMOS(NCHAN vto=2)\n.model jx NJF vto=-2\n\
        .subckt amp in+ in- out ; signals\n+ vcc vee params: gain=10\nR1 in+ in- 1k\n.model inner D\n.ends\n\
        .SUBCKT Two 1 2 gain=3\n.ends\n.subckt spaced (a b) gain = 3\n.ends\n\
        .subckt opt a b optional: c=0\n.ends\n.model after D\n";

    #[test]
    fn models_and_subcircuits_are_found() {
        let model = |name: &str| match find(LIBRARY, name) {
            Some(Found::Model { kind, body }) => (kind, body),
            other => panic!("{name}: {other:?}"),
        };
        let (kind, body) = model("QX");
        assert_eq!(kind, "NPN");
        assert_eq!(remaining(&body, &[]), "bf=100 is=1e-15 rb={a + 1}");
        assert_eq!(remaining(&body, &["is"]), "bf=100 rb={a + 1}");
        assert_eq!(
            (model("mx").0.as_str(), remaining(&model("mx").1, &[])),
            ("VDMOS", "NCHAN vto=2".into())
        );
        assert_eq!(
            (model("jx").0.as_str(), remaining(&model("jx").1, &[])),
            ("NJF", "vto=-2".into())
        );
        assert_eq!(model("after").0, "D");
        let ports = |name: &str| match find(LIBRARY, name) {
            Some(Found::Subcircuit { ports }) => ports,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(ports("amp"), ["in+", "in-", "out", "vcc", "vee"]);
        assert_eq!(ports("two"), ["1", "2"]);
        assert_eq!(ports("spaced"), ["a", "b"]);
        assert_eq!(ports("opt"), ["a", "b"]);
        assert_eq!(find(LIBRARY, "inner"), None);
        assert_eq!(find(LIBRARY, "nothing"), None);
    }
}
