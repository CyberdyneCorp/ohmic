//! Which signals and which rows of a table a client gets.

use std::cmp::Ordering;
use std::ops::Range;

use ohmic_results::{Part, Quantity, Signal, Table, TableInfo};
use ohmic_session::Save;

/// Splits a list such as `v(a,b),i(v1)` at the commas outside parentheses.
pub(crate) fn split_names(list: &str) -> Vec<String> {
    let mut names = vec![String::new()];
    let mut depth = 0_usize;
    for c in list.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                names.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(name) = names.last_mut() {
            name.push(c);
        }
    }
    names.retain_mut(|name| {
        *name = name.trim().to_owned();
        !name.is_empty()
    });
    names
}

/// The signals that the netlist asks to keep of this table. Empty means all,
/// also when the table has none of them.
pub(crate) fn saved(info: &TableInfo, saves: &[Save]) -> Vec<String> {
    let is_all = |name: &str| name.trim().eq_ignore_ascii_case("all");
    let mut names: Vec<String> = Vec::new();
    for save in saves.iter().filter(|save| save.applies_to(info.requested_as())) {
        if is_all(&save.signal) {
            return Vec::new();
        }
        if Signal::resolve(info, &save.signal).is_ok() && !names.contains(&save.signal) {
            names.push(save.signal.clone());
        }
    }
    names
}

/// The scale, if there is one, and then the named signals; all when there are
/// no names. The error is a sentence.
pub(crate) fn resolve(info: &TableInfo, names: &[String]) -> Result<Vec<Signal>, String> {
    let everything = names.is_empty();
    let fixed = if everything { info.variables.len() } else { info.point_columns() };
    let mut signals: Vec<Signal> =
        (0..fixed).filter_map(|index| Signal::column(info, index)).collect();
    for name in names {
        let signal = Signal::resolve(info, name)?;
        if !signals.contains(&signal) {
            signals.push(signal);
        }
    }
    Ok(signals)
}

/// The rows a client wants to see.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Window {
    /// Range of the scale.
    pub(crate) from: Option<f64>,
    pub(crate) to: Option<f64>,
    /// Most rows to send.
    pub(crate) points: Option<usize>,
}

/// Fewest rows that a reduction can give: both ends of two buckets.
pub(crate) const FEWEST_POINTS: usize = 4;

/// Picks the rows for a plot. `None` stands for all of them.
///
/// The window is cut into buckets, and each gives the rows with the smallest
/// and the largest value of every signal, so that a narrow spike stays
/// visible. Every row is a real sample.
pub(crate) fn pick(table: &Table, signals: &[Signal], window: &Window) -> Option<Vec<usize>> {
    let scale = table.scale();
    let rows = match &scale {
        Some(scale) => visible(scale, window),
        None => 0..table.rows(),
    };
    let limit = window.points.map(|points| points.max(FEWEST_POINTS));
    let Some(limit) = limit.filter(|limit| rows.len() > *limit) else {
        return (rows.len() < table.rows()).then(|| rows.collect());
    };
    // Magnitudes say where a complex signal has its peaks.
    let shown: Vec<Vec<f64>> =
        signals.iter().skip(table.info.point_columns()).map(|s| sizes(table, s)).collect();
    // Both ends of the window are always kept.
    let buckets = ((limit - 2) / (2 * shown.len().max(1))).max(1);
    let mut picked = vec![rows.start, rows.end - 1];
    for bucket in cut(table, scale.as_deref(), &rows, buckets) {
        for values in &shown {
            let finite = || bucket.clone().filter(|&row| values[row].is_finite());
            let order = |a: &usize, b: &usize| {
                values[*a].partial_cmp(&values[*b]).unwrap_or(Ordering::Equal)
            };
            picked.extend(finite().min_by(order));
            picked.extend(finite().max_by(order));
        }
    }
    picked.sort_unstable();
    picked.dedup();
    // With more signals than room, equally spaced rows are the fair answer.
    if picked.len() > limit {
        let last = picked.len() - 1;
        picked = (0..limit).map(|k| picked[k * last / (limit - 1)]).collect();
    }
    Some(picked)
}

/// The rows from the last one before the window to the first one after it, so
/// that a line enters and leaves where it should. A scale that turns back, as
/// in a nested sweep, is searched as a whole.
fn visible(scale: &[f64], window: &Window) -> Range<usize> {
    let (from, to) = (window.from.unwrap_or(f64::MIN), window.to.unwrap_or(f64::MAX));
    let is_inside = |value: &f64| (from..=to).contains(value);
    let Some(first) = scale.iter().position(is_inside) else { return 0..0 };
    let last = scale.iter().rposition(is_inside).unwrap_or(first);
    first.saturating_sub(1)..(last + 2).min(scale.len())
}

fn sizes(table: &Table, signal: &Signal) -> Vec<f64> {
    if table.info.complex && signal.part == Part::Native {
        let mut magnitude = signal.clone();
        magnitude.part = Part::Magnitude;
        return magnitude.values(table);
    }
    signal.values(table)
}

