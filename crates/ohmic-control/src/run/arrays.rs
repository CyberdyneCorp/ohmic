//! Commands that make and arrange vectors: `compose`, `reshape`,
//! `transpose`, `settype`.

use std::sync::Arc;

use ohmic_results::Quantity;

use super::vectors::real;
use super::{Done, Interpreter};
use crate::lexer::words;

/// Longest vector that `compose` makes.
const MAX_LENGTH: f64 = 1e8;

/// What `compose` can be told.
const PARTS: [&str; 13] = [
    "start", "stop", "step", "lin", "log", "dec", "oct", "center", "span", "gauss", "unif", "mean",
    "sd",
];

impl Interpreter<'_> {
    pub(super) fn array_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "compose" => self.compose(text),
            "reshape" => self.reshape(text),
            "transpose" => self.transpose(text),
            "settype" => self.set_type(text),
            "deftype" => self.define_type(text),
            "setscale" => self.set_scale(text),
            _ => return None,
        })
    }

    /// `compose name values 1 2 3` or `compose name start=0 stop=1 step=0.1`.
    fn compose(&mut self, text: &str) -> Done {
        let usage = "expected `compose name values ...` or `compose name start= stop= step=`";
        let (name, rest) = text.split_once(char::is_whitespace).ok_or(usage)?;
        let rest = rest.trim();
        if let Some(list) = rest.strip_prefix("values") {
            let values: Result<Vec<f64>, String> =
                words(list).iter().map(|word| self.number(word)).collect();
            let values = values?;
            if values.is_empty() {
                return Err(usage.to_owned());
            }
            return self.store(name, real(values));
        }
        let spaced = rest.replace(" =", "=").replace("= ", "=");
        let mut given = Vec::new();
        for word in words(&spaced) {
            let (key, value) = word.split_once('=').ok_or(usage)?;
            if !PARTS.contains(&key) {
                return Err(format!("`compose` with `{key}=` is not supported"));
            }
            given.push((key.to_owned(), self.number(value)?));
        }
        let part = |name: &str| given.iter().find(|(key, _)| key == name).map(|(_, value)| *value);
        if let Some(count) = part("gauss").or(part("unif")) {
            let count = length(name, count)?;
            let mean = part("mean").unwrap_or(0.0);
            let values: Vec<f64> = if part("gauss").is_some() {
                let deviation = part("sd").ok_or("`compose` with `gauss=` needs `sd=`")?;
                (0..count).map(|_| deviation.mul_add(self.random.gaussian(), mean)).collect()
            } else {
                let span = part("span").ok_or("`compose` with `unif=` needs `span=`")?;
                (0..count).map(|_| span.mul_add(self.random.uniform() - 0.5, mean)).collect()
            };
            return self.store(name, real(values));
        }
        // The distance of the ends, where a step and a number of values give it.
        let reach = part("step").zip(part("lin")).map(|(step, count)| step * (count.floor() - 1.0));
        let (start, stop) = match (part("center"), part("span"), part("start"), part("stop")) {
            (Some(center), Some(span), ..) => (center - span / 2.0, center + span / 2.0),
            (.., Some(start), None) => (start, start + reach.ok_or(usage)?),
            (.., None, None) => (0.0, reach.ok_or(usage)?),
            (.., None, Some(stop)) => (reach.map_or(0.0, |reach| stop - reach), stop),
            (.., Some(start), Some(stop)) => (start, stop),
        };
        let both_ends =
            part("center").is_some() || part("start").is_some() && part("stop").is_some();
        if reach.is_some() && both_ends {
            self.warn("`step=` has no effect beside `lin=` and both ends");
        }
        let values = spaced_values(name, start, stop, &part)?.ok_or(usage)?;
        self.store(name, real(values))
    }

    /// `transpose vector ...`: swaps the last two dimensions.
    fn transpose(&mut self, text: &str) -> Done {
        for name in words(text) {
            let missing = || format!("there is no vector `{name}`");
            let (plot, at) = self.plots.locate(&name).ok_or_else(missing)?;
            let vector = &mut self.plots.get_mut(plot).ok_or_else(missing)?.vectors[at];
            let &[.., rows, columns] = &vector.dims[..] else {
                return Err(format!("`{name}` has only one dimension"));
            };
            let block = rows * columns;
            let from = |to: usize| {
                let (start, inside) = (to - to % block, to % block);
                start + (inside % rows) * columns + inside / rows
            };
            vector.data = vector.data.pick((0..vector.len()).map(from));
            let last = vector.dims.len() - 1;
            vector.dims.swap(last - 1, last);
        }
        Ok(())
    }

    /// `reshape a b [2][3]` or `reshape a [2,3]`.
    fn reshape(&mut self, text: &str) -> Done {
        let at = text.find('[').ok_or("expected `reshape vector ... [length][length]`")?;
        let (names, dims) = text.split_at(at);
        let dims: Option<Vec<usize>> = dims
            .split(['[', ']', ','])
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(|text| text.parse().ok())
            .collect();
        let dims = dims.ok_or("the lengths must be whole numbers")?;
        let product = dims.iter().try_fold(1_usize, |all, length| all.checked_mul(*length));
        for name in words(names) {
            let missing = || format!("there is no vector `{name}`");
            let (plot, at) = self.plots.locate(&name).ok_or_else(missing)?;
            let plot = self.plots.get_mut(plot).ok_or_else(missing)?;
            let vector = &mut plot.vectors[at];
            if product != Some(vector.len()) {
                let length = vector.len();
                return Err(format!("`{name}` has {length} values, which do not fill the shape"));
            }
            vector.dims.clone_from(&dims);
        }
        Ok(())
    }

    /// `deftype v name unit`: a type for `settype`. The unit would label the axis of a drawing.
    fn define_type(&mut self, text: &str) -> Done {
        match &words(text)[..] {
            [kind, name, _] if kind == "v" => {
                self.types.push(name.clone());
                Ok(())
            }
            [kind, _, _, ..] if kind == "p" => {
                Err("`deftype p` is not supported: plots have the names of their analyses"
                    .to_owned())
            }
            _ => Err("expected `deftype v name unit`".to_owned()),
        }
    }

    fn set_type(&mut self, text: &str) -> Done {
        let words = words(text);
        let (kind, names) = words.split_first().ok_or("expected `settype type vector ...`")?;
        let quantity = match kind.as_str() {
            "time" => Quantity::Time,
            "frequency" => Quantity::Frequency,
            "voltage" => Quantity::Voltage,
            "current" => Quantity::Current,
            "temperature" | "temp-sweep" => Quantity::Temperature,
            "voltage-density" | "current-density" => Quantity::NoiseDensity,
            // Units that only label the axis of a plot.
            "notype" | "charge" | "capacitance" | "inductance" | "impedance" | "admittance"
            | "power" | "phase" | "decibel" | "res-sweep" | "s-param" | "pole" | "zero" => {
                Quantity::Other
            }
            _ if self.types.contains(kind) => Quantity::Other,
            _ => return Err(format!("there is no type `{kind}` of vectors")),
        };
        let has_own = matches!(quantity, Quantity::Other) && kind != "notype";
        let own: Option<Arc<str>> = has_own.then(|| kind.as_str().into());
        for name in names {
            let missing = || format!("there is no vector `{name}`");
            let places = match self.plots.group(name) {
                Some(group) => group
                    .iter()
                    .filter_map(|one| {
                        Some((one.plot?, self.plots.get(one.plot?)?.position(&one.name)?))
                    })
                    .collect(),
                None => vec![self.plots.locate(name).ok_or_else(missing)?],
            };
            for (plot, at) in places {
                let vector = &mut self.plots.get_mut(plot).ok_or_else(missing)?.vectors[at];
                vector.quantity = quantity;
                vector.kind = own.clone();
            }
        }
        Ok(())
    }

    fn set_scale(&mut self, text: &str) -> Done {
        if text.is_empty() {
            let scale = self.plots.current().scale();
            let line = scale.map_or("there is no scale\n".to_owned(), |scale| {
                crate::print::described(scale, true)
            });
            self.print(&line);
            return Ok(());
        }
        let plot = self.plots.current_mut().ok_or("there is no plot")?;
        let position = plot.position(text);
        plot.scale = Some(position.ok_or_else(|| format!("there is no vector `{text}` here"))?);
        Ok(())
    }
}

