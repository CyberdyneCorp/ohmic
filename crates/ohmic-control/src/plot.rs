//! Plots: the sets of vectors that analyses make.

use std::collections::{BTreeMap, HashMap};

use num_complex::Complex64;
use ohmic_results::{
    BALANCE, DISTORTION, ENVELOPE, LOAD_PULL, LOSSES, Openings, PERIODIC_AC, PERIODIC_NOISE,
    PERIODIC_TRANSFER, Quantity, RATINGS, SHOOTING, STABILITY, Table, TableInfo, Variable,
};

use crate::date;
use crate::value::{Data, Vector};

/// The vectors of one analysis.
#[derive(Clone, Debug)]
pub(crate) struct Plot {
    /// The short name, such as `tran1`.
    pub(crate) id: String,
    pub(crate) title: String,
    /// What it holds, such as `Transient Analysis`.
    pub(crate) kind: String,
    pub(crate) date: String,
    pub(crate) vectors: Vec<Vector>,
    /// Which vector the others depend on.
    pub(crate) scale: Option<usize>,
    /// Whether an analysis made it; `print` then shows the scale too.
    pub(crate) simulated: bool,
    /// The number of the analysis from which `linearize`, `fft` and the like made it.
    pub(crate) source: Option<usize>,
    /// When nothing drives digital nodes, by their names; see [`Openings`].
    pub(crate) open: HashMap<String, Vec<f64>>,
}

/// Long names of plots, with the analysis in [`TableInfo`] and the short name.
const KINDS: [(&str, &str, &str); 42] = [
    ("Operating Point", "op", "op"),
    ("DC transfer characteristic", "dc", "dc"),
    ("Transient Analysis", "tran", "tran"),
    ("AC Analysis", "ac", "ac"),
    ("Noise Spectral Density Curves", "noise", "noise"),
    ("Integrated Noise", ohmic_results::raw::INTEGRATED_NOISE, "noise"),
    ("Transfer Function", "tf", "tf"),
    ("Sensitivity Analysis", "sens", "sens"),
    ("Pole-Zero Analysis", "pz", "pz"),
    ("SP Analysis", "sp", "sp"),
    ("DISTORTION - 2nd harmonic", DISTORTION[0], "disto"),
    ("DISTORTION - 3rd harmonic", DISTORTION[1], "disto"),
    ("DISTORTION - IM: f1+f2", DISTORTION[2], "disto"),
    ("DISTORTION - IM: f1-f2", DISTORTION[3], "disto"),
    ("DISTORTION - IM: 2f1-f2", DISTORTION[4], "disto"),
    ("Loop Gain Analysis", STABILITY[0], "stb"),
    ("Margins of Loop Gain", STABILITY[1], "stb"),
    ("Time Domain Periodic Steady State Analysis", SHOOTING[0], "pss"),
    ("Frequency Domain Periodic Steady State Analysis", SHOOTING[1], "pss"),
    ("Periodic Steady State Accuracy", SHOOTING[2], "pss"),
    ("Harmonic Balance Analysis", BALANCE[0], "hb"),
    ("Time Domain Harmonic Balance Analysis", BALANCE[1], "hb"),
    ("Harmonic Balance Error Estimate", BALANCE[2], "hb"),
    ("Periodic Noise Spectral Density Curves", PERIODIC_NOISE[0], "pnoise"),
    ("Periodic Noise Summary", PERIODIC_NOISE[1], "pnoise"),
    // The longer names come first, since a plot is known by how its name starts.
    ("Periodic AC Analysis of All Products", PERIODIC_AC[1], "pac"),
    ("Periodic AC Analysis", PERIODIC_AC[0], "pac"),
    ("Periodic AC Summary", PERIODIC_AC[2], "pac"),
    ("Periodic Transfer Function of All Products", PERIODIC_TRANSFER[1], "pxf"),
    ("Periodic Transfer Function Summary", PERIODIC_TRANSFER[2], "pxf"),
    ("Periodic Transfer Function", PERIODIC_TRANSFER[0], "pxf"),
    ("Load Pull", LOAD_PULL[0], "loadpull"),
    ("Optimum of Load Pull", LOAD_PULL[1], "loadpull"),
    ("Envelope Analysis", ENVELOPE[0], "env"),
    ("Envelopes of All Harmonics", ENVELOPE[1], "env"),
    ("Envelope Spectrum", ENVELOPE[2], "env"),
    ("Envelope Summary", ENVELOPE[3], "env"),
    ("Losses of Devices", LOSSES, "losses"),
    ("Ratings of Devices", RATINGS, "ratings"),
    ("Spectrum", "ac", "sp"),
    ("PSD", "ac", "sp"),
    ("unknown", "unknown", "unknown"),
];

