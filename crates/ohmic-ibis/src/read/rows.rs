//! The lines below the keywords.

use super::keywords::is_for_tests;
use super::line::{Line, Word, entry, number, slope, spread};
use super::{Lines, Part, Reader};
use crate::file::{ModelKind, Pin, Spread, Table};
use crate::{INCOMPLETE, Joint, MALFORMED, Pair, TOO_LARGE};

/// The resistor of `[Ramp]` if a file names none.
pub(super) const RAMP_LOAD: f64 = 50.0;
/// The standard allows 100 rows of currents and 1000 of a waveform.
const MOST_ROWS: usize = 10_000;

/// Whether the first column of a table grows or falls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Direction {
    #[default]
    Unknown,
    Up,
    Down,
}

/// The columns of resistance, inductance and capacitance in the header of `[Pin]`.
pub(super) fn pin_columns(header: &[Word<'_>]) -> [usize; 3] {
    let mut columns = [3, 4, 5];
    for (column, name) in columns.iter_mut().zip(["R_pin", "L_pin", "C_pin"]) {
        // The keyword itself is the first column.
        if let Some(position) = header.iter().position(|word| word.is(name)) {
            *column = position + 1;
        }
    }
    columns
}

impl Reader {
    /// Reads a line that is no keyword.
    pub(super) fn content(&mut self, line: Line<'_>) {
        if self.part == Part::Other {
            return;
        }
        let words = line.words();
        let Some((first, values)) = words.split_first() else { return };
        match self.lines {
            Lines::Text | Lines::Ignored | Lines::Until(_) => {}
            Lines::None => {
                let message = "this line belongs to no keyword";
                self.report.error(MALFORMED, message, line.range());
            }
            Lines::Package => self.package(*first, values),
            Lines::Pins(columns) => self.pin(&words, columns, line),
            Lines::Pairs => self.pair(&words, line),
            Lines::Joints => self.joint(&words, line),
            Lines::Choices => self.choice(line, *first),
            Lines::Model => self.model_line(*first, values),
            Lines::Thresholds => self.difference(*first, values),
            Lines::Specification => self.specification(*first, values),
            Lines::Capacitances => self.capacitance(*first, values),
            Lines::Table(table) => self.table_row(table, *first, values),
            Lines::Ramp => self.ramp(*first, values),
            Lines::Waveform(rises) => self.waveform_line(rises, *first, values),
        }
    }

    fn unknown(&mut self, name: Word<'_>) {
        let message =
            format!("the standard has nothing called `{}` here; it is left out", name.text);
        self.report.warn(message, name.range());
    }

    fn package(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        let Some(part) = ["R_pkg", "L_pkg", "C_pkg"].iter().position(|known| name.is(known)) else {
            return self.unknown(name);
        };
        let Some(values) = self.spread(values, name) else { return };
        if let Some(component) = self.file.components.last_mut() {
            component.package[part] = Some(values);
        }
    }

    fn pin(&mut self, words: &[Word<'_>], columns: [usize; 3], line: Line<'_>) {
        let [name, signal, model, others @ ..] = words else {
            let message = "expected a pin with the names of its signal and its model";
            return self.report.error(MALFORMED, message, line.range());
        };
        let mut package = [None; 3];
        if !others.is_empty() {
            for (part, column) in package.iter_mut().zip(columns) {
                let Some(word) = words.get(column) else {
                    let message = "expected the resistance, inductance and capacitance of the \
                                   pin; write `NA` for one that is not known";
                    return self.report.error(MALFORMED, message, line.range());
                };
                let Some(value) = self.entry(*word) else { return };
                *part = value;
            }
        }
        let place = self.report.span(&line.range());
        if let Some(component) = self.file.components.last_mut() {
            component.pins.push(Pin {
                name: name.text.to_owned(),
                signal: signal.text.to_owned(),
                model: model.text.to_owned(),
                package,
                place,
            });
        }
    }

    /// A line of `[Diff Pin]`. Its mistakes concern only those who use the pair.
    fn pair(&mut self, words: &[Word<'_>], line: Line<'_>) {
        let [first, second, values @ ..] = words else {
            let message = "expected two pins, `vdiff` and `tdelay_typ`; this line is left out";
            return self.report.warn(message, line.range());
        };
        if !matches!(values.len(), 2 | 4) {
            let message = "a line of `[Diff Pin]` has four or six columns: two pins, `vdiff`, \
                           `tdelay_typ`, and perhaps `tdelay_min` and `tdelay_max`; missing \
                           values count as `NA`, and more are left out";
            self.report.warn(message, line.range());
        }
        let mut numbers = [None; 4];
        for (number, word) in numbers.iter_mut().zip(values) {
            let value = entry(word.text);
            if value.is_none() {
                let message = format!("`{}` is no number of the standard", word.text);
                self.report.error(INCOMPLETE, message, word.range());
            }
            *number = value.flatten();
        }
        let place = self.report.span(&line.range());
        if let Some(component) = self.file.components.last_mut() {
            let pins = [first, second].map(|pin| pin.text.to_owned());
            component.pairs.push(Pair::new(pins, numbers, place));
        }
    }

    /// A line of `[Series Pin Mapping]`. The group in its fourth column is only of use for
    /// switches.
    fn joint(&mut self, words: &[Word<'_>], line: Line<'_>) {
        let [first, second, model, ..] = words else {
            let message = "expected two pins and the name of a model; this line is left out";
            return self.report.warn(message, line.range());
        };
        let place = self.report.span(&line.range());
        if let Some(component) = self.file.components.last_mut() {
            let pins = [first, second].map(|pin| pin.text.to_owned());
            component.joints.push(Joint { pins, model: model.text.to_owned(), place });
        }
    }

    /// The one threshold of `[Receiver Thresholds]` that a pair needs. A mistake in it is no error,
    /// since single pins do not use it.
    fn difference(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        if !name.is("Vdiff_ac") {
            return;
        }
        let value = values.first().and_then(|word| entry(word.text));
        if value.is_none() {
            let message =
                "expected a number after `Vdiff_ac`; `vdiff` of `[Diff Pin]` counts instead";
            self.report.warn(message, name.range());
        }
        if let Some(model) = self.file.models.last_mut() {
            model.difference = value.flatten().map(f64::abs);
        }
    }

    fn choice(&mut self, line: Line<'_>, model: Word<'_>) {
        let description = line.after(model).trim();
        if let Some(selector) = self.file.selectors.last_mut() {
            selector.choices.push((model.text.to_owned(), description.to_owned()));
        }
    }

    /// Reads a number or `NA`.
    fn entry(&mut self, word: Word<'_>) -> Option<Option<f64>> {
        let value = entry(word.text);
        if value.is_none() {
            let message = format!("`{}` is no number of the standard", word.text);
            self.report.error(MALFORMED, message, word.range());
        }
        value
    }

    /// Reads the one number of a subparameter.
    fn single(&mut self, name: Word<'_>, values: &[Word<'_>]) -> Option<f64> {
        let value = values.first().and_then(|word| number(word.text));
        if value.is_none() {
            let message = format!("expected a number after `{}`", name.text);
            self.report.error(MALFORMED, message, name.range());
        }
        value
    }

    /// A subparameter of a model, or of a component.
    fn model_line(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        if is_for_tests(name.text) {
            return;
        }
        if self.part != Part::Model {
            return self.unknown(name);
        }
        let threshold = ["Vinl", "Vinh"].iter().position(|known| name.is(known));
        if let Some(threshold) = threshold {
            let value = self.single(name, values).map(Spread::constant);
            if let Some(model) = self.file.models.last_mut() {
                model.thresholds[threshold] = value;
            }
        } else if name.is("Model_type") || name.is("Polarity") || name.is("Enable") {
            self.choose(name, values);
        } else {
            self.capacitance(name, values);
        }
    }

    /// A subparameter whose value is one of a few names.
    fn choose(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        let Some(model) = self.file.models.last_mut() else { return };
        let is = |known: &str| values.first().is_some_and(|word| word.is(known));
        let is_known = if name.is("Model_type") {
            let kind = ModelKind::ALL.into_iter().find(|kind| is(kind.name));
            model.kind = kind.unwrap_or(model.kind);
            kind.is_some()
        } else if name.is("Polarity") {
            model.is_inverting = is("Inverting");
            is("Inverting") || is("Non-Inverting")
        } else {
            model.is_enabled_low = is("Active-Low");
            is("Active-Low") || is("Active-High")
        };
        if !is_known {
            let value = values.first().unwrap_or(&name);
            let message = format!("the standard has no `{}` called `{}`", name.text, value.text);
            self.report.error(MALFORMED, message, value.range());
        }
    }

    /// The capacitance of the die.
    fn capacitance(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        const NAMES: [&str; 5] = [
            "C_comp_pullup",
            "C_comp_pulldown",
            "C_comp_power_clamp",
            "C_comp_gnd_clamp",
            "C_comp",
        ];
        let Some(index) = NAMES.iter().position(|known| name.is(known)) else {
            return self.unknown(name);
        };
        let Some(values) = self.spread(values, name) else { return };
        let is_negative = |value: f64| value < 0.0;
        if is_negative(values.typical)
            || [values.minimum, values.maximum].into_iter().flatten().any(is_negative)
        {
            let message = "a capacitance is below zero";
            return self.report.error(MALFORMED, message, name.range());
        }
        let Some(model) = self.file.models.last_mut() else { return };
        // The values of `[C Comp Corner]` hold, wherever they are.
        if model.is_capacitance_by_corner && self.lines != Lines::Capacitances {
            return;
        }
        match model.capacitances.get_mut(index) {
            Some(target) => *target = Some(values),
            None => model.capacitance = Some(values),
        }
    }

    fn specification(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        let Some(threshold) = ["Vinl", "Vinh"].iter().position(|known| name.is(known)) else {
            let is_hysteresis = ["Vinh+", "Vinh-", "Vinl+", "Vinl-"].iter().any(|n| name.is(n));
            if is_hysteresis {
                let message =
                    format!("`{}` is not used; the receiver uses `Vinl` and `Vinh`", name.text);
                self.report.warn(message, name.range());
            } else if !is_for_tests(name.text) {
                self.unknown(name);
            }
            return;
        };
        let Some(values) = self.spread(values, name) else { return };
        if let Some(model) = self.file.models.last_mut() {
            model.thresholds[threshold] = Some(values);
        }
    }

    fn ramp(&mut self, name: Word<'_>, values: &[Word<'_>]) {
        if name.is("R_load") {
            let Some(load) = self.single(name, values) else { return };
            if load <= 0.0 {
                return self.report.error(MALFORMED, "a load has to be above zero", name.range());
            }
            if let Some(ramp) = self.file.models.last_mut().and_then(|model| model.ramp.as_mut()) {
                ramp.load = load;
            }
            return;
        }
        let rises = name.is("dV/dt_r");
        if !rises && !name.is("dV/dt_f") {
            return self.unknown(name);
        }
        let result = spread(values, slope);
        let Some(values) = self.unless_fault(result, name, MALFORMED) else { return };
        if let Some(ramp) = self.file.models.last_mut().and_then(|model| model.ramp.as_mut()) {
            *(if rises { &mut ramp.rise } else { &mut ramp.fall }) = Some(values);
        }
    }

    /// Reads a row with three values.
    fn row(&mut self, first: Word<'_>, values: &[Word<'_>]) -> Option<(f64, [Option<f64>; 3])> {
        let Some(at) = self.entry(first)? else {
            self.report.error(MALFORMED, "the first column cannot be `NA`", first.range());
            return None;
        };
        let [typical, minimum, maximum] = values else {
            let message = "expected four columns: a voltage or time, and the values typ, min and \
                           max; write `NA` for one that is not known";
            self.report.error(MALFORMED, message, first.range());
            return None;
        };
        Some((at, [self.entry(*typical)?, self.entry(*minimum)?, self.entry(*maximum)?]))
    }

    fn table_row(&mut self, table: usize, first: Word<'_>, values: &[Word<'_>]) {
        let Some(row) = self.row(first, values) else { return };
        let Some(target) =
            self.file.models.last_mut().and_then(|model| model.tables[table].as_mut())
        else {
            return;
        };
        let before = target.rows.last().map(|(at, _)| *at);
        let present = match before {
            Some(before) if row.0 > before => Direction::Up,
            Some(before) if row.0 < before => Direction::Down,
            _ => self.direction,
        };
        if self.direction != Direction::Unknown && present != self.direction {
            let message = "the voltages of a table have to grow, or to fall, from row to row";
            return self.report.error(MALFORMED, message, first.range());
        }
        self.direction = present;
        push(target, row, first, &mut self.report);
    }

    fn waveform_line(&mut self, rises: bool, first: Word<'_>, values: &[Word<'_>]) {
        const FIXTURE: [&str; 9] = [
            "R_fixture",
            "V_fixture",
            "V_fixture_min",
            "V_fixture_max",
            "C_fixture",
            "L_fixture",
            "R_dut",
            "L_dut",
            "C_dut",
        ];
        let known = FIXTURE.iter().position(|known| first.is(known));
        if known.is_none() && first.text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return self.unknown(first);
        }
        let value = match known {
            Some(_) => self.single(first, values).map(|value| (value, [None; 3])),
            None => self.row(first, values),
        };
        let Some(row) = value else { return };
        let Some(model) = self.file.models.last_mut() else { return };
        let waveforms = if rises { &mut model.rising } else { &mut model.falling };
        let Some(waveform) = waveforms.last_mut() else { return };
        match known {
            Some(0) => waveform.resistance = row.0,
            Some(1) => waveform.voltage.typical = row.0,
            Some(2) => waveform.voltage.minimum = Some(row.0),
            Some(3) => waveform.voltage.maximum = Some(row.0),
            Some(4) => waveform.capacitance = row.0,
            Some(other) => waveform.others[other - 5] = row.0,
            None => {
                let last = waveform.table.rows.last();
                if last.is_some_and(|last| *last == row) {
                    return;
                }
                if last.is_some_and(|(before, _)| row.0 <= *before) {
                    let message = "the times of a waveform have to grow from row to row";
                    return self.report.error(MALFORMED, message, first.range());
                }
                push(&mut waveform.table, row, first, &mut self.report);
            }
        }
    }

    /// Ends the table that was read last.
    pub(super) fn close(&mut self) {
        let Some(model) = self.file.models.last_mut().filter(|_| self.part == Part::Model) else {
            return;
        };
        let table = match self.lines {
            Lines::Table(index) => model.tables[index].as_mut(),
            Lines::Waveform(true) => model.rising.last_mut().map(|waveform| &mut waveform.table),
            Lines::Waveform(false) => model.falling.last_mut().map(|waveform| &mut waveform.table),
            _ => return,
        };
        let Some(table) = table else { return };
        if self.direction == Direction::Down {
            table.rows.reverse();
        }
        if let Some(fault) = fault(table) {
            let message = format!("this table of the model `{}` {fault}", model.name);
            self.report.error(MALFORMED, message, self.opened.clone());
        }
    }
}

