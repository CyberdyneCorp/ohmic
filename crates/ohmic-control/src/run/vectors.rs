//! Commands about vectors and plots: `let`, `print`, `setplot`.

use std::fmt::Write;

use num_complex::Complex64;
use ohmic_results::Quantity;

use super::{Done, Interpreter};
use crate::expr::parse_all;
use crate::lexer::words;
use crate::number::scientific;
use crate::plot::{Plot, stored_name};
use crate::print::{self, Page};
use crate::value::{Data, Vector};
use crate::variables::Setting;

impl Interpreter<'_> {
    pub(super) fn vector_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "let" if !text.is_empty() => self.assign_vector(text),
            "let" | "display" => self.display(text),
            "unlet" => self.unlet(text),
            "diff" => self.compare_plots(text),
            "remzerovec" => self.remove_empty(),
            "print" => self.print_vectors(text),
            "setplot" => self.set_plot(text),
            "destroy" => self.destroy(text),
            _ => return None,
        })
    }

    /// `let name = expression` and `let name[index] = expression`.
    fn assign_vector(&mut self, text: &str) -> Done {
        let (target, expression) =
            text.split_once('=').ok_or("expected `let name = expression`")?;
        let target = target.trim();
        let value = self.value(expression)?;
        let (name, indices) = match target.find('[') {
            // `@m1[gm]` is a name, not a value of a vector.
            Some(at) if !target.starts_with('@') => target.split_at(at),
            _ => (target, ""),
        };
        let name = name.trim_end();
        // Between the parentheses stands the name of a node, which may hold any character.
        let is_output = ["v(", "i("].iter().any(|start| name.starts_with(start))
            && name.find(')') == Some(name.len() - 1);
        let is_allowed = |c: char| allowed_in_name(c) || (is_output && !c.is_whitespace());
        if name.is_empty() || !name.chars().all(is_allowed) {
            return Err(format!("`{name}` cannot be the name of a vector"));
        }
        if indices.is_empty() {
            self.store(name, value)
        } else {
            self.replace(name, indices, value)
        }
    }

    /// Puts a vector into the current plot, or over the one that `name` finds.
    pub(super) fn store(&mut self, name: &str, value: Vector) -> Done {
        let found = self.plots.locate(name);
        let (plot, name) = match (found, name.split_once('.')) {
            (Some((plot, _)), _) => (plot, name),
            // `tran1.x` makes a vector in that plot.
            (None, Some((id, rest))) => match self.plots.named(id) {
                Some(plot) => (plot, rest),
                None => (self.plots.current_index(), name),
            },
            (None, None) => (self.plots.current_index(), name),
        };
        let plot = self.plots.get_mut(plot).ok_or("the plot is gone")?;
        match found {
            Some((_, at)) => {
                let name = plot.vectors[at].name.clone();
                plot.vectors[at] = Vector { name, plot: None, ..value };
            }
            None => {
                plot.vectors.push(Vector { name: stored_name(name), plot: None, ..value });
                // The first vector of a new plot becomes its scale.
                plot.scale = plot.scale.or(Some(0));
            }
        }
        Ok(())
    }

    /// Replaces some values of a vector that exists.
    fn replace(&mut self, name: &str, indices: &str, value: Vector) -> Done {
        let (plot, at) = self
            .plots
            .locate(name)
            .ok_or_else(|| format!("there is no vector `{name}` whose values could change"))?;
        let ranges = self.ranges(indices)?;
        let vector = self
            .plots
            .get_mut(plot)
            .and_then(|plot| plot.vectors.get_mut(at))
            .ok_or("the vector is gone")?;
        let positions = positions(vector, &ranges)?;
        if positions.len() != value.len() {
            let (places, given) = (positions.len(), value.len());
            return Err(format!("{given} values do not fit {places} places of `{name}`"));
        }
        if value.data.is_complex() && !vector.data.is_complex() {
            return Err(format!("`{name}` holds real numbers, but the new value is complex"));
        }
        for (index, position) in positions.into_iter().enumerate() {
            vector.data.set(position, value.data.extended(index), false);
        }
        Ok(())
    }

    /// Reads `[1][2:4]` or `[1,2:4]`: the first and last index of each dimension.
    pub(super) fn ranges(&mut self, text: &str) -> Result<Vec<(usize, usize)>, String> {
        let mut ranges = Vec::new();
        let mut rest = text.trim();
        while !rest.is_empty() {
            let inside = rest.strip_prefix('[').and_then(|rest| rest.split_once(']'));
            let (inside, after) =
                inside.ok_or_else(|| format!("expected `[index]` in `{text}`"))?;
            let mut index = |text: &str| -> Result<usize, String> {
                let value = (self.number(text)? + 0.5).floor();
                if (0.0..1e15).contains(&value) {
                    Ok(value as usize)
                } else {
                    Err(format!("`{}` is not an index", text.trim()))
                }
            };
            for dimension in inside.split(',') {
                let (from, to) = dimension.split_once(':').unwrap_or((dimension, dimension));
                ranges.push((index(from)?, index(to)?));
            }
            rest = after.trim_start();
        }
        Ok(ranges)
    }

    fn display(&mut self, text: &str) -> Done {
        let out = if text.is_empty() {
            print::listing(self.plots.current(), !self.is_set("nosort"))
        } else {
            let scale = self.plots.current().scale().map(|scale| scale.name.clone());
            let vectors = self.vectors(text)?;
            let is_scale = |vector: &Vector| scale.as_ref() == Some(&vector.name);
            vectors.iter().map(|vector| print::described(vector, is_scale(vector))).collect()
        };
        self.print(&out);
        Ok(())
    }

    fn unlet(&mut self, text: &str) -> Done {
        for name in words(text) {
            if name == "all" {
                self.remove_all();
                continue;
            }
            let missing = || format!("there is no vector `{name}` to remove");
            let (plot, at) = self.plots.locate(&name).ok_or_else(missing)?;
            let plot = self.plots.get_mut(plot).ok_or_else(missing)?;
            if plot.scale == Some(at) {
                self.warn(&format!("`{name}` is the scale of the plot and stays"));
                continue;
            }
            plot.vectors.remove(at);
            plot.scale = plot.scale.map(|scale| if scale > at { scale - 1 } else { scale });
        }
        Ok(())
    }

    /// `unlet all`: leaves only the scale of the current plot. Nothing happens in ngspice.
    fn remove_all(&mut self) {
        if let Some(plot) = self.plots.current_mut() {
            let scale = plot.scale.and_then(|at| plot.vectors.get(at).cloned());
            plot.scale = scale.is_some().then_some(0);
            plot.vectors = scale.into_iter().collect();
        }
    }

    /// `diff plot plot vector ...`: shows where the vectors of two plots differ.
    fn compare_plots(&mut self, text: &str) -> Done {
        let words = words(text);
        let [first, second, names @ ..] = &words[..] else {
            return Err("expected `diff plot plot vector ...`".to_owned());
        };
        let limit = |name: &str, usual: f64| match self.variables.get(name) {
            Some(Setting::Number(value)) => *value,
            _ => usual,
        };
        let (share, volts, other) =
            (limit("diff_reltol", 1e-3), limit("diff_vntol", 1e-6), limit("diff_abstol", 1e-12));
        let plot = |id: &str| {
            let found = self.plots.newest_first().find(|(_, plot)| plot.id == id);
            found.map(|(_, plot)| plot).ok_or_else(|| format!("there is no plot `{id}`"))
        };
        let (a, b) = (plot(first)?, plot(second)?);
        let is_wanted = |vector: &&Vector| {
            names.is_empty() || names.iter().any(|n| stored_name(n) == vector.name)
        };
        let mut shown = String::new();
        for (from, other, id) in [(a, b, second), (b, a, first)] {
            let missing = from.vectors.iter().filter(is_wanted);
            for vector in missing.filter(|vector| other.position(&vector.name).is_none()) {
                let _ = writeln!(shown, "{} of {} is not in {id}", vector.name, from.id);
            }
        }
        for x in a.vectors.iter().filter(is_wanted) {
            let Some(at) = b.position(&x.name) else { continue };
            let y = &b.vectors[at];
            if x.len() != y.len() {
                let (n, m) = (x.len(), y.len());
                let _ = writeln!(shown, "{}: {n} values in {first}, {m} in {second}", x.name);
            }
            let floor = if x.quantity == Quantity::Voltage { volts } else { other };
            for (row, (p, q)) in x.data.iter().zip(y.data.iter()).enumerate() {
                if (p - q).norm() > share * p.norm().max(q.norm()) + floor {
                    let (p, q) = (complex_text(p), complex_text(q));
                    let name = &x.name;
                    let _ = writeln!(
                        shown,
                        "{first}.{name}[{row}] = {p}    {second}.{name}[{row}] = {q}"
                    );
                }
            }
        }
        self.print(&shown);
        Ok(())
    }

    /// `remzerovec`: removes the vectors of the current plot that have no values.
    fn remove_empty(&mut self) -> Done {
        if let Some(plot) = self.plots.current_mut() {
            let scale = plot.scale().map(|scale| scale.name.clone());
            plot.vectors.retain(|vector| vector.len() > 0);
            plot.scale = scale.and_then(|name| plot.position(&name));
        }
        Ok(())
    }

    pub(super) fn page(&self) -> Page {
        let page = Page::default();
        Page {
            width: self.count("width").unwrap_or(page.width),
            height: self.count("height").unwrap_or(page.height),
            digits: self.count("numdgt").filter(|n| (1..=16).contains(n)).unwrap_or(page.digits),
            endless: self.is_set("nobreak"),
            no_scale: self.is_set("noprintscale"),
        }
    }

    fn print_vectors(&mut self, text: &str) -> Done {
        let (form, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let (in_columns, text) = match form {
            "col" => (Some(true), rest),
            "line" => (Some(false), rest),
            _ => (None, text),
        };
        let mut vectors = Vec::new();
        let mut problems = Vec::new();
        for parsed in parse_all(text)? {
            match self.named(parsed) {
                Ok(mut found) => vectors.append(&mut found),
                Err(problem) => problems.push(problem),
            }
        }
        if vectors.is_empty() && problems.is_empty() {
            return Err("name at least one vector".to_owned());
        }
        let page = self.page();
        let out = if in_columns.unwrap_or_else(|| vectors.iter().any(|vector| vector.len() > 1)) {
            print::columns(&vectors, &self.plots, page)
        } else {
            print::lines(&vectors, &self.plots, page)
        };
        self.print(&out);
        // The other expressions are shown even if one has no value.
        if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
    }

    fn set_plot(&mut self, text: &str) -> Done {
        if !text.is_empty() {
            return self.choose_plot(text);
        }
        let mut list = "List of plots available:\n\n".to_owned();
        for (index, plot) in self.plots.newest_first() {
            let mark = if index == self.plots.current_index() { "Current " } else { "\t" };
            let _ = writeln!(list, "{mark}{}\t{} ({})", plot.id, plot.title, plot.kind);
        }
        self.print(&list);
        Ok(())
    }

    /// Makes another plot the current one, or a new and empty one.
    pub(super) fn choose_plot(&mut self, name: &str) -> Done {
        if name == "new" {
            self.plots.add(Plot::new("Anonymous", "unknown"));
            return Ok(());
        }
        let found = match name {
            "next" => self.plots.neighbour(true),
            "previous" => self.plots.neighbour(false),
            _ => self.plots.named(name),
        };
        let missing = || match name {
            "next" => "there is no newer plot".to_owned(),
            "previous" => "there is no older plot".to_owned(),
            _ => format!("there is no plot `{name}`"),
        };
        self.plots.select(found.ok_or_else(missing)?);
        Ok(())
    }

    fn destroy(&mut self, text: &str) -> Done {
        if text.is_empty() {
            return self.plots.remove(self.plots.current_index());
        }
        for name in words(text) {
            if name == "all" {
                self.plots.clear();
                continue;
            }
            let missing = || format!("there is no plot `{name}` to remove");
            self.plots.remove(self.plots.named(&name).ok_or_else(missing)?)?;
        }
        Ok(())
    }
}

