//! Reads `.tolerance`, and finds what it means in the netlist.

use ohmic_base::Diagnostic;
use ohmic_syntax::settings::{
    Line, Read, UNKNOWN_NAME, assignments, number, refuse, refuse_value, share, single,
};

use crate::pattern::Pattern;
use crate::{Inventory, Session};

/// `.tolerance name ... tol=1% [sigma=3]`
#[derive(Clone, Debug)]
pub(crate) struct Tolerance {
    pub(crate) names: Vec<Pattern>,
    /// The largest change as a share of the value.
    pub(crate) reach: f64,
    /// How many standard deviations that is. Without a number every value is as likely.
    pub(crate) sigma: Option<f64>,
}

pub(crate) fn tolerance(line: &Line<'_>) -> Read<Tolerance> {
    let (names, rest) = Pattern::leading(&line.command.args)?;
    let span = line.command.name.span;
    if names.is_empty() {
        return refuse("the names of parts are missing", span);
    }
    let (mut reach, mut sigma) = (None, None);
    for (key, values) in assignments(rest)? {
        let word = single(key, values)?;
        match key.text.as_str() {
            "tol" => match share(word).filter(|share| *share > 0.0 && *share < 1.0) {
                Some(share) => reach = Some(share),
                None => {
                    return refuse_value("`tol` is a share between 0 and 100 %", word.span);
                }
            },
            "sigma" => match number(word)? {
                count if count > 0.0 => sigma = Some(count),
                _ => return refuse_value("`sigma` must be above zero", word.span),
            },
            _ => return refuse("a tolerance has `tol` and perhaps `sigma`", key.span),
        }
    }
    match reach {
        Some(reach) => Ok(Tolerance { names, reach, sigma }),
        None => refuse("a tolerance needs `tol`, such as `tol=5%`", span),
    }
}

impl Tolerance {
    /// Why one of the names cannot have a tolerance, if so.
    pub(crate) fn problem(
        &self,
        name: &Pattern,
        found: &Inventory,
        session: &Session,
    ) -> Option<Diagnostic> {
        let text = &name.text;
        let message = if session.has_parameter(text) {
            let is_zero = found.parameters.get(text) == Some(&0.0);
            is_zero.then(|| format!("the parameter `{text}` is zero, and so is every share of it"))
        } else {
            let mut parts = found.parts.iter().filter(|part| name.fits(&part.name)).peekable();
            if parts.peek().is_none() {
                Some(format!("the netlist has no element or parameter `{text}`"))
            } else if parts.all(|part| part.value.is_none_or(|value| value == 0.0)) {
                Some(format!(
                    "`{text}` has no value that a tolerance could change; give the parameters of \
                     its model or subcircuit a random function such as `agauss`"
                ))
            } else {
                None
            }
        };
        message.map(|message| Diagnostic::error(UNKNOWN_NAME, message, name.span))
    }
}
