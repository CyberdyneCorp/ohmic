//! What an IBIS file contains, as far as it is used.

use ohmic_base::{Diagnostic, Span};

use crate::{Joint, LEFT_OUT, Pair};

/// One of the three columns of values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Column {
    /// The first one, which every file has.
    #[default]
    Typical,
    /// The second one: slow and weak, or the smallest value.
    Minimum,
    /// The third one: fast and strong, or the largest value.
    Maximum,
}

/// All of them, in the order of a file.
pub(crate) const COLUMNS: [Column; 3] = [Column::Typical, Column::Minimum, Column::Maximum];

/// A value in the three columns. The second and the third may be missing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    /// The typical value.
    pub typical: f64,
    /// The value of the second column.
    pub minimum: Option<f64>,
    /// The value of the third column.
    pub maximum: Option<f64>,
}

impl Spread {
    /// The same value in all columns.
    #[must_use]
    pub const fn constant(value: f64) -> Self {
        Self { typical: value, minimum: None, maximum: None }
    }

    /// Whether a column has a value of its own.
    #[must_use]
    pub const fn has(&self, column: Column) -> bool {
        match column {
            Column::Typical => true,
            Column::Minimum => self.minimum.is_some(),
            Column::Maximum => self.maximum.is_some(),
        }
    }

    /// The value in a column, or the typical one if that has none.
    #[must_use]
    pub fn at(&self, column: Column) -> f64 {
        match column {
            Column::Typical => None,
            Column::Minimum => self.minimum,
            Column::Maximum => self.maximum,
        }
        .unwrap_or(self.typical)
    }
}

/// A table with three columns over a voltage or a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The voltage or time, which grows, and the values. A value can be missing.
    pub rows: Vec<(f64, [Option<f64>; 3])>,
}

impl Table {
    /// Whether a column has values.
    #[must_use]
    pub fn has(&self, column: Column) -> bool {
        self.rows.iter().any(|(_, values)| values[column as usize].is_some())
    }

    /// The points of a column, or of the typical one if that has none.
    #[must_use]
    pub fn points(&self, column: Column) -> Vec<(f64, f64)> {
        let index = if self.has(column) { column as usize } else { 0 };
        self.rows.iter().filter_map(|(x, values)| Some((*x, values[index]?))).collect()
    }
}

/// A keyword that is not used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// Its name as the standard writes it.
    pub keyword: String,
    /// What is missing without it.
    pub effect: &'static str,
    /// Where it is.
    pub place: Span,
}

impl LeftOut {
    /// Tells the user.
    #[must_use]
    pub fn warning(&self) -> Diagnostic {
        let message = format!("`[{}]` is not used: {}", self.keyword, self.effect);
        Diagnostic::warning(LEFT_OUT, message, self.place)
    }
}

/// Everything in a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    /// The version of the standard that the file names.
    pub version: String,
    /// The components, which are chips with their pins.
    pub components: Vec<Component>,
    /// Lists of models of which a pin can have one.
    pub selectors: Vec<Selector>,
    /// The models of the buffers.
    pub models: Vec<Model>,
    /// What is not used and belongs to no component or model.
    pub left_out: Vec<LeftOut>,
}

impl File {
    /// The component with this name.
    #[must_use]
    pub fn component(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|component| component.name == name)
    }

    /// The model with this name.
    #[must_use]
    pub fn model(&self, name: &str) -> Option<&Model> {
        self.models.iter().find(|model| model.name == name)
    }

    /// The selector with this name.
    #[must_use]
    pub fn selector(&self, name: &str) -> Option<&Selector> {
        self.selectors.iter().find(|selector| selector.name == name)
    }
}

/// A chip.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    /// Its name.
    pub name: String,
    /// Who makes it.
    pub manufacturer: String,
    /// Resistance, inductance and capacitance of a pin that has no values of its own.
    pub package: [Option<Spread>; 3],
    /// Its pins.
    pub pins: Vec<Pin>,
    /// Pins with opposite signals.
    pub pairs: Vec<Pair>,
    /// What connects two pins.
    pub joints: Vec<Joint>,
    /// What is not used.
    pub left_out: Vec<LeftOut>,
    /// Where the keyword is that begins it.
    pub title: Span,
    /// From its first to its last line.
    pub place: Span,
}

impl Component {
    /// The pin with this name.
    #[must_use]
    pub fn pin(&self, name: &str) -> Option<&Pin> {
        self.pins.iter().find(|pin| pin.name == name)
    }

    /// Resistance, inductance and capacitance of a pin.
    #[must_use]
    pub fn package_of(&self, pin: &Pin, column: Column) -> [f64; 3] {
        let default = self.package.map(|part| part.map_or(0.0, |part| part.at(column)));
        std::array::from_fn(|part| pin.package[part].unwrap_or(default[part]))
    }
}

