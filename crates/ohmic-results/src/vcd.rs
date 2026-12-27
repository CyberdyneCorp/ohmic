//! Writes a transient table as a value change dump, clause 18 of IEEE 1364-2005, which programs
//! such as `GTKWave` show.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::Write;

use ohmic_base::vcd::{self, Declaration, Kind, Tick};
use ohmic_base::{BusSpec, SimError, SimResult};

use crate::states::analog;
use crate::{Bus, Quantity, Signal, States, Table, TableInfo};

/// The scope of signals that are in no subcircuit.
const TOP: &str = "circuit";
/// Bytes after which a piece is complete.
const PIECE: usize = 64 << 10;

/// Numbers of digital nodes come out of the solution with the analog ones. What differs by less than
/// this share of the largest one so far is its rounding, and no event.
const ROUNDING: f64 = 1e-12;

/// What a file holds besides the digital nodes.
#[derive(Clone, Debug, Default)]
pub struct VcdOptions {
    /// Bits to show as vectors, and not one by one.
    pub buses: Vec<Bus>,
    /// The columns to add as real numbers, with a value for each time step; see
    /// [`analog_columns`]. Digital ones among them are there anyway.
    pub analog: Vec<usize>,
    /// The date at the head of the file, or nothing.
    pub date: String,
    /// The length of a tick, in which only the last value of a signal counts. Without one it is
    /// the finest that can count to the end, a femtosecond for up to 2.5 hours, and no change is
    /// lost: a second one of the same bit in one tick moves to the next.
    pub tick: Option<Tick>,
}

impl VcdOptions {
    /// Shows the vectors of the circuit, the buses that a user writes as [`Bus::parse`] reads
    /// them, and the named analog signals, all of them for the name `all`.
    pub fn choose(
        info: &TableInfo,
        circuit: &[BusSpec],
        buses: &[&str],
        signals: &[String],
    ) -> Result<Self, String> {
        let mut chosen = Bus::known(circuit, info);
        for text in buses {
            chosen.push(Bus::parse(text, info)?);
        }
        let analog = if signals.iter().any(|name| name.eq_ignore_ascii_case("all")) {
            analog_columns(info)
        } else {
            let column = |name: &String| {
                let message = || format!("`{name}` is not one signal of a value change dump");
                Signal::resolve(info, name)?.as_column().ok_or_else(message)
            };
            signals.iter().map(column).collect::<Result<_, _>>()?
        };
        Ok(Self { buses: chosen, analog, ..Self::default() })
    }
}

/// The columns of a table that are neither digital nor the time.
#[must_use]
pub fn analog_columns(info: &TableInfo) -> Vec<usize> {
    let is_analog =
        |quantity| !matches!(quantity, Quantity::Time | Quantity::Logic | Quantity::Number);
    let columns = info.variables.iter().enumerate();
    columns.filter(|(_, variable)| is_analog(variable.quantity)).map(|(index, _)| index).collect()
}

/// Writes a table piece by piece, so that a large one never is in memory as text.
#[derive(Clone, Debug)]
pub struct VcdWriter {
    head: String,
    states: States,
    /// For each bit that is followed its wire and its place there.
    places: Vec<(usize, usize)>,
    output: Output,
    is_done: bool,
}

impl VcdWriter {
    /// Prepares to write a table. It has to be real and to run over time.
    pub fn new(table: &Table, options: &VcdOptions) -> SimResult<Self> {
        let info = &table.info;
        let is_transient = info.has_scale()
            && !info.complex
            && info.variables.first().is_some_and(|scale| scale.quantity == Quantity::Time);
        if !is_transient {
            let message = "a value change dump holds only waveforms over time, as from `.tran`";
            return Err(SimError::Request(message.to_owned()));
        }
        let stop = table.columns.first().and_then(|times| times.last()).copied().unwrap_or(0.0);
        let mut plan = Plan::new(options.tick.unwrap_or_else(|| Tick::reaching(stop)));
        plan.output.keeps_all = options.tick.is_none();
        for bus in &options.buses {
            plan.add_bus(table, bus);
        }
        let analog: HashSet<usize> = options.analog.iter().copied().collect();
        for (column, variable) in info.variables.iter().enumerate().skip(1) {
            match variable.quantity {
                Quantity::Logic if plan.in_buses.contains(&column) => {}
                Quantity::Logic => plan.add_node(table, column),
                Quantity::Number => plan.add_number(table, column, true),
                _ if analog.contains(&column) => plan.add_number(table, column, false),
                _ => {}
            }
        }
        if plan.names.is_empty() {
            let message = "there are no digital signals to write; ask for the analog ones as well, \
                           or for a bus of analog nodes";
            return Err(SimError::Request(message.to_owned()));
        }
        let mut known = HashSet::new();
        if let Some(twice) = plan.names.iter().find(|signal| !known.insert(&signal.path)) {
            let name = twice.path.join(".");
            let message =
                format!("two signals would be `{name}`; give a bus a name in front of `=`");
            return Err(SimError::Request(message));
        }
        let program = concat!("ohmic ", env!("CARGO_PKG_VERSION"));
        Ok(Self {
            head: vcd::header(&options.date, program, plan.output.tick, &plan.names),
            states: States::new(plan.bits),
            places: plan.places,
            output: plan.output,
            is_done: false,
        })
    }

