//! Writes what was measured as the groups of a Liberty file.

use std::collections::BTreeSet;

use super::file::{Supply, Thresholds, rails};
use super::measure::{Job, Measured, Readings};
use super::model::{STORED, Storage};
use super::trace::Timing;
use crate::format::{Group, Value};

/// The units of the file: nanoseconds, picofarads, and with them picojoules and nanowatts.
pub(super) const NANO: f64 = 1e9;
pub(super) const PICO: f64 = 1e12;

/// What every library begins with.
pub(super) struct Header<'a> {
    pub(super) name: &'a str,
    pub(super) conditions: &'a str,
    pub(super) comment: String,
    pub(super) celsius: f64,
    pub(super) supplies: &'a [Supply],
    pub(super) thresholds: Thresholds,
    pub(super) max_transition: f64,
}

/// A number with enough digits for every use.
pub(super) fn text_of(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return "0".to_owned();
    }
    let digits = (6 - value.abs().log10().floor() as i32).clamp(0, 12) as usize;
    let text = format!("{value:.digits$}");
    if !text.contains('.') {
        return text;
    }
    let short = text.trim_end_matches('0').trim_end_matches('.');
    if matches!(short, "0" | "-0") { format!("{value:.6e}") } else { short.to_owned() }
}

fn number(value: f64) -> Value {
    Value::word(text_of(value))
}

/// Numbers in one text.
fn row(values: impl IntoIterator<Item = f64>) -> Value {
    Value::quoted(values.into_iter().map(text_of).collect::<Vec<_>>().join(", "))
}

/// A table over slopes, and perhaps a second index. `values` has a row for each slope.
pub(super) fn table(
    name: &str,
    template: &str,
    first: &[f64],
    second: Option<(&[f64], f64)>,
    values: &[f64],
) -> Group {
    let mut table = Group::new(name, "");
    table.arguments.push(Value::word(template));
    table.list("index_1", vec![row(first.iter().map(|value| value * NANO))]);
    let width = second.map_or(values.len(), |(second, _)| second.len());
    if let Some((second, unit)) = second {
        table.list("index_2", vec![row(second.iter().map(|value| value * unit))]);
    }
    let rows = values.chunks(width.max(1)).map(|values| row(values.iter().copied()));
    table.list("values", rows.collect());
    table
}

fn template(kind: &str, name: String, variables: &[&str], sizes: &[usize]) -> Group {
    let mut template = Group::new(kind, "");
    template.arguments.push(Value::word(name));
    for (at, variable) in variables.iter().enumerate() {
        template.set(&format!("variable_{}", at + 1), Value::word(*variable));
    }
    for (at, size) in sizes.iter().enumerate() {
        // Every table has its own numbers.
        let index = row((1..=*size).map(|value| value as f64));
        template.list(&format!("index_{}", at + 1), vec![index]);
    }
    template
}

/// The library without its cells. `sizes` are how many loads the tables have.
pub(super) fn library(
    header: &Header<'_>,
    slopes: usize,
    sizes: &BTreeSet<usize>,
    constraints: usize,
) -> Group {
    let mut library = Group::new("library", header.name);
    library.set("comment", Value::quoted(header.comment.as_str()));
    library.set("delay_model", Value::word("table_lookup"));
    for (name, unit) in [
        ("time_unit", "1ns"),
        ("voltage_unit", "1V"),
        ("current_unit", "1mA"),
        ("pulling_resistance_unit", "1kohm"),
        ("leakage_power_unit", "1nW"),
    ] {
        library.set(name, Value::quoted(unit));
    }
    library.list("capacitive_load_unit", vec![Value::word("1"), Value::word("pf")]);
    let volts = rails(header.supplies).map_or(0.0, |(_, high)| high);
    library.set("nom_process", number(1.0));
    library.set("nom_temperature", number(header.celsius));
    library.set("nom_voltage", number(volts));
    let Thresholds { delay, low, high, derate } = header.thresholds;
    for side in ["input", "output"] {
        library.set(&format!("{side}_threshold_pct_rise"), number(100.0 * delay));
        library.set(&format!("{side}_threshold_pct_fall"), number(100.0 * delay));
    }
    for edge in ["rise", "fall"] {
        library.set(&format!("slew_lower_threshold_pct_{edge}"), number(100.0 * low));
        library.set(&format!("slew_upper_threshold_pct_{edge}"), number(100.0 * high));
    }
    library.set("slew_derate_from_library", number(derate));
    library.set("default_max_transition", number(header.max_transition * NANO));
    // Limits of fanout count each input as one.
    library.set("default_fanout_load", number(1.0));
    for name in [
        "default_cell_leakage_power",
        "default_inout_pin_cap",
        "default_input_pin_cap",
        "default_output_pin_cap",
    ] {
        library.set(name, number(0.0));
    }
    for supply in header.supplies {
        library.list("voltage_map", vec![Value::quoted(&*supply.name), number(supply.volts)]);
    }
    let mut conditions = Group::new("operating_conditions", header.conditions);
    conditions.set("process", number(1.0));
    conditions.set("temperature", number(header.celsius));
    conditions.set("voltage", number(volts));
    conditions.set("tree_type", Value::quoted("balanced_tree"));
    library.push(conditions);
    library.set("default_operating_conditions", Value::quoted(header.conditions));
    let load = "total_output_net_capacitance";
    for size in sizes {
        let sizes = [slopes, *size];
        let name = |kind| format!("{kind}_{slopes}x{size}");
        let delay =
            template("lu_table_template", name("delay"), &["input_net_transition", load], &sizes);
        library.push(delay);
        let energy = ["input_transition_time", load];
        library.push(template("power_lut_template", name("energy"), &energy, &sizes));
    }
    let name = format!("energy_{slopes}");
    library.push(template("power_lut_template", name, &["input_transition_time"], &[slopes]));
    let both = ["related_pin_transition", "constrained_pin_transition"];
    let name = format!("constraint_{constraints}x{constraints}");
    library.push(template("lu_table_template", name, &both, &[constraints; 2]));
    let name = format!("width_{constraints}");
    library.push(template("lu_table_template", name, &both[1..], &[constraints]));
    library
}

