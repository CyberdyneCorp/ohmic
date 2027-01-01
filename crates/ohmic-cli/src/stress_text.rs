//! The tables of `.losses` and `.ratings` for people.

use std::collections::HashSet;

use ohmic_results::{LOSSES, Quantity, RATINGS};

use crate::digest::Digest;
use crate::text::{align, value};

/// Names shown of the devices that nobody checks.
const NAMED: usize = 20;

/// The values of a table with one row, by the names of its columns.
struct Values<'a>(&'a Digest);

impl<'a> Values<'a> {
    fn all(&self) -> impl Iterator<Item = (&'a str, f64, Quantity)> {
        self.0.info.variables.iter().enumerate().map(|(column, variable)| {
            let number = self.0.first.get(column).copied().unwrap_or(f64::NAN);
            (variable.name.as_str(), number, variable.quantity)
        })
    }

    fn get(&self, name: &str) -> Option<f64> {
        self.all().find(|(known, ..)| *known == name).map(|(_, number, _)| number)
    }

    fn show(&self, name: &str) -> Option<String> {
        let (_, number, quantity) = self.all().find(|(known, ..)| *known == name)?;
        Some(value(number, quantity))
    }

    /// What stands between the parentheses of the columns `what(...)`, with their values.
    fn of(&self, what: &str) -> Vec<(&'a str, f64)> {
        let inside = |name: &'a str| name.strip_prefix(what)?.strip_prefix('(')?.strip_suffix(')');
        self.all().filter_map(|(name, number, _)| Some((inside(name)?, number))).collect()
    }
}

/// The text for a table of one of the two, or nothing for any other table.
pub(crate) fn table(table: &Digest) -> Option<String> {
    let values = Values(table);
    match table.info.analysis {
        LOSSES => Some(losses(&values)),
        RATINGS => Some(ratings(&values)),
        _ => None,
    }
}

/// How many devices of a table use more than they may.
pub(crate) fn failed(table: &Digest) -> usize {
    let is_ratings = table.info.analysis == RATINGS;
    Values(table).get("failed").filter(|_| is_ratings).map_or(0, |count| count as usize)
}

/// A row with its name and the values in the columns `what(name)`.
fn row(values: &Values<'_>, name: &str, columns: &[&str]) -> Vec<String> {
    let cells = columns.iter().filter_map(|what| values.show(&format!("{what}({name})")));
    std::iter::once(name.to_owned()).chain(cells).collect()
}

/// The columns of a table of losses, with and without time, and their titles.
const DEVICE_COLUMNS: [(&str, &str); 4] =
    [("loss", "mean"), ("peak", "peak"), ("peaktime", "at"), ("energy", "energy")];
const SOURCE_COLUMNS: [(&str, &str); 2] = [("given", "gives"), ("energy", "energy")];

/// Rows for `names` below a heading, or nothing if there are none.
fn section(values: &Values<'_>, kind: &str, names: &[&str], columns: &[(&str, &str)]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let titles = columns.iter().map(|(_, title)| *title);
    let mut rows = vec![std::iter::once(kind).chain(titles).map(str::to_owned).collect()];
    let columns: Vec<&str> = columns.iter().map(|(what, _)| *what).collect();
    rows.extend(names.iter().map(|name| row(values, name, &columns)));
    align(&rows)
}

fn losses(values: &Values<'_>) -> String {
    let time = values.show("from").zip(values.show("to"));
    let over = time.as_ref().map_or_else(
        || " at the operating point".to_owned(),
        |(from, to)| format!(" from {from} to {to}"),
    );
    let has_time = time.is_some();
    let mut found = values.of("loss");
    found.sort_by(|(_, a), (_, b)| b.abs().total_cmp(&a.abs()));
    // The highest power of a device that gives energy can be zero, and then the mean is not. What
    // is left of a capacitor after rounding is none.
    let peaks = values.of("peak");
    let powers = || peaks.iter().chain(&found).map(|(name, power)| (*name, power.abs()));
    let least = 1e-12 * powers().map(|(_, power)| power).fold(0.0, f64::max);
    let busy: HashSet<&str> =
        powers().filter(|(_, power)| *power > least).map(|(name, _)| name).collect();
    // A subcircuit has the name of its devices up to a dot.
    let groups: HashSet<&str> = found
        .iter()
        .flat_map(|(name, _)| name.match_indices('.').map(|(end, _)| &name[..end]))
        .collect();
    let names = |is_wanted: &dyn Fn(&str) -> bool| -> Vec<&str> {
        found.iter().map(|(name, _)| *name).filter(|name| is_wanted(name)).collect()
    };
    let columns = if has_time { &DEVICE_COLUMNS[..] } else { &[("loss", "power")] };
    let given = &SOURCE_COLUMNS[..if has_time { 2 } else { 1 }];
    let devices = names(&|name| !groups.contains(name) && busy.contains(name));
    let sources: Vec<&str> = values.of("given").into_iter().map(|(name, _)| name).collect();
    let mut out = format!("Losses{over}\n");
    out += &section(values, "device", &devices, columns);
    out += &section(values, "subcircuit", &names(&|name| groups.contains(name)), columns);
    out += &section(values, "source", &sources, given);
    let what = if has_time { "energy" } else { "power" };
    let parts = ["given", "lost", "stored", "missing"].iter().filter_map(|part| {
        let value = values.show(&format!("{what}_{part}"))?;
        Some(format!("{value} {part}"))
    });
    out += &format!("  balance: {}\n", parts.collect::<Vec<_>>().join(", "));
    let without = names(&|name| !groups.contains(name) && !busy.contains(name));
    if !without.is_empty() {
        out += &format!("  without losses: {}\n", listed(without.into_iter()));
    }
    out
}

