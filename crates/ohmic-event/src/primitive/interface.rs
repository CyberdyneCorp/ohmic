//! What connects digital nodes with analog ones: the `N` and `O` devices of
//! `PSpice`, and simple ones of our own.

use std::sync::Arc;

use ohmic_base::{DriveSlot, MatrixSlot, SimResult, Unknown};
use ohmic_device::{DeviceModel, EvalContext, Layout, ModelCard, ParamValue, Stamps};

use super::IoModel;
use crate::bridge::Table;
use crate::logic::{Level, State};
use crate::params::{Reader, SHORTEST};
use crate::ranges::{Range, Ranges};

/// How long an output of our own takes to switch.
pub(crate) const SWITCHING: f64 = 1e-10;
/// How much later its signal is half way, in either direction. The digital
/// device in front of it switches as much earlier.
pub const HALF_WAY: f64 = SWITCHING / 2.0;
/// The resistance of a branch that is off, in ohms.
const OFF: f64 = 1e9;
/// The time between two looks at an input when the model gives none.
const USUAL_TIMESTEP: f64 = 1e-9;

/// An `N` device: a digital node drives an analog one through two resistors.
#[derive(Clone, Debug)]
pub struct DigitalInput {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// The analog node, and those of the low and the high level.
    pub nodes: [Unknown; 3],
    /// The digital node.
    pub net: Unknown,
    /// The model of type `dinput`. Without one the resistances are those of
    /// the I/O model.
    pub model: Option<Arc<ModelCard>>,
    /// The I/O model.
    pub io: Arc<ModelCard>,
    /// The name of the state at rest, if the digital node does not decide it.
    pub start: Option<String>,
    /// How many of it are connected in parallel.
    pub copies: f64,
}

/// An `O` device: an analog voltage drives a digital node.
#[derive(Clone, Debug)]
pub struct DigitalOutput {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// The analog node.
    pub node: Unknown,
    /// What its voltage is compared with.
    pub reference: Reference,
    /// The digital node.
    pub net: Unknown,
    /// The I/O model.
    pub io: Arc<ModelCard>,
    /// How many of it are connected in parallel.
    pub copies: f64,
}

/// How an analog voltage becomes a level.
#[derive(Clone, Debug)]
pub enum Reference {
    /// By the ranges of a model of type `doutput`, above this node.
    Model(Arc<ModelCard>, Unknown),
    /// By its place between these two, a ground and a supply.
    Supply([Unknown; 2]),
}

/// Declares the names of the parameters of all states.
macro_rules! states {
    ($name:ident: $($suffix:literal),*) => {
        states!(@ $name [$($suffix)*] 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19);
    };
    (@ $name:ident $suffixes:tt $($number:literal)*) => {
        const $name: [[&str; 4]; 20] = [$(states!(% $number $suffixes)),*];
    };
    (% $number:literal [$($suffix:literal)*]) => { [$(concat!("s", $number, $suffix)),*] };
}
states!(INPUT_STATES: "name", "tsw", "rlo", "rhi");
states!(OUTPUT_STATES: "name", "vlo", "vhi", "tsw");

/// A state that a name stands for.
fn named(name: &str) -> Option<State> {
    Some(State::forced(match name.to_ascii_uppercase().as_str() {
        "0" => Level::Zero,
        "1" => Level::One,
        "X" => Level::Unknown,
        "R" => Level::Rising,
        "F" => Level::Falling,
        "Z" => return Some(State::FLOATING),
        _ => return None,
    }))
}

/// The state that a parameter names, if it is given.
fn state(reader: &mut Reader<'_>, name: &'static str) -> SimResult<Option<State>> {
    let text = match reader.peek(name) {
        None => return Ok(None),
        Some(ParamValue::Text(text)) => text.clone(),
        Some(ParamValue::Number(number)) => number.to_string(),
        Some(ParamValue::List(_)) => String::new(),
    };
    match named(&text) {
        Some(state) => Ok(Some(state)),
        None => reader.error(format!(
            "`{name}` is `{text}`, but a digital node is `0`, `1`, `X`, `R`, `F` or `Z`"
        )),
    }
}

/// Models that read or write files have parameters of their own.
fn reject_files(reader: &mut Reader<'_>) -> SimResult<()> {
    if reader.peek("file").is_some() {
        return reader.error("digital files are not supported");
    }
    Ok(())
}

