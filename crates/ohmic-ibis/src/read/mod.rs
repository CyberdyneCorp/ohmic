//! Reads the text of an IBIS file, line by line.

mod check;
mod keywords;
mod line;
mod report;
mod rows;

use std::collections::HashSet;
use std::ops::Range;

use ohmic_base::{Diagnostic, SourceId};

use crate::file::{Component, File, LeftOut, Model, Selector, Spread, Table, Waveform};
use crate::{INCOMPLETE, MALFORMED};
use keywords::{Place, begins_part, is_silent, unused};
use line::{Fault, Line, Word, entry, spread};
use report::Report;
use rows::Direction;

/// Models have at most so many waveforms, says the standard.
const MOST_WAVEFORMS: usize = 100;

/// To which part of the file the present line belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// None yet.
    File,
    /// The last component.
    Component,
    /// The last selector.
    Selector,
    /// The last model.
    Model,
    /// One that is not used.
    Other,
}

/// What the lines after a keyword are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lines {
    /// Nothing may come.
    None,
    /// Text for people, in which anything may stand.
    Text,
    /// Something that is not used.
    Ignored,
    /// Everything up to this keyword is not used.
    Until(&'static str),
    Package,
    /// The columns with resistance, inductance and capacitance.
    Pins([usize; 3]),
    Pairs,
    /// Models between two pins.
    Joints,
    Choices,
    /// Subparameters of a model.
    Model,
    Specification,
    /// Thresholds, of which only that of a pair is used.
    Thresholds,
    Capacitances,
    /// The table with this number.
    Table(usize),
    Ramp,
    /// Whether the edge rises.
    Waveform(bool),
}

struct Reader {
    report: Report,
    file: File,
    /// The names of the components, and those of the models and selectors.
    names: [HashSet<String>; 2],
    /// The keywords of the present component or model that may stand there only once.
    seen: HashSet<String>,
    comment: char,
    part: Part,
    lines: Lines,
    /// Of the table that is being read.
    direction: Direction,
    /// The keyword above the present lines.
    opened: Range<usize>,
    has_ended: bool,
}

/// Reads an IBIS file. Its messages are about places in `source`.
///
/// Errors with the code [`INCOMPLETE`] belong to one model or component, and the others can be
/// used. After any other error the file is not complete.
///
/// ```
/// use ohmic_base::SourceId;
/// use ohmic_ibis::{Column, read};
///
/// let text = "[IBIS Ver] 4.2\n[Component] Gate\n[Manufacturer] We\n[Package]\nR_pkg 0.1 NA NA\n\
///             L_pkg 5nH 4nH 6nH\nC_pkg 1pF NA NA\n[Pin] signal_name model_name\n1 A IN\n\
///             [Model] IN\nModel_type Input\nVinl = 0.8V\nVinh = 2.0V\nC_comp 3pF 2pF 4pF\n\
///             [Voltage Range] 3.3 3.0 3.6\n[End]\n";
/// let (file, messages) = read(text, SourceId(0));
/// assert!(messages.is_empty(), "{messages:?}");
/// assert_eq!(file.model("IN").unwrap().capacitance.unwrap().at(Column::Maximum), 4e-12);
/// ```
#[must_use]
pub fn read(text: &str, source: SourceId) -> (File, Vec<Diagnostic>) {
    let mut reader = Reader {
        report: Report::new(text, source),
        file: File::default(),
        names: Default::default(),
        seen: HashSet::new(),
        comment: '|',
        part: Part::File,
        lines: Lines::None,
        direction: Direction::default(),
        opened: 0..0,
        has_ended: false,
    };
    let mut start = 0;
    for raw in text.split_inclusive('\n') {
        if reader.report.has_stopped() || reader.has_ended {
            break;
        }
        let mark =
            if start == 0 { raw.len() - raw.trim_start_matches('\u{feff}').len() } else { 0 };
        let line = Line::new(&raw[mark..], start + mark, reader.comment);
        start += raw.len();
        if !line.is_empty() {
            reader.line(line);
        }
    }
    reader.finish(text.len())
}