    /// The next part of the file, or `None` after the end. The table has to be the same each time.
    pub fn next_piece(&mut self, table: &Table) -> Option<String> {
        if self.is_done {
            return None;
        }
        let mut text = std::mem::take(&mut self.head);
        while text.len() < PIECE && !self.is_done {
            self.step(table, &mut text);
        }
        Some(text)
    }

    /// Goes to the next row, or ends the file.
    fn step(&mut self, table: &Table, text: &mut String) {
        let is_first = self.states.row().is_none();
        if self.states.next_time(table).is_none() {
            self.output.end(text);
            self.is_done = true;
            return;
        }
        let row = self.states.row().unwrap_or(0);
        if is_first {
            for ((wire, place), state) in self.places.iter().zip(self.states.present()) {
                self.output.wires[*wire].states[*place] = state;
            }
            self.output.begin(table, row, text);
            return;
        }
        for change in self.states.changes() {
            self.output.set_bit(self.places[change.bit], change.time, change.state, text);
        }
        self.output.set_numbers(table, row, text);
    }
}

/// Writes a transient table as a value change dump.
pub fn write_vcd(table: &Table, options: &VcdOptions, out: &mut dyn Write) -> SimResult<()> {
    let mut writer = VcdWriter::new(table, options)?;
    while let Some(piece) = writer.next_piece(table) {
        out.write_all(piece.as_bytes())?;
    }
    Ok(())
}

/// A signal with bits.
#[derive(Clone, Debug)]
struct Wire {
    code: String,
    states: Vec<u8>,
    /// What the file says.
    written: Vec<u8>,
    /// The first tick at which each bit can change again.
    free: Vec<u64>,
    is_waiting: bool,
}

/// A signal with real numbers.
#[derive(Clone, Debug)]
struct Number {
    code: String,
    column: usize,
    value: f64,
    /// Whether it changes at events, of which none may be lost.
    is_event: bool,
    /// The largest size so far.
    largest: f64,
    free: u64,
}

impl Number {
    fn is_same(&self, value: f64) -> bool {
        value.to_bits() == self.value.to_bits()
            || self.is_event && (value - self.value).abs() <= ROUNDING * self.largest
    }
}

/// The signals, and what changes at the present tick.
#[derive(Clone, Debug)]
struct Output {
    tick: Tick,
    /// Whether a second change moves to the next tick.
    keeps_all: bool,
    wires: Vec<Wire>,
    numbers: Vec<Number>,
    now: u64,
    /// The last time of the table.
    last: u64,
    waiting: Vec<usize>,
    /// The lines for numbers at the present tick.
    lines: String,
    is_stamped: bool,
}

impl Output {
    fn begin(&mut self, table: &Table, row: usize, text: &mut String) {
        self.now = self.tick.count(table.columns[0][row]);
        self.last = self.now;
        let _ = writeln!(text, "#{}\n$dumpvars", self.now);
        for wire in &mut self.wires {
            wire.free.fill(self.now + 1);
            wire.write(text);
        }
        for number in &mut self.numbers {
            number.value = table.columns[number.column][row];
            number.largest = number.value.abs();
            number.free = self.now + 1;
            vcd::push_real(text, number.value, &number.code);
        }
        text.push_str("$end\n");
    }

    /// Goes to a tick, or stays if it has passed. What waits is written before.
    fn go_to(&mut self, tick: u64, text: &mut String) {
        if tick > self.now {
            self.flush(text);
            self.now = tick;
        }
    }

    fn set_bit(&mut self, (wire, place): (usize, usize), time: f64, state: u8, text: &mut String) {
        let free = if self.keeps_all { self.wires[wire].free[place] } else { 0 };
        self.go_to(self.tick.count(time).max(free), text);
        let changed = &mut self.wires[wire];
        changed.states[place] = state;
        changed.free[place] = self.now + 1;
        if !std::mem::replace(&mut changed.is_waiting, true) {
            self.waiting.push(wire);
        }
    }

