//! What a Liberty file says about its cells, in SI units: seconds, farads, joules and watts.
//!
//! ```
//! use ohmic_liberty::format::Group;
//! use ohmic_liberty::library::Library;
//!
//! let text = r#"library (demo) {
//!   time_unit : "1ns";
//!   voltage_unit : "1V";
//!   leakage_power_unit : "1nW";
//!   capacitive_load_unit (1, pf);
//!   lu_table_template (delay) {
//!     variable_1 : input_net_transition;
//!     variable_2 : total_output_net_capacitance;
//!     index_1 ("0.01, 0.1");
//!     index_2 ("0.001, 0.003");
//!   }
//!   cell (INV) {
//!     pin (Y) {
//!       direction : output;
//!       timing () {
//!         related_pin : "A";
//!         cell_rise (delay) { values ("0.1, 0.3", "0.2, 0.4"); }
//!       }
//!     }
//!   }
//! }"#;
//! let library = Library::new(&Group::parse(text)?)?;
//! let arc = &library.cells[0].pins[0].timing[0];
//! let (name, table) = &arc.tables[0];
//! assert_eq!(name, "cell_rise");
//! // Halfway between two loads.
//! let delay = table.at(&[1e-11, 2e-15]).ok_or("within the table")?;
//! assert!((delay - 0.2e-9).abs() < 1e-15);
//! assert_eq!(table.at(&[1e-9, 2e-15]), None);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::format::{Error, Group, number};
use crate::logic::Function;

/// The names of the stored bit and its inverse in functions, as most Liberty files have them.
pub(crate) const STORED: [&str; 2] = ["IQ", "IQN"];

/// How far beyond its ends a table still counts, as a share of its last value: files round.
const ROUNDING: f64 = 1e-3;
/// The values of an index, and so also those that a table can have.
const MAX_INDEX: usize = 1000;

/// What the values of the units are in SI units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Units {
    /// Seconds.
    pub time: f64,
    /// Farads.
    pub capacitance: f64,
    /// Joules.
    pub energy: f64,
    /// Watts of leakage.
    pub power: f64,
}

/// Where delays and slopes are measured, in percent of the supply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thresholds {
    /// Of the input and the output, for the rising and the falling edge.
    pub delay: [f64; 4],
    /// The lower and the upper one for the rising edge, then for the falling edge.
    pub slope: [f64; 4],
    /// `slew_derate_from_library`.
    pub derate: f64,
}

/// A library.
#[derive(Clone, Debug)]
pub struct Library {
    /// Its name.
    pub name: String,
    /// Its thresholds.
    pub thresholds: Thresholds,
    /// Its cells in the order of the file.
    pub cells: Vec<Cell>,
}

/// A cell.
#[derive(Clone, Debug)]
pub struct Cell {
    /// Its name.
    pub name: String,
    /// `cell_leakage_power` in watts.
    pub leakage: Option<f64>,
    /// The leakage in states.
    pub states: Vec<(Condition, f64)>,
    /// Its pins. The stored bit and its inverse are `IQ` and `IQN` in their functions.
    pub pins: Vec<Pin>,
    /// What the cell stores: `next_state` of a flip-flop or `data_in` of a latch.
    pub stores: Option<Function>,
    /// Groups of pins that are not read, such as `bus (D)`.
    pub left_out: Vec<String>,
}

/// A pin.
#[derive(Clone, Debug, Default)]
pub struct Pin {
    /// Its name.
    pub name: String,
    /// What an output does.
    pub function: Option<Function>,
    /// Capacitances and limits by their names in the file, in SI units.
    pub values: Vec<(&'static str, f64)>,
    /// `timing` groups.
    pub timing: Vec<Arc>,
    /// `internal_power` groups.
    pub power: Vec<Arc>,
}

/// The state in which something holds. Without one it holds in all that have no group of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    /// As written.
    pub text: String,
    /// The same for functions that are the same.
    key: String,
}

/// A group with tables.
#[derive(Clone, Debug)]
pub struct Arc {
    /// `related_pin`.
    pub related: String,
    /// `timing_type`; that of combinational cells is `combinational`. Empty for energies.
    pub kind: String,
    /// `timing_sense`, empty if it is not given.
    pub sense: String,
    /// `when`.
    pub when: Option<Condition>,
    /// The tables with their names.
    pub tables: Vec<(String, Table)>,
}