impl Reader {
    fn finish(mut self, end: usize) -> (File, Vec<Diagnostic>) {
        self.close();
        if !self.report.has_stopped() && !self.has_ended {
            let message = match self.lines {
                Lines::Until(keyword) => format!("the file ends without `[{keyword}]`"),
                _ => "the file ends without `[End]`; the rest of it may be lost".to_owned(),
            };
            self.report.error(MALFORMED, message, end..end);
        }
        // Of a damaged file they would only say what follows from the damage.
        if !self.report.is_damaged() {
            check::check(&self.file, &mut self.report);
        }
        (self.file, self.report.finish())
    }

    fn line(&mut self, line: Line<'_>) {
        let keyword = line.keyword();
        if let Lines::Until(end) = self.lines {
            if keyword.is_some_and(|(name, ..)| name == end) {
                self.lines = Lines::None;
            }
            return;
        }
        // The first keyword has to say what this is.
        if self.file.version.is_empty() {
            return self.version(line, keyword);
        }
        match keyword {
            Some((name, word, rest)) => {
                self.close();
                self.keyword(&name, word, rest);
            }
            None if line.whole().text.starts_with('[') && self.lines != Lines::Text => {
                self.report.error(MALFORMED, "this keyword has no `]`", line.range());
            }
            None => self.content(line),
        }
        self.extend(line);
    }

    fn version(&mut self, line: Line<'_>, keyword: Option<(String, Word<'_>, Line<'_>)>) {
        match keyword {
            Some((name, _, rest)) if name == "ibis ver" && !rest.is_empty() => {
                rest.whole().text.clone_into(&mut self.file.version);
                self.lines = Lines::None;
            }
            _ => {
                let message = "this is no IBIS file; the first line has to be `[IBIS Ver]` with \
                               the version of the standard";
                self.report.error(MALFORMED, message, line.range());
                self.report.stop();
            }
        }
    }

    /// Lets the place of the present part end with this line.
    fn extend(&mut self, line: Line<'_>) {
        let place = match self.part {
            Part::Component => self.file.components.last_mut().map(|part| &mut part.place),
            Part::Selector => self.file.selectors.last_mut().map(|part| &mut part.place),
            Part::Model => self.file.models.last_mut().map(|part| &mut part.place),
            Part::File | Part::Other => None,
        };
        if let Some(place) = place {
            place.end = line.range().end as u32;
        }
    }

    /// Begins what a keyword announces.
    fn keyword(&mut self, name: &str, word: Word<'_>, rest: Line<'_>) {
        if self.part == Part::Other && !begins_part(name) {
            return;
        }
        self.lines = Lines::None;
        self.opened = word.range();
        match name {
            "end" => self.has_ended = true,
            "comment char" => self.comment_char(rest, word),
            "component" => self.component(rest, word),
            "model selector" => self.selector(rest, word),
            "model" => self.model(rest, word),
            "begin board description" | "begin emd" => {
                let message = "descriptions of boards and modules (`.ebd`, `.emd`) are not \
                               supported; name the `.ibs` file of a chip";
                self.report.error(MALFORMED, message, word.range());
                self.report.stop();
            }
            _ if is_silent(name) => self.lines = Lines::Text,
            _ if self.component_keyword(name, rest, word) => {}
            _ if self.model_keyword(name, rest, word) => {}
            _ => self.other_keyword(name, word),
        }
    }

    /// Notes a keyword that is not used, or not known.
    fn other_keyword(&mut self, name: &str, word: Word<'_>) {
        let Some(unused) = unused(name) else {
            let message = format!("the standard has no keyword `[{}]`; it is left out", word.text);
            self.report.warn(message, word.range());
            self.lines = Lines::Ignored;
            return;
        };
        if unused.place == Place::File {
            self.part = Part::Other;
        }
        self.lines = match unused.end {
            Some(end) => Lines::Until(end),
            None if name == "receiver thresholds" && self.part == Part::Model => Lines::Thresholds,
            None => Lines::Ignored,
        };
        let place = self.report.span(&word.range());
        let left_out = LeftOut { keyword: word.text.to_owned(), effect: unused.effect, place };
        match self.part {
            Part::Component => self.file.components.last_mut().map(|part| &mut part.left_out),
            Part::Model => self.file.models.last_mut().map(|part| &mut part.left_out),
            _ => None,
        }
        .unwrap_or(&mut self.file.left_out)
        .push(left_out);
    }

