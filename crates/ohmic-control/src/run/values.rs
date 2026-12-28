//! The values that commands and `$` see.

use super::Interpreter;
use crate::expr::{Context, Expr, Parsed, Window, parse, parse_all};
use crate::number::echoed;
use crate::value::Vector;
use crate::variables::{Lookup, Setting};

impl Interpreter<'_> {
    /// Lets `work` use an expression context, and shows its warnings.
    pub(super) fn evaluate<T>(
        &mut self,
        work: impl FnOnce(&mut Context<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let degrees = matches!(self.variables.get("units"), Some(Setting::Text(unit)) if unit.starts_with('d'));
        let window = self.window(Window::Rectangular);
        let average_window = match self.variables.get("mtimeavgwindow") {
            None => Ok(None),
            Some(Setting::Number(time)) => Ok(Some(*time)),
            Some(_) => Err("`mtimeavgwindow` must be a time".to_owned()),
        };
        let simulator = &mut *self.simulator;
        let mut devices = |device: &str, quantity: &str| {
            if let Some(numbers) = simulator.written(device, quantity) {
                return Ok(Vector::real(numbers));
            }
            // Without `save`, ngspice keeps the last value only.
            let values = simulator.device(device, quantity)?;
            let last = values.last().copied().ok_or("there are no results yet")?;
            Ok(Vector::number(last))
        };
        let mut context = Context {
            plots: &self.plots,
            definitions: &self.definitions,
            devices: &mut devices,
            random: &mut self.random,
            degrees,
            window,
            average_window,
            warnings: Vec::new(),
            calls: 0,
            depth: 0,
        };
        let result = work(&mut context);
        for warning in context.warnings {
            self.console.warning(&warning);
        }
        self.warn_of_results();
        result
    }

    pub(super) fn value_of(&mut self, expr: &Expr) -> Result<Vector, String> {
        self.evaluate(|context| context.value(expr))
    }

    /// The value of one expression.
    pub(super) fn value(&mut self, text: &str) -> Result<Vector, String> {
        let expr = parse(text)?;
        self.value_of(&expr)
    }

    /// The value of an expression that must be one number.
    pub(super) fn number(&mut self, text: &str) -> Result<f64, String> {
        self.value(text)?.scalar().ok_or_else(|| format!("`{text}` is not one number"))
    }

    /// The vectors that a list of expressions names, named by their text.
    pub(super) fn vectors(&mut self, text: &str) -> Result<Vec<Vector>, String> {
        let mut vectors = Vec::new();
        for parsed in parse_all(text)? {
            vectors.append(&mut self.named(parsed)?);
        }
        if vectors.is_empty() {
            return Err("name at least one vector".to_owned());
        }
        Ok(vectors)
    }

    /// The vectors of one expression.
    pub(super) fn named(&mut self, parsed: Parsed) -> Result<Vec<Vector>, String> {
        let mut found = self.evaluate(|context| context.values(&parsed.expr))?;
        if let [only] = &mut found[..] {
            only.name = parsed.text;
            // What is computed belongs to the current plot, as in ngspice,
            // unless it needs the scale of another one.
            let scale = self.plots.current().scale().map_or(1, Vector::len);
            let computed = !matches!(parsed.expr, Expr::Name(_));
            if only.plot.is_none() || (computed && (only.len() == 1 || only.len() == scale)) {
                only.plot = Some(self.plots.current_index());
            }
        }
        Ok(found)
    }
}

impl Lookup for Interpreter<'_> {
    fn variable(&self, name: &str) -> Option<Vec<String>> {
        let plot = self.plots.current();
        let one = |text: &str| Some(vec![text.to_owned()]);
        let asked = name;
        let name = name.to_ascii_lowercase();
        match name.as_str() {
            "curplot" => return one(&plot.id),
            "inputdir" => {
                let deck = self.simulator.files().into_iter().next()?;
                let folder = deck.parent().filter(|folder| !folder.as_os_str().is_empty());
                return one(&folder.map_or(".".into(), |folder| folder.to_string_lossy()));
            }
            "curplottitle" => return one(&plot.title),
            "curplotname" => return one(&plot.kind),
            "curplotdate" => return one(&plot.date),
            "plots" => {
                let mut ids: Vec<String> =
                    self.plots.newest_first().map(|(_, plot)| plot.id.clone()).collect();
                ids.reverse();
                return Some(ids);
            }
            _ => {}
        }
        let setting = self.variables.get(&name).map(Setting::words);
        // As in ngspice, `$HOME` and the like come from the environment.
        setting.or_else(|| std::env::var(asked).ok().map(|value| vec![value]))
    }

    fn vector(&mut self, expression: &str) -> Result<String, String> {
        let digits = self.count("csnumprec").filter(|digits| *digits > 0).unwrap_or(6);
        let expression = expression.to_ascii_lowercase();
        let vector = self.value(&expression)?;
        let text = |value: f64| echoed(value, digits);
        let words: Vec<String> = vector.data.iter().map(|value| text(value.re)).collect();
        Ok(words.join(" "))
    }
}
