//! Compares two libraries table by table.

use std::borrow::Cow;
use std::fmt;

use crate::library::{Arc, Axis, Cell, Condition, Library, Pin, STORED, Table};
use crate::logic::Function;

/// How much a value may differ: a share of the reference, and an amount in SI units on top, as
/// small values differ by much without harm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Allowance {
    /// A share, such as 0.05.
    pub share: f64,
    /// Seconds.
    pub time: f64,
    /// Farads.
    pub capacitance: f64,
    /// Joules.
    pub energy: f64,
    /// Watts.
    pub power: f64,
}

impl Default for Allowance {
    fn default() -> Self {
        Self { share: 0.05, time: 1e-12, capacitance: 1e-17, energy: 1e-16, power: 1e-12 }
    }
}

/// What a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    /// Delays, slopes and constraints.
    Time,
    /// Pins and loads.
    Capacitance,
    /// Internal energies.
    Energy,
    /// Leakage.
    Power,
}

impl Quantity {
    /// Its unit.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Time => "s",
            Self::Capacitance => "F",
            Self::Energy => "J",
            Self::Power => "W",
        }
    }

    const fn allowed(self, allowance: &Allowance) -> f64 {
        match self {
            Self::Time => allowance.time,
            Self::Capacitance => allowance.capacitance,
            Self::Energy => allowance.energy,
            Self::Power => allowance.power,
        }
    }
}

/// Two values at one point.
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    /// The point, in the order of `axes` of the comparison.
    pub point: Vec<f64>,
    /// The value of the new library.
    pub new: f64,
    /// That of the reference.
    pub reference: f64,
}

impl Pair {
    /// The difference as a share of the reference.
    #[must_use]
    pub fn share(&self) -> f64 {
        if self.new == self.reference {
            return 0.0;
        }
        (self.new - self.reference) / self.reference.abs()
    }
}

/// One table or value that both libraries have.
#[derive(Clone, Debug)]
pub struct Comparison {
    /// Where it is: `A -> Y rising_edge, B & !C`.
    pub place: String,
    /// Such as `cell_rise`.
    pub name: String,
    /// What it is.
    pub quantity: Quantity,
    /// What the numbers of the points are.
    pub axes: Vec<Axis>,
    /// All points of the reference that are within the new table.
    pub pairs: Vec<Pair>,
    /// Points that are outside of it.
    pub outside: usize,
}

impl Comparison {
    /// The pair that differs most in relation to what is allowed.
    #[must_use]
    pub fn worst(&self, allowance: &Allowance) -> Option<&Pair> {
        self.pairs
            .iter()
            .max_by(|a, b| self.excess(a, allowance).total_cmp(&self.excess(b, allowance)))
    }

    /// The median of the differences without their signs, as a share.
    #[must_use]
    pub fn typical(&self) -> f64 {
        let mut shares: Vec<f64> = self.pairs.iter().map(|pair| pair.share().abs()).collect();
        shares.sort_by(f64::total_cmp);
        match shares.len() {
            0 => 0.0,
            count => f64::midpoint(shares[(count - 1) / 2], shares[count / 2]),
        }
    }

    /// The mean difference with its sign, in SI units.
    #[must_use]
    pub fn mean(&self) -> f64 {
        let sum: f64 = self.pairs.iter().map(|pair| pair.new - pair.reference).sum();
        sum / self.pairs.len().max(1) as f64
    }

    /// The difference in units of what is allowed: above 1 is too much.
    #[must_use]
    pub fn excess(&self, pair: &Pair, allowance: &Allowance) -> f64 {
        let allowed = allowance.share * pair.reference.abs() + self.quantity.allowed(allowance);
        (pair.new - pair.reference).abs() / allowed.max(f64::MIN_POSITIVE)
    }

    /// Whether every point is within what is allowed. Without any point in common nothing is.
    #[must_use]
    pub fn passes(&self, allowance: &Allowance) -> bool {
        !self.pairs.is_empty() && self.pairs.iter().all(|pair| self.excess(pair, allowance) <= 1.0)
    }
}

/// A cell that both libraries have.
#[derive(Clone, Debug)]
pub struct CellComparison {
    /// Its name.
    pub name: String,
    /// Every table and value that both have.
    pub comparisons: Vec<Comparison>,
    /// What only the reference has, or what is another function.
    pub missing: Vec<String>,
}