/// What an index of a table is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// The slope of the input, or for a constraint that of the constrained pin.
    Slope,
    /// The slope of the clock or enable of a constraint.
    RelatedSlope,
    /// The load.
    Load,
}

/// Values over no, one or two indexes.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    /// The indexes, each with rising values.
    pub axes: Vec<(Axis, Vec<f64>)>,
    /// One row for each value of the first index after the other.
    pub values: Vec<f64>,
}

impl Condition {
    fn read(group: &Group) -> Result<Option<Self>, Error> {
        let Some(attribute) = group.attribute("when") else { return Ok(None) };
        let text = attribute.values.first().map_or("", |value| value.text.trim());
        let function =
            Function::parse(text).map_err(|message| Error { line: attribute.line, message })?;
        Ok(Some(Self { text: text.to_owned(), key: function.key() }))
    }

    /// Whether both hold in the same states.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.key == other.key
    }

    /// Whether the other one holds in every state in which this one does.
    #[must_use]
    pub fn is_within(&self, other: &Self) -> bool {
        let both = Function::parse(&format!("({}) & ({})", self.text, other.text));
        both.is_ok_and(|both| both.key() == self.key)
    }
}

impl Table {
    /// The value at a point with straight lines between the entries, or nothing outside of the
    /// table. The point has a value for each axis.
    #[must_use]
    pub fn at(&self, point: &[f64]) -> Option<f64> {
        if point.len() != self.axes.len() {
            return None;
        }
        // Each corner of the field around the point with its weight.
        let mut corners = vec![(0, 1.0)];
        for ((_, index), value) in self.axes.iter().zip(point) {
            let (low, share) = place(index, *value)?;
            let step = |(at, weight): (usize, f64), next: usize, own: f64| {
                (at * index.len() + low + next, weight * own)
            };
            corners = corners
                .into_iter()
                .flat_map(|corner| [step(corner, 0, 1.0 - share), step(corner, 1, share)])
                .filter(|(_, weight)| *weight != 0.0)
                .collect();
        }
        corners.into_iter().map(|(at, weight)| self.values.get(at).map(|own| own * weight)).sum()
    }

    /// The same table with the axes in this order, or nothing if it has others.
    #[must_use]
    pub fn along(&self, order: &[Axis]) -> Option<Self> {
        let own: Vec<Axis> = self.axes.iter().map(|(axis, _)| *axis).collect();
        if own == order {
            return Some(self.clone());
        }
        let [(first, rows), (second, columns)] = &self.axes[..] else { return None };
        if [*second, *first] != order {
            return None;
        }
        let turned = (0..columns.len()).flat_map(|column| {
            (0..rows.len()).map(move |row| self.values[row * columns.len() + column])
        });
        let axes = vec![(*second, columns.clone()), (*first, rows.clone())];
        Some(Self { axes, values: turned.collect() })
    }

    /// Every point with its value.
    pub fn points(&self) -> impl Iterator<Item = (Vec<f64>, f64)> + '_ {
        self.values.iter().enumerate().map(|(at, value)| {
            let mut rest = at;
            let mut point: Vec<f64> = self
                .axes
                .iter()
                .rev()
                .map(|(_, index)| {
                    let own = index[rest % index.len()];
                    rest /= index.len();
                    own
                })
                .collect();
            point.reverse();
            (point, *value)
        })
    }
}

/// The entry before a value, and how far it is to the next one.
fn place(index: &[f64], value: f64) -> Option<(usize, f64)> {
    let (first, last) = (*index.first()?, *index.last()?);
    let margin = ROUNDING * last.abs();
    if !(first - margin..=last + margin).contains(&value) {
        return None;
    }
    let value = value.clamp(first, last);
    let next = index.partition_point(|own| *own <= value).min(index.len() - 1);
    if next == 0 {
        return Some((0, 0.0));
    }
    let (before, after) = (index[next - 1], index[next]);
    Some((next - 1, (value - before) / (after - before)))
}

/// The templates and units that tables need.
struct Context<'a> {
    library: &'a Group,
    units: Units,
}

impl Library {
    /// Takes what is known of the groups of a file. Others are left out.
    pub fn new(library: &Group) -> Result<Self, Error> {
        let context = Context { library, units: units(library)? };
        let cells =
            library.groups("cell").map(|cell| context.cell(cell)).collect::<Result<_, _>>()?;
        Ok(Self {
            name: library.first_argument().to_owned(),
            thresholds: thresholds(library)?,
            cells,
        })
    }

