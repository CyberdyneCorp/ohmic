//! The file of `$dumpvars`, clause 18 of the standard: the values of signals at the end of every
//! point of time at which one of them has changed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use ohmic_base::vcd::{self, Declaration, Tick};

use super::store::Store;
use super::{FileText, Notice};
use crate::bits::{Bit, Bits};
use crate::design::{Design, DumpTask, Dumped, SignalId};

/// The name of the file if no `$dumpfile` gives one.
const USUAL_NAME: &str = "dump.vcd";

/// What the tasks have decided. This is copied for the undo, so it is small.
#[derive(Clone, Debug, Default)]
pub(super) struct Control {
    file: Option<Arc<str>>,
    /// The numbers in [`Design::dumps`] of the first `$dumpvars` and those at the same time.
    chosen: Vec<usize>,
    /// Whether the head of the file is written.
    has_begun: bool,
    is_off: bool,
    /// The bytes that may still come, if there is a limit.
    limit: Option<u64>,
    written: u64,
    /// The last tasks at the present time.
    asked: Asked,
}

/// What has to be written at the end of the present time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Asked {
    #[default]
    Nothing,
    On,
    Off,
    All,
}

/// Writes the file.
#[derive(Clone, Debug, Default)]
pub(super) struct Dumper {
    pub(super) control: Control,
    /// What is written, by its number in the file.
    signals: Vec<Dumped>,
    /// The numbers of each signal. It is empty until the file begins.
    numbers: HashMap<SignalId, Vec<usize>>,
    /// The signals that something was assigned to at the present time, with their values before.
    touched: BTreeMap<SignalId, Bits>,
    /// What the tasks have to say.
    remarks: Vec<String>,
}

impl Dumper {
    pub(super) fn ask(&mut self, task: &DumpTask) {
        let control = &mut self.control;
        match task {
            DumpTask::File(_) if control.has_begun => {
                self.remarks.push("`$dumpfile` has no effect after the file has begun".to_owned());
            }
            DumpTask::File(name) => control.file = Some(name.clone()),
            // All of them have to come at one time, as the file begins with the names.
            DumpTask::Variables(_) if control.has_begun => self
                .remarks
                .push("`$dumpvars` has no effect at a later time than the first one".to_owned()),
            DumpTask::Variables(number) => control.chosen.push(*number),
            DumpTask::Limit(limit) => control.limit = Some(*limit),
            DumpTask::On if control.is_off => {
                (control.is_off, control.asked) = (false, Asked::On);
            }
            DumpTask::Off if !control.is_off => {
                (control.is_off, control.asked) = (true, Asked::Off);
            }
            DumpTask::All if !control.is_off => control.asked = Asked::All,
            DumpTask::On | DumpTask::Off | DumpTask::All | DumpTask::Flush => {}
        }
    }

    /// Whether changes of the signal belong into the file.
    pub(super) fn watches(&self, signal: SignalId) -> bool {
        !self.numbers.is_empty() && self.numbers.contains_key(&signal)
    }

    /// Keeps the value of a signal before the first assignment of the present time.
    pub(super) fn touch(&mut self, design: &Design, store: &Store, signal: SignalId) {
        self.touched.entry(signal).or_insert_with(|| store.whole(design.signal(signal)));
    }

    /// Writes what has changed at a point of time that ends.
    pub(super) fn end_instant(&mut self, design: &Design, store: &Store, now: u64) -> Vec<Notice> {
        let remarks = std::mem::take(&mut self.remarks).into_iter().map(Notice::Warning);
        let mut notices: Vec<Notice> = remarks.collect();
        if self.control.chosen.is_empty() {
            return notices;
        }
        let asked = std::mem::take(&mut self.control.asked);
        let is_first = !self.control.has_begun;
        let mut text = String::new();
        if is_first {
            self.begin(design, now, &mut text);
            self.section(&mut text, "$dumpvars", (design, store), self.control.is_off);
        } else {
            self.changes(&mut text, (design, store), asked);
            if !text.is_empty() {
                text.insert_str(0, &format!("#{now}\n"));
            }
        }
        self.touched.clear();
        if !text.is_empty()
            && let Some(text) = self.limited(text)
        {
            let name = self.control.file.clone().unwrap_or_else(|| USUAL_NAME.into());
            notices.push(Notice::File(FileText { name, is_first, text }));
        }
        notices
    }