    fn comment_char(&mut self, rest: Line<'_>, word: Word<'_>) {
        // `|_char` says that `|` begins a comment. With the present character in it, the line
        // ends before.
        let chosen = rest.whole().text;
        let mut letters = chosen.chars();
        match (letters.next(), letters.as_str()) {
            (Some(letter), "_char") if letter.is_ascii_punctuation() => self.comment = letter,
            (None, _) => {}
            _ => {
                let message = "expected the new character and `_char`, such as `#_char`";
                self.report.error(MALFORMED, message, word.range());
            }
        }
    }

    /// The name after a keyword.
    fn name(&mut self, rest: Line<'_>, word: Word<'_>) -> String {
        if rest.is_empty() {
            let message = format!("expected a name after `[{}]`", word.text);
            self.report.error(MALFORMED, message, word.range());
        }
        rest.whole().text.to_owned()
    }

    fn component(&mut self, rest: Line<'_>, word: Word<'_>) {
        let name = self.name(rest, word);
        self.begin(0, "component", &name, word);
        self.part = Part::Component;
        self.lines = Lines::Model;
        self.file.components.push(Component {
            name,
            manufacturer: String::new(),
            package: [None; 3],
            pins: Vec::new(),
            pairs: Vec::new(),
            joints: Vec::new(),
            left_out: Vec::new(),
            title: self.report.span(&word.range()),
            place: self.report.span(&word.range()),
        });
    }

    fn selector(&mut self, rest: Line<'_>, word: Word<'_>) {
        let name = self.name(rest, word);
        self.begin(1, "model or selector", &name, word);
        self.part = Part::Selector;
        self.lines = Lines::Choices;
        let place = self.report.span(&word.range());
        self.file.selectors.push(Selector { name, choices: Vec::new(), place });
    }

    fn model(&mut self, rest: Line<'_>, word: Word<'_>) {
        let name = self.name(rest, word);
        self.begin(1, "model or selector", &name, word);
        self.part = Part::Model;
        self.lines = Lines::Model;
        self.file.models.push(Model::new(name, self.report.span(&word.range())));
    }

    /// Notes the name of a new part.
    fn begin(&mut self, kind: usize, what: &str, name: &str, word: Word<'_>) {
        self.seen.clear();
        if !self.names[kind].insert(name.to_owned()) {
            let message = format!("there is already a {what} `{name}`; the first one is used");
            self.report.error(INCOMPLETE, message, word.range());
        }
    }

    /// Reports a keyword that its part has already.
    fn only_once(&mut self, name: &str, word: Word<'_>) {
        if !self.seen.insert(name.to_owned()) {
            let message = format!("there is a second `[{}]` here; the last one is used", word.text);
            self.report.warn(message, word.range());
        }
    }

    /// Begins what a keyword of a component announces. Returns whether it is one.
    fn component_keyword(&mut self, name: &str, rest: Line<'_>, word: Word<'_>) -> bool {
        self.lines = match name {
            "manufacturer" => Lines::None,
            "package" => Lines::Package,
            "pin" => Lines::Pins(rows::pin_columns(&rest.words())),
            "diff pin" => Lines::Pairs,
            "series pin mapping" => Lines::Joints,
            _ => return false,
        };
        let component = self.file.components.last_mut().filter(|_| self.part == Part::Component);
        match component {
            None => self.misplaced(word, "[Component]"),
            Some(_) if name == "package" => self.only_once(name, word),
            Some(component) if name == "manufacturer" => {
                rest.whole().text.clone_into(&mut component.manufacturer);
            }
            Some(_) => {}
        }
        true
    }

    fn misplaced(&mut self, word: Word<'_>, home: &str) {
        let message = format!("`[{}]` belongs under `{home}`", word.text);
        self.report.error(MALFORMED, message, word.range());
        self.lines = Lines::Ignored;
    }