    /// Reads a file.
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::new(&Group::parse(text)?)
    }
}

/// `1ns` or `100ps` as a number, for a unit that ends with `base`.
fn unit(library: &Group, name: &str, base: &str, default: f64) -> Result<f64, Error> {
    let Some(attribute) = library.attribute(name) else { return Ok(default) };
    let text: String = attribute.values.iter().map(|value| value.text.as_str()).collect();
    let text = text.trim().to_ascii_lowercase();
    let known = text.strip_suffix(base).and_then(|text| {
        let scales = [('m', 1e-3), ('u', 1e-6), ('n', 1e-9), ('p', 1e-12), ('f', 1e-15)];
        let scale = scales.iter().find_map(|(c, scale)| Some((text.strip_suffix(*c)?, *scale)));
        let (count, scale) = scale.unwrap_or((text, 1.0));
        let count: f64 = if count.is_empty() { 1.0 } else { count.trim().parse().ok()? };
        Some(count * scale)
    });
    known.filter(|value| value.is_finite() && *value > 0.0).ok_or_else(|| Error {
        line: attribute.line,
        message: format!("`{name}` is no unit that is known, such as `1n{base}`"),
    })
}

fn units(library: &Group) -> Result<Units, Error> {
    let volts = unit(library, "voltage_unit", "v", 1.0)?;
    let capacitance = unit(library, "capacitive_load_unit", "f", 1e-12)?;
    Ok(Units {
        time: unit(library, "time_unit", "s", 1e-9)?,
        capacitance,
        energy: capacitance * volts * volts,
        power: unit(library, "leakage_power_unit", "w", 1e-9)?,
    })
}

fn thresholds(library: &Group) -> Result<Thresholds, Error> {
    let read = |name: &str, default: f64| library.number(name).map(|own| own.unwrap_or(default));
    Ok(Thresholds {
        delay: [
            read("input_threshold_pct_rise", 50.0)?,
            read("input_threshold_pct_fall", 50.0)?,
            read("output_threshold_pct_rise", 50.0)?,
            read("output_threshold_pct_fall", 50.0)?,
        ],
        slope: [
            read("slew_lower_threshold_pct_rise", 20.0)?,
            read("slew_upper_threshold_pct_rise", 80.0)?,
            read("slew_lower_threshold_pct_fall", 20.0)?,
            read("slew_upper_threshold_pct_fall", 80.0)?,
        ],
        derate: read("slew_derate_from_library", 1.0)?,
    })
}

/// The numbers of texts such as `"1, 2"`.
fn numbers(group: &Group, name: &str) -> Result<Option<Vec<f64>>, Error> {
    let Some(attribute) = group.attribute(name) else { return Ok(None) };
    let texts = attribute.values.iter().flat_map(|value| value.text.split([',', ' ', '\t', '\n']));
    let texts = texts.map(str::trim).filter(|text| !text.is_empty());
    texts.map(|text| number(text, attribute.line)).collect::<Result<_, _>>().map(Some)
}