/// How an arc is called in the file.
#[derive(Clone, Copy, PartialEq)]
struct Kind {
    sense: &'static str,
    timing: Option<&'static str>,
}

/// The arcs from one input to one output in one state of the others, or in all.
struct Arc<'a> {
    when: Option<String>,
    rise: Vec<&'a Measured>,
    fall: Vec<&'a Measured>,
}

/// All events of these groups in one for any state.
fn together<'a>(groups: &[Arc<'a>]) -> Arc<'a> {
    let rise = groups.iter().flat_map(|group| group.rise.iter().copied()).collect();
    let fall = groups.iter().flat_map(|group| group.fall.iter().copied()).collect();
    Arc { when: None, rise, fall }
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0), |(sum, count), value| (sum + value, count + 1));
    sum / f64::from(count.max(1))
}

impl Job<'_> {
    /// The group of the cell. `limits` are its constraints, for each input.
    pub(super) fn group(
        &self,
        readings: &Readings,
        supplies: &[Supply],
        mut limits: Vec<Vec<Group>>,
    ) -> Group {
        let model = &self.cell.model;
        let mut cell = Group::new("cell", &self.cell.name);
        if let Some(area) = self.cell.area {
            cell.set("area", number(area));
        }
        if let Some(footprint) = &self.cell.footprint {
            cell.set("cell_footprint", Value::quoted(footprint.as_str()));
        }
        let powers = readings.leakage.iter().map(|(_, power)| *power);
        cell.set("cell_leakage_power", number(mean(powers) * NANO));
        // A tie cell has no state beside the only one.
        let states = if model.inputs.is_empty() { &[] } else { &readings.leakage[..] };
        for (situation, power) in states {
            let mut leakage = Group::new("leakage_power", "");
            leakage.set("when", Value::quoted(model.state(*situation, None, true)));
            leakage.set("value", number(power * NANO));
            cell.push(leakage);
        }
        for supply in supplies {
            cell.push(supply_pin(supply, supplies));
        }
        if let Some(storage) = &model.storage {
            cell.push(self.storage(storage));
        }
        for (at, limits) in limits.iter_mut().enumerate() {
            cell.push(self.input(at, readings, supplies, std::mem::take(limits)));
        }
        for at in 0..model.outputs.len() {
            cell.push(self.output(at, readings, supplies));
        }
        cell
    }

    fn storage(&self, storage: &Storage) -> Group {
        let (name, attributes) = match storage {
            Storage::FlipFlop { .. } => ("ff", ["clocked_on", "next_state"]),
            Storage::Latch { .. } => ("latch", ["enable", "data_in"]),
        };
        let mut group = Group::new(name, "");
        group.arguments = STORED.map(Value::word).to_vec();
        group.set(attributes[0], Value::quoted(storage.gate().to_string()));
        group.set(attributes[1], Value::quoted(storage.data().to_string()));
        let forces = storage.forces();
        for (name, function) in [("clear", &forces.clear), ("preset", &forces.preset)] {
            if let Some(function) = function {
                group.set(name, Value::quoted(function.to_string()));
            }
        }
        if let Some(both) = forces.both {
            for (at, level) in both.iter().enumerate() {
                let name = format!("clear_preset_var{}", at + 1);
                group.set(&name, Value::word(if *level { "H" } else { "L" }));
            }
        }
        group
    }

    fn pin(&self, name: &str, direction: &str, supplies: &[Supply]) -> Group {
        let mut pin = Group::new("pin", name);
        pin.set("direction", Value::word(direction));
        let rail =
            |volts: f64| supplies.iter().find(|supply| !supply.is_well && supply.volts == volts);
        for (name, volts) in
            [("related_power_pin", self.scale.high), ("related_ground_pin", self.scale.low)]
        {
            if let Some(supply) = rail(volts) {
                pin.set(name, Value::quoted(&*supply.name));
            }
        }
        pin
    }

    fn input(
        &self,
        at: usize,
        readings: &Readings,
        supplies: &[Supply],
        limits: Vec<Group>,
    ) -> Group {
        let model = &self.cell.model;
        let mut pin = self.pin(&model.inputs[at], "input", supplies);
        let gate = model.storage.as_ref().map(Storage::gate);
        if gate.is_some_and(|gate| gate.names().contains(&model.inputs[at])) {
            pin.set("clock", Value::word("true"));
        }
        let of_edge = |rises: bool| {
            let events = readings.active.iter().chain(&readings.quiet);
            let own = events.filter(move |own| own.event.input == at && own.event.rises() == rises);
            // The table of a quiet event is smaller, but it counts as much.
            own.map(|own| mean(own.readings.iter().map(|reading| reading.capacitance))).collect()
        };
        let edges: [Vec<f64>; 2] = [of_edge(true), of_edge(false)];
        let [rise, fall] = edges.each_ref().map(|edge| mean(edge.iter().copied()) * PICO);
        pin.set("capacitance", number(f64::midpoint(rise, fall)));
        for (name, value, all) in [("rise", rise, &edges[0]), ("fall", fall, &edges[1])] {
            pin.set(&format!("{name}_capacitance"), number(value));
            let least = all.iter().copied().fold(f64::INFINITY, f64::min) * PICO;
            let most = all.iter().copied().fold(f64::NEG_INFINITY, f64::max) * PICO;
            pin.list(&format!("{name}_capacitance_range"), vec![number(least), number(most)]);
        }
        pin.set("max_transition", number(self.largest_slope() * NANO));
        limits.into_iter().for_each(|limit| pin.push(limit));
        for arc in self.hidden(readings, at) {
            let mut power = Group::new("internal_power", "");
            if let Some(when) = &arc.when {
                power.set("when", Value::quoted(when.as_str()));
            }
            self.energies(&mut power, &arc, None);
            pin.push(power);
        }
        pin
    }

    /// The events of an input for the energies that count at it: none if each switches an output.
    /// Several states have a group each, with zeros where an output switches, and there is none
    /// without `when`: OpenSTA adds that to the group of the state, and so counts twice.
    fn hidden<'a>(&self, readings: &'a Readings, input: usize) -> Vec<Arc<'a>> {
        let own = |own: &&Measured| own.event.input == input;
        if !readings.quiet.iter().any(|event| own(&event)) {
            return Vec::new();
        }
        let is_quiet = !readings.active.iter().any(|event| own(&event));
        let mut arcs = self.states(readings.quiet.iter().chain(&readings.active).filter(own));
        if arcs.len() == 1 && is_quiet {
            arcs.iter_mut().for_each(|arc| arc.when = None);
        }
        arcs
    }

    pub(super) fn largest_slope(&self) -> f64 {
        self.slopes.last().copied().unwrap_or(0.0)
    }

    fn output(&self, at: usize, readings: &Readings, supplies: &[Supply]) -> Group {
        let model = &self.cell.model;
        let mut pin = self.pin(&model.outputs[at].name, "output", supplies);
        pin.set("function", Value::quoted(model.outputs[at].function.to_string()));
        let own: Vec<Measured> =
            readings.active.iter().filter(|own| model.changes(own.event)[at]).cloned().collect();
        pin.set("max_capacitance", number(self.largest_load(&own, at) * PICO));
        for (input, name) in model.inputs.iter().enumerate() {
            let arcs = self.arcs(&own, input);
            for arc in &arcs {
                for kind in self.kinds(arc, at) {
                    let mut timing = Group::new("timing", "");
                    timing.set("related_pin", Value::quoted(name.as_str()));
                    if let Some(when) = &arc.when {
                        timing.set("when", Value::quoted(when.as_str()));
                        timing.set("sdf_cond", Value::quoted(sdf(when)));
                    }
                    timing.set("timing_sense", Value::word(kind.sense));
                    if let Some(kind) = kind.timing {
                        timing.set("timing_type", Value::word(kind));
                    }
                    self.timings(&mut timing, arc, at, kind);
                    pin.push(timing);
                }
            }
            // The first of several arcs is for any state. OpenSTA takes the mean of it and the one
            // for the state, so energies have only the latter.
            for arc in &arcs[usize::from(arcs.len() > 1)..] {
                let mut power = Group::new("internal_power", "");
                power.set("related_pin", Value::quoted(name.as_str()));
                if let Some(when) = &arc.when {
                    power.set("when", Value::quoted(when.as_str()));
                }
                self.energies(&mut power, arc, Some(at));
                pin.push(power);
            }
        }
        pin
    }

    /// The largest load at which no slope is larger than those of the table.
    fn largest_load(&self, own: &[Measured], output: usize) -> f64 {
        let loads = &self.cell.loads;
        let slope = |load: usize| {
            let readings =
                own.iter().flat_map(|own| own.readings.iter().skip(load).step_by(loads.len()));
            let slopes =
                readings.filter_map(|reading| reading.timings[output].map(|own| own.slope));
            slopes.fold(0.0, f64::max)
        };
        let limit = self.largest_slope();
        let mut before = (loads[0], slope(0));
        for (at, load) in loads.iter().enumerate().skip(1) {
            let now = (*load, slope(at));
            if now.1 > limit {
                // There is no smaller load in the table that would do.
                let share = ((limit - before.1) / (now.1 - before.1)).max(0.0);
                return before.0 + (now.0 - before.0) * share;
            }
            before = now;
        }
        before.0
    }

    /// The events of one input that switch an output: a group for each state of the other pins if
    /// there are several, and one for all.
    fn arcs<'a>(&self, measured: &'a [Measured], input: usize) -> Vec<Arc<'a>> {
        let mut groups = self.states(measured.iter().filter(|own| own.event.input == input));
        if groups.is_empty() {
            return groups;
        }
        let all = together(&groups);
        // Of the arcs of a clock only the worst is of use.
        if groups.len() == 1 || self.cell.model.storage.is_some() {
            groups.clear();
        }
        groups.insert(0, all);
        groups
    }

    /// A group for each state of the pins other than the one that changes.
    fn states<'a>(&self, measured: impl Iterator<Item = &'a Measured>) -> Vec<Arc<'a>> {
        let mut groups: Vec<Arc<'a>> = Vec::new();
        for own in measured {
            // Of a pair of events, there and back, the lower situation gives the name.
            let event = own.event;
            let low = if event.rises() { event.before } else { event.after };
            let when = Some(self.cell.model.state(low, Some(event.input), true));
            let at = groups.iter().position(|group| group.when == when).unwrap_or_else(|| {
                groups.push(Arc { when, rise: Vec::new(), fall: Vec::new() });
                groups.len() - 1
            });
            let group = &mut groups[at];
            if event.rises() { group.rise.push(own) } else { group.fall.push(own) }
        }
        groups
    }

    /// What tools have to know about the arcs of a group. Clear and preset have one each, and so has
    /// each direction of an exclusive or: a tool that follows an edge must not take the delay of
    /// the state in which the output goes the other way.
    fn kinds(&self, arc: &Arc<'_>, output: usize) -> Vec<Kind> {
        let mut kinds = Vec::new();
        for own in arc.rise.iter().chain(&arc.fall) {
            let kind = self.kind_of(own, output);
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        kinds
    }

    fn kind_of(&self, own: &Measured, output: usize) -> Kind {
        let model = &self.cell.model;
        let event = own.event;
        let goes_high = model.levels(event.after)[output] == Some(true);
        let sense = if event.rises() == goes_high { "positive_unate" } else { "negative_unate" };
        let [before, after] = [event.before, event.after].map(|place| model.forced(place.inputs));
        if model.storage.is_none() {
            Kind { sense, timing: None }
        } else if before != after {
            Kind { sense, timing: Some(if goes_high { "preset" } else { "clear" }) }
        } else if !model.is_open(event.before.inputs) && model.is_open(event.after.inputs) {
            let edge = if event.rises() { "rising_edge" } else { "falling_edge" };
            Kind { sense: "non_unate", timing: Some(edge) }
        } else {
            Kind { sense, timing: None }
        }
    }

    /// The worst delay and slope at each point, for each edge of the output.
    fn timings(&self, group: &mut Group, arc: &Arc<'_>, output: usize, kind: Kind) {
        let model = &self.cell.model;
        let name = format!("delay_{}x{}", self.slopes.len(), self.cell.loads.len());
        for (edge, level) in [("rise", true), ("fall", false)] {
            let own: Vec<&&Measured> = arc
                .rise
                .iter()
                .chain(&arc.fall)
                .filter(|own| model.levels(own.event.after)[output] == Some(level))
                .filter(|own| self.kind_of(own, output) == kind)
                .collect();
            if own.is_empty() {
                continue;
            }
            let worst = |value: fn(Timing) -> f64| -> Vec<f64> {
                let points = 0..self.slopes.len() * self.cell.loads.len();
                let at = |point: usize| {
                    let readings = own.iter().filter_map(|own| own.readings[point].timings[output]);
                    readings.map(value).fold(f64::NEG_INFINITY, f64::max) * NANO
                };
                points.map(at).collect()
            };
            for (table_name, values) in [
                (format!("cell_{edge}"), worst(|timing| timing.delay)),
                (format!("{edge}_transition"), worst(|timing| timing.slope)),
            ] {
                let loads = Some((&self.cell.loads[..], PICO));
                group.push(table(&table_name, &name, self.slopes, loads, &values));
            }
        }
    }

    /// The mean energy at each point: for the edges of an output, or those of the input itself,
    /// which has none where the energy counts at an output.
    fn energies(&self, group: &mut Group, arc: &Arc<'_>, output: Option<usize>) {
        let model = &self.cell.model;
        let loads = if output.is_some() { &self.cell.loads[..] } else { &[] };
        let name = match output {
            Some(_) => format!("energy_{}x{}", self.slopes.len(), loads.len()),
            None => format!("energy_{}", self.slopes.len()),
        };
        for (edge, level) in [("rise", true), ("fall", false)] {
            let is_own = |own: &&&Measured| match output {
                Some(output) => model.levels(own.event.after)[output] == Some(level),
                None => own.event.rises() == level,
            };
            let mut own: Vec<&&Measured> =
                arc.rise.iter().chain(&arc.fall).filter(is_own).collect();
            if own.is_empty() {
                continue;
            }
            if output.is_none() {
                own.retain(|own| !model.changes(own.event).contains(&true));
            }
            if own.is_empty() {
                let mut zero = Group::new(&format!("{edge}_power"), "");
                zero.arguments.push(Value::word("scalar"));
                zero.list("values", vec![row([0.0])]);
                group.push(zero);
                continue;
            }
            let points = 0..self.slopes.len() * loads.len().max(1);
            let at = |point: usize| mean(own.iter().map(|own| own.readings[point].energy)) * PICO;
            let second = output.map(|_| (loads, PICO));
            let values: Vec<f64> = points.map(at).collect();
            group.push(table(&format!("{edge}_power"), &name, self.slopes, second, &values));
        }
    }
}