/// Two libraries.
#[derive(Clone, Debug)]
pub struct Report {
    /// Reasons why the numbers may not mean the same.
    pub notes: Vec<String>,
    /// The cells of both.
    pub cells: Vec<CellComparison>,
    /// Names of cells that only the new library has.
    pub unknown: Vec<String>,
    /// How many cells only the reference has.
    pub left_out: usize,
}

impl Report {
    /// Whether everything is there and within what is allowed.
    #[must_use]
    pub fn passes(&self, allowance: &Allowance) -> bool {
        let good = |cell: &CellComparison| {
            cell.missing.is_empty() && cell.comparisons.iter().all(|own| own.passes(allowance))
        };
        !self.cells.is_empty() && self.unknown.is_empty() && self.cells.iter().all(good)
    }
}

/// Compares the cells that both have, at the points of the reference.
///
/// The energies of both edges are compared one by one and as a sum, `rise_power + fall_power`,
/// because libraries split the energy of the load between the edges in different ways.
#[must_use]
pub fn compare(new: &Library, reference: &Library) -> Report {
    let mut notes = Vec::new();
    if new.thresholds != reference.thresholds {
        notes.push("the libraries measure delays or slopes at different thresholds".to_owned());
    }
    let find =
        |library: &'_ Library, name: &str| library.cells.iter().position(|own| own.name == name);
    let mut report = Report { notes, cells: Vec::new(), unknown: Vec::new(), left_out: 0 };
    for cell in &new.cells {
        match find(reference, &cell.name) {
            Some(at) => report.cells.push(compare_cells(cell, &reference.cells[at])),
            None => report.unknown.push(cell.name.clone()),
        }
    }
    report.left_out = reference.cells.iter().filter(|cell| find(new, &cell.name).is_none()).count();
    report
}

fn compare_cells(new: &Cell, reference: &Cell) -> CellComparison {
    let mut result =
        CellComparison { name: new.name.clone(), comparisons: Vec::new(), missing: Vec::new() };
    match (new.leakage, reference.leakage) {
        (Some(own), Some(other)) => {
            result.single("cell", "cell_leakage_power", Quantity::Power, own, other);
        }
        (None, Some(_)) => result.missing.push("`cell_leakage_power`".to_owned()),
        _ => {}
    }
    for (when, value) in &reference.states {
        // States with the outputs in them differ from those without, so nobody can expect all.
        if let Some((_, own)) = new.states.iter().find(|(own, _)| own.is_same(when)) {
            result.single(&when.text, "leakage_power", Quantity::Power, *own, *value);
        }
    }
    let is_inverse = stores_inverse(new, reference);
    for pin in &reference.pins {
        match new.pins.iter().find(|own| own.name == pin.name) {
            Some(own) => result.pins(own, pin, is_inverse),
            None => result.missing.push(format!("pin `{}`", pin.name)),
        }
    }
    for group in &reference.left_out {
        result.missing.push(format!("`{group}`: only single pins can be compared"));
    }
    result
}

impl CellComparison {
    fn single(&mut self, place: &str, name: &str, quantity: Quantity, new: f64, reference: f64) {
        self.comparisons.push(Comparison {
            place: place.to_owned(),
            name: name.to_owned(),
            quantity,
            axes: Vec::new(),
            pairs: vec![Pair { point: Vec::new(), new, reference }],
            outside: 0,
        });
    }

    /// Compares two pins. `is_inverse` says that the new cell stores the inverse of the bit of the
    /// other one.
    fn pins(&mut self, new: &Pin, reference: &Pin, is_inverse: bool) {
        if let (Some(own), Some(other)) = (&new.function, &reference.function)
            && of_bit(own, is_inverse).key() != of_bit(other, false).key()
        {
            self.missing.push(format!("`{}` has the function `{own}`, not `{other}`", new.name));
        }
        for (name, value) in &reference.values {
            if let Some((_, own)) = new.values.iter().find(|(own, _)| own == name) {
                let is_time = *name == "max_transition";
                let quantity = if is_time { Quantity::Time } else { Quantity::Capacitance };
                self.single(&new.name, name, quantity, *own, *value);
            } else if *name != "max_transition" && *value != 0.0 {
                // Libraries differ in which pins have a limit for slopes.
                self.missing.push(format!("`{name}` of `{}`", new.name));
            }
        }
        for (arcs, own, quantity) in [
            (&reference.timing, &new.timing, Quantity::Time),
            (&reference.power, &new.power, Quantity::Energy),
        ] {
            for arc in arcs {
                let is_twin = |own: &&Arc| own.is_same_event(arc) && own.is_same_state(arc);
                let mut place = place(&new.name, arc);
                if arcs.iter().filter(is_twin).count() > 1 {
                    place = format!("{place}, {}", arc.sense);
                }
                self.arcs(place, arc, own, quantity);
            }
        }
    }