impl Context<'_> {
    fn cell(&self, group: &Group) -> Result<Cell, Error> {
        let mut states: Vec<(Condition, f64)> = Vec::new();
        for own in group.groups("leakage_power") {
            let (when, value) = (Condition::read(own)?, own.number("value")?);
            let (Some(when), Some(value)) = (when, value) else { continue };
            let value = value * self.units.power;
            // One for each supply.
            match states.iter_mut().find(|(known, _)| known.is_same(&when)) {
                Some((_, sum)) => *sum += value,
                None => states.push((when, value)),
            }
        }
        let mut pins: Vec<Pin> = Vec::new();
        for own in group.groups("pin") {
            let mut pin = self.pin(own)?;
            if let Some(function) = &mut pin.function {
                name_stored(group, function);
            }
            // One group can be for several pins.
            for name in own.arguments.iter().flat_map(|value| value.text.split_whitespace()) {
                pins.push(Pin { name: name.to_owned(), ..pin.clone() });
            }
        }
        let others = ["bus", "bundle"].into_iter().flat_map(|kind| group.groups(kind));
        Ok(Cell {
            name: group.first_argument().to_owned(),
            leakage: group.number("cell_leakage_power")?.map(|own| own * self.units.power),
            states,
            pins,
            stores: stored(group)?,
            left_out: others
                .map(|own| format!("{} ({})", own.name, own.first_argument()))
                .collect(),
        })
    }

    fn pin(&self, group: &Group) -> Result<Pin, Error> {
        let Units { time, capacitance, energy, .. } = self.units;
        let mut pin = Pin { function: function(group, "function")?, ..Pin::default() };
        for (name, unit) in [
            ("capacitance", capacitance),
            ("rise_capacitance", capacitance),
            ("fall_capacitance", capacitance),
            ("max_capacitance", capacitance),
            ("max_transition", time),
        ] {
            if let Some(value) = group.number(name)? {
                pin.values.push((name, value * unit));
            }
        }
        pin.timing =
            group.groups("timing").map(|own| self.arc(own, time)).collect::<Result<_, _>>()?;
        for arc in &mut pin.timing {
            if arc.kind.is_empty() {
                "combinational".clone_into(&mut arc.kind);
            }
        }
        for own in group.groups("internal_power") {
            let arc = self.arc(own, energy)?;
            let is_other = own.attribute("related_pg_pin").is_some();
            let same = |known: &&mut Arc| known.is_same_event(&arc) && known.is_same_state(&arc);
            match pin.power.iter_mut().find(same) {
                Some(known) if is_other => known.add(&arc),
                _ => pin.power.push(arc),
            }
        }
        Ok(pin)
    }

    fn arc(&self, group: &Group, unit: f64) -> Result<Arc, Error> {
        let mut tables = Vec::new();
        for item in &group.items {
            let crate::format::Item::Group(own) = item else { continue };
            // Current sources and the like have groups in groups.
            if own.attribute("values").is_some() {
                tables.push((own.name.clone(), self.table(own, unit)?));
            }
        }
        Ok(Arc {
            related: group.text("related_pin").unwrap_or_default().trim().to_owned(),
            kind: group.text("timing_type").unwrap_or_default().to_owned(),
            sense: group.text("timing_sense").unwrap_or_default().to_owned(),
            when: Condition::read(group)?,
            tables,
        })
    }

    fn table(&self, group: &Group, unit: f64) -> Result<Table, Error> {
        let fail = |message: String| Error { line: group.line, message };
        let template = group.first_argument();
        // Tables of energies have templates of their own, which can have the same names.
        let mut templates = ["lu_table_template", "power_lut_template"];
        if group.name.ends_with("power") {
            templates.reverse();
        }
        let mut own = templates.iter().flat_map(|kind| self.library.groups(kind));
        let template = match own.find(|own| own.first_argument() == template) {
            Some(own) => Some(own),
            None if template.is_empty() || template == "scalar" => None,
            None => return Err(fail(format!("there is no template `{template}`"))),
        };
        let mut axes = Vec::new();
        for place in ["1", "2", "3"] {
            let variable = template.and_then(|own| own.text(&format!("variable_{place}")));
            let Some(variable) = variable else { break };
            let (axis, unit) = match variable {
                "input_net_transition" | "input_transition_time" | "constrained_pin_transition" => {
                    (Axis::Slope, self.units.time)
                }
                "related_pin_transition" => (Axis::RelatedSlope, self.units.time),
                "total_output_net_capacitance" => (Axis::Load, self.units.capacitance),
                other => return Err(fail(format!("the variable `{other}` is not supported"))),
            };
            let name = format!("index_{place}");
            let index = match numbers(group, &name)? {
                Some(index) => index,
                None => template
                    .map(|own| numbers(own, &name))
                    .transpose()?
                    .flatten()
                    .unwrap_or_default(),
            };
            let rises = index.windows(2).all(|pair| pair[0] < pair[1]);
            if index.is_empty() || index.len() > MAX_INDEX || !rises {
                return Err(fail(format!("`{name}` needs 1 to {MAX_INDEX} rising numbers")));
            }
            axes.push((axis, index.into_iter().map(|own| own * unit).collect::<Vec<_>>()));
        }
        // The slope of the pin itself has either name if there is no other.
        if let [(axis @ Axis::RelatedSlope, _)] = &mut axes[..] {
            *axis = Axis::Slope;
        }
        let values = numbers(group, "values")?.unwrap_or_default();
        let size: usize = axes.iter().map(|(_, index)| index.len()).product();
        if values.len() != size {
            return Err(fail(format!("the table needs {size} values, but has {}", values.len())));
        }
        Ok(Table { axes, values: values.into_iter().map(|value| value * unit).collect() })
    }
}