impl DigitalInput {
    /// The logarithms of the resistances to the low and the high node for each
    /// state.
    pub(crate) fn tables(
        &self,
        reader: Option<&mut Reader<'_>>,
        io: &IoModel,
        start: Option<usize>,
    ) -> SimResult<[Table; 2]> {
        let states = match reader {
            Some(reader) => input_states(reader)?,
            None => usual_states(io),
        };
        let logarithm = |ohms: f64| (ohms / self.copies).ln();
        Ok([0, 1].map(|end| Table {
            states: states.map(|(ohms, time)| (logarithm(ohms[end]), time)),
            start,
        }))
    }

    /// The state at rest, if the device names one. An error is its bad name.
    pub(crate) fn start(&self) -> Result<Option<usize>, &str> {
        let Some(name) = &self.start else { return Ok(None) };
        named(name).map(|state| Some(Table::place(state))).ok_or(name)
    }
}

/// Two resistances and the time to reach them.
type Ohms = ([f64; 2], f64);

fn input_states(reader: &mut Reader<'_>) -> SimResult<[Ohms; 6]> {
    reject_files(reader)?;
    let mut states = [None; 6];
    for [name, time, low, high] in INPUT_STATES {
        let Some(state) = state(reader, name)? else { continue };
        let ohms = [low, high].map(|name| reader.required_positive(name));
        let [low, high] = ohms;
        let time = reader.duration(time)?.unwrap_or(0.0).max(SHORTEST);
        states[Table::place(state)] = Some(([low?, high?], time));
    }
    let [Some(zero), Some(one), Some(unknown), rising, falling, off] = states else {
        return reader.error("the states `0`, `1` and `X` are needed");
    };
    for (name, state) in [("R", rising), ("F", falling), ("Z", off)] {
        if state.is_none() {
            reader.warn(&format!("there is no state `{name}`, so `X` stands for it"));
        }
    }
    let or_unknown = |state: Option<Ohms>| state.unwrap_or(unknown);
    Ok([zero, one, unknown, or_unknown(rising), or_unknown(falling), or_unknown(off)])
}

/// One resistor is off when the output is 0 or 1. An unknown level is in the
/// middle, behind the smaller of the two resistances.
fn usual_states(io: &IoModel) -> [Ohms; 6] {
    let middle = [2.0 * io.low.min(io.high); 2];
    [[io.low, OFF], [OFF, io.high], middle, middle, middle, [2.0 * io.off; 2]]
        .map(|ohms| (ohms, SWITCHING))
}

impl DigitalOutput {
    /// The ranges of the model, and how long the output waits.
    pub(crate) fn ranges(reader: &mut Reader<'_>) -> SimResult<(Ranges, f64)> {
        reject_files(reader)?;
        // Others have made elements of these.
        reader.know(&["rload", "cload"]);
        reader.ignore(&["chgonly", "format", "timescale"]);
        let step = reader.positive("timestep", USUAL_TIMESTEP)?;
        let mut states = Vec::new();
        for [name, low, high, _] in OUTPUT_STATES {
            let Some(state) = state(reader, name)? else { continue };
            let (from, to) = (reader.required(low)?, reader.required(high)?);
            if from >= to {
                return reader.error(format!("`{low}` must be less than `{high}`"));
            }
            states.push(Range { level: state.level, low: from, high: to });
        }
        if states.is_empty() {
            return reader.error("at least one state is needed, such as `s0name=\"0\"`");
        }
        let outside = state(reader, "sxname")?.map(|state| state.level);
        Ok((Ranges::new(states, outside), (step / 1000.0).max(SHORTEST)))
    }
}

/// A resistor whose resistance the event side sets by its logarithm.
#[derive(Clone, Debug)]
pub(crate) struct Resistance {
    pub(crate) name: String,
    ends: [Unknown; 2],
    slot: DriveSlot,
    /// Row by row.
    entries: [MatrixSlot; 4],
}

impl Resistance {
    pub(crate) fn new(
        layout: &mut dyn Layout,
        name: String,
        ends: [Unknown; 2],
        slot: DriveSlot,
    ) -> Self {
        layout.begin_device();
        let [a, b] = ends;
        let entries = [(a, a), (a, b), (b, a), (b, b)];
        let entries = entries.map(|(row, column)| layout.entry(row, column));
        Self { name, ends, slot, entries }
    }
}

impl DeviceModel for Resistance {
    fn name(&self) -> &str {
        &self.name
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let conductance = (-cx.drives[self.slot.index()]).exp();
        let [a, b] = self.ends;
        let current = conductance * cx.across(a, b);
        out.add_f(a, current);
        out.add_f(b, -current);
        for (entry, sign) in self.entries.iter().zip([1.0, -1.0, -1.0, 1.0]) {
            out.add_g(*entry, sign * conductance);
        }
    }
}
