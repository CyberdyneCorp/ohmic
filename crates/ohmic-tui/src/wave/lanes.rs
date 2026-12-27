//! Buses and their bits as rows of text, each value from one change to the next.

use ohmic_results::{BusTrace, Radix};

use super::data::{Component, WaveData};
use super::state::{Pane, WaveState};

/// One row of a pane with buses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lane {
    /// The bus.
    pub(crate) variable: usize,
    /// The place of a bit from the highest one, or nothing for the whole bus.
    pub(crate) bit: Option<usize>,
    /// A short name for the space on the left.
    pub(crate) label: String,
    /// The row on the screen.
    pub(crate) row: i32,
}

/// What a cell of a row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    /// Nothing is known here.
    Outside,
    /// The value with this number.
    Value(usize),
    /// The change to the value with this number.
    Change(usize),
    /// More than one change.
    Many,
}

/// All lanes of a pane, without a place on the screen yet.
pub(crate) fn lanes(data: &WaveData, state: &WaveState, pane: &Pane) -> Vec<Lane> {
    let of_bus = |variable: &usize| {
        let variable = *variable;
        let Some(bus) = data.bus(variable) else { return Vec::new() };
        let name = bus.name(None);
        let short = name.rsplit('.').next().unwrap_or(&name).to_owned();
        let mut lanes = vec![Lane { variable, bit: None, label: short, row: 0 }];
        if state.is_open(variable) {
            let label = |place| bus.name(Some(place))[name.len()..].to_owned();
            let bit = |place| Lane { variable, bit: Some(place), label: label(place), row: 0 };
            lanes.extend((0..bus.width()).map(bit));
        }
        lanes
    };
    pane.traces.iter().flat_map(of_bus).collect()
}

/// Puts the lanes from number `first` on into rows. With enough room a row stays free between them.
pub(crate) fn placed(lanes: Vec<Lane>, first: usize, top: i32, height: usize) -> Vec<Lane> {
    let step = if 2 * lanes.len() <= height + 1 { 2 } else { 1 };
    let first = first.min(lanes.len().saturating_sub(height));
    let shown = lanes.into_iter().skip(first).take(height).enumerate();
    shown.map(|(place, lane)| Lane { row: top + (place * step) as i32, ..lane }).collect()
}

/// What each cell of a row has. `edge` gives the time at the left end of a cell, and `end` is the
/// last time of the table. Each cell costs one search, however many changes it has.
pub(crate) fn cells(
    trace: &BusTrace,
    end: f64,
    width: usize,
    edge: impl Fn(usize) -> f64,
) -> Vec<Cell> {
    let cell = |column: usize| {
        let (from, to) = (edge(column), edge(column + 1));
        let Some(last) = trace.at(to).filter(|_| from <= end) else { return Cell::Outside };
        match last - trace.at(from).unwrap_or(0) {
            0 => Cell::Value(last),
            1 => Cell::Change(last),
            _ => Cell::Many,
        }
    };
    (0..width).map(cell).collect()
}

/// The characters of a row, each with whether it belongs to a number.
pub(crate) fn text(trace: &BusTrace, cells: &[Cell], radix: Option<Radix>) -> Vec<(char, bool)> {
    let mut row = Vec::with_capacity(cells.len());
    for run in cells.chunk_by(|a, b| a == b) {
        let index = match run[0] {
            Cell::Value(index) => index,
            other => {
                let sign = match other {
                    Cell::Outside => ' ',
                    Cell::Many => '▒',
                    _ if radix.is_some() => '╳',
                    _ => '│',
                };
                row.extend(run.iter().map(|_| (sign, false)));
                continue;
            }
        };
        let states = trace.states(index);
        let fill = match (radix, states) {
            _ if states.contains(&b'x') => '░',
            _ if states.iter().all(|state| *state == b'z') => '─',
            (Some(_), _) => '═',
            (None, [b'1', ..]) => '▔',
            _ => '▁',
        };
        let start = row.len();
        row.extend(run.iter().map(|_| (fill, false)));
        let Some(number) = radix.map(|radix| radix.write(states)) else { continue };
        // Blanks around it if there is room. A number without all of its digits would be wrong.
        let number = if number.len() + 4 <= run.len() { format!(" {number} ") } else { number };
        if number.len() <= run.len() {
            let from = start + (run.len() - number.len()) / 2;
            for (cell, sign) in row[from..].iter_mut().zip(number.chars()) {
                *cell = (sign, true);
            }
        }
    }
    row
}

/// The number of a bus or a bit at a time, as text.
pub(crate) fn reading(
    data: &WaveData,
    (variable, component): (usize, Component),
    bit: Option<usize>,
    at: f64,
) -> Option<String> {
    let states = data.states_at(variable, bit, at)?;
    let radix = component.radix().filter(|_| bit.is_none()).unwrap_or(Radix::Binary);
    Some(radix.write(states))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::bus_table;
    use crate::wave::bus::BusData;
    use ohmic_results::Bus;

    /// The rows of the bus and its bits between two times, 24 cells wide.
    fn rows(from: f64, to: f64, radix: Radix) -> Vec<String> {
        let table = bus_table();
        let mut data = BusData::new(Bus::parse("q[1:0]", &table.info).unwrap(), None);
        data.prepare(&table, true);
        let edge = |column: usize| from + (to - from) * column as f64 / 24.0;
        let row = |bit: Option<usize>| {
            let trace = data.trace(bit).unwrap();
            let cells = cells(trace, 12.0, 24, edge);
            text(trace, &cells, bit.is_none().then_some(radix)).iter().map(|(c, _)| *c).collect()
        };
        [None, Some(0), Some(1)].map(row).to_vec()
    }

    #[test]
    fn values_stand_between_their_changes() {
        assert_eq!(
            rows(0.0, 12.0, Radix::Binary),
            ["░xx░░╳═01══╳═10══╳─ zz ─", "░░░░░│▁▁▁▁▁│▔▔▔▔▔│──────", "░░░░░│▔▔▔▔▔│▁▁▁▁▁│──────"]
        );
        // Without room there is no number, and what lies outside stays empty.
        assert_eq!(rows(-24.0, 48.0, Radix::Hexadecimal)[0], "       x╳╳╳z─           ");
        assert_eq!(rows(-60.0, 180.0, Radix::Hexadecimal)[0], "     x▒z                ");
        assert_eq!(rows(7.0, 8.0, Radix::Unsigned)[0], "══════════ 2 ═══════════");
    }

    #[test]
    fn more_lanes_than_rows_scroll() {
        let lane = |variable| Lane { variable, bit: None, label: String::new(), row: 0 };
        let rows = |count: usize, first, height| -> Vec<(usize, i32)> {
            let lanes = placed((0..count).map(lane).collect(), first, 10, height);
            lanes.iter().map(|lane| (lane.variable, lane.row)).collect()
        };
        assert_eq!(rows(3, 0, 5), [(0, 10), (1, 12), (2, 14)]);
        assert_eq!(rows(3, 0, 4), [(0, 10), (1, 11), (2, 12)]);
        assert_eq!(rows(5, 1, 3), [(1, 10), (2, 11), (3, 12)]);
        assert_eq!(rows(5, 9, 3), [(2, 10), (3, 11), (4, 12)]);
        assert!(rows(5, 0, 0).is_empty());
    }
}
