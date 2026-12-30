//! Reads the file that says which cells to characterise, and how.

use ohmic_base::{Diagnostic, Dialect, Severity, Span};
use ohmic_syntax::settings::{
    BAD_STATEMENT, Corner, Line, MAIN_SOURCE, NetlistFile, Read, assignments, command_of, divided,
    number, numbers, refuse, refuse_value, share, single,
};
use ohmic_syntax::{Arg, Card, Value, Word, split_cards};

use super::model::{Forces, MAX_INPUTS, Model, Output, STORED, Storage};
use crate::logic::Function;

const STATEMENTS: &str = "it has .title, .netlist, .library, .corner, .supply, .thresholds, \
                          .waveform, .table, .criteria, .energy and .cell";
/// What others can characterise and this program cannot, by how such a statement could be called.
const LEFT_OUT: [(&str, &str); 9] = [
    ("ccs", "current source models"),
    ("ecsm", "current source models"),
    ("noise", "noise tables"),
    ("ccsn", "noise tables"),
    ("lvf", "variation"),
    ("ocv", "variation"),
    ("aocv", "variation"),
    ("pocv", "variation"),
    ("variation", "variation"),
];
/// Values of one index of a table.
const MAX_VALUES: usize = 100;

/// A supply pin of all cells.
#[derive(Clone, Debug)]
pub(super) struct Supply {
    pub(super) name: String,
    pub(super) volts: f64,
    pub(super) is_well: bool,
}

/// Where delays and slopes are measured, as shares of the supply.
#[derive(Clone, Copy, Debug)]
pub(super) struct Thresholds {
    pub(super) delay: f64,
    pub(super) low: f64,
    pub(super) high: f64,
    /// Time between the two divided by the slope in the file.
    pub(super) derate: f64,
}

/// A cell to characterise.
#[derive(Clone, Debug)]
pub(super) struct CellRequest {
    pub(super) name: String,
    pub(super) span: Span,
    /// The statement, for messages about what is added to the netlist for it.
    pub(super) card: Card,
    pub(super) area: Option<f64>,
    /// Cells with the same one can take each other's place.
    pub(super) footprint: Option<String>,
    pub(super) loads: Vec<f64>,
    pub(super) model: Model,
}

/// Everything in the file.
#[derive(Clone, Debug)]
pub(super) struct Document {
    pub(super) title: Option<String>,
    pub(super) netlist: Option<NetlistFile>,
    pub(super) library: Option<String>,
    pub(super) corners: Vec<Corner>,
    pub(super) supplies: Vec<Supply>,
    pub(super) thresholds: Thresholds,
    /// Multiples of the slope with levels from 0 to 1.
    pub(super) waveform: Vec<(f64, f64)>,
    pub(super) slopes: Vec<f64>,
    pub(super) loads: Vec<f64>,
    /// The slopes for setup and the like.
    pub(super) constraints: Vec<f64>,
    /// How much longer the delay may be at the limit of a constraint.
    pub(super) degrade: f64,
    /// Whether each edge leaves out half of the energy of the load.
    pub(super) splits_load: bool,
    pub(super) cells: Vec<CellRequest>,
    seen: Vec<String>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            title: None,
            netlist: None,
            library: None,
            corners: Vec::new(),
            supplies: Vec::new(),
            thresholds: Thresholds { delay: 0.5, low: 0.2, high: 0.8, derate: 1.0 },
            waveform: Vec::new(),
            slopes: Vec::new(),
            loads: Vec::new(),
            constraints: Vec::new(),
            degrade: 0.1,
            splits_load: false,
            cells: Vec::new(),
            seen: Vec::new(),
        }
    }
}

/// Reads the text. Every problem is an error.
pub(super) fn read(text: &str) -> (Document, Vec<Diagnostic>) {
    let mut document = Document::default();
    let split = split_cards(MAIN_SOURCE, text, false, Dialect::Ngspice);
    let mut problems = split.diagnostics;
    for card in &split.cards {
        let (command, found) = command_of(card);
        if !found.is_empty() {
            problems.extend(found);
            continue;
        }
        let result = match &command {
            Some(command) => Reader(Line { text, command }).add_to(&mut document, card),
            None => Err(unknown("", card.span(0..card.keyword().len()))),
        };
        problems.extend(result.err());
    }
    if problems.is_empty() {
        complete(&mut document, &mut problems);
    }
    for problem in &mut problems {
        problem.severity = Severity::Error;
    }
    (document, problems)
}