    fn arcs(&mut self, mut place: String, reference: &Arc, new: &[Arc], quantity: Quantity) {
        let Some(new) = counterpart(reference, new) else {
            self.missing.push(place);
            return;
        };
        if matches!(&new, Cow::Owned(_)) && quantity == Quantity::Energy {
            place = format!("{place} (new: mean of the states)");
        } else if !new.is_same_state(reference) {
            let state = new.when.as_ref().map_or("any state", |when| &when.text);
            place = format!("{place} (new: {state})");
        }
        for (name, table) in &reference.tables {
            let own = new.table(name);
            // Zeros stand for an edge that the event does not cause.
            if table.values.iter().all(|value| *value == 0.0)
                && own.is_none_or(|own| own.axes.len() != table.axes.len())
            {
                continue;
            }
            match own {
                Some(own) => self.tables(&place, name, quantity, own, table),
                None => self.missing.push(format!("{place}: {name}")),
            }
        }
        let sum = |arc: &Arc| {
            let (rise, fall) = (arc.table("rise_power")?, arc.table("fall_power")?);
            let values = rise.values.iter().zip(&fall.values).map(|(rise, fall)| rise + fall);
            (rise.axes == fall.axes)
                .then(|| Table { axes: rise.axes.clone(), values: values.collect() })
        };
        if let (Some(own), Some(other)) = (sum(&new), sum(reference)) {
            self.tables(&place, "rise_power + fall_power", quantity, &own, &other);
        }
    }

    fn tables(
        &mut self,
        place: &str,
        name: &str,
        quantity: Quantity,
        new: &Table,
        reference: &Table,
    ) {
        let axes: Vec<Axis> = reference.axes.iter().map(|(axis, _)| *axis).collect();
        let Some(new) = new.along(&axes) else {
            self.missing.push(format!("{place}: {name} over the same indexes"));
            return;
        };
        let (mut pairs, mut outside) = (Vec::new(), 0);
        for (point, reference) in reference.points() {
            match new.at(&point) {
                Some(new) => pairs.push(Pair { point, new, reference }),
                None => outside += 1,
            }
        }
        let (place, name) = (place.to_owned(), name.to_owned());
        self.comparisons.push(Comparison { place, name, quantity, axes, pairs, outside });
    }
}

/// The arc that says the same as this one, or else what a timing tool would take for it.
fn counterpart<'a>(reference: &Arc, new: &'a [Arc]) -> Option<Cow<'a, Arc>> {
    let is_sense = |own: &&Arc| own.sense == reference.sense;
    let events = || new.iter().filter(|own| own.is_same_event(reference));
    let same = || events().filter(|own| own.is_same_state(reference));
    // Some files tell the two senses of an exclusive or apart, and others the states with them.
    let mut others = events().filter(is_sense);
    let only = others.next().filter(|_| !reference.sense.is_empty() && others.next().is_none());
    let any = || {
        let own = || events().filter(|own| own.when.is_none());
        own().find(is_sense).or_else(|| own().next())
    };
    if let Some(own) = same().find(is_sense).or(only) {
        return Some(Cow::Borrowed(own));
    }
    // Without a sense a file leaves it to the function.
    let is_of_both = matches!(&*reference.sense, "non_unate" | "") && !reference.kind.is_empty();
    if is_of_both && same().count() > 1 {
        return worst(same());
    }
    let found = same().next().or_else(any).map(Cow::Borrowed);
    // A file can tell more states apart than the other, such as those of the stored bit.
    let is_inside = |own: &&Arc| match (&own.when, &reference.when) {
        (_, None) => true,
        (Some(own), Some(all)) => own.is_within(all),
        (None, Some(_)) => false,
    };
    let is_energy = reference.kind.is_empty();
    found.or_else(|| is_energy.then(|| mean(events().filter(is_inside))).flatten())
}