fn allowed_in_name(letter: char) -> bool {
    letter.is_alphanumeric() || "_.#$@()[]-+:".contains(letter)
}

/// The places in a vector that a range for each dimension covers. Dimensions
/// that are not given are covered as a whole.
fn positions(vector: &Vector, ranges: &[(usize, usize)]) -> Result<Vec<usize>, String> {
    let plain = [vector.len()];
    let dims = if vector.dims.is_empty() { &plain[..] } else { &vector.dims[..] };
    if ranges.len() > dims.len() {
        let (given, count) = (ranges.len(), dims.len());
        return Err(format!("{given} indices are too many for {count} dimensions"));
    }
    let mut places = vec![0];
    for (at, &length) in dims.iter().enumerate() {
        let (from, to) = ranges.get(at).copied().unwrap_or((0, length.saturating_sub(1)));
        if from > to || to >= length {
            return Err(format!("the range [{from},{to}] does not fit the length {length}"));
        }
        places = places
            .into_iter()
            .flat_map(|place| (from..=to).map(move |index| place * length + index))
            .collect();
    }
    Ok(places)
}

/// A vector of real numbers for the current plot.
pub(super) fn real(values: Vec<f64>) -> Vector {
    Vector::new("", Data::Real(values))
}

/// A number, with its imaginary part if it has one.
fn complex_text(value: Complex64) -> String {
    match value.im {
        0.0 => scientific(value.re, 6),
        im => format!("{},{}", scientific(value.re, 6), scientific(im, 6)),
    }
}