/// The first names of a list, and how many more there are.
fn listed<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = names.len().saturating_sub(NAMED);
    let shown = names.take(NAMED).collect::<Vec<_>>().join(", ");
    if more == 0 { shown } else { format!("{shown} and {more} more") }
}

fn ratings(values: &Values<'_>) -> String {
    let allowed = values.get("allowed").unwrap_or(100.0);
    let mut limits = Vec::new();
    let mut unchecked = Vec::new();
    for (name, share) in values.of("use") {
        match name.split_once(',') {
            Some((device, limit)) => limits.push((device, limit, share)),
            None if share.is_nan() => unchecked.push(name),
            None => {}
        }
    }
    limits.sort_by(|(.., a), (.., b)| b.total_cmp(a));
    let count = |name: &str| values.get(name).unwrap_or(0.0);
    let mut out = format!(
        "Ratings, of which {} % may be used: {} of {} checked devices fail\n",
        (1e6 * allowed).round() / 1e6,
        count("failed"),
        count("checked"),
    );
    if !limits.is_empty() {
        let titles = ["device", "rating", "use", "value", "limit", "at", ""];
        let has_place = values.all().any(|(name, ..)| name.starts_with("when("));
        let titles = titles.into_iter().filter(|title| has_place || *title != "at");
        let mut rows = vec![titles.map(str::to_owned).collect::<Vec<_>>()];
        for (device, limit, share) in limits {
            let mut row = vec![device.to_owned(), limit.to_owned(), format!("{share:.1} %")];
            let cells = ["value", "limit", "when"].iter();
            row.extend(cells.filter_map(|what| values.show(&format!("{what}({device},{limit})"))));
            row.push(if share > allowed { "FAIL" } else { "pass" }.to_owned());
            rows.push(row);
        }
        out += &align(&rows);
    }
    if !unchecked.is_empty() {
        let names = listed(unchecked.iter().copied());
        out += &format!("  not checked, without ratings: {names}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use ohmic_results::{Openings, Table, TableInfo, Variable};

    use super::*;

    fn single(analysis: &'static str, columns: &[(&str, Quantity, f64)]) -> Digest {
        let variable = |(name, quantity, _): &(&str, Quantity, f64)| Variable {
            name: (*name).to_owned(),
            quantity: *quantity,
        };
        let variables = columns.iter().map(variable).collect();
        let info = TableInfo { analysis, title: String::new(), complex: false, variables };
        let columns = columns.iter().map(|(.., number)| vec![*number]).collect();
        Digest::of(&Table { info, columns, complete: true, openings: Openings::default() })
    }

    #[test]
    fn losses_are_sorted_and_those_of_subcircuits_apart() {
        use Quantity::Power;
        let text = table(&single(
            LOSSES,
            &[
                ("power_given", Power, 3.0),
                ("power_lost", Power, 3.0),
                ("power_missing", Power, 0.0),
                ("loss(x1)", Power, 2.0),
                ("given(v1)", Power, 3.0),
                ("loss(r1)", Power, 1.0),
                ("loss(x1.r1)", Power, 2.0),
                ("loss(c1)", Power, 1e-20),
            ],
        ));
        let expected = "Losses at the operating point
  device  power
  x1.r1     2 W
  r1        1 W
  subcircuit  power
  x1            2 W
  source  gives
  v1        3 W
  balance: 3 W given, 3 W lost, 0 W missing
  without losses: c1
";
        assert_eq!(text.as_deref(), Some(expected));
    }

    /// A controlled source that feeds a load is at most at zero.
    #[test]
    fn a_device_that_gives_energy_is_not_without_losses() {
        use Quantity::{Power, Time};
        let text = table(&single(
            LOSSES,
            &[
                ("from", Time, 0.0),
                ("to", Time, 1.0),
                ("loss(b1)", Power, -2.0),
                ("peak(b1)", Power, 0.0),
                ("loss(r1)", Power, 2.0),
                ("peak(r1)", Power, 4.0),
                ("loss(c1)", Power, 0.0),
                ("peak(c1)", Power, 0.0),
            ],
        ));
        let text = text.unwrap_or_default();
        assert!(text.contains("  b1      -2 W   0 W"), "{text}");
        assert!(text.ends_with("without losses: c1\n"), "{text}");
    }

    #[test]
    fn a_device_without_ratings_is_not_safe() {
        let table_of = |failed: f64| {
            let columns = [
                ("allowed", Quantity::Percent, 80.0),
                ("checked", Quantity::Other, 1.0),
                ("failed", Quantity::Other, failed),
                ("use(d1)", Quantity::Percent, 90.0),
                ("use(d1,bv_max)", Quantity::Percent, 90.0),
                ("value(d1,bv_max)", Quantity::Voltage, 90.0),
                ("limit(d1,bv_max)", Quantity::Voltage, 100.0),
                ("when(d1,bv_max)", Quantity::Time, 1e-3),
                ("use(m1)", Quantity::Percent, f64::NAN),
            ];
            single(RATINGS, &columns)
        };
        let expected = "Ratings, of which 80 % may be used: 1 of 1 checked devices fail
  device  rating     use  value  limit    at
  d1      bv_max  90.0 %   90 V  100 V  1 ms  FAIL
  not checked, without ratings: m1
";
        assert_eq!(table(&table_of(1.0)).as_deref(), Some(expected));
        assert_eq!((failed(&table_of(1.0)), failed(&table_of(0.0))), (1, 0));
    }
}
