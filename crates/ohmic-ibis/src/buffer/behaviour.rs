//! What a buffer does in one corner.

use ohmic_models::kit::Dual;

use super::curve::Curve;
use super::edges::{self, Fixture};
use super::shapes::Shapes;
use super::waveform::Smooth;
use crate::file::{Column, Model, ModelKind, Role, Sides, Waveform};

/// Which values of a file to take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Corner {
    /// The first column of everything.
    #[default]
    Typical,
    /// The second column of everything.
    Minimum,
    /// The third column of everything.
    Maximum,
    /// The second column with the largest capacitance of the die, so that all is slow.
    Slow,
    /// The third column with the smallest capacitance of the die.
    Fast,
}

impl std::str::FromStr for Corner {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, ()> {
        match name {
            "typ" => Ok(Self::Typical),
            "min" => Ok(Self::Minimum),
            "max" => Ok(Self::Maximum),
            "slow" => Ok(Self::Slow),
            "fast" => Ok(Self::Fast),
            _ => Err(()),
        }
    }
}

impl Corner {
    /// The column of all values but the capacitance.
    #[must_use]
    pub const fn column(self) -> Column {
        match self {
            Self::Typical => Column::Typical,
            Self::Minimum | Self::Slow => Column::Minimum,
            Self::Maximum | Self::Fast => Column::Maximum,
        }
    }

    /// The column of the capacitance and of the delay in a pair, which a file sorts by size.
    #[must_use]
    pub const fn size(self) -> Column {
        match self {
            Self::Typical => Column::Typical,
            Self::Minimum | Self::Fast => Column::Minimum,
            Self::Maximum | Self::Slow => Column::Maximum,
        }
    }
}

/// How many waveforms of a file shape an edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Edges {
    /// None: only the speed of `[Ramp]`.
    Ramp,
    /// The first one.
    First,
    /// All. Without any it is the ramp.
    #[default]
    All,
}

/// Which part of a model to use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Choice {
    /// Which values.
    pub corner: Corner,
    /// What the rising edges come from.
    pub rising: Edges,
    /// What the falling edges come from.
    pub falling: Edges,
    /// Whether the voltages of the supply and the ground come from the circuit and can move.
    pub has_moving_rails: bool,
}

/// A buffer in one corner, ready for a circuit.
#[derive(Clone, Debug)]
pub struct Behaviour {
    /// The name of its model.
    pub name: String,
    /// Its type.
    pub kind: ModelKind,
    pub(super) is_inverting: bool,
    pub(super) is_enabled_low: bool,
    /// The voltages of the rails of the four tables.
    pub(super) rails: [f64; 4],
    /// Currents into the pin over the voltage from each rail. A table that is missing has none.
    pub(super) curves: [Option<Curve>; 4],
    /// The capacitance from the die to ground.
    pub(super) to_ground: f64,
    /// Those to the rails.
    pub(super) to_rails: [f64; 4],
    /// Seconds by which the current of a clamp gives its charge.
    pub(super) transit: [f64; 4],
    /// The receiver is low below the first voltage and high above the second.
    pub(super) thresholds: [f64; 2],
    /// The rising and the falling edge of an output.
    pub(super) edges: Option<[Shapes; 2]>,
    /// What the user should know.
    pub remarks: Vec<String>,
}

impl Behaviour {
    /// Prepares a model. An error says why that cannot be done.
    pub fn new(model: &Model, choice: Choice) -> Result<Self, String> {
        refuse(model)?;
        let column = choice.corner.column();
        let size = if model.is_capacitance_by_corner { column } else { choice.corner.size() };
        let mut remarks = missing(model, column, size);
        let mut rails = [0.0; 4];
        for (table, rail) in rails.iter_mut().enumerate() {
            *rail = model.reference(table, column).unwrap_or(0.0);
            if model.tables[table].is_some() && model.reference(table, column).is_none() {
                return Err(format!("the model `{}` has no `[Voltage Range]`", model.name));
            }
        }
        if model.reference(Model::PULLUP, column).is_none() {
            // An open drain can have a supply for its clamp alone.
            rails[Model::PULLUP] = rails[Model::POWER_CLAMP];
        }
        let is_used = |table: usize| match table {
            Model::PULLUP => model.kind.drives() && model.kind.sides != Sides::Down,
            Model::PULLDOWN => model.kind.drives() && model.kind.sides != Sides::Up,
            _ => true,
        };
        let curves = std::array::from_fn(|table| {
            let rows = model.tables[table].as_ref().filter(|_| is_used(table))?.points(column);
            let is_clamp = table == Model::POWER_CLAMP || table == Model::GROUND_CLAMP;
            let curve = if is_clamp { Curve::clamp } else { Curve::new };
            Some(curve(&rows, model.is_over_supply(table)))
        });
        let to_rails = model.capacitances.map(|part| part.map_or(0.0, |part| part.at(size)));
        let is_split = model.capacitances.iter().any(Option::is_some);
        let whole = model.capacitance.filter(|_| !is_split);
        let transit = |clamp: usize| model.transit[clamp].map_or(0.0, |time| time.at(column));
        let threshold = |index: usize, default| {
            model.thresholds[index].map_or(default, |threshold| threshold.at(column))
        };
        let mut behaviour = Self {
            name: model.name.clone(),
            kind: model.kind,
            is_inverting: model.is_inverting,
            is_enabled_low: model.is_enabled_low,
            rails,
            curves,
            to_ground: whole.map_or(0.0, |whole| whole.at(size)),
            to_rails,
            transit: [0.0, 0.0, transit(0), transit(1)],
            thresholds: [threshold(0, 0.8), threshold(1, 2.0)],
            edges: None,
            remarks: Vec::new(),
        };
        if model.kind.drives() {
            let rising = behaviour.edge(model, choice, true, &mut remarks)?;
            let falling = behaviour.edge(model, choice, false, &mut remarks)?;
            behaviour.edges = Some([rising, falling]);
        }
        behaviour.remarks = remarks;
        Ok(behaviour)
    }