fn push(
    table: &mut Table,
    row: (f64, [Option<f64>; 3]),
    first: Word<'_>,
    report: &mut super::report::Report,
) {
    if table.rows.len() == MOST_ROWS {
        let message = format!("this table has more than {MOST_ROWS} rows");
        report.error(TOO_LARGE, message, first.range());
        report.stop();
    } else {
        table.rows.push(row);
    }
}

/// What is wrong with a finished table.
fn fault(table: &Table) -> Option<&'static str> {
    let [(_, first), .., (_, last)] = table.rows.as_slice() else {
        return Some("has fewer than two rows");
    };
    let is_open = |column: usize| {
        table.rows.iter().any(|(_, values)| values[column].is_some())
            && (first[column].is_none() || last[column].is_none())
    };
    if first[0].is_none() || (0..3).any(is_open) {
        return Some("has `NA` in its first or last row, where the standard demands a number");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_of_the_pins_gives_their_columns() {
        let line = Line::new("signal_name model_name L_pin R_pin C_pin", 0, '|');
        assert_eq!(pin_columns(&line.words()), [4, 3, 5]);
        assert_eq!(pin_columns(&[]), [3, 4, 5]);
    }

    #[test]
    fn open_ends_are_faults() {
        let table = |rows: &[(f64, [Option<f64>; 3])]| Table { rows: rows.to_vec() };
        let full = [Some(1.0); 3];
        assert_eq!(fault(&table(&[(0.0, full), (1.0, full)])), None);
        assert!(fault(&table(&[(0.0, full)])).is_some());
        assert!(fault(&table(&[(0.0, full), (1.0, [Some(1.0), None, None])])).is_some());
        let sparse = [Some(1.0), None, None];
        assert_eq!(fault(&table(&[(0.0, sparse), (0.5, [None; 3]), (1.0, sparse)])), None);
    }
}