/// `A & !B` as delays in SDF files have it.
fn sdf(when: &str) -> String {
    let terms = when.split(" & ").map(|term| match term.strip_prefix('!') {
        Some(name) => format!("{name} === 1'b0"),
        None => format!("{term} === 1'b1"),
    });
    terms.collect::<Vec<_>>().join(" && ")
}

fn supply_pin(supply: &Supply, supplies: &[Supply]) -> Group {
    let mut pin = Group::new("pg_pin", &supply.name);
    let is_high =
        rails(supplies).is_some_and(|(low, high)| supply.volts - low > high - supply.volts);
    let kind = match (supply.is_well, is_high) {
        (false, true) => "primary_power",
        (false, false) => "primary_ground",
        (true, true) => "nwell",
        (true, false) => "pwell",
    };
    pin.set("voltage_name", Value::quoted(&*supply.name));
    pin.set("pg_type", Value::quoted(kind));
    pin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_exact_enough() {
        for (value, text) in [
            (0.0, "0"),
            (1.0, "1"),
            (0.012_345_678_9, "0.01234568"),
            (-1234.5678, "-1234.568"),
            (1e-15, "1.000000e-15"),
            (12_345_678.9, "12345679"),
        ] {
            assert_eq!(text_of(value), text);
        }
    }

    #[test]
    fn conditions_have_two_notations() {
        assert_eq!(sdf("A & !B"), "A === 1'b1 && B === 1'b0");
    }
}