/// Fills in what follows from other statements, and finds what is missing.
fn complete(document: &mut Document, problems: &mut Vec<Diagnostic>) {
    let start = Span::new(MAIN_SOURCE, 0, 0);
    let mut miss = |is_missing: bool, what: &str| {
        if is_missing {
            problems.push(Diagnostic::error(BAD_STATEMENT, what, start));
        }
    };
    miss(document.netlist.is_none(), "there is no `.netlist file`");
    miss(document.cells.is_empty(), "there is no `.cell`, so there is nothing to characterise");
    miss(document.supplies.is_empty(), "there is no `.supply`");
    miss(document.slopes.is_empty(), "there is no `.table` with `slopes`");
    let Thresholds { low, high, derate, .. } = document.thresholds;
    if document.waveform.is_empty() {
        document.waveform = vec![(0.0, 0.0), (derate / (high - low), 1.0)];
    }
    let between = |low, high| time_at(&document.waveform, high) - time_at(&document.waveform, low);
    // A falling edge goes through the levels from the other side.
    let edges = [between(low, high), between(1.0 - high, 1.0 - low)];
    miss(
        edges.iter().any(|time| (time / derate - 1.0).abs() > 0.01),
        "the `.waveform` must need `derate` from one threshold of slopes to the other, for rising \
         and for falling edges",
    );
    if let (true, Some(last)) = (document.constraints.is_empty(), document.slopes.last()) {
        let middle = document.slopes[document.slopes.len() / 2];
        document.constraints = vec![document.slopes[0], middle, *last];
        document.constraints.dedup();
    }
    for cell in &mut document.cells {
        if cell.loads.is_empty() {
            cell.loads.clone_from(&document.loads);
        }
        if cell.loads.is_empty() {
            let message = "neither this cell nor `.table` has `loads`";
            problems.push(Diagnostic::error(BAD_STATEMENT, message, cell.span));
        }
    }
}

/// When a rising waveform reaches a level.
pub(super) fn time_at(waveform: &[(f64, f64)], level: f64) -> f64 {
    let pair = waveform.windows(2).find(|pair| pair[1].1 >= level);
    pair.map_or(0.0, |pair| {
        let [(t0, v0), (t1, v1)] = [pair[0], pair[1]];
        t0 + (t1 - t0) * (level - v0) / (v1 - v0)
    })
}

fn unknown(name: &str, span: Span) -> Diagnostic {
    if let Some((_, what)) = LEFT_OUT.iter().find(|(known, _)| *known == name) {
        return Diagnostic::error(BAD_STATEMENT, format!("{what} are not supported"), span)
            .with_help(
                "there are delays, slopes, energies, capacitances, leakage and constraints",
            );
    }
    Diagnostic::error(BAD_STATEMENT, "this is no statement of a characterisation", span)
        .with_help(STATEMENTS)
}

/// One statement.
struct Reader<'a>(Line<'a>);