    /// Begins what a keyword of a model announces. Returns whether it is one.
    fn model_keyword(&mut self, name: &str, rest: Line<'_>, word: Word<'_>) -> bool {
        let lines = match name {
            "pullup" => Lines::Table(Model::PULLUP),
            "pulldown" => Lines::Table(Model::PULLDOWN),
            "power clamp" => Lines::Table(Model::POWER_CLAMP),
            "gnd clamp" => Lines::Table(Model::GROUND_CLAMP),
            "model spec" => Lines::Specification,
            "c comp corner" => Lines::Capacitances,
            "ramp" => Lines::Ramp,
            "rising waveform" | "falling waveform" => Lines::Waveform(name.starts_with('r')),
            "voltage range"
            | "temperature range"
            | "pullup reference"
            | "pulldown reference"
            | "power clamp reference"
            | "gnd clamp reference"
            | "ttgnd"
            | "r series"
            | "ttpower" => Lines::Model,
            _ => return false,
        };
        self.lines = lines;
        self.direction = Direction::default();
        if self.part != Part::Model {
            self.misplaced(word, "[Model]");
            return true;
        }
        if !matches!(lines, Lines::Waveform(_)) {
            self.only_once(name, word);
        }
        let place = self.report.span(&word.range());
        let Some(model) = self.file.models.last_mut() else { return true };
        match lines {
            Lines::Table(table) => model.tables[table] = Some(Table::default()),
            Lines::Capacitances => {
                model.capacitance = None;
                model.capacitances = [None; 4];
                model.is_capacitance_by_corner = true;
            }
            Lines::Ramp => {
                model.ramp = Some(crate::Ramp { rise: None, fall: None, load: rows::RAMP_LOAD });
            }
            Lines::Waveform(rises) => {
                let waveforms = if rises { &mut model.rising } else { &mut model.falling };
                if waveforms.len() >= MOST_WAVEFORMS {
                    let message = format!("a model has more than {MOST_WAVEFORMS} waveforms");
                    self.report.error(crate::TOO_LARGE, message, word.range());
                    self.lines = Lines::Ignored;
                    return true;
                }
                waveforms.push(Waveform {
                    resistance: 0.0,
                    voltage: Spread::default(),
                    capacitance: 0.0,
                    others: [0.0; 4],
                    table: Table::default(),
                    place,
                });
            }
            Lines::Model => self.values(name, rest, word),
            _ => {}
        }
        true
    }

    /// A keyword with three values in its line.
    fn values(&mut self, name: &str, rest: Line<'_>, word: Word<'_>) {
        // Of a damaged resistor only those have to know whose pins it connects.
        let code = if name == "r series" { INCOMPLETE } else { MALFORMED };
        let result = spread(&rest.words(), entry);
        let Some(values) = self.unless_fault(result, word, code) else { return };
        let Some(model) = self.file.models.last_mut() else { return };
        let target = match name {
            "voltage range" => &mut model.supply,
            "temperature range" => &mut model.temperature,
            "pullup reference" => &mut model.references[Model::PULLUP],
            "pulldown reference" => &mut model.references[Model::PULLDOWN],
            "power clamp reference" => &mut model.references[Model::POWER_CLAMP],
            "gnd clamp reference" => &mut model.references[Model::GROUND_CLAMP],
            "ttpower" => &mut model.transit[0],
            "r series" => &mut model.resistance,
            _ => &mut model.transit[1],
        };
        *target = Some(values);
    }

    /// Reads three values that belong to `owner`.
    fn spread(&mut self, words: &[Word<'_>], owner: Word<'_>) -> Option<Spread> {
        let result = spread(words, entry);
        self.unless_fault(result, owner, MALFORMED)
    }

    /// Reports what is wrong with three values.
    fn unless_fault(
        &mut self,
        result: Result<Spread, Fault<'_>>,
        owner: Word<'_>,
        code: &'static str,
    ) -> Option<Spread> {
        let (message, range) = match result {
            Ok(values) => return Some(values),
            Err(Fault::Count) => {
                let message = "expected the three values typ, min and max; write `NA` for one \
                               that is not known";
                (message.to_owned(), owner.range())
            }
            Err(Fault::Word(word)) => {
                (format!("`{}` is no number of the standard", word.text), word.range())
            }
            Err(Fault::Typical) => ("the typical value is required".to_owned(), owner.range()),
        };
        self.report.error(code, message, range);
        None
    }
}