    fn set_numbers(&mut self, table: &Table, row: usize, text: &mut String) {
        self.last = self.tick.count(table.columns[0][row]);
        for index in 0..self.numbers.len() {
            let number = &self.numbers[index];
            let value = table.columns[number.column].get(row).copied().unwrap_or(f64::NAN);
            if number.is_same(value) {
                continue;
            }
            let free = if self.keeps_all && number.is_event { number.free } else { 0 };
            self.go_to(self.last.max(free), text);
            let number = &mut self.numbers[index];
            (number.value, number.free) = (value, self.now + 1);
            number.largest = number.largest.max(value.abs());
            vcd::push_real(&mut self.lines, value, &number.code);
        }
    }

    /// Writes what has changed at the present tick.
    fn flush(&mut self, text: &mut String) {
        let start = text.len();
        for wire in self.waiting.drain(..) {
            let wire = &mut self.wires[wire];
            wire.is_waiting = false;
            if wire.states != wire.written {
                wire.write(text);
            }
        }
        text.push_str(&self.lines);
        self.lines.clear();
        self.is_stamped = text.len() > start;
        if self.is_stamped {
            text.insert_str(start, &format!("#{}\n", self.now));
        }
    }

    /// Writes the rest, and the time at which the table ends.
    fn end(&mut self, text: &mut String) {
        self.flush(text);
        if self.last > self.now || !self.is_stamped && self.last == self.now && self.last > 0 {
            let _ = writeln!(text, "#{}", self.last);
        }
    }
}

impl Wire {
    fn write(&mut self, text: &mut String) {
        self.written.clone_from(&self.states);
        if let [state] = self.states[..] {
            vcd::push_bit(text, char::from(state), &self.code);
        } else {
            let states: String = self.states.iter().map(|state| char::from(*state)).collect();
            vcd::push_vector(text, &states, &self.code);
        }
    }
}

/// Collects the signals of a file.
struct Plan {
    names: Vec<Declaration>,
    /// The column and the threshold of each bit.
    bits: Vec<(usize, Option<f64>)>,
    places: Vec<(usize, usize)>,
    in_buses: HashSet<usize>,
    output: Output,
}

impl Plan {
    fn new(tick: Tick) -> Self {
        let output = Output {
            tick,
            keeps_all: true,
            wires: Vec::new(),
            numbers: Vec::new(),
            now: 0,
            last: 0,
            waiting: Vec::new(),
            lines: String::new(),
            is_stamped: true,
        };
        let (names, bits, places) = (Vec::new(), Vec::new(), Vec::new());
        Self { names, bits, places, in_buses: HashSet::new(), output }
    }

    fn declare(&mut self, name: &str, kind: Kind, width: usize, range: Option<(i64, i64)>) {
        let number = self.names.len();
        let width = u32::try_from(width).unwrap_or(u32::MAX);
        self.names.push(Declaration { path: path(name), kind, width, range, number });
    }

    fn add_wire(&mut self, name: &str, range: Option<(i64, i64)>, bits: Vec<(usize, Option<f64>)>) {
        let (index, width) = (self.output.wires.len(), bits.len());
        self.output.wires.push(Wire {
            code: vcd::code(self.names.len()),
            states: vec![b'x'; width],
            written: Vec::new(),
            free: vec![0; width],
            is_waiting: false,
        });
        self.places.extend((0..width).map(|place| (index, place)));
        self.bits.extend(bits);
        self.declare(name, Kind::Wire, width, range);
    }

    fn add_bus(&mut self, table: &Table, bus: &Bus) {
        let threshold = bus.threshold_in(table);
        self.in_buses.extend(&bus.columns);
        let bits = bus.columns.iter().map(|column| (*column, analog(table, *column, threshold)));
        let range = bus.range.or(Some((bus.columns.len() as i64 - 1, 0)));
        self.add_wire(&bus.name, range, bits.collect());
    }

    fn add_node(&mut self, table: &Table, column: usize) {
        self.add_wire(&table.info.variables[column].name, None, vec![(column, None)]);
    }

    fn add_number(&mut self, table: &Table, column: usize, is_event: bool) {
        let code = vcd::code(self.names.len());
        let (value, largest) = (0.0, 0.0);
        self.output.numbers.push(Number { code, column, value, is_event, largest, free: 0 });
        self.declare(&table.info.variables[column].name, Kind::Real, 64, None);
    }
}