impl Plot {
    pub(crate) fn new(title: &str, kind: &str) -> Self {
        // `linearize` adds a remark to the name.
        let known = KINDS.iter().find(|(long, ..)| kind.starts_with(long));
        let short = known.map_or("unknown", |kind| kind.2);
        Self {
            id: short.to_owned(),
            title: title.to_owned(),
            kind: kind.to_owned(),
            date: date::now(),
            vectors: Vec::new(),
            scale: None,
            simulated: false,
            source: None,
            open: HashMap::new(),
        }
    }

    /// Takes over the results of an analysis.
    pub(crate) fn from_table(table: Table) -> Self {
        let Table { info, columns, openings, .. } = table;
        let kind = KINDS.iter().find(|(_, analysis, _)| *analysis == info.analysis);
        let mut plot = Self::new(&info.title, kind.map_or(info.analysis, |kind| kind.0));
        let has_scale = info.has_scale();
        for (index, (variable, column)) in info.variables.into_iter().zip(columns).enumerate() {
            let data = if info.complex {
                let (pairs, _) = column.as_chunks::<2>();
                Data::Complex(pairs.iter().map(|&[re, im]| Complex64::new(re, im)).collect())
            } else {
                Data::Real(column)
            };
            let name = stored_name(&variable.name);
            if !openings.times(index).is_empty() {
                plot.open.insert(name.clone(), openings.times(index).to_vec());
            }
            plot.vectors.push(Vector { quantity: variable.quantity, ..Vector::new(name, data) });
        }
        plot.scale = (!plot.vectors.is_empty()).then_some(0);
        plot.simulated = has_scale;
        plot
    }

    /// The vector that the others depend on.
    pub(crate) fn scale(&self) -> Option<&Vector> {
        self.vectors.get(self.scale?)
    }

    pub(crate) fn position(&self, name: &str) -> Option<usize> {
        let find = |name: &str| self.vectors.iter().position(|v| v.name.eq_ignore_ascii_case(name));
        find(name).or_else(|| find(&stored_name(name))).or_else(|| {
            // ngspice puts the letter of an element inside a subcircuit in
            // front of its path: `v.x1.v1#branch`.
            let (letter, rest) =
                stored_name(name).split_once('.').map(|(a, b)| (a.to_owned(), b.to_owned()))?;
            (letter.len() == 1 && rest.contains('.')).then(|| find(&rest)).flatten()
        })
    }

    /// The vectors in the order of their names, as ngspice lists them.
    pub(crate) fn sorted(&self) -> Vec<&Vector> {
        let mut vectors: Vec<&Vector> = self.vectors.iter().collect();
        vectors.sort_by(|a, b| a.name.cmp(&b.name));
        vectors
    }

    /// The plot as a table with these columns, the scale first. Shorter
    /// vectors are extended with their last value.
    pub(crate) fn table(&self, vectors: &[Vector]) -> Table {
        let complex = vectors.iter().any(|vector| vector.data.is_complex());
        let analysis = KINDS.iter().find(|(long, ..)| self.kind.starts_with(long));
        let rows = vectors.iter().map(Vector::len).max().unwrap_or(0);
        let column = |vector: &Vector| -> Vec<f64> {
            let values = (0..rows).map(|at| vector.data.extended(at));
            if complex {
                values.flat_map(|value| [value.re, value.im]).collect()
            } else {
                values.map(|value| value.re).collect()
            }
        };
        let variable = |vector: &Vector| Variable {
            name: self.output_name(vector),
            quantity: vector.quantity,
        };
        Table {
            info: TableInfo {
                analysis: analysis.map_or("unknown", |kind| kind.1),
                title: self.title.clone(),
                complex,
                variables: vectors.iter().map(variable).collect(),
            },
            columns: vectors.iter().map(column).collect(),
            complete: true,
            openings: Openings::default(),
        }
    }