impl Reader<'_> {
    fn add_to(&self, document: &mut Document, card: &Card) -> Read<()> {
        let span = self.0.command.name.span;
        let name = self.0.command.name.text.as_str();
        let args = &self.0.command.args[..];
        if !matches!(name, "corner" | "cell") {
            if document.seen.iter().any(|known| known == name) {
                return refuse(format!("there is a `.{name}` already"), span);
            }
            document.seen.push(name.to_owned());
        }
        match name {
            "title" => document.title = Some(self.0.command.text.clone()),
            "netlist" => document.netlist = Some(self.0.netlist()?),
            "library" => {
                let (library, span, rest) = self.0.subject("the name of the library")?;
                nothing_more(rest)?;
                if library.contains(|c: char| !c.is_ascii_graphic() || "\"\\(){};".contains(c)) {
                    return refuse_value(
                        "the name has a sign that Liberty files cannot have",
                        span,
                    );
                }
                document.library = Some(library);
            }
            "corner" => {
                let corner = self.0.corner()?;
                let same = |known: &Corner| known.name.eq_ignore_ascii_case(&corner.name);
                if document.corners.iter().any(same) {
                    return refuse("there is a corner of this name already", corner.span);
                }
                document.corners.push(corner);
            }
            "supply" => document.supplies = self.supplies()?,
            "thresholds" => document.thresholds = thresholds(args)?,
            "waveform" => document.waveform = waveform(args, span)?,
            "table" => table(document, args)?,
            "criteria" => {
                for (name, values) in assignments(args)? {
                    match name.text.as_str() {
                        "degrade" => document.degrade = share_in(single(name, values)?, 1.0)?,
                        _ => return refuse("the only criterion is `degrade`", name.span),
                    }
                }
            }
            "energy" => {
                for (name, values) in assignments(args)? {
                    document.splits_load = match (&*name.text, &*single(name, values)?.text) {
                        ("load", "rise") => false,
                        ("load", "both") => true,
                        _ => return refuse("expected `load=rise` or `load=both`", name.span),
                    };
                }
            }
            "cell" => {
                let cell = self.cell(card)?;
                let same = |known: &CellRequest| known.name.eq_ignore_ascii_case(&cell.name);
                if document.cells.iter().any(same) {
                    return refuse("there is a cell of this name already", cell.span);
                }
                document.cells.push(cell);
            }
            _ => return Err(unknown(name, span)),
        }
        Ok(())
    }

    fn supplies(&self) -> Read<Vec<Supply>> {
        let (pins, wells) = divided(&self.0.command.args, "wells");
        let mut supplies: Vec<Supply> = Vec::new();
        for (args, is_well) in [(pins, false), (wells.unwrap_or_default(), true)] {
            for (name, values) in assignments(args)? {
                let volts = number(single(name, values)?)?;
                let name = (self.0.written(name.span), name.span);
                if supplies.iter().any(|known| known.name.eq_ignore_ascii_case(&name.0)) {
                    return refuse("this pin has its voltage already", name.1);
                }
                supplies.push(Supply { name: name.0, volts, is_well });
            }
        }
        if rails(&supplies).is_none() {
            let message = "the cells need supply pins with two different voltages, such as \
                           `VDD=1.8 VSS=0`, and no third one but for `wells`";
            return refuse(message, self.0.command.name.span);
        }
        Ok(supplies)
    }

    fn cell(&self, card: &Card) -> Read<CellRequest> {
        let (name, span, rest) = self.0.subject("the name of the cell")?;
        let (own, logic) = divided(rest, "out");
        let mut cell = CellRequest {
            name,
            span,
            card: card.clone(),
            area: None,
            footprint: None,
            loads: Vec::new(),
            model: Model::new(Vec::new(), None),
        };
        for (name, values) in assignments(own)? {
            match name.text.as_str() {
                "area" => cell.area = Some(number(single(name, values)?)?),
                "footprint" => {
                    cell.footprint = Some(match values {
                        [Value::Text(text, _)] if !text.is_empty() => text.clone(),
                        _ => self.0.written(single(name, values)?.span),
                    });
                }
                "loads" => cell.loads = rising(name, values)?,
                _ => {
                    let known = "a cell has area, footprint, loads and, after `out`, its functions";
                    return refuse(known, name.span);
                }
            }
        }
        let logic = logic.unwrap_or_default();
        let (rest, latch) = divided(logic, "latch");
        let (outputs, flip_flop) = divided(rest, "ff");
        let mut found: Vec<Output> = Vec::new();
        for (name, values) in assignments(outputs)? {
            let output = Output { name: self.0.written(name.span), function: function(values)? };
            if STORED.iter().any(|stored| stored.eq_ignore_ascii_case(&output.name)) {
                return refuse("`IQ` and `IQN` are the names of the stored bit", name.span);
            }
            found.push(output);
        }
        if found.is_empty() {
            return refuse("a cell needs `out PIN=\"function\"`", span);
        }
        let storage = match (flip_flop, latch) {
            (None, None) => None,
            (Some(args), None) => Some(flip_flop_of(args, span)?),
            (None, Some(args)) => Some(latch_of(args, span)?),
            _ => return refuse("a cell with `ff` and `latch` is not supported", span),
        };
        cell.model = Model::new(found, storage);
        check(&cell.model, span)?;
        Ok(cell)
    }
}