    /// Why two buffers cannot be the pins of a pair.
    #[must_use]
    pub fn misfit(&self, other: &Self) -> Option<String> {
        let names = || format!("the models `{}` and `{}` cannot be a pair", self.name, other.name);
        if let Some(reason) = self.kind.misfit(other.kind) {
            return Some(format!("{}: {reason}", names()));
        }
        let is_same = self.rails.iter().zip(&other.rails).all(|(a, b)| (a - b).abs() < 1e-9);
        (!is_same).then(|| format!("{}: their supplies differ", names()))
    }

    /// The shapes of the two halves during a rising or a falling edge.
    #[must_use]
    pub fn shapes(&self, rises: bool) -> Option<&Shapes> {
        self.edges.as_ref().map(|edges| &edges[usize::from(!rises)])
    }

    /// The current that a half would take at a voltage of the pin if it conducted fully.
    pub(super) fn half(&self, half: usize, v: f64) -> f64 {
        self.curves[half].as_ref().map_or(0.0, |curve| curve.at(v - self.rails[half]).value)
    }

    /// The current of the clamps with its derivative.
    pub(super) fn clamps(&self, v: f64) -> Dual<1> {
        let clamps = [Model::POWER_CLAMP, Model::GROUND_CLAMP];
        let currents = clamps
            .into_iter()
            .filter_map(|table| Some(self.curves[table].as_ref()?.at(v - self.rails[table])));
        currents.fold(Dual::constant(0.0), |sum, one| sum + one)
    }

    /// The capacitance that the die has at a voltage.
    pub(super) fn capacitance(&self, v: f64) -> f64 {
        let fixed = self.to_ground + self.to_rails.iter().sum::<f64>();
        let clamps = [Model::POWER_CLAMP, Model::GROUND_CLAMP];
        clamps.into_iter().filter(|table| self.transit[*table] != 0.0).fold(fixed, |sum, table| {
            let slope = self.curves[table]
                .as_ref()
                .map_or(0.0, |curve| curve.at(v - self.rails[table]).slope[0]);
            sum + self.transit[table] * slope
        })
    }

    /// The shares while the output is at rest.
    pub(super) const fn at_rest(is_high: bool) -> [f64; 2] {
        if is_high { [1.0, 0.0] } else { [0.0, 1.0] }
    }

    /// Finds the shapes of one edge.
    fn edge(
        &self,
        model: &Model,
        choice: Choice,
        rises: bool,
        remarks: &mut Vec<String>,
    ) -> Result<Shapes, String> {
        let (waveforms, edges, name) = if rises {
            (&model.rising, choice.rising, "rising")
        } else {
            (&model.falling, choice.falling, "falling")
        };
        let column = choice.corner.column();
        let most = match edges {
            Edges::Ramp => 0,
            Edges::First => 1,
            Edges::All => usize::MAX,
        };
        // All waveforms of a model count from one moment.
        let all = model.rising.iter().chain(&model.falling);
        let begin =
            all.filter_map(|one| Some(one.table.rows.first()?.0)).fold(f64::INFINITY, f64::min);
        let used = waveforms.iter().filter(|one| !one.is_left_out() && one.resistance > 0.0);
        let mut fixtures: Vec<Fixture> =
            used.take(most).map(|one| fixture(one, column, begin)).collect();
        if fixtures.is_empty() {
            let ramp = model.ramp.as_ref();
            let speed = ramp.and_then(|ramp| if rises { ramp.rise } else { ramp.fall });
            let (Some(ramp), Some(speed)) = (ramp, speed) else {
                return Err(format!(
                    "the model `{}` has neither a {name} waveform nor a `[Ramp]` for it",
                    self.name
                ));
            };
            if !speed.has(column) {
                remarks.push(format!(
                    "the model `{}` has no `[Ramp]` for a {name} edge in this corner; the typical \
                     one is used",
                    self.name
                ));
            }
            fixtures.push(edges::ramp(self, rises, speed.at(column), ramp.load));
        } else {
            edges::compare(self, rises, &fixtures, remarks);
        }
        // Without a capacitance at the die nothing holds its voltage, either.
        let is_free = self.to_ground + self.to_rails.iter().sum::<f64>() == 0.0;
        Ok(edges::shapes(self, rises, &fixtures, choice.has_moving_rails || is_free))
    }
}