/// Cuts rows into parts that take equal room on the axis: logarithmic for a
/// frequency. Where the scale turns back, the parts have equal numbers of rows.
fn cut(
    table: &Table,
    scale: Option<&[f64]>,
    rows: &Range<usize>,
    buckets: usize,
) -> Vec<Range<usize>> {
    let equal = |count: usize| rows.len() * count / buckets + rows.start;
    let by_count = || (0..buckets).map(|k| equal(k)..equal(k + 1)).collect();
    let Some(scale) = scale.map(|scale| &scale[rows.clone()]) else { return by_count() };
    let is_frequency = table.info.variables[0].quantity == Quantity::Frequency;
    let logarithmic = is_frequency && scale.iter().all(|value| *value > 0.0);
    let place = |value: f64| if logarithmic { value.ln() } else { value };
    let (low, high) = (place(scale[0]), place(scale[scale.len() - 1]));
    let falls = high < low;
    let ordered = |pair: &[f64]| if falls { pair[1] <= pair[0] } else { pair[1] >= pair[0] };
    if high == low || !scale.windows(2).all(ordered) {
        return by_count();
    }
    let bucket = |value: f64| {
        let part = (place(value) - low) / (high - low) * buckets as f64;
        (part as usize).min(buckets - 1)
    };
    let start = |k: usize| rows.start + scale.partition_point(|&value| bucket(value) < k);
    (0..buckets).map(|k| start(k)..start(k + 1)).filter(|part| !part.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use ohmic_results::Variable;

    use ohmic_results::Openings;

    use super::*;

    fn table(scale: Vec<f64>, y: Vec<f64>) -> Table {
        let variable = |name: &str, quantity| Variable { name: name.to_owned(), quantity };
        let variables = vec![variable("time", Quantity::Time), variable("v(a)", Quantity::Voltage)];
        let info = TableInfo { analysis: "tran", title: String::new(), complex: false, variables };
        Table { info, columns: vec![scale, y], complete: true, openings: Openings::default() }
    }

    fn rows(table: &Table, window: Window) -> Option<Vec<usize>> {
        pick(table, &resolve(&table.info, &[]).unwrap(), &window)
    }

    #[test]
    fn names_are_split_outside_parentheses() {
        assert_eq!(split_names("v(a,b), i(v1),,db(v(x,y))"), ["v(a,b)", "i(v1)", "db(v(x,y))"]);
        assert!(split_names(" , ").is_empty());
        assert_eq!(split_names("a),b"), ["a)", "b"]);
    }

    #[test]
    fn a_spike_survives_the_reduction() {
        let mut y = vec![0.0; 100_000];
        y[43_210] = 5.0;
        y[77_777] = f64::NAN;
        let table = table((0..100_000).map(f64::from).collect(), y);
        for points in [0, 4, 7, 100, 5_000] {
            let window = Window { points: Some(points), ..Window::default() };
            let picked = rows(&table, window).unwrap();
            assert!(picked.len() <= points.max(FEWEST_POINTS), "{points}: {}", picked.len());
            assert!(picked.contains(&43_210), "{points}");
            assert_eq!((picked[0], picked[picked.len() - 1]), (0, 99_999));
            assert!(picked.is_sorted());
        }
    }

    #[test]
    fn a_window_keeps_one_row_on_each_side() {
        let table = table((0..10).map(f64::from).collect(), vec![1.0; 10]);
        let window = |from, to| Window { from: Some(from), to: Some(to), points: None };
        assert_eq!(rows(&table, window(2.5, 4.0)).unwrap(), [2, 3, 4, 5]);
        assert_eq!(rows(&table, window(-1.0, 0.5)).unwrap(), [0, 1]);
        assert!(rows(&table, window(20.0, 30.0)).unwrap().is_empty());
        assert_eq!(rows(&table, Window::default()), None);
        assert_eq!(rows(&table, Window { points: Some(10), ..Window::default() }), None);
    }

    #[test]
    fn scales_that_fall_turn_back_or_stand_still() {
        let falling: Vec<f64> = (0..1000).rev().map(f64::from).collect();
        let nested: Vec<f64> = (0..1000).map(|k| f64::from(k % 100)).collect();
        for scale in [falling, nested, vec![1.0; 1000], vec![f64::NAN; 1000]] {
            let mut table = table(scale, vec![0.0; 1000]);
            table.columns[1][500] = 1.0;
            let picked = rows(&table, Window { points: Some(20), ..Window::default() }).unwrap();
            assert!(picked.len() <= 20);
            assert!(picked.contains(&500) || table.columns[0][0].is_nan());
        }
        assert_eq!(rows(&table(vec![], vec![]), Window::default()), None);
    }

    #[test]
    fn many_signals_still_respect_the_limit() {
        let mut table = table((0..1000).map(f64::from).collect(), vec![]);
        table.columns.pop();
        let one = table.info.variables.pop().unwrap();
        for k in 0..50 {
            table.info.variables.push(Variable { name: format!("v({k})"), ..one.clone() });
            table.columns.push((0..1000).map(|row| f64::from(row * k % 997)).collect());
        }
        let picked = rows(&table, Window { points: Some(10), ..Window::default() }).unwrap();
        assert_eq!(picked.len(), 10);
    }
}