/// A pin of a component.
#[derive(Clone, Debug, PartialEq)]
pub struct Pin {
    /// Its number or name.
    pub name: String,
    /// The name of its signal.
    pub signal: String,
    /// A model, a selector, or `POWER`, `GND` or `NC`.
    pub model: String,
    /// Resistance, inductance and capacitance, where it has its own.
    pub package: [Option<f64>; 3],
    /// Where it is.
    pub place: Span,
}

impl Pin {
    /// Whether it has no buffer.
    #[must_use]
    pub fn is_reserved(&self) -> bool {
        ["POWER", "GND", "NC", "CIRCUITCALL"]
            .iter()
            .any(|name| self.model.eq_ignore_ascii_case(name))
    }
}

/// A list of models of which a pin can have one.
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    /// Its name.
    pub name: String,
    /// The models with their descriptions. The first one is the default.
    pub choices: Vec<(String, String)>,
    /// From its first to its last line.
    pub place: Span,
}

/// What a buffer does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// It listens.
    Input,
    /// It always drives.
    #[default]
    Output,
    /// It drives while it is enabled.
    ThreeState,
    /// It drives while it is enabled, and listens.
    InputOutput,
    /// It is a load without logic levels.
    Terminator,
    /// It connects two pins.
    Series,
}

/// Which halves the output has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    /// It pulls up and down.
    #[default]
    Both,
    /// It only pulls down, as an open drain does.
    Down,
    /// It only pulls up, as an open source does.
    Up,
}

/// The type of a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelKind {
    /// Its name as the standard writes it.
    pub name: &'static str,
    /// What it does.
    pub role: Role,
    /// Which halves its output has.
    pub sides: Sides,
    /// Whether its tables are those of emitter-coupled logic.
    pub is_ecl: bool,
    /// Whether it is differential by itself.
    pub is_differential: bool,
}

impl ModelKind {
    const fn new(name: &'static str, role: Role, sides: Sides) -> Self {
        Self { name, role, sides, is_ecl: false, is_differential: false }
    }

    const fn ecl(name: &'static str, role: Role) -> Self {
        Self { is_ecl: true, ..Self::new(name, role, Sides::Both) }
    }

    const fn differential(name: &'static str, role: Role) -> Self {
        Self { is_differential: true, ..Self::new(name, role, Sides::Both) }
    }

    /// All types.
    pub(crate) const ALL: [Self; 21] = [
        Self::new("Input", Role::Input, Sides::Both),
        Self::new("Output", Role::Output, Sides::Both),
        Self::new("I/O", Role::InputOutput, Sides::Both),
        Self::new("3-state", Role::ThreeState, Sides::Both),
        Self::new("Open_drain", Role::Output, Sides::Down),
        Self::new("I/O_open_drain", Role::InputOutput, Sides::Down),
        Self::new("Open_sink", Role::Output, Sides::Down),
        Self::new("I/O_open_sink", Role::InputOutput, Sides::Down),
        Self::new("Open_source", Role::Output, Sides::Up),
        Self::new("I/O_open_source", Role::InputOutput, Sides::Up),
        Self::ecl("Input_ECL", Role::Input),
        Self::ecl("Output_ECL", Role::Output),
        Self::ecl("I/O_ECL", Role::InputOutput),
        Self::ecl("3-state_ECL", Role::ThreeState),
        Self::new("Terminator", Role::Terminator, Sides::Both),
        Self::new("Series", Role::Series, Sides::Both),
        Self::new("Series_switch", Role::Series, Sides::Both),
        Self::differential("Input_diff", Role::Input),
        Self::differential("Output_diff", Role::Output),
        Self::differential("I/O_diff", Role::InputOutput),
        Self::differential("3-state_diff", Role::ThreeState),
    ];

    /// Whether it has an output.
    #[must_use]
    pub const fn drives(self) -> bool {
        matches!(self.role, Role::Output | Role::ThreeState | Role::InputOutput)
    }

    /// Whether it can be switched off.
    #[must_use]
    pub const fn has_enable(self) -> bool {
        matches!(self.role, Role::ThreeState | Role::InputOutput)
    }

    /// Whether it tells the level of its pin.
    #[must_use]
    pub const fn listens(self) -> bool {
        matches!(self.role, Role::Input | Role::InputOutput)
    }
}

/// How fast the edges are at a resistor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ramp {
    /// Volts per second of the rising edge between 20 % and 80 %.
    pub rise: Option<Spread>,
    /// The same of the falling edge, without a sign.
    pub fall: Option<Spread>,
    /// The resistor in ohms.
    pub load: f64,
}

