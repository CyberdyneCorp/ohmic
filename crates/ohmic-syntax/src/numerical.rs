//! `.model` statements that describe a device physically, in the format of CIDER.
//!
//! Each line of such a statement after the first is a card of its own, with its own
//! parameters. A second `+` continues the card before it.

use ohmic_base::Diagnostic;

use crate::card::Card;
use crate::scan::Scanner;
use crate::statement::{Arg, Group, Value};

/// The types of models that have cards.
const KINDS: [&str; 3] = ["numd", "nbjt", "numos"];
/// The cards that are comments.
const COMMENTS: [&str; 4] = ["*", "$", "#", "comment"];
/// The card after which nothing is read.
const END: &str = "end";

/// The arguments of a `.model` statement whose type has cards: the name, the type and what
/// follows them as values, then a group for each card with the name of the card. `None`
/// for any other statement.
pub(crate) fn model(card: &Card, start: usize) -> Option<Result<Vec<Arg>, Diagnostic>> {
    let mut scanner = Scanner::new(card, start);
    scanner.word()?;
    let kind = scanner.word()?;
    KINDS.contains(&kind.text.as_str()).then(|| cards(card, start))
}

fn cards(card: &Card, start: usize) -> Result<Vec<Arg>, Diagnostic> {
    let mut args: Vec<Arg> = Vec::new();
    for (index, line) in card.lines().enumerate() {
        let line = line.start.max(start)..line.end;
        let text = &card.text()[line.clone()];
        let continued = text.strip_prefix('+').map(str::trim_start);
        let begin = line.end - continued.unwrap_or(text).len();
        let first = card.text()[begin..line.end].split_whitespace().next().unwrap_or_default();
        let first = first.to_ascii_lowercase();
        if COMMENTS.iter().any(|comment| first == *comment) || first.starts_with(['*', '$', '#']) {
            continue;
        }
        if first == END {
            break;
        }
        let values = values(card, begin..line.end)?;
        match args.last_mut() {
            Some(Arg::Group(group)) if continued.is_some() => group.args.extend(values),
            _ if index == 0 || continued.is_some() => args.extend(values),
            _ => args.extend(group(card, values, begin..line.end)),
        }
    }
    Ok(args)
}

/// One card, unless the line is empty.
fn group(card: &Card, mut values: Vec<Arg>, line: std::ops::Range<usize>) -> Option<Arg> {
    let Some(Arg::Value(Value::Word(_))) = values.first() else {
        // Text or an expression in the place of the name. The compiler reports it.
        return (!values.is_empty()).then(|| {
            Arg::Group(Box::new(Group { name: None, args: values, span: card.span(line) }))
        });
    };
    let Arg::Value(Value::Word(name)) = values.remove(0) else { return None };
    Some(Arg::Group(Box::new(Group { name: Some(name), args: values, span: card.span(line) })))
}

/// The values on a line. Parentheses, commas and equal signs only separate them.
fn values(card: &Card, line: std::ops::Range<usize>) -> Result<Vec<Arg>, Diagnostic> {
    let mut scanner = Scanner::new(card, line.start);
    let mut found = Vec::new();
    while scanner.position() < line.end && !scanner.at_end() {
        if ['(', ')', ',', '='].into_iter().any(|separator| scanner.take(separator)) {
            continue;
        }
        let value = scanner.value()?;
        found.push(Arg::Value(value));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use ohmic_base::{Dialect, SourceId};

    use super::*;
    use crate::card::split_cards;

    /// The words of each card, with the name first.
    fn read(text: &str) -> Vec<Vec<String>> {
        let cards = split_cards(SourceId(0), text, false, Dialect::Ngspice).cards;
        let args = model(&cards[0], ".model".len()).unwrap().unwrap();
        let word = |value: &Value| match value {
            Value::Word(word) => word.text.clone(),
            Value::Text(text, _) => format!("\"{text}\""),
            Value::Expr(_) => "{}".to_owned(),
        };
        let mut found = vec![Vec::new()];
        for arg in &args {
            match arg {
                Arg::Value(value) => found[0].push(word(value)),
                Arg::Group(group) => {
                    let Group { name, args, .. } = &**group;
                    let name: Vec<String> = name.iter().map(|name| name.text.clone()).collect();
                    let values = args.iter().map(|arg| match arg {
                        Arg::Value(value) => word(value),
                        _ => unreachable!(),
                    });
                    found.push(name.into_iter().chain(values).collect());
                }
                _ => unreachable!(),
            }
        }
        found
    }

    #[test]
    fn every_line_is_a_card() {
        let text = ".MODEL m NUMD level=1\n\
                    + ******* a (comment = here\n\
                    + Models SRH ^aval\n\
                    +\n\
                    + material (num = 1, silicon) nc=3.0e19cm^-3\n\
                    + + tn={t} ic.file=\"A b\"\n\
                    + comment nothing\n\
                    + end\n\
                    + nonsense";
        let expected: [&[&str]; 3] = [
            &["m", "numd", "level", "1"],
            &["models", "srh", "^aval"],
            &[
                "material",
                "num",
                "1",
                "silicon",
                "nc",
                "3.0e19cm^-3",
                "tn",
                "{}",
                "ic.file",
                "\"A b\"",
            ],
        ];
        assert_eq!(read(text), expected);
    }

    #[test]
    fn other_models_are_left_alone() {
        let cards = split_cards(SourceId(0), ".model numd d is=1f", false, Dialect::Ngspice).cards;
        assert!(model(&cards[0], ".model".len()).is_none());
    }
}