    /// The name of a vector outside of scripts, as in raw files.
    fn output_name(&self, vector: &Vector) -> String {
        // The text of an expression can hold spaces, which these names cannot.
        let name: String = vector.name.chars().filter(|letter| !letter.is_whitespace()).collect();
        let is_text = name.contains(['(', '[', '*', '/', '+', '^', '@']);
        // Nodes such as `d[1]` and `/out` look like expressions, but the plot has them.
        let is_result = !name.contains(['(', '@']) && self.position(&vector.name).is_some();
        let is_plain = !is_text || is_result;
        match name.strip_suffix("#branch") {
            Some(element) if is_plain => format!("i({element})"),
            _ if is_plain && vector.quantity == Quantity::Voltage && !name.ends_with("-sweep") => {
                format!("v({name})")
            }
            _ => name,
        }
    }
}

/// The name of a result inside a plot: `out` for `v(out)`, `v1#branch` for `i(v1)`.
pub(crate) fn stored_name(name: &str) -> String {
    let inside = |prefix: &str| {
        let head = name.get(..prefix.len())?;
        let inside =
            head.eq_ignore_ascii_case(prefix).then(|| name[prefix.len()..].strip_suffix(')'))?;
        // `v(a)-v(b)` is an expression.
        inside.filter(|inside| !inside.contains(')'))
    };
    let stored = match (inside("v("), inside("i(")) {
        (Some(node), _) => node.trim().to_owned(),
        (_, Some(element)) => format!("{}#branch", element.trim()),
        _ => name.to_owned(),
    };
    stored.to_ascii_lowercase()
}

/// All plots. The first one holds constants and always exists.
#[derive(Clone, Debug)]
pub(crate) struct Plots {
    plots: BTreeMap<usize, Plot>,
    current: usize,
    next: usize,
    /// The number that the next plot gets if its name is free.
    counter: usize,
}

const CONSTANTS: usize = 0;

impl Default for Plots {
    fn default() -> Self {
        let mut constants = Plot::new("Constant values", "constants");
        "const".clone_into(&mut constants.id);
        let real = |name: &str, value: f64| Vector::new(name, Data::Real(vec![value]));
        constants.vectors = vec![
            real("yes", 1.0),
            real("true", 1.0),
            real("no", 0.0),
            real("false", 0.0),
            real("pi", std::f64::consts::PI),
            real("e", std::f64::consts::E),
            real("c", 299_792_458.0),
            Vector::new("i", Data::Complex(vec![Complex64::I])),
            real("kelvin", -273.15),
            real("echarge", 1.602_176_634e-19),
            real("boltz", 1.380_649e-23),
            real("planck", 6.626_070_15e-34),
        ];
        constants.scale = Some(0);
        Self {
            plots: BTreeMap::from([(CONSTANTS, constants)]),
            current: CONSTANTS,
            next: 1,
            counter: 1,
        }
    }
}

impl Plots {
    pub(crate) fn set_constant(&mut self, name: &str, value: f64) {
        let Some(plot) = self.plots.get_mut(&CONSTANTS) else { return };
        let vector = Vector::new(name, Data::Real(vec![value]));
        match plot.position(name) {
            Some(at) => plot.vectors[at] = vector,
            None => plot.vectors.push(vector),
        }
    }

    /// The vectors that every plot sees.
    pub(crate) fn constants(&self) -> &[Vector] {
        &self.plots[&CONSTANTS].vectors
    }

    pub(crate) fn current(&self) -> &Plot {
        &self.plots[&self.current]
    }

    pub(crate) const fn current_index(&self) -> usize {
        self.current
    }

    pub(crate) fn current_mut(&mut self) -> Option<&mut Plot> {
        self.plots.get_mut(&self.current)
    }

    pub(crate) fn get(&self, index: usize) -> Option<&Plot> {
        self.plots.get(&index)
    }

    pub(crate) fn get_mut(&mut self, index: usize) -> Option<&mut Plot> {
        self.plots.get_mut(&index)
    }