/// The scopes and the name of a signal. `v(x1.q)` is `q` in `x1`, and `i(x1.v1)` is `i(v1)`.
fn path(name: &str) -> Vec<String> {
    let inside = |prefix: &str| {
        let inside = name.strip_prefix(prefix)?.strip_suffix(')')?;
        (!inside.contains(['(', ')', ',', ' '])).then_some(inside)
    };
    let (node, is_current) = match (inside("v("), inside("i(")) {
        (Some(node), _) => (node, false),
        (_, Some(element)) => (element, true),
        _ if name.contains(['(', '@', '*', '/', '+']) => return vec![TOP.to_owned(), name.into()],
        _ => (name, false),
    };
    let mut path: Vec<String> = node.split('.').map(str::to_owned).collect();
    if is_current && let Some(last) = path.last_mut() {
        *last = format!("i({last})");
    }
    if path.len() == 1 {
        path.insert(0, TOP.to_owned());
    }
    path
}

#[cfg(test)]
mod tests {
    use ohmic_base::vcd::{Reader, Value};

    use super::*;
    use crate::{Openings, Variable};

    fn table(columns: &[(&str, Quantity, &[f64])]) -> Table {
        let variable = |(name, quantity, _): &(&str, Quantity, &[f64])| Variable {
            name: name.to_string(),
            quantity: *quantity,
        };
        Table {
            info: TableInfo {
                analysis: "tran",
                title: String::new(),
                complex: false,
                variables: columns.iter().map(variable).collect(),
            },
            columns: columns.iter().map(|(.., values)| values.to_vec()).collect(),
            complete: true,
            openings: Openings::default(),
        }
    }

    fn sample() -> Table {
        let mut table = table(&[
            ("time", Quantity::Time, &[0.0, 1e-9, 1e-9, 2e-9, 2e-9, 5e-9]),
            ("v(x1.q)", Quantity::Logic, &[0.0, 0.0, 1.0, 1.0, 0.5, 0.5]),
            ("v(d1)", Quantity::Logic, &[0.5, 0.5, 0.5, 0.5, 1.0, 1.0]),
            ("v(d0)", Quantity::Logic, &[0.0, 0.0, 1.0, 1.0, 1.0, 1.0]),
            ("v(n)", Quantity::Number, &[1.5, 1.5, 1.5, 1.5, 2.5, 2.5]),
            ("v(a)", Quantity::Voltage, &[0.0, 1.0, 1.0, 2.0, 2.0, 5.0]),
            ("i(x1.v1)", Quantity::Current, &[0.0; 6]),
        ]);
        table.openings.set(1, 3e-9, true);
        table.openings.set(2, 0.0, true);
        table.openings.set(2, 2e-9, false);
        table
    }