/// One arc for any state with the mean energies of those that have one. Zeros stand for states
/// whose energy counts elsewhere.
fn mean<'a>(arcs: impl Iterator<Item = &'a Arc> + Clone) -> Option<Cow<'a, Arc>> {
    let first = arcs.clone().next()?;
    let mut tables: Vec<(String, Table)> = Vec::new();
    for name in ["rise_power", "fall_power"] {
        let has_energy = |table: &&Table| table.values.iter().any(|value| *value != 0.0);
        let mut own = arcs.clone().filter_map(|arc| arc.table(name)).filter(has_energy);
        let Some(mut sum) = own.next().cloned() else { continue };
        let mut count = 1.0;
        for table in own.filter(|own| own.axes == sum.axes).collect::<Vec<_>>() {
            sum.values.iter_mut().zip(&table.values).for_each(|(sum, value)| *sum += value);
            count += 1.0;
        }
        sum.values.iter_mut().for_each(|value| *value /= count);
        tables.push((name.to_owned(), sum));
    }
    Some(Cow::Owned(Arc { when: None, tables, ..first.clone() }))
}

/// One arc with the largest values of several, as `non_unate` stands for both senses.
fn worst<'a>(mut arcs: impl Iterator<Item = &'a Arc>) -> Option<Cow<'a, Arc>> {
    let mut result = arcs.next()?.clone();
    for (name, table) in arcs.flat_map(|arc| &arc.tables) {
        match result.tables.iter_mut().find(|(own, _)| own == name) {
            Some((_, own)) if own.axes == table.axes => {
                let pairs = own.values.iter_mut().zip(&table.values);
                pairs.for_each(|(own, other)| *own = own.max(*other));
            }
            Some(_) => {}
            None => result.tables.push((name.clone(), table.clone())),
        }
    }
    Some(Cow::Owned(result))
}

/// The function with the stored bit alone and not its inverse, or the other way round.
fn of_bit(function: &Function, is_inverse: bool) -> Function {
    let [bit, inverse] = STORED;
    let mut function = function.clone().with_inverse(inverse);
    function.rename(|name| if name == inverse { bit } else { name }.to_owned());
    if is_inverse { function.with_inverse(bit) } else { function }
}

/// Whether a cell stores the inverse of the bit that the other one stores, which is the same to the
/// outside. If the files do not tell, it is what makes the functions of all pins equal.
fn stores_inverse(new: &Cell, reference: &Cell) -> bool {
    if let (Some(own), Some(other)) = (&new.stores, &reference.stores) {
        let other = of_bit(other, false).key();
        let is_same = of_bit(own, false).key() == other;
        // A bit that toggles is both.
        if is_same != (of_bit(own, true).inverse().key() == other) {
            return !is_same;
        }
    }
    let has_same_functions = |is_inverse: bool| {
        reference.pins.iter().all(|pin| {
            let own = new.pins.iter().find(|own| own.name == pin.name);
            let functions = own.and_then(|own| own.function.as_ref()).zip(pin.function.as_ref());
            functions.is_none_or(|(own, other)| {
                of_bit(own, is_inverse).key() == of_bit(other, false).key()
            })
        })
    };
    !has_same_functions(false) && has_same_functions(true)
}

fn place(pin: &str, arc: &Arc) -> String {
    let when = arc.when.as_ref().map(|Condition { text, .. }| format!(", {text}"));
    let from = if arc.related.is_empty() { pin } else { &arc.related };
    let kind = match arc.kind.as_str() {
        "" | "combinational" => String::new(),
        kind => format!(" {kind}"),
    };
    format!("{from} -> {pin}{kind}{}", when.unwrap_or_default())
}