/// Finds what makes no sense in the functions of a cell.
fn check(model: &Model, span: Span) -> Read<()> {
    if model.lacks_storage() {
        return refuse("a function has `IQ` or `IQN`, but the cell has no `ff` or `latch`", span);
    }
    if model.has_loop() {
        let message = "only `next_state` can depend on the stored bit";
        return refuse(message, span);
    }
    if model.storage.as_ref().is_some_and(|storage| storage.gate().names().len() != 1) {
        return refuse("a clock or an enable that depends on several pins is not supported", span);
    }
    let is_gate = |name: &String| {
        model.storage.as_ref().is_some_and(|storage| storage.gate().names().contains(name))
    };
    if let Some(output) = model.outputs.iter().find(|own| own.function.names().iter().any(is_gate))
    {
        let message = format!(
            "the output `{}` depends on the clock or enable itself, as that of a clock gate, which is \
             not supported",
            output.name
        );
        return refuse(message, span);
    }
    let count = model.inputs.len();
    if count > MAX_INPUTS {
        let message = format!("a cell can have up to {MAX_INPUTS} inputs, not {count}");
        return refuse(message, span);
    }
    if count == 0 && model.storage.is_none() {
        // A tie cell, whose outputs are constant.
        return Ok(());
    }
    let is_input = |output: &&Output| {
        model.inputs.iter().any(|input| input.eq_ignore_ascii_case(&output.name))
    };
    if let Some(output) = model.outputs.iter().find(is_input) {
        let message = format!("the output `{}` is also in a function", output.name);
        return refuse(message, span);
    }
    let changes = |at: usize| model.events().iter().any(|event| model.changes(*event)[at]);
    if let Some(at) = (0..model.outputs.len()).find(|at| !changes(*at)) {
        let message = format!("the output `{}` never changes", model.outputs[at].name);
        return refuse(message, span);
    }
    Ok(())
}

/// The two voltages of the pins that are no wells, if there are two.
pub(super) fn rails(supplies: &[Supply]) -> Option<(f64, f64)> {
    let volts = || supplies.iter().filter(|supply| !supply.is_well).map(|supply| supply.volts);
    let (low, high) = (volts().reduce(f64::min)?, volts().reduce(f64::max)?);
    let is_rail = |volts: f64| volts == low || volts == high;
    (low < high && volts().all(is_rail)).then_some((low, high))
}

fn nothing_more(rest: &[Arg]) -> Read<()> {
    rest.first().map_or(Ok(()), |arg| refuse("nothing more can stand here", arg.span()))
}

fn function(values: &[Value]) -> Read<Function> {
    let (text, span) = match values {
        [Value::Text(text, span)] => (text.as_str(), *span),
        [Value::Word(word)] => (word.text.as_str(), word.span),
        [other, ..] => return refuse("a function stands in double quotes", other.span()),
        [] => return refuse("a function is missing", Span::new(MAIN_SOURCE, 0, 0)),
    };
    Function::parse(text).or_else(|message| refuse_value(message, span))
}

fn flip_flop_of(args: &[Arg], span: Span) -> Read<Storage> {
    let (clock, next, forces) = storage(args, ["clocked_on", "next_state"], span)?;
    Ok(Storage::FlipFlop { clock, next, forces })
}

fn latch_of(args: &[Arg], span: Span) -> Read<Storage> {
    let (enable, data, forces) = storage(args, ["enable", "data_in"], span)?;
    Ok(Storage::Latch { enable, data, forces })
}

/// The two functions with these names, and those of clear and preset.
fn storage(args: &[Arg], names: [&str; 2], span: Span) -> Read<(Function, Function, Forces)> {
    let mut functions = [None, None];
    let mut forces = Forces::default();
    let mut both = [None, None];
    for (name, values) in assignments(args)? {
        let bit = || match &*single(name, values)?.text {
            "l" => Ok(Some(false)),
            "h" => Ok(Some(true)),
            _ => refuse("expected `L` or `H`; other values are not supported", name.span),
        };
        match name.text.as_str() {
            own if own == names[0] => functions[0] = Some(function(values)?),
            own if own == names[1] => functions[1] = Some(function(values)?),
            "clear" => forces.clear = Some(function(values)?),
            "preset" => forces.preset = Some(function(values)?),
            "clear_preset_var1" => both[0] = bit()?,
            "clear_preset_var2" => both[1] = bit()?,
            _ => {
                let [first, second] = names;
                let known = format!(
                    "there are {first}, {second}, clear, preset, clear_preset_var1 and \
                     clear_preset_var2"
                );
                return refuse(known, name.span);
            }
        }
    }
    forces.both = match both {
        [Some(first), Some(second)] => Some([first, second]),
        [None, None] => None,
        _ => {
            return refuse("a cell needs both `clear_preset_var1` and `clear_preset_var2`", span);
        }
    };
    match functions {
        [Some(first), Some(second)] => Ok((first, second, forces)),
        _ => refuse(format!("the cell needs `{}` and `{}`", names[0], names[1]), span),
    }
}

