//! Computes the value of an expression.

use std::collections::BTreeMap;

use ohmic_session::Random;

use super::parse::Expr;
use super::spectrum::Window;
use super::{functions, operators};
use crate::plot::Plots;
use crate::value::Vector;

/// Deepest nesting of calls of user functions, which may call themselves.
const MAX_CALLS: usize = 30;

/// Deepest nesting of expressions, with those inside the functions they call.
const MAX_DEPTH: usize = 200;

/// A function made by `define`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Definition {
    pub(crate) parameters: Vec<String>,
    pub(crate) body: Expr,
    /// The body as written.
    pub(crate) text: String,
}

/// User functions by name and number of parameters.
pub(crate) type Definitions = BTreeMap<(String, usize), Definition>;

/// Reads `@device[parameter]`: the device, then the parameter.
type Devices<'a> = &'a mut dyn FnMut(&str, &str) -> Result<Vector, String>;

/// What an expression may refer to.
pub(crate) struct Context<'a> {
    pub(crate) plots: &'a Plots,
    pub(crate) definitions: &'a Definitions,
    pub(crate) devices: Devices<'a>,
    pub(crate) random: &'a mut Random,
    /// Whether angles are in degrees.
    pub(crate) degrees: bool,
    /// The window of `fft(x)`, or what is wrong with its name.
    pub(crate) window: Result<Window, String>,
    /// The time over which `mtimeavg(x)` averages, or what is wrong with it.
    pub(crate) average_window: Result<Option<f64>, String>,
    /// Remarks about the evaluation.
    pub(crate) warnings: Vec<String>,
    pub(crate) calls: usize,
    pub(crate) depth: usize,
}

