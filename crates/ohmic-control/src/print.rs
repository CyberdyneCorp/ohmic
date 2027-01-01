//! The layouts of `print` and `display`.

use std::fmt::Write;

use ohmic_results::Quantity;

use crate::number::printed;
use crate::plot::{Plot, Plots};
use crate::value::{Data, Vector};

/// Settings of the output, which scripts change with `set`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Page {
    pub(crate) width: usize,
    pub(crate) height: usize,
    /// Decimals of numbers.
    pub(crate) digits: usize,
    /// Print one long page.
    pub(crate) endless: bool,
    /// Do not put the scale in front of the columns.
    pub(crate) no_scale: bool,
}

impl Default for Page {
    fn default() -> Self {
        Self { width: 80, height: 60, digits: 6, endless: false, no_scale: false }
    }
}

/// Every vector on lines of its own: `name = 1.0` or `name = (  1.0  2.0 )`.
pub(crate) fn lines(vectors: &[Vector], plots: &Plots, page: Page) -> String {
    let width = page.width.max(60);
    let first = vectors.first().and_then(|vector| vector.plot);
    let mixed = vectors.iter().any(|vector| vector.plot != first);
    let mut out = String::new();
    for vector in vectors {
        if mixed {
            // Constants and numbers belong to the first plot.
            let plot = vector.plot.and_then(|index| plots.get(index));
            out.push_str(plot.map_or("const", |plot| plot.id.as_str()));
            out.push('.');
        }
        out.push_str(&vector.name);
        if vector.len() == 1 {
            let _ = writeln!(out, " = {}", element(vector, 0, page.digits, ","));
            continue;
        }
        out.push_str(" = (  ");
        // As in ngspice, columns are eight wide and the first line starts at 10.
        let mut used = 10;
        for at in 0..vector.len() {
            let text = element(vector, at, page.digits, ",");
            used = (used + text.len()).div_ceil(8) * 8 + 1;
            out.push_str(&text);
            out.push('\t');
            if used > width {
                out.push_str("\n\t");
                used = 9;
            }
        }
        out.push_str(")\n");
    }
    out
}

/// One value: two numbers with `comma` between them when it is complex.
pub(crate) fn element(vector: &Vector, at: usize, digits: usize, comma: &str) -> String {
    let value = vector.data.extended(at);
    if vector.data.is_complex() && !is_frequency(vector) {
        format!("{}{comma}{}", printed(value.re, digits), printed(value.im, digits))
    } else {
        printed(value.re, digits)
    }
}

/// The vectors side by side, on as many pages as they need.
pub(crate) fn columns(vectors: &[Vector], plots: &Plots, page: Page) -> String {
    let mut out = String::new();
    let mut rest = vectors.to_vec();
    while let Some(first) = rest.first() {
        let plot = first.plot.and_then(|index| plots.get(index)).unwrap_or_else(|| plots.current());
        if plot.simulated
            && !page.no_scale
            && let Some(scale) = plot.scale()
            && scale.name != stored(&first.name)
        {
            rest.insert(0, scale.clone());
        }
        let fitting = fitting(&rest, page.width.max(40));
        let later = rest.split_off(fitting);
        set(&mut out, plot, &rest, page);
        if !later.is_empty() {
            out.push_str(if page.endless { "\n" } else { "\u{c}\n" });
        }
        rest = later;
    }
    out
}

fn stored(name: &str) -> String {
    crate::plot::stored_name(name)
}

/// ngspice keeps the frequencies of an AC analysis as complex numbers, but
/// shows them as real ones until something is computed from them.
fn is_frequency(vector: &Vector) -> bool {
    vector.quantity == Quantity::Frequency && vector.name == "frequency"
}

fn column_width(vector: &Vector) -> usize {
    if vector.data.is_complex() && !is_frequency(vector) { 32 } else { 16 }
}

/// How many vectors fit on a page: at least two.
fn fitting(vectors: &[Vector], width: usize) -> usize {
    let mut used = 8;
    vectors
        .iter()
        .enumerate()
        .position(|(at, vector)| {
            // Here ngspice counts a frequency as complex.
            used += if vector.data.is_complex() { 32 } else { 16 };
            used > width && at >= 2
        })
        .unwrap_or(vectors.len())
}

/// All rows of the vectors that fit side by side.
fn set(out: &mut String, plot: &Plot, vectors: &[Vector], page: Page) {
    let width = page.width.max(40);
    let indent = " ".repeat(width.saturating_sub(plot.title.len()) / 2);
    let _ = writeln!(out, "{indent}{}\n{indent}{}  {}", plot.title, plot.kind, plot.date);
    let rule = "-".repeat(width);
    let mut names = "Index   ".to_owned();
    for vector in vectors {
        let width = column_width(vector);
        let name: String = vector.name.chars().take(width - 1).collect();
        let _ = write!(names, "{name:width$}");
    }
    let rows = vectors.iter().map(Vector::len).max().unwrap_or(0);
    let _ = writeln!(out, "{rule}\n{names}\n{rule}");
    let mut left = page.height.max(20) - 5;
    for row in 0..rows {
        if left == 0 && !page.endless {
            let _ = writeln!(out, "\u{c}\n{names}\n{rule}");
            left = page.height.max(20) - 2;
        }
        left = left.saturating_sub(1);
        let _ = write!(out, "{row}\t");
        for vector in vectors {
            if row < vector.len() {
                let _ = write!(out, "{}\t", element(vector, row, page.digits, ",\t"));
            } else {
                out.push_str(if column_width(vector) > 16 { "\t\t\t\t" } else { "\t\t" });
            }
        }
        out.push('\n');
    }
}