/// A percentage above 0 and below `limit`.
fn share_in(word: &Word, limit: f64) -> Read<f64> {
    match share(word) {
        Some(value) if value > 0.0 && value < limit => Ok(value),
        _ => {
            refuse_value(format!("expected a percentage from 0% to {}%", limit * 100.0), word.span)
        }
    }
}

fn thresholds(args: &[Arg]) -> Read<Thresholds> {
    let mut found = Document::default().thresholds;
    for (name, values) in assignments(args)? {
        match (name.text.as_str(), values) {
            ("delay", _) => found.delay = share_in(single(name, values)?, 1.0)?,
            ("slew", [Value::Word(low), Value::Word(high)]) => {
                (found.low, found.high) = (share_in(low, 1.0)?, share_in(high, 1.0)?);
                if found.low >= found.high {
                    return refuse_value("the lower threshold comes first", name.span);
                }
            }
            ("derate", _) => {
                found.derate = number(single(name, values)?)?;
                if !(found.derate > 0.0 && found.derate <= 1.0) {
                    return refuse_value("`derate` must be above 0, and at most 1", name.span);
                }
            }
            _ => {
                let known = "expected `delay=50%`, `slew=20%,80%` or `derate=1`";
                return refuse(known, name.span);
            }
        }
    }
    Ok(found)
}

fn waveform(args: &[Arg], span: Span) -> Read<Vec<(f64, f64)>> {
    let (mut times, mut levels) = (Vec::new(), Vec::new());
    for (name, values) in assignments(args)? {
        let list = numbers(values)?.into_iter().map(|(value, _)| value).collect();
        match name.text.as_str() {
            "time" => times = list,
            "level" => levels = list,
            _ => return refuse("a waveform has `time` and `level`", name.span),
        }
    }
    let rises = |list: &[f64]| list.windows(2).all(|pair| pair[0] < pair[1]);
    let is_sound = times.len() == levels.len()
        && times.len() <= MAX_VALUES
        && rises(&times)
        && rises(&levels)
        && (times.first(), levels.first()) == (Some(&0.0), Some(&0.0))
        && levels.last() == Some(&1.0);
    if !is_sound {
        let message = "`time` and `level` need as many values each, which rise from 0; the last \
                       level is 1";
        return refuse_value(message, span);
    }
    Ok(times.into_iter().zip(levels).collect())
}

fn table(document: &mut Document, args: &[Arg]) -> Read<()> {
    for (name, values) in assignments(args)? {
        match name.text.as_str() {
            "slopes" => document.slopes = rising(name, values)?,
            "loads" => document.loads = rising(name, values)?,
            "constraints" => document.constraints = rising(name, values)?,
            _ => return refuse("a table has slopes, loads and constraints", name.span),
        }
    }
    Ok(())
}