impl Context<'_> {
    /// The scale that belongs to `x`.
    pub(super) fn scale(&self, x: &Vector) -> Result<Vec<f64>, String> {
        let plot = x.plot.and_then(|plot| self.plots.get(plot));
        let plot = plot.unwrap_or_else(|| self.plots.current());
        let scale = plot.scale().ok_or("there is no scale to compute with")?;
        if scale.len() != x.len() {
            let lengths = format!("{} values, but its scale has {}", x.len(), scale.len());
            return Err(format!("the vector has {lengths}"));
        }
        Ok(scale.data.reals())
    }

    pub(super) fn current_scale(&self) -> Result<Vec<f64>, String> {
        let scale = self.plots.current().scale();
        scale.map(|scale| scale.data.reals()).ok_or_else(|| "the plot has no scale".to_owned())
    }

    /// Evaluates to one vector.
    pub(crate) fn value(&mut self, expr: &Expr) -> Result<Vector, String> {
        self.evaluate(expr, &BTreeMap::new())
    }

    /// Evaluates to several vectors when the expression is a name such as `all`.
    pub(crate) fn values(&mut self, expr: &Expr) -> Result<Vec<Vector>, String> {
        if let Expr::Name(name) = expr
            && let Some(group) = self.plots.group(name)
        {
            return if group.is_empty() {
                Err(format!("there is no vector for `{name}`"))
            } else {
                Ok(group)
            };
        }
        Ok(vec![self.value(expr)?])
    }

    fn evaluate(
        &mut self,
        expr: &Expr,
        arguments: &BTreeMap<String, Vector>,
    ) -> Result<Vector, String> {
        if self.depth == MAX_DEPTH {
            return Err("the functions in this expression nest too deeply".to_owned());
        }
        self.depth += 1;
        let result = self.node(expr, arguments);
        self.depth -= 1;
        result
    }

    fn node(
        &mut self,
        expr: &Expr,
        arguments: &BTreeMap<String, Vector>,
    ) -> Result<Vector, String> {
        match expr {
            Expr::Number(value) => Ok(Vector::number(*value)),
            Expr::Name(name) => self.name(name, arguments),
            Expr::Call(name, given) => self.call(name, given, arguments),
            Expr::Negate(inner) => Ok(operators::negate(&self.evaluate(inner, arguments)?)),
            Expr::Not(inner) => Ok(operators::not(&self.evaluate(inner, arguments)?)),
            Expr::Binary(..) => self.chain(expr, arguments),
            Expr::Index(value, from, to) => {
                let value = self.evaluate(value, arguments)?;
                let from = self.evaluate(from, arguments)?;
                match to {
                    None => operators::index(&value, &from, &mut self.warnings),
                    Some(to) => {
                        let to = self.evaluate(to, arguments)?;
                        operators::range(&value, &from, &to, &mut self.warnings)
                    }
                }
            }
            Expr::Between(value, from, to) => {
                let value = self.evaluate(value, arguments)?;
                let from = self.evaluate(from, arguments)?;
                let to = to.as_ref().map(|to| self.evaluate(to, arguments)).transpose()?;
                let scale = self.scale(&value)?;
                operators::between(&value, &scale, &from, to.as_ref())
            }
            Expr::Choose(condition, yes, no) => {
                let condition = self.evaluate(condition, arguments)?;
                if condition.len() != 1 {
                    let message = "the condition before `?` must be one number";
                    return Err(message.to_owned());
                }
                self.evaluate(if condition.is_true() { yes } else { no }, arguments)
            }
        }
    }

    /// Operators group to the left, so a long sum is a deep tree. Going through
    /// it in a loop keeps it off the stack.
    fn chain(
        &mut self,
        expr: &Expr,
        arguments: &BTreeMap<String, Vector>,
    ) -> Result<Vector, String> {
        let mut first = expr;
        let mut rest = Vec::new();
        while let Expr::Binary(operator, a, b) = first {
            rest.push((*operator, b));
            first = a;
        }
        let mut value = self.evaluate(first, arguments)?;
        for (operator, b) in rest.into_iter().rev() {
            let b = self.evaluate(b, arguments)?;
            value = operators::binary(operator, &value, &b)?;
        }
        Ok(value)
    }

    fn name(&mut self, name: &str, arguments: &BTreeMap<String, Vector>) -> Result<Vector, String> {
        if let Some(value) = arguments.get(name) {
            return Ok(value.clone());
        }
        // In `define f(x) v(x)` the parameter stands for a node.
        if let Some(value) = name.split_once('(').and_then(|(function, inside)| {
            matches!(function, "v" | "i").then(|| arguments.get(inside.strip_suffix(')')?))?
        }) {
            return Ok(value.clone());
        }
        // `save` stores device quantities under their own name.
        if let Some(vector) = self.plots.find(name) {
            return Ok(vector);
        }
        if let Some((device, rest)) = name.strip_prefix('@').and_then(|name| name.split_once('['))
            && let Some(parameter) = rest.strip_suffix(']')
        {
            return (self.devices)(device, parameter);
        }
        Err(format!("there is no vector `{name}`"))
    }

    fn call(
        &mut self,
        name: &str,
        given: &[Expr],
        arguments: &BTreeMap<String, Vector>,
    ) -> Result<Vector, String> {
        // Some results are named like a call, such as `pole(1)`.
        if let Some(vector) = result_name(name, given).and_then(|name| self.plots.find(&name)) {
            return Ok(vector);
        }
        let values: Vec<Vector> = given
            .iter()
            .map(|argument| self.evaluate(argument, arguments))
            .collect::<Result<_, _>>()?;
        if let Some(definition) = self.definitions.get(&(name.to_owned(), values.len())) {
            if self.calls == MAX_CALLS {
                return Err(format!("`{name}` calls itself without end"));
            }
            self.calls += 1;
            let arguments = definition.parameters.iter().cloned().zip(values).collect();
            let result = self.evaluate(&definition.body, &arguments);
            self.calls -= 1;
            return result;
        }
        match &values[..] {
            [value] => functions::call(name, value, self),
            [a, b] => larger_or_smaller(name, a, b),
            _ => None,
        }
        .unwrap_or_else(|| Err(self.unknown_function(name, values.len())))
    }

    fn unknown_function(&self, name: &str, count: usize) -> String {
        let known = |function: &(String, usize)| function.0 == name;
        if self.definitions.keys().any(known) {
            return format!("`{name}` does not take {count} values");
        }
        // `out(1)` may be meant as an index.
        if self.plots.find(name).is_some() {
            return format!("`{name}` is a vector; its values are written `{name}[index]`");
        }
        format!("there is no function `{name}` of {count} values")
    }
}

/// The text of `name(1)` or `name(v(out))`, which an analysis may have given to a result.
fn result_name(name: &str, given: &[Expr]) -> Option<String> {
    match given {
        [Expr::Number(value)] => Some(format!("{name}({value})")),
        [Expr::Name(inner)] => Some(format!("{name}({inner})")),
        _ => None,
    }
}

/// `max(a,b)` and `min(a,b)`, element by element.
fn larger_or_smaller(name: &str, a: &Vector, b: &Vector) -> Option<Result<Vector, String>> {
    use super::parse::Operator::{Greater, Less};
    let operator = match name {
        "max" => Greater,
        "min" => Less,
        _ => return None,
    };
    let chosen = operators::binary(operator, a, b).map(|wins| {
        let mut result = wins.clone();
        for (at, first) in wins.data.reals().into_iter().enumerate() {
            let source = if first != 0.0 { a } else { b };
            result.data.set(at, source.data.extended(at), source.data.is_complex());
        }
        result
    });
    Some(chosen)
}