/// The voltage at a pin while it switches with a known load.
#[derive(Clone, Debug, PartialEq)]
pub struct Waveform {
    /// The resistor from the pin to a voltage.
    pub resistance: f64,
    /// This voltage.
    pub voltage: Spread,
    /// A capacitor from the pin to ground.
    pub capacitance: f64,
    /// Inductance of the load, and resistance, inductance and capacitance of a package.
    pub others: [f64; 4],
    /// The voltage over the time.
    pub table: Table,
    /// Where it is.
    pub place: Span,
}

/// The model of a buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// Its name.
    pub name: String,
    /// Its type.
    pub kind: ModelKind,
    /// Whether the output is low while the input is high.
    pub is_inverting: bool,
    /// Whether a low level enables the output.
    pub is_enabled_low: bool,
    /// The input is low below this voltage and high above the other one.
    pub thresholds: [Option<Spread>; 2],
    /// The capacitance of the die.
    pub capacitance: Option<Spread>,
    /// The capacitance to the rail of each table, in place of the above.
    pub capacitances: [Option<Spread>; 4],
    /// Whether the capacitances belong to the corners. Otherwise their columns are sorted by
    /// size.
    pub is_capacitance_by_corner: bool,
    /// The supply.
    pub supply: Option<Spread>,
    /// The voltages of the rails of the tables.
    pub references: [Option<Spread>; 4],
    /// The temperatures in degrees Celsius.
    pub temperature: Option<Spread>,
    /// Currents into the pin: [`PULLUP`](Self::PULLUP) and the others.
    pub tables: [Option<Table>; 4],
    /// Transit times of the clamp to the supply and that to ground.
    pub transit: [Option<Spread>; 2],
    /// The speed of the edges.
    pub ramp: Option<Ramp>,
    /// The resistor between two pins of a model that connects them.
    pub resistance: Option<Spread>,
    /// The difference of voltages at which `[Receiver Thresholds]` lets a pair switch. It
    /// replaces that of the pair.
    pub difference: Option<f64>,
    /// Waveforms of rising edges.
    pub rising: Vec<Waveform>,
    /// Waveforms of falling edges.
    pub falling: Vec<Waveform>,
    /// What is not used.
    pub left_out: Vec<LeftOut>,
    /// Where the keyword is that begins it.
    pub title: Span,
    /// From its first to its last line.
    pub place: Span,
}

impl Model {
    /// The half that pulls up. Its table is over the voltage from the pin to the supply.
    pub const PULLUP: usize = 0;
    /// The half that pulls down.
    pub const PULLDOWN: usize = 1;
    /// The diode to the supply. Its table is over the voltage from the pin to the supply.
    pub const POWER_CLAMP: usize = 2;
    /// The diode to ground.
    pub const GROUND_CLAMP: usize = 3;

    pub(crate) fn new(name: String, place: Span) -> Self {
        Self {
            name,
            kind: ModelKind::default(),
            is_inverting: false,
            is_enabled_low: false,
            thresholds: [None; 2],
            capacitance: None,
            capacitances: [None; 4],
            is_capacitance_by_corner: false,
            supply: None,
            references: [None; 4],
            temperature: None,
            tables: [None, None, None, None],
            transit: [None; 2],
            ramp: None,
            resistance: None,
            difference: None,
            rising: Vec::new(),
            falling: Vec::new(),
            left_out: Vec::new(),
            title: place,
            place,
        }
    }

    /// The capacitances of the die in the order of a file's columns, all together.
    #[must_use]
    pub fn total_capacitance(&self, column: Column) -> Option<f64> {
        let parts: Vec<f64> =
            self.capacitances.iter().flatten().map(|part| part.at(column)).collect();
        if parts.is_empty() { Some(self.capacitance?.at(column)) } else { Some(parts.iter().sum()) }
    }

    /// The voltage of the rail of a table. Without one of its own it is the supply or ground.
    #[must_use]
    pub fn reference(&self, table: usize, column: Column) -> Option<f64> {
        if let Some(reference) = self.references[table] {
            return Some(reference.at(column));
        }
        if self.is_over_supply(table) { Some(self.supply?.at(column)) } else { Some(0.0) }
    }

    /// Whether a table is over the voltage from the pin up to its rail.
    #[must_use]
    pub fn is_over_supply(&self, table: usize) -> bool {
        table == Self::PULLUP
            || table == Self::POWER_CLAMP
            || (table == Self::PULLDOWN && self.kind.is_ecl)
    }
}

impl Waveform {
    /// Whether its load has an inductance or a package, without which it cannot be used.
    #[must_use]
    pub fn is_left_out(&self) -> bool {
        self.others.iter().any(|value| *value != 0.0)
    }
}