/// Positive values, each larger than the one before.
fn rising(name: &Word, values: &[Value]) -> Read<Vec<f64>> {
    let mut found: Vec<f64> = Vec::new();
    for (value, span) in numbers(values)? {
        if !(value > found.last().copied().unwrap_or(0.0) && value < 1.0) {
            return refuse_value("expected seconds or farads above zero, in rising order", span);
        }
        found.push(value);
    }
    if found.is_empty() || found.len() > MAX_VALUES {
        return refuse_value(format!("`{}` takes 1 to {MAX_VALUES} values", name.text), name.span);
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = ".netlist cells.cir\n.supply VDD=1.8 VSS=0 wells VPB=1.8\n\
                        .table slopes=10p,100p loads=1f,10f\n";

    fn problems(text: &str) -> Vec<String> {
        read(text).1.into_iter().map(|problem| problem.message).collect()
    }

    #[test]
    fn a_whole_file_is_read() {
        let text = format!(
            "* A comment\n{HEAD}.title Demo\n.library Demo_tt\n.corner tt temper=25 lib tt=ss\n\
             .thresholds delay=50% slew=30%,70% derate=0.5\n.criteria degrade=5%\n\
             .energy load=both\n.cell INVx1 area=3.75 footprint=Inv loads=2f out Y=\"!A\"\n\
             .cell DFFR out Q=\"IQ\" ff clocked_on=\"CK\" next_state=\"D\" clear=\"!RN\"\n\
             + preset=\"!SN\" clear_preset_var1=L clear_preset_var2=H\n"
        );
        let (document, problems) = read(&text);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(document.library.as_deref(), Some("Demo_tt"));
        assert_eq!(document.cells[0].name, "INVx1");
        assert_eq!(document.cells[0].footprint.as_deref(), Some("Inv"));
        let quoted = text.replace("footprint=Inv", "footprint=\"Inv/2 x\"");
        let (quoted, problems) = read(&quoted);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(quoted.cells[0].footprint.as_deref(), Some("Inv/2 x"));
        assert_eq!(document.cells[0].loads, [2e-15]);
        assert_eq!(document.cells[1].loads, [1e-15, 1e-14]);
        assert_eq!(document.cells[1].model.inputs, ["CK", "D", "RN", "SN"]);
        assert_eq!(document.constraints, [1e-11, 1e-10]);
        assert!(document.splits_load && document.supplies[2].is_well);
        // 40 % of the swing in half of the slope.
        assert!((document.waveform[1].0 - 1.25).abs() < 1e-12);
    }

    #[test]
    fn mistakes_have_messages() {
        for (statement, part) in [
            (".cell X out Y=\"A &\"", "ends where it needs a name"),
            (".cell X out Y=\"IQ\"", "has no `ff` or `latch`"),
            (".cell X out Y=\"A | !A\"", "never changes"),
            (".cell X out Y=\"A&B&C&D&E&F&G&H&I&J&K\"", "up to 10 inputs, not 11"),
            (".cell X out Y=\"!A\" Z=\"!Y\"", "also in a function"),
            (".cell X out Q=\"IQ\" ff next_state=\"D\"", "needs `clocked_on`"),
            (".cell X out Q=\"IQ\" latch enable=\"G\" data_in=\"IQN\"", "only `next_state`"),
            (
                ".cell X out Q=\"IQ\" ff clocked_on=\"C\" next_state=\"D\" clear_preset_var1=X",
                "`L`",
            ),
            (".cell X", "needs `out"),
            (".cell X size=3 out Y=\"A\"", "a cell has area"),
            (".table slopes=1p", "already"),
            (".ccs yes", "current source models are not supported"),
            (".lvf", "variation are not supported"),
            (".speed 5", "no statement of a characterisation"),
            (".criteria degrade=10", "percentage"),
            (".criteria glitch=10%", "only criterion"),
            (".energy load=fall", "load=both"),
            (".waveform time=0,1 level=0,0.5", "the last level is 1"),
            (".waveform time=0,1 level=0,1", "must need `derate`"),
            (
                ".thresholds slew=10%,50%\n.waveform time=0,0.5,1.5,5 level=0,0.1,0.5,1",
                "for rising and for falling edges",
            ),
            (
                ".cell X out G=\"CK & IQ\" latch enable=\"!CK\" data_in=\"E\"",
                "as that of a clock gate",
            ),
            (
                ".cell X out Q=\"IQ\" ff clocked_on=\"C\" next_state=\"D\" clear_preset_var2=L",
                "both `clear_preset_var1`",
            ),
            (".thresholds slew=80%,20%", "comes first"),
            ("R1 a b 1k", "no statement"),
        ] {
            let text = format!("{HEAD}.cell INV out Y=\"!A\"\n{statement}\n");
            let found = problems(&text);
            assert!(found.iter().any(|message| message.contains(part)), "{statement}: {found:?}");
        }
        assert_eq!(problems("").len(), 4);
        let unsorted = ".netlist a\n.supply A=1 B=0\n.table slopes=2p,1p loads=1f\n";
        assert!(problems(unsorted)[0].contains("rising order"));
        for supplies in ["A=1 B=1", "A=1 B=0 C=3"] {
            let found = problems(&format!(".supply {supplies}\n"));
            assert!(found[0].contains("two different voltages"), "{found:?}");
        }
    }
}
