//! Sources with a transfer function: `laplace` and `pole`.
//!
//! `PSpice` writes `laplace {input} = {function of s}`, `LTspice` puts
//! `laplace=function` after the controls or the expression, and HSPICE lists
//! coefficients, or poles and zeros, after the controls.

use std::f64::consts::TAU;
use std::sync::Arc;

use ohmic_base::rational::RationalError;
use ohmic_base::{Dialect, Rational, Span};
use ohmic_syntax::{Expr, TransferFunction, Value, Word};

use super::Parts;
use crate::code;
use crate::elaborate::Elaborator;

/// What a source with a transfer function reads, and the function.
pub(super) type Filtered = (Arc<Expr>, Transfer);

/// A function of `s`, and how much later the output comes.
#[derive(Clone, Debug)]
pub(super) struct Transfer {
    pub(super) ratio: Arc<Rational>,
    pub(super) delay: f64,
}

/// How finely `LTspice` samples the function, and what HSPICE says instead.
/// Here the function is solved as differential equations.
const SAMPLING: [&str; 7] = ["window", "nfft", "mtol", "delf", "delta", "maxf", "level"];

impl Elaborator {
    /// The function given as `laplace=function` in `LTspice`. The outer `None`
    /// is an error that was reported.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn assigned_function(&mut self, parts: &mut Parts<'_>) -> Option<Option<Transfer>> {
        if self.scopes.dialect != Dialect::Ltspice {
            return Some(None);
        }
        let Some((key, values)) = self.take(parts, &["laplace"]) else { return Some(None) };
        let [Value::Expr(function)] = values else {
            let message = "`laplace` needs a function of `s`";
            self.scopes.error(code::BAD_VALUE, message, key.name.span);
            return None;
        };
        self.ignore_sampling(parts);
        self.function_of_s(parts, function).map(Some)
    }

    /// `laplace {input} = {function}`, or a form of HSPICE. The inner `None`
    /// stands for a source of another kind.
    #[allow(clippy::option_option, reason = "the outer level is an error that was reported")]
    pub(super) fn filter_form(&mut self, parts: &mut Parts<'_>) -> Option<Option<Filtered>> {
        let is_hspice = self.scopes.dialect == Dialect::Hspice;
        let form = parts.args.positional.word(0);
        let is_listed = form == Some("laplace") || form == Some("pole") && has_slash(parts);
        if form == Some("laplace") && matches!(parts.args.positional.peek(1), Some(Value::Expr(_)))
        {
            return self.transform(parts).map(Some);
        }
        if is_hspice && is_listed {
            return self.listed_function(parts).map(Some);
        }
        if form == Some("laplace") {
            let message = "`laplace` needs an input and a function of `s`, both in braces";
            self.scopes.error(code::BAD_VALUE, message, parts.span);
            return None;
        }
        Some(None)
    }

    /// `laplace {input} = {function}`.
    fn transform(&mut self, parts: &mut Parts<'_>) -> Option<Filtered> {
        parts.args.positional.next();
        let input = self.next(parts)?;
        let function = self.next(parts)?;
        let (Value::Expr(input), Value::Expr(function)) = (input, &function) else {
            let message = "`laplace` needs a function of `s` in braces after its input";
            self.scopes.error(code::BAD_VALUE, message, function.span());
            return None;
        };
        Some((input, self.function_of_s(parts, function)?))
    }

    fn function_of_s(&mut self, parts: &Parts<'_>, expr: &Expr) -> Option<Transfer> {
        let TransferFunction { ratio, delay } = self.scopes.transfer_function(parts.scope, expr)?;
        if !(delay >= 0.0 && delay.is_finite()) {
            let message = format!("the output would come {} s before the input", -delay);
            self.scopes.error(code::BAD_VALUE, message, expr.span());
            return None;
        }
        Some(Transfer { ratio: self.proper(ratio, expr.span())?, delay })
    }

    /// Refuses a function that grows without limit, as a derivative does.
    fn proper(&mut self, function: Rational, span: Span) -> Option<Arc<Rational>> {
        let (above, below) = function.degrees();
        if above > below {
            let message = format!(
                "this function of `s` is not proper: its numerator has degree {above} and its \
                 denominator only {below}"
            );
            self.scopes.error(code::BAD_VALUE, message, span);
            return None;
        }
        self.states += below;
        Some(Arc::new(function))
    }

    /// `laplace in+ in- k0 k1 ... / d0 d1 ...` or
    /// `pole in+ in- a az1 fz1 ... / b ap1 fp1 ...`.
    fn listed_function(&mut self, parts: &mut Parts<'_>) -> Option<Filtered> {
        let by_poles = parts.args.positional.word(0) == Some("pole");
        parts.args.positional.next();
        let first = self.next_word(parts)?;
        let second = self.next_word(parts)?;
        let input = Expr::voltage(&first.text, &second.text, first.span);
        self.ignore_sampling(parts);
        let scale = match self.take(parts, &["scale"]) {
            Some((_, [value])) => self.scopes.number(parts.scope, value)?,
            _ => 1.0,
        };
        let [numerator, denominator] = self.lists_around_slash(parts)?;
        let read = if by_poles { product_of_roots } else { Rational::polynomial };
        let count_is_fine = |list: &[f64]| !list.is_empty() && (!by_poles || list.len() % 2 == 1);
        if ![&numerator, &denominator].into_iter().all(|list| count_is_fine(list)) {
            let message = if by_poles {
                "`pole` needs a factor and pairs of numbers for the zeros, a `/`, and the same \
                 for the poles"
            } else {
                "`laplace` needs coefficients on both sides of a `/`"
            };
            self.scopes.error(code::INCOMPLETE_ELEMENT, message, parts.span);
            return None;
        }
        let function = Rational::constant(scale).and_then(|scale| {
            scale.multiply(&read(&numerator)?)?.multiply(&read(&denominator)?.invert()?)
        });
        match function {
            Ok(function) => {
                let ratio = self.proper(function, parts.span)?;
                Some((Arc::new(input), Transfer { ratio, delay: 0.0 }))
            }
            Err(error) => {
                let message = format!("this transfer function cannot be used: {error}");
                self.scopes.error(code::BAD_VALUE, message, parts.span);
                None
            }
        }
    }

    /// The remaining arguments as numbers before and after a `/`, which may
    /// touch them.
    fn lists_around_slash(&mut self, parts: &mut Parts<'_>) -> Option<[Vec<f64>; 2]> {
        let mut lists = [Vec::new(), Vec::new()];
        let mut side = 0;
        for value in std::mem::take(&mut parts.args.positional) {
            let Value::Word(word) = value else {
                lists[side].push(self.scopes.number(parts.scope, &value)?);
                continue;
            };
            for (index, text) in word.text.split('/').enumerate() {
                if index > 0 {
                    side += 1;
                }
                if side > 1 {
                    let message = "a transfer function has only one `/`";
                    self.scopes.error(code::BAD_VALUE, message, word.span);
                    return None;
                }
                if !text.is_empty() {
                    let part = Value::Word(Word { text: text.to_owned(), span: word.span });
                    lists[side].push(self.scopes.number(parts.scope, &part)?);
                }
            }
        }
        Some(lists)
    }

    pub(super) fn ignore_sampling(&mut self, parts: &mut Parts<'_>) {
        while let Some((key, _)) = self.take(parts, &SAMPLING) {
            let name = &key.name.text;
            let message = format!("`{name}` has no effect: the response is not sampled");
            self.scopes.warn(code::INFORMATION_IGNORED, message, key.name.span);
        }
    }
}

fn has_slash(parts: &Parts<'_>) -> bool {
    let is_slash = |value: &Value| matches!(value, Value::Word(word) if word.text.contains('/'));
    parts.args.positional.iter().any(is_slash)
}

/// `a (s + a1) (s + a2 + j 2 pi f2) (s + a2 - j 2 pi f2) ...` from `a`, `a1`, 0,
/// `a2`, `f2` and so on. A root with a frequency stands for two.
fn product_of_roots(list: &[f64]) -> Result<Rational, RationalError> {
    let (gain, roots) = list.split_first().unwrap_or((&1.0, &[]));
    let mut result = Rational::constant(*gain)?;
    for &[real, frequency] in roots.as_chunks().0 {
        let turn = TAU * frequency;
        let factor = if frequency == 0.0 {
            Rational::polynomial(&[real, 1.0])
        } else {
            Rational::polynomial(&[real * real + turn * turn, 2.0 * real, 1.0])
        };
        result = result.multiply(&factor?)?;
    }
    Ok(result)
}