/// The waveform of a column with its load.
fn fixture(waveform: &Waveform, column: Column, begin: f64) -> Fixture {
    let points = waveform.table.points(column);
    let points = points.into_iter().map(|(time, v)| (time - begin, v)).collect();
    Fixture {
        resistance: waveform.resistance,
        voltage: waveform.voltage.at(column),
        capacitance: waveform.capacitance,
        waveform: Smooth::new(points),
    }
}

/// Says which types of models have no buffer here.
fn refuse(model: &Model) -> Result<(), String> {
    let name = &model.name;
    let kind = model.kind;
    if let Some(external) = model
        .left_out
        .iter()
        .find(|one| {
            let keyword = one.keyword.replace('_', " ");
            keyword.eq_ignore_ascii_case("external model")
        })
        .filter(|_| model.tables.iter().all(Option::is_none))
    {
        return Err(format!(
            "the model `{name}` is only described by `[{}]`, a model in another language, which is not supported",
            external.keyword
        ));
    }
    let reason = if kind.name.is_empty() {
        "has no `Model_type`".to_owned()
    } else if kind.is_differential {
        format!(
            "has the type `{}`, whose two outputs depend on each other. Only `[External Model]` \
             can describe them, a model in another language, which is not supported",
            kind.name
        )
    } else if kind.is_ecl {
        format!("has the type `{}`; emitter-coupled logic is not supported", kind.name)
    } else if kind.role == Role::Series {
        format!("has the type `{}`; connections between two pins are not supported", kind.name)
    } else if kind.role == Role::Terminator {
        "has the type `Terminator`, which is not supported; write its resistors and capacitors \
         into the netlist"
            .to_owned()
    } else {
        return Ok(());
    };
    Err(format!("the model `{name}` {reason}"))
}

/// Names what has no values for a corner, for which the typical ones stand. `size` is the column
/// of the capacitance.
fn missing(model: &Model, column: Column, size: Column) -> Vec<String> {
    let names = ["[Pullup]", "[Pulldown]", "[POWER Clamp]", "[GND Clamp]"];
    let tables =
        model.tables.iter().zip(names).filter_map(|(table, name)| Some((table.as_ref()?, name)));
    let rising = model.rising.iter().map(|one| (&one.table, "[Rising Waveform]"));
    let falling = model.falling.iter().map(|one| (&one.table, "[Falling Waveform]"));
    let all = tables.chain(rising).chain(falling);
    let references = [
        "[Pullup Reference]",
        "[Pulldown Reference]",
        "[POWER Clamp Reference]",
        "[GND Clamp Reference]",
    ];
    let references = model.references.iter().zip(references);
    let voltages = std::iter::once((&model.supply, "[Voltage Range]")).chain(references);
    let voltages = voltages.map(|(values, name)| (values, name, column));
    let capacitances = std::iter::once(&model.capacitance).chain(&model.capacitances);
    let values = voltages.chain(capacitances.map(|values| (values, "C_comp", size)));
    let values = values.filter(|(values, _, column)| values.is_some_and(|one| !one.has(*column)));
    let mut without: Vec<&str> = values
        .map(|(_, name, _)| name)
        .chain(all.filter(|(table, _)| !table.has(column)).map(|(_, name)| name))
        .collect();
    without.dedup();
    if without.is_empty() {
        return Vec::new();
    }
    let what = without.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ");
    vec![format!(
        "the model `{}` has no values for this corner in {what}; the typical ones are used there",
        model.name
    )]
}

#[cfg(test)]
mod tests {
    use ohmic_base::SourceId;

    use super::*;

    const CHIP: &str = include_str!("../../tests/chip.ibs");

    fn behaviour(model: &str, choice: Choice) -> Behaviour {
        let (file, _) = crate::read(CHIP, SourceId(0));
        Behaviour::new(file.model(model).unwrap(), choice).unwrap()
    }

    #[test]
    fn an_input_takes_no_current_between_its_rails() {
        // The tables of both clamps end at their rails, 14 mA/V before that.
        let input = behaviour("IN", Choice::default());
        for v in [0.0, 1.0, 3.3] {
            assert!(input.clamps(v).value.abs() < 1e-12, "{v} V: {:?}", input.clamps(v));
        }
        assert!(input.clamps(4.0).value > 5e-3 && input.clamps(-0.7).value < -5e-3);
    }

    #[test]
    fn typical_values_in_another_corner_are_told() {
        let corner = |corner| Choice { corner, ..Choice::default() };
        assert_eq!(behaviour("OUT2", Choice::default()).remarks, Vec::<String>::new());
        let found = behaviour("OUT2", corner(Corner::Minimum)).remarks;
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].contains("in `[Voltage Range]`, `C_comp`, `[Pulldown]`"), "{found:?}");
        assert!(found[1].contains("no `[Ramp]` for a rising edge"), "{found:?}");
        assert_eq!(behaviour("IN", corner(Corner::Typical)).remarks.len(), 0);
    }
}