    /// The plots from the newest to the oldest.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = (usize, &Plot)> {
        self.plots.iter().rev().map(|(&index, plot)| (index, plot))
    }

    /// Adds a plot under the next free name and makes it the current one.
    pub(crate) fn add(&mut self, mut plot: Plot) {
        let short = plot.id.clone();
        // One counter serves all kinds, and grows only when a name is taken.
        while self.named(&format!("{short}{}", self.counter)).is_some() {
            self.counter += 1;
        }
        plot.id = format!("{short}{}", self.counter);
        self.plots.insert(self.next, plot);
        self.current = self.next;
        self.next += 1;
    }

    /// Adds rows to the vectors of a plot, which becomes the current one.
    pub(crate) fn extend(&mut self, index: usize, more: Plot) {
        let Some(plot) = self.plots.get_mut(&index) else { return self.add(more) };
        for vector in more.vectors {
            if let Some(at) = plot.position(&vector.name) {
                plot.vectors[at].data.append(vector.data);
            }
        }
        for (name, times) in more.open {
            plot.open.entry(name).or_default().extend(times);
        }
        self.current = index;
    }

    /// Adds a plot that was made of the current one.
    pub(crate) fn add_derived(&mut self, plot: Plot) {
        let source = self.current().source.unwrap_or(self.current);
        self.add(Plot { source: Some(source), ..plot });
    }

    pub(crate) fn named(&self, id: &str) -> Option<usize> {
        self.plots.iter().find(|(_, plot)| plot.id == id).map(|(&index, _)| index)
    }

    pub(crate) fn select(&mut self, index: usize) {
        self.current = index;
    }

    /// The plot made before or after the current one.
    pub(crate) fn neighbour(&self, newer: bool) -> Option<usize> {
        if newer {
            self.plots.range(self.current + 1..).next().map(|(&index, _)| index)
        } else {
            self.plots.range(..self.current).next_back().map(|(&index, _)| index)
        }
    }

    /// Removes a plot. The newest remaining one becomes the current one if
    /// the current one goes. The constants stay.
    pub(crate) fn remove(&mut self, index: usize) -> Result<(), String> {
        if index == CONSTANTS {
            return Err("the plot of constants cannot be removed".to_owned());
        }
        self.plots.remove(&index);
        if self.current == index {
            self.current = self.plots.keys().next_back().copied().unwrap_or(CONSTANTS);
        }
        Ok(())
    }

    pub(crate) fn clear(&mut self) {
        self.plots.retain(|&index, _| index == CONSTANTS);
        self.current = CONSTANTS;
    }

    /// Splits `tran1.v(out)` into the plot and the name in it.
    fn split<'a>(&self, name: &'a str) -> Option<(usize, &'a str)> {
        let (plot, rest) = name.split_once('.')?;
        Some((self.named(plot)?, rest))
    }

    /// Finds the plot and position of a vector.
    pub(crate) fn locate(&self, name: &str) -> Option<(usize, usize)> {
        let within =
            |index: usize, name: &str| self.plots.get(&index)?.position(name).map(|at| (index, at));
        within(self.current, name)
            .or_else(|| within(CONSTANTS, name))
            .or_else(|| self.split(name).and_then(|(index, rest)| within(index, rest)))
    }

    /// A copy of the vector called `name`.
    pub(crate) fn find(&self, name: &str) -> Option<Vector> {
        if let Some((index, at)) = self.locate(name) {
            let mut vector = self.plots[&index].vectors[at].clone();
            vector.plot = Some(index);
            return Some(vector);
        }
        // Ground is no result, but `v(a,0)` is common.
        let is_ground = matches!(name.to_ascii_lowercase().as_str(), "v(0)" | "v(gnd)");
        is_ground.then(|| Vector {
            quantity: Quantity::Voltage,
            plot: Some(self.current),
            ..Vector::number(0.0)
        })
    }

    /// The vectors that `all`, `allv`, `alli`, `ally`, `tran1.all` or
    /// `all.out` stand for. `None` when `name` is not one of these.
    pub(crate) fn group(&self, name: &str) -> Option<Vec<Vector>> {
        if let Some(wanted) = name.strip_prefix("all.") {
            let every = self.plots.iter().filter_map(|(&index, plot)| {
                Some(Vector { plot: Some(index), ..plot.vectors[plot.position(wanted)?].clone() })
            });
            return Some(every.collect());
        }
        let (index, group) = self.split(name).unwrap_or((self.current, name));
        let plot = self.plots.get(&index)?;
        let scale = plot.scale().map(|scale| scale.name.as_str());
        let wanted = |vector: &&Vector| match group {
            "allv" => vector.quantity == Quantity::Voltage,
            "alli" => vector.quantity == Quantity::Current,
            "ally" => scale != Some(&vector.name),
            _ => true,
        };
        matches!(group, "all" | "allv" | "alli" | "ally").then(|| {
            let found = plot.sorted().into_iter().filter(wanted);
            found.map(|vector| Vector { plot: Some(index), ..vector.clone() }).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot(kind: &str) -> Plot {
        let mut plot = Plot::new("t", kind);
        let voltage = |name: &str| Vector {
            quantity: Quantity::Voltage,
            ..Vector::new(name, Data::Real(vec![1.0]))
        };
        let current = Vector {
            quantity: Quantity::Current,
            ..Vector::new("x1.v1#branch", Data::Real(vec![2.0]))
        };
        plot.vectors = vec![voltage("out"), voltage("a"), current];
        plot
    }

    #[test]
    fn one_counter_names_all_plots() {
        let mut plots = Plots::default();
        let kinds = [
            "Transient Analysis",
            "Transient Analysis (linearized)",
            "Operating Point",
            "AC Analysis",
        ];
        for kind in kinds {
            plots.add(plot(kind));
        }
        plots.add(plot("AC Analysis"));
        let names: Vec<&str> = plots.newest_first().map(|(_, plot)| plot.id.as_str()).collect();
        assert_eq!(names, ["ac3", "ac2", "op2", "tran2", "tran1", "const"]);
    }

    #[test]
    fn names_of_vectors_have_several_forms() {
        let mut plots = Plots::default();
        plots.add(plot("Transient Analysis"));
        plots.add(Plot::new("t", "unknown"));
        assert!(plots.find("v(out)").is_none());
        assert_eq!(plots.find("tran1.V(OUT)").unwrap().name, "out");
        assert_eq!(plots.find("tran1.a").unwrap().name, "a");
        plots.select(1);
        for name in ["i(x1.v1)", "i(v.x1.v1)", "x1.v1#branch", "v.x1.v1#branch"] {
            assert_eq!(plots.find(name).unwrap().data.reals(), [2.0], "{name}");
        }
        assert_eq!(plots.find("pi").unwrap().data.reals(), [std::f64::consts::PI]);
        assert_eq!(plots.find("v(0)").unwrap().data.reals(), [0.0]);
    }

    #[test]
    fn groups_are_sorted_by_name() {
        let mut plots = Plots::default();
        plots.add(plot("Transient Analysis"));
        let names = |group| -> Vec<String> {
            plots.group(group).unwrap().into_iter().map(|vector| vector.name).collect()
        };
        assert_eq!(names("all"), ["a", "out", "x1.v1#branch"]);
        assert_eq!(names("tran1.allv"), ["a", "out"]);
        assert_eq!(names("alli"), ["x1.v1#branch"]);
        assert_eq!(names("all.out"), ["out"]);
        assert!(plots.group("out").is_none());
    }

    #[test]
    fn raw_files_name_vectors_by_their_unit() {
        let plot = plot("Transient Analysis");
        let names: Vec<String> =
            plot.vectors.iter().map(|vector| plot.output_name(vector)).collect();
        assert_eq!(names, ["v(out)", "v(a)", "i(x1.v1)"]);
        // Nodes of buses and sheets are no expressions, unlike what a script computes.
        let mut plot = plot;
        let node = |name: &str| Vector { name: name.to_owned(), ..plot.vectors[0].clone() };
        let (bus, sheet, sum) = (node("d[1]"), node("/amp/out"), node("a+out"));
        plot.vectors.extend([bus.clone(), sheet.clone()]);
        let names = [&bus, &sheet, &sum].map(|vector| plot.output_name(vector));
        assert_eq!(names, ["v(d[1])", "v(/amp/out)", "a+out"]);
    }
}