/// Checks how many values `compose` shall make.
fn length(name: &str, count: f64) -> Result<usize, String> {
    if (1.0..=MAX_LENGTH).contains(&count) {
        Ok(count as usize)
    } else {
        Err(format!("`{name}` would have {count} values"))
    }
}

/// Values from `start` to `stop`: by `step=`, `lin=` or `log=` of them, or
/// `dec=` or `oct=` in every decade or octave. `None` when nothing says how many.
fn spaced_values(
    name: &str,
    start: f64,
    stop: f64,
    part: &dyn Fn(&str) -> Option<f64>,
) -> Result<Option<Vec<f64>>, String> {
    let linear = |step: f64, count: f64| -> Result<Option<Vec<f64>>, String> {
        let count = length(name, count)?;
        Ok(Some((0..count).map(|at| start + step * at as f64).collect()))
    };
    if let Some(count) = part("lin").filter(|count| *count >= 2.0) {
        return linear((stop - start) / (count.floor() - 1.0), count);
    }
    if let Some(step) = part("step").filter(|step| *step != 0.0) {
        return linear(step, ((stop - start) / step + 1e-9).floor() + 1.0);
    }
    let ratio = stop / start;
    let count = match (part("log"), part("dec"), part("oct")) {
        (Some(count), ..) => count.floor(),
        (_, Some(density), _) => (density * ratio.log10().abs() + 1e-9).floor() + 1.0,
        (.., Some(density)) => (density * ratio.log2().abs() + 1e-9).floor() + 1.0,
        _ => return Ok(None),
    };
    if !(start > 0.0 && stop > 0.0) {
        return Err("a logarithmic scale needs `start` and `stop` above zero".to_owned());
    }
    let factor = match (part("dec"), part("oct")) {
        _ if part("log").is_some() => ratio.powf(1.0 / (count - 1.0).max(1.0)),
        (Some(density), _) => 10_f64.powf(ratio.log10().signum() / density),
        (_, Some(density)) => 2_f64.powf(ratio.log2().signum() / density),
        _ => return Ok(None),
    };
    let count = length(name, count)?;
    Ok(Some((0..count).map(|at| start * factor.powf(at as f64)).collect()))
}