/// The list of vectors of a plot.
pub(crate) fn listing(plot: &Plot, by_name: bool) -> String {
    if plot.vectors.is_empty() {
        return "There are no vectors currently active.\n".to_owned();
    }
    let mut out = format!(
        "Here are the vectors currently active:\n\nTitle: {}\nName: {} ({})\nDate: {}\n\n",
        plot.title, plot.id, plot.kind, plot.date
    );
    let scale = plot.scale().map(|scale| scale.name.as_str());
    let vectors = if by_name { plot.sorted() } else { plot.vectors.iter().collect() };
    for vector in vectors {
        out.push_str(&described(vector, scale == Some(&vector.name)));
    }
    out
}

/// One line about a vector.
pub(crate) fn described(vector: &Vector, is_scale: bool) -> String {
    let kind = match &vector.data {
        Data::Real(_) => "real",
        Data::Complex(_) => "complex",
    };
    let mut line = format!(
        "    {:20}: {}, {kind}, {} long",
        vector.name,
        vector.kind.as_deref().unwrap_or_else(|| quantity_name(vector.quantity)),
        vector.len()
    );
    if vector.quantity == Quantity::Frequency {
        line += ", grid = xlog";
    }
    if vector.dims.len() > 1 {
        let dims: Vec<String> = vector.dims.iter().map(ToString::to_string).collect();
        let _ = write!(line, ", dims = [{}]", dims.join(","));
    }
    line + if is_scale { " [default scale]\n" } else { "\n" }
}

const fn quantity_name(quantity: Quantity) -> &'static str {
    match quantity {
        Quantity::Time => "time",
        Quantity::Frequency => "frequency",
        Quantity::Voltage => "voltage",
        Quantity::Current => "current",
        Quantity::Temperature => "temp-sweep",
        Quantity::NoiseDensity => "voltage-density",
        Quantity::Power => "power",
        Quantity::Energy => "energy",
        Quantity::Percent => "percent",
        _ => "notype",
    }
}

#[cfg(test)]
mod tests {
    use num_complex::Complex64;

    use super::*;

    fn plots() -> Plots {
        let mut plot = Plot::new("title", "Transient Analysis");
        plot.date = "today".to_owned();
        plot.vectors = vec![
            Vector { quantity: Quantity::Time, ..Vector::new("time", Data::Real(vec![0.0, 1.0])) },
            Vector::new("a", Data::Real(vec![-1.0, 2.0])),
        ];
        (plot.scale, plot.simulated) = (Some(0), true);
        let mut plots = Plots::default();
        plots.add(plot);
        plots
    }

    #[test]
    fn single_values_are_lines() {
        let plots = plots();
        let complex = Vector::new("z", Data::Complex(vec![Complex64::new(1.0, -2.0)]));
        let text = lines(&[Vector { plot: None, ..complex }], &plots, Page::default());
        assert_eq!(text, "z = 1.000000e+00,-2.00000e+00\n");
        let mixed = [plots.find("a").unwrap(), plots.find("pi").unwrap()];
        let text = lines(&mixed, &plots, Page { digits: 3, ..Page::default() });
        assert_eq!(text, "tran1.a = (  -1.00e+00\t2.000e+00\t)\nconst.pi = 3.142e+00\n");
    }

    #[test]
    fn long_vectors_wrap_as_in_ngspice() {
        let vector = Vector::new("r", Data::Real(vec![1.0; 6]));
        let text = lines(&[vector], &plots(), Page::default());
        let one = "1.000000e+00\t";
        assert_eq!(text, format!("r = (  {}\n\t{one})\n", one.repeat(5)));
    }

    #[test]
    fn columns_start_with_the_scale() {
        let plots = plots();
        let text =
            columns(&[plots.find("a").unwrap()], &plots, Page { width: 40, ..Page::default() });
        let rule = "-".repeat(40);
        let expected = format!(
            "                 title\n                 Transient Analysis  today\n{rule}\n\
             Index   time            a               \n{rule}\n\
             0\t0.000000e+00\t-1.00000e+00\t\n1\t1.000000e+00\t2.000000e+00\t\n"
        );
        assert_eq!(text, expected);
    }

    #[test]
    fn pages_hold_a_fixed_number_of_rows() {
        let mut plots = Plots::default();
        let vector = |name: &str| Vector::new(name, Data::Real(vec![0.0; 60]));
        plots.add(Plot::new("t", "unknown"));
        let vectors = ["a", "b", "c", "d", "e"].map(vector);
        let text = columns(&vectors, &plots, Page::default());
        let pages: Vec<usize> = text.split('\u{c}').map(|page| page.lines().count()).collect();
        // Titles, a rule, the names and a rule stand above the rows.
        assert_eq!(pages, [5 + 55, 1 + 2 + 5, 1 + 5 + 55, 1 + 2 + 5]);
        let endless = columns(&vectors, &plots, Page { endless: true, ..Page::default() });
        assert!(!endless.contains('\u{c}'));
    }
}