fn function(group: &Group, name: &str) -> Result<Option<Function>, Error> {
    let Some(attribute) = group.attribute(name) else { return Ok(None) };
    let text = attribute.values.first().map_or("", |value| &value.text);
    Function::parse(text).map(Some).map_err(|message| Error { line: attribute.line, message })
}

/// The group of a cell that stores a bit.
fn storage(cell: &Group) -> Option<&Group> {
    ["ff", "latch"].into_iter().flat_map(|kind| cell.groups(kind)).next()
}

/// What a cell stores.
fn stored(cell: &Group) -> Result<Option<Function>, Error> {
    let Some(storage) = storage(cell) else { return Ok(None) };
    let mut found = match function(storage, "next_state")? {
        None => function(storage, "data_in")?,
        found => found,
    };
    if let Some(function) = &mut found {
        name_stored(cell, function);
    }
    Ok(found)
}

/// Gives the stored bit and its inverse the usual names, as each file has its own.
fn name_stored(cell: &Group, function: &mut Function) {
    let Some(storage) = storage(cell) else { return };
    let own = |name: &str| storage.arguments.iter().position(|value| value.text == name);
    function
        .rename(|name| own(name).and_then(|at| STORED.get(at)).map_or(name, |new| new).to_owned());
}

impl Arc {
    /// Whether both are for the same pins and event.
    #[must_use]
    pub fn is_same_event(&self, other: &Self) -> bool {
        (&self.related, &self.kind) == (&other.related, &other.kind)
    }

    /// Whether both hold in the same states.
    #[must_use]
    pub fn is_same_state(&self, other: &Self) -> bool {
        match (&self.when, &other.when) {
            (None, None) => true,
            (Some(own), Some(other)) => own.is_same(other),
            _ => false,
        }
    }