impl fmt::Display for Axis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Slope => "slope",
            Self::RelatedSlope => "slope of the clock",
            Self::Load => "load",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An inverter with one delay table over two slopes and two loads.
    fn library(delays: &str, extra: &str) -> Library {
        let text = format!(
            "library (a) {{\n\
             lu_table_template (t) {{ variable_1 : input_net_transition;\n\
             variable_2 : total_output_net_capacitance; index_1 (\"0.1, 0.3\");\n\
             index_2 (\"0.01, 0.02\"); }}\n\
             cell (INV) {{ cell_leakage_power : 2;\n\
             pin (A) {{ capacitance : 0.002; }}\n\
             pin (Y) {{ function : \"!A\";\n\
             timing () {{ related_pin : A; cell_rise (t) {{ {delays} }} }}\n{extra} }} }} }}"
        );
        Library::parse(&text).unwrap()
    }

    #[test]
    fn the_same_library_has_no_difference() {
        let own = library("values (\"1, 2\", \"3, 4\");", "");
        let report = compare(&own, &own);
        let strict = Allowance { share: 0.0, time: 0.0, capacitance: 0.0, energy: 0.0, power: 0.0 };
        assert!(report.passes(&strict));
        assert_eq!(report.cells[0].comparisons.len(), 3);
    }

    #[test]
    fn differences_have_their_place() {
        let reference = library("values (\"1, 2\", \"3, 4\");", "");
        let new = library("values (\"1, 2.1\", \"3, 5\");", "");
        let report = compare(&new, &reference);
        let delays = &report.cells[0].comparisons[2];
        assert_eq!((delays.place.as_str(), delays.name.as_str()), ("A -> Y", "cell_rise"));
        let worst = delays.worst(&Allowance::default()).unwrap();
        assert!((worst.share() - 0.25).abs() < 1e-12);
        assert!((worst.point[0] - 3e-10).abs() < 1e-20 && (worst.point[1] - 2e-14).abs() < 1e-24);
        // Halfway between the second and the third of four.
        assert!((delays.typical() - 0.025).abs() < 1e-9);
        assert!((delays.mean() - 0.275e-9).abs() < 1e-18);
        assert!(!report.passes(&Allowance { share: 0.2, ..Allowance::default() }));
        assert!(report.passes(&Allowance { share: 0.26, ..Allowance::default() }));
        // An amount helps where a share does not.
        assert!(report.passes(&Allowance { time: 1e-9, ..Allowance::default() }));
    }

    #[test]
    fn points_between_and_outside_are_told_apart() {
        let reference = library("values (\"1, 2\", \"3, 4\");", "");
        let new = library("index_1 (\"0.1, 0.2\"); values (\"1, 2\", \"2, 3\");", "");
        let delays = &compare(&new, &reference).cells[0].comparisons[2];
        assert_eq!((delays.pairs.len(), delays.outside), (2, 2));
        let new = library("index_1 (\"0.05, 0.5\"); values (\"0.5, 1.5\", \"5, 6\");", "");
        let delays = &compare(&new, &reference).cells[0].comparisons[2];
        assert_eq!((delays.outside, delays.typical() < 1e-9), (0, true));
    }

    #[test]
    fn what_is_missing_is_named() {
        let states = "timing () { related_pin : B; when : \"!(B | C)\";\n\
                      cell_rise (scalar) { values (\"1\"); } }";
        let own = library("values (\"1, 2\", \"3, 4\");", "");
        let other = library("values (\"1, 2\", \"3, 4\");", states);
        let report = compare(&own, &other);
        assert_eq!(report.cells[0].missing, ["B -> Y, !(B | C)"]);
        assert!(!report.passes(&Allowance::default()));
        // An energy of zero for an edge that never happens is nothing to miss.
        let power =
            "internal_power () { related_pin : A; fall_power (scalar) { values (\"1\"); }\n";
        let zero = "rise_power (scalar) { values (\"0\"); }";
        let less = library("values (\"1, 2\", \"3, 4\");", &format!("{power} }}"));
        let more = library("values (\"1, 2\", \"3, 4\");", &format!("{power} {zero} }}"));
        assert!(compare(&less, &more).passes(&Allowance::default()));
        // The same state in other words.
        let words = library("values (\"1, 2\", \"3, 4\");", &states.replace("!(B | C)", "!C&!B"));
        assert!(compare(&words, &other).passes(&Allowance::default()));
        assert!(compare(&other, &own).passes(&Allowance::default()));
    }

    #[test]
    fn what_cannot_be_compared_does_not_pass() {
        let delays = "values (\"1, 2\", \"3, 4\");";
        let own = library(delays, "");
        let far = library("index_1 (\"5, 6\"); values (\"1, 2\", \"3, 4\");", "");
        assert!(!compare(&far, &own).passes(&Allowance::default()));
        let cell = |statements: &str| {
            Library::parse(&format!("library (a) {{ cell (b) {{ {statements} }} }}")).unwrap()
        };
        let missing = |new: &str, reference: &str| {
            compare(&cell(new), &cell(reference)).cells.remove(0).missing
        };
        assert_eq!(missing("", "cell_leakage_power : 1;"), ["`cell_leakage_power`"]);
        assert_eq!(
            missing("pin (A) { }", "pin (A) { capacitance : 1; }"),
            ["`capacitance` of `A`"]
        );
        assert_eq!(missing("pin (A) { }", "pin (A, B) { }"), ["pin `B`"]);
        let bus = missing("", "bus (D) { capacitance : 1; }");
        assert_eq!(bus, ["`bus (D)`: only single pins can be compared"]);
        // A stored bit has the names that its file gives it.
        let stored = |bit: &str| format!("ff ({bit}, n) {{ }} pin (Q) {{ function : \"{bit}\"; }}");
        assert!(missing(&stored("IQ"), &stored("state")).is_empty());
        let gate = "pin (Q) { function : \"!A\"; }";
        assert_eq!(missing(gate, &stored("state")), ["`Q` has the function `!A`, not `IQ`"]);
    }

    /// A cell can store its data or their inverse. What is at the outputs must be the same.
    #[test]
    fn exchanged_outputs_of_a_flip_flop_are_noticed() {
        let missing = |new: &str, reference: &str| {
            let cell = |text| Library::parse(&format!("library (a) {{ cell (b) {{ {text} }} }}"));
            compare(&cell(new).unwrap(), &cell(reference).unwrap()).cells.remove(0).missing
        };
        let outputs = |q: &str, qn: &str| {
            format!("pin (Q) {{ function : \"{q}\"; }} pin (QN) {{ function : \"{qn}\"; }}")
        };
        let of = |kind: &str, data: &str, q: &str, qn: &str| {
            format!("{kind} : \"{data}\"; }} {}", outputs(q, qn))
        };
        for kind in ["ff (IQ, IQN) { next_state", "latch (IQ, IQN) { data_in"] {
            let usual = of(kind, "D", "IQ", "IQN");
            let exchanged = of(kind, "D", "IQN", "IQ");
            let found = missing(&exchanged, &usual);
            let first = "`Q` has the function `IQN`, not `IQ`";
            assert_eq!(found, [first, "`QN` has the function `IQ`, not `IQN`"]);
            assert!(missing(&of(kind, "!D", "IQN", "IQ"), &usual).is_empty());
            assert!(missing(&usual, &of(kind, "!D", "!IQ", "IQ")).is_empty());
            assert_eq!(missing(&of(kind, "!D", "IQ", "IQN"), &usual).len(), 2);
            // One output only.
            assert_eq!(missing(&of(kind, "D", "IQ", "IQ"), &usual).len(), 1);
        }
        // The bit itself is in what a cell with an enable stores.
        let kind = "ff (B, N) { next_state";
        let usual = of(kind, "E&D | !E&B", "B", "N");
        assert!(missing(&of(kind, "!(E&D | !E&N)", "N", "B"), &usual).is_empty());
        assert_eq!(missing(&of(kind, "!(E&D | !E&N)", "B", "N"), &usual).len(), 2);
        // Without the data nobody knows, but both outputs must fit to each other.
        let bare = |q: &str, qn: &str| format!("ff (IQ, IQN) {{ }} {}", outputs(q, qn));
        assert!(missing(&bare("IQN", "IQ"), &bare("IQ", "IQN")).is_empty());
        assert_eq!(missing(&bare("IQ", "IQ"), &bare("IQ", "IQN")).len(), 1);
    }

    #[test]
    fn a_table_for_any_state_stands_for_each() {
        let pulse = |when: &str, width: &str| {
            library(
                "values (\"1, 2\", \"3, 4\");",
                &format!(
                    "timing () {{ related_pin : Y; timing_type : min_pulse_width; {when}\n\
                     rise_constraint (scalar) {{ values (\"{width}\"); }} }}"
                ),
            )
        };
        let report = compare(&pulse("", "2"), &pulse("when : \"A\";", "1"));
        assert!(report.cells[0].missing.is_empty());
        let width = report.cells[0].comparisons.last().unwrap();
        assert_eq!(width.place, "Y -> Y min_pulse_width, A (new: any state)");
        assert_eq!(width.pairs[0].share(), 1.0);
    }

    #[test]
    fn energies_of_states_have_a_mean_for_any_state() {
        let energy = |when: &str, value: &str| {
            format!(
                "internal_power () {{ related_pin : B; {when}\n\
                 rise_power (scalar) {{ values (\"{value}\"); }} }}\n"
            )
        };
        let delays = "values (\"1, 2\", \"3, 4\");";
        let states = energy("when : \"!A\";", "1") + &energy("when : \"A\";", "3");
        let compared = |new: &str, reference: &str| {
            compare(&library(delays, new), &library(delays, reference)).cells.remove(0)
        };
        let cell = compared(&states, &energy("", "2"));
        assert!(cell.missing.is_empty(), "{:?}", cell.missing);
        let last = cell.comparisons.last().unwrap();
        assert_eq!((&*last.name, last.typical() < 1e-9), ("rise_power", true));
        assert_eq!(last.place, "B -> Y (new: mean of the states)");
        // Of the states of the new file those count that the reference has as one.
        let states = energy("when : \"!A & C\";", "1")
            + &energy("when : \"!A & !C\";", "3")
            + &energy("when : \"A\";", "9");
        let cell = compared(&states, &energy("when : \"!A\";", "2"));
        assert!(cell.missing.is_empty(), "{:?}", cell.missing);
        assert!(cell.comparisons.last().unwrap().typical() < 1e-9);
        let cell = compared(&energy("when : \"A\";", "9"), &energy("when : \"!A\";", "2"));
        assert_eq!(cell.missing.len(), 1);
        // Zeros say that the energy counts at another pin.
        let zero = energy("when : \"A\";", "0");
        let cell = compared(&(energy("when : \"!A\";", "2") + &zero), &energy("", "2"));
        assert!(cell.comparisons.last().unwrap().typical() < 1e-9);
    }

    #[test]
    fn arcs_of_both_senses_are_told_apart() {
        let arc = |sense: &str, when: &str, delay: &str| {
            format!(
                "timing () {{ related_pin : B; timing_sense : {sense}; {when}\n\
                 cell_rise (scalar) {{ values (\"{delay}\"); }} }}\n"
            )
        };
        let [positive, negative] = ["positive_unate", "negative_unate"];
        let states = arc("non_unate", "", "9")
            + &arc(positive, "when : \"!A\";", "1")
            + &arc(negative, "when : \"A\";", "2");
        let senses = arc(negative, "", "2") + &arc(positive, "", "1");
        let delays = "values (\"1, 2\", \"3, 4\");";
        let report = compare(&library(delays, &states), &library(delays, &senses));
        let places: Vec<_> =
            report.cells[0].comparisons[3..].iter().map(|own| own.place.as_str()).collect();
        assert_eq!(places, ["B -> Y, negative_unate (new: A)", "B -> Y, positive_unate (new: !A)"]);
        assert!(report.passes(&Allowance::default()));
        // One arc for both senses has the worst of them.
        let one = arc("non_unate", "", "2");
        let report = compare(&library(delays, &senses), &library(delays, &one));
        assert!(report.passes(&Allowance::default()));
        assert_eq!(report.cells[0].comparisons.last().unwrap().pairs[0].new, 2e-9);
        let turned = arc(positive, "", "1") + &arc(negative, "", "2");
        let silent = one.replace("timing_sense : non_unate;", "");
        let report = compare(&library(delays, &turned), &library(delays, &silent));
        assert_eq!(report.cells[0].comparisons.last().unwrap().pairs[0].new, 2e-9);
        // For a state that the new file lacks, the arc of the same sense counts.
        let state = arc(positive, "when : \"!A\";", "1");
        let report =
            compare(&library(delays, &(senses.clone() + &senses)), &library(delays, &state));
        assert!(report.passes(&Allowance::default()));
    }
}