    /// Joins the lists of signals, and writes the head.
    fn begin(&mut self, design: &Design, now: u64, text: &mut String) {
        self.control.has_begun = true;
        self.signals.clear();
        self.numbers.clear();
        let mut names = Vec::new();
        let mut known = HashSet::new();
        for list in &self.control.chosen {
            let dump = &design.dumps[*list];
            let first = self.signals.len();
            self.signals.extend(&dump.signals);
            for name in dump.names.iter().filter(|name| known.insert(&name.path)) {
                names.push(Declaration { number: first + name.number, ..name.clone() });
            }
        }
        for (number, dumped) in self.signals.iter().enumerate() {
            self.numbers.entry(dumped.signal).or_default().push(number);
        }
        // No module has a coarser or finer precision than a file.
        let tick = Tick::of_power(design.precision).unwrap_or(Tick::reaching(1.0));
        let program = concat!("ohmic ", env!("CARGO_PKG_VERSION"));
        text.push_str(&vcd::header("", program, tick, &names));
        let _ = writeln!(text, "#{now}");
    }

    /// The changes, and all values if a task asks for them.
    fn changes(&self, text: &mut String, source: (&Design, &Store), asked: Asked) {
        if asked == Asked::Off || !self.control.is_off && asked != Asked::On {
            self.write_changes(text, source);
        }
        match asked {
            Asked::Nothing => {}
            Asked::On => self.section(text, "$dumpon", source, false),
            Asked::Off => self.section(text, "$dumpoff", source, true),
            Asked::All => self.section(text, "$dumpall", source, false),
        }
    }

    fn write_changes(&self, text: &mut String, (design, store): (&Design, &Store)) {
        for (signal, before) in &self.touched {
            let after = store.whole(design.signal(*signal));
            for number in self.numbers.get(signal).into_iter().flatten() {
                let Dumped { start, width, .. } = self.signals[*number];
                let value = after.extract(start, width);
                if value != before.extract(start, width) {
                    push(text, &value, *number, design.signal(*signal).is_real);
                }
            }
        }
    }

    /// Writes the values of all signals, or `x` for each while the file is switched off.
    fn section(
        &self,
        text: &mut String,
        keyword: &str,
        (design, store): (&Design, &Store),
        is_off: bool,
    ) {
        text.push_str(keyword);
        text.push('\n');
        for (number, Dumped { signal, start, width }) in self.signals.iter().enumerate() {
            let value = if is_off {
                Bits::unknown(*width)
            } else {
                store.read(design.signal(*signal), *start, *width)
            };
            push(text, &value, number, design.signal(*signal).is_real);
        }
        text.push_str("$end\n");
    }

    /// The text, unless it goes beyond the limit of `$dumplimit`.
    fn limited(&mut self, text: String) -> Option<String> {
        let control = &mut self.control;
        let Some(limit) = control.limit else { return Some(text) };
        let size = text.len() as u64;
        if control.written > limit {
            return None;
        }
        control.written += size;
        if control.written <= limit {
            return Some(text);
        }
        // Nothing follows after this.
        control.written = u64::MAX;
        control.limit = Some(0);
        Some("$comment The limit of $dumplimit is reached. $end\n".to_owned())
    }
}

fn push(text: &mut String, value: &Bits, number: usize, is_real: bool) {
    let state = |bit: u32| match value.bit(bit) {
        Bit::Zero => '0',
        Bit::One => '1',
        Bit::Unknown => 'x',
        Bit::Open => 'z',
    };
    let code = vcd::code(number);
    if is_real {
        // While the file is switched off there is no number, as in the files of Icarus Verilog.
        let value = if value.to_u64().is_some() { value.to_real() } else { f64::NAN };
        return vcd::push_real(text, value, &code);
    }
    if value.width() == 1 {
        vcd::push_bit(text, state(0), &code);
    } else {
        let states: String = (0..value.width()).rev().map(state).collect();
        vcd::push_vector(text, &states, &code);
    }
}