    /// The table with this name.
    #[must_use]
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|(own, _)| own == name).map(|(_, table)| table)
    }

    /// Adds the energies that another supply gives.
    fn add(&mut self, other: &Self) {
        for (name, table) in &other.tables {
            match self.tables.iter_mut().find(|(own, _)| own == name) {
                Some((_, own)) if own.axes == table.axes => {
                    own.values.iter_mut().zip(&table.values).for_each(|(own, new)| *own += new);
                }
                Some(_) => {}
                None => self.tables.push((name.clone(), table.clone())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "library (demo) {\n time_unit : 10ps;\n capacitive_load_unit (100, ff);\n\
                        leakage_power_unit : \"1uW\";\n voltage_unit : 100mV;\n\
                        lu_table_template (t) { variable_1 : total_output_net_capacitance;\n\
                        variable_2 : input_net_transition; index_1 (\"1, 2\"); index_2 (\"1, 3, 5\"); }\n";

    fn table(statements: &str) -> Result<Table, Error> {
        let text = format!(
            "{HEAD}cell (a) {{ pin (Y) {{ timing () {{ related_pin : A;\n{statements}\n}} }} }} }}"
        );
        Library::parse(&text).map(|library| library.cells[0].pins[0].timing[0].tables[0].1.clone())
    }

    #[test]
    fn units_and_the_order_of_the_axes_count() {
        let own = table("cell_rise (t) { values (\"1, 2, 3\", \"4, 5, 6\"); }").unwrap();
        assert_eq!(own.axes[0].0, Axis::Load);
        assert!((own.axes[0].1[1] - 2e-13).abs() < 1e-20);
        let turned = own.along(&[Axis::Slope, Axis::Load]).unwrap();
        let near = |found: Option<f64>, wanted: f64| (found.unwrap() - wanted).abs() < 1e-20;
        assert!(near(turned.at(&[3e-11, 2e-13]), 5e-11));
        assert!(near(own.at(&[1.5e-13, 2e-11]), 3e-11));
        assert!(near(own.at(&[2e-13, 5.001e-11]), 6e-11));
        assert_eq!(own.at(&[2e-13, 6e-11]), None);
        assert_eq!(turned.points().nth(1).unwrap().0, [1e-11, 2e-13]);
        assert!(own.along(&[Axis::Slope]).is_none());
        let units = units(&Group::parse(&format!("{HEAD}}}")).unwrap()).unwrap();
        assert!((units.energy - 1e-15).abs() < 1e-24 && units.power == 1e-6);
    }

    #[test]
    fn energies_have_templates_of_their_own() {
        let template = |kind: &str, index: &str| {
            format!("{kind} (t) {{ variable_1 : input_net_transition; index_1 (\"{index}\"); }}\n")
        };
        let text = format!(
            "library (a) {{ {}{} cell (b) {{ pin (Y) {{\n\
             timing () {{ cell_rise (t) {{ values (\"1, 2\"); }} }}\n\
             internal_power () {{ rise_power (t) {{ values (\"1, 2\"); }} }} }} }} }}",
            template("lu_table_template", "1, 2"),
            template("power_lut_template", "3, 4"),
        );
        let pin = Library::parse(&text).unwrap().cells.remove(0).pins.remove(0);
        let last = |arc: &Arc| arc.tables[0].1.axes[0].1[1];
        assert!((last(&pin.timing[0]) - 2e-9).abs() < 1e-18);
        assert!((last(&pin.power[0]) - 4e-9).abs() < 1e-18);
    }

    #[test]
    fn tables_that_make_no_sense_name_their_line() {
        for (text, part) in [
            ("cell_rise (t) { values (\"1, 2\"); }", "needs 6 values, but has 2"),
            ("cell_rise (t) { index_1 (\"2, 1\"); values (\"1\"); }", "rising numbers"),
            ("cell_rise (u) { values (\"1\"); }", "no template `u`"),
            ("cell_rise (t) { values (\"1, 2, x, 4, 5, 6\"); }", "`x` is not a number"),
            ("cell_rise (t) { values (\"1, 2, nan, 4, 5, 6\"); }", "`nan` is not a number"),
            ("when : \"A &\"; cell_rise (scalar) { values (\"1\"); }", "ends where"),
        ] {
            let error = table(text).unwrap_err();
            assert!(error.message.contains(part), "{text}: {error}");
            assert_eq!(error.line, 9, "{text}");
        }
        assert_eq!(
            table("cell_rise (scalar) { values (\"3\"); }").unwrap().at(&[]).unwrap(),
            3e-11
        );
        let error = Library::parse("library (a) {\n time_unit : 1h;\n}").unwrap_err();
        assert_eq!((error.line, error.message.contains("`time_unit`")), (2, true));
    }

    #[test]
    fn energies_of_several_supplies_add_up() {
        let group = |pin: &str, value: &str| {
            format!(
                "internal_power () {{ related_pin : A; related_pg_pin : {pin};\n\
                 rise_power (scalar) {{ values (\"{value}\"); }} }}\n"
            )
        };
        let text = format!(
            "library (a) {{ cell (b) {{ pin (Y) {{ {}{} }} }} }}",
            group("VDD", "1"),
            group("VSS", "2")
        );
        let library = Library::parse(&text).unwrap();
        let power = &library.cells[0].pins[0].power;
        assert_eq!(power.len(), 1);
        assert_eq!(power[0].table("rise_power").unwrap().values, [3e-12]);
    }

    #[test]
    fn damaged_files_are_errors_and_no_panics() {
        let good = format!(
            "{HEAD}cell (a) {{ pin (Y) {{ function : \"!A\"; timing () {{ related_pin : A;\n\
             when : \"!B\"; cell_rise (t) {{ values (\"1, 2, 3\", \"4, 5, 6\"); }} }} }} }} }}"
        );
        let library = Library::parse(&good).unwrap();
        assert_eq!(crate::compare::compare(&library, &library).cells.len(), 1);
        for at in 0..good.len() {
            assert!(Library::parse(&good[..at]).is_err(), "{at}");
            for other in ["", "}", "{", "\"", "-", "9e999", "(", "\\", "\u{e9}"] {
                let text = format!("{}{other}{}", &good[..at], &good[at + 1..]);
                if let Ok(damaged) = Library::parse(&text) {
                    let report = crate::compare::compare(&damaged, &library);
                    let points = report.cells.iter().flat_map(|cell| &cell.comparisons);
                    assert!(points.flat_map(|own| &own.pairs).all(|pair| pair.new.is_finite()));
                }
            }
        }
    }
}
