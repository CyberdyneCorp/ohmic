//! Commands that make and arrange vectors: `compose`, `reshape`, `settype`.

use ohmic_results::Quantity;

use super::vectors::real;
use super::{Done, Interpreter};
use crate::lexer::words;

/// Longest vector that `compose` makes.
const MAX_LENGTH: f64 = 1e8;

impl Interpreter<'_> {
    pub(super) fn array_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "compose" => self.compose(text),
            "reshape" => self.reshape(text),
            "settype" => self.set_type(text),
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
        let [mut start, mut stop, mut step, mut count] = [None; 4];
        let spaced = rest.replace(" =", "=").replace("= ", "=");
        for word in words(&spaced) {
            let (key, value) = word.split_once('=').ok_or(usage)?;
            let value = Some(self.number(value)?);
            match key {
                "start" => start = value,
                "stop" => stop = value,
                "step" => step = value,
                "lin" => count = value,
                _ => return Err(format!("`compose` with `{key}=` is not supported")),
            }
        }
        let (start, stop) = (start.unwrap_or(0.0), stop.ok_or(usage)?);
        let (step, count) = match (step, count) {
            (Some(step), None) if step != 0.0 => {
                (step, ((stop - start) / step + 1e-9).floor() + 1.0)
            }
            (None, Some(count)) if count >= 2.0 => ((stop - start) / (count - 1.0), count),
            _ => return Err(usage.to_owned()),
        };
        if !(1.0..=MAX_LENGTH).contains(&count) {
            return Err(format!("`{name}` would have {count} values"));
        }
        let values = (0..count as usize).map(|at| start + step * at as f64).collect();
        self.store(name, real(values))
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
            | "power" | "phase" | "decibel" | "res-sweep" => Quantity::Other,
            _ => return Err(format!("there is no type `{kind}` of vectors")),
        };
        for name in names {
            let missing = || format!("there is no vector `{name}`");
            let (plot, at) = self.plots.locate(name).ok_or_else(missing)?;
            self.plots.get_mut(plot).ok_or_else(missing)?.vectors[at].quantity = quantity;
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