    fn write(table: &Table, options: &VcdOptions) -> String {
        let mut out = Vec::new();
        write_vcd(table, options, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    /// The changes of a signal in ticks.
    fn changes(text: &str, path: &str) -> Vec<(u64, String)> {
        let mut reader = Reader::new(text).unwrap();
        let named = reader.names().iter().find(|named| named.path == path).unwrap().clone();
        let value = |value: Value<'_>| match value {
            Value::Bits(_) => value.padded(named.width).unwrap(),
            Value::Real(value) => value.to_string(),
        };
        let all: Vec<_> = reader.by_ref().map(Result::unwrap).collect();
        let own = all.iter().filter(|change| change.signal == named.signal);
        own.map(|change| (change.time, value(change.value))).collect()
    }

    fn list(changes: &[(u64, &str)]) -> Vec<(u64, String)> {
        changes.iter().map(|(at, value)| (*at, value.to_string())).collect()
    }

    #[test]
    fn a_file_has_every_change_at_its_time() {
        let text = write(&sample(), &VcdOptions::default());
        let expected = concat!(
            "$version ohmic ",
            env!("CARGO_PKG_VERSION"),
            " $end\n$timescale 1 fs $end\n$scope module circuit $end\n$var wire 1 \" d1 $end\n\
             $var wire 1 # d0 $end\n$var real 64 $ n $end\n$upscope $end\n$scope module x1 $end\n\
             $var wire 1 ! q $end\n$upscope $end\n$enddefinitions $end\n\
             #0\n$dumpvars\n0!\nz\"\n0#\nr1.5 $\n$end\n#1000000\n1!\n1#\n\
             #2000000\nx!\n1\"\nr2.5 $\n#3000000\nz!\n#5000000\n"
        );
        assert_eq!(text, expected);
    }

    #[test]
    fn buses_and_analog_signals_can_be_added() {
        let table = sample();
        let buses = ["d[1:0]", "both=a,x1.q@1.5"].map(|bus| Bus::parse(bus, &table.info).unwrap());
        let analog = analog_columns(&table.info);
        let options = VcdOptions { buses: buses.to_vec(), analog, ..VcdOptions::default() };
        let text = write(&table, &options);
        let expected = list(&[(0, "z0"), (1_000_000, "z1"), (2_000_000, "11")]);
        assert_eq!(changes(&text, "circuit.d"), expected);
        // The voltage passes 1.5 V between two rows.
        let expected = [(0, "00"), (1_000_000, "01"), (1_500_000, "11"), (2_000_000, "1x")];
        assert_eq!(changes(&text, "circuit.both")[..4], list(&expected));
        assert_eq!(changes(&text, "circuit.a").len(), 4);
        assert_eq!(changes(&text, "x1.i(v1)"), list(&[(0, "0")]));
        assert!(!text.contains(" d1 "), "bits of a bus are not repeated:\n{text}");
    }

    #[test]
    fn changes_closer_than_a_tick_are_kept_apart() {
        let table = table(&[
            ("time", Quantity::Time, &[0.0, 0.1e-15, 0.2e-15, 0.3e-15, 1e-14]),
            ("v(a)", Quantity::Logic, &[0.0, 1.0, 0.0, 1.0, 1.0]),
            ("v(b)", Quantity::Logic, &[0.0, 0.0, 0.0, 1.0, 1.0]),
        ]);
        let text = write(&table, &VcdOptions::default());
        assert_eq!(changes(&text, "circuit.a"), list(&[(0, "0"), (1, "1"), (2, "0"), (3, "1")]));
        assert_eq!(changes(&text, "circuit.b"), list(&[(0, "0"), (3, "1")]));
        // With a tick that the user wants, the last value counts.
        let tick = Tick::parse("1 ns");
        let text = write(&table, &VcdOptions { tick, ..VcdOptions::default() });
        assert_eq!(changes(&text, "circuit.a"), list(&[(0, "0"), (0, "1")]));
    }

    #[test]
    fn the_rounding_of_a_solution_is_no_event() {
        let values = [2.5, 0.1, 0.1 + 4e-16, 0.0, 1e-16, 0.1];
        let table = table(&[
            ("time", Quantity::Time, &[0.0, 1e-15, 2e-15, 3e-15, 4e-15, 5e-15]),
            ("v(n)", Quantity::Number, &values),
            ("v(a)", Quantity::Voltage, &values),
        ]);
        let options = VcdOptions { analog: vec![2], ..VcdOptions::default() };
        let text = write(&table, &options);
        let expected = [(0, "2.5"), (1, "0.1"), (3, "0"), (5, "0.1")];
        assert_eq!(changes(&text, "circuit.n"), list(&expected));
        assert_eq!(changes(&text, "circuit.a").len(), 6);
    }

    #[test]
    fn a_long_table_comes_in_pieces() {
        let count = 50_000;
        let times: Vec<f64> = (0..count).map(|row| f64::from(row) * 1e-9).collect();
        let levels: Vec<f64> = (0..count).map(|row| f64::from(row % 2)).collect();
        let table = table(&[("time", Quantity::Time, &times), ("v(a)", Quantity::Logic, &levels)]);
        let mut writer = VcdWriter::new(&table, &VcdOptions::default()).unwrap();
        let mut pieces = Vec::new();
        while let Some(piece) = writer.next_piece(&table) {
            assert!(piece.len() < 2 * PIECE);
            pieces.push(piece);
        }
        assert!(pieces.len() > 5);
        assert_eq!(changes(&pieces.concat(), "circuit.a").len(), count as usize);
    }

    #[test]
    fn only_waveforms_over_time_fit() {
        let refused = |table: &Table| {
            VcdWriter::new(table, &VcdOptions::default()).err().map(|error| error.to_string())
        };
        let mut wrong = sample();
        wrong.info.complex = true;
        assert!(refused(&wrong).unwrap().contains("only waveforms over time"));
        let analog =
            table(&[("time", Quantity::Time, &[0.0]), ("v(a)", Quantity::Voltage, &[0.0])]);
        assert!(refused(&analog).unwrap().contains("no digital signals"));
        let digital = sample();
        let bus = Bus::parse("x1.q=d1,d0", &digital.info).unwrap();
        let options = VcdOptions { buses: vec![bus], ..VcdOptions::default() };
        let message = VcdWriter::new(&digital, &options).unwrap_err().to_string();
        assert!(message.contains("two signals would be `x1.q`"), "{message}");
        let empty = table(&[("time", Quantity::Time, &[]), ("v(a)", Quantity::Logic, &[])]);
        assert!(write(&empty, &VcdOptions::default()).ends_with("$enddefinitions $end\n"));
    }
}
