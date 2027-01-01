//! One result table with everything derived from it for drawing.

use std::collections::HashMap;

use ohmic_results::{Bus, Openings, Quantity, Radix, Table, TableInfo};

use super::axis::{Axis, Scale};
use super::bus::BusData;
use crate::decimate::{Pyramid, Run, Runs, first_from};
use crate::format::Unit;

/// Which number to show for a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Component {
    /// The value itself, or the magnitude of a complex value.
    Magnitude,
    /// Twenty times the decimal logarithm of the magnitude.
    Decibel,
    /// The angle in degrees, from -180 to 180.
    Phase,
    /// The real part.
    Real,
    /// The imaginary part.
    Imaginary,
    /// The number of a bus, written like this.
    Bus(Radix),
}

impl Component {
    /// The components that make sense, in the order they are cycled through.
    pub(crate) const fn choices(complex: bool) -> &'static [Self] {
        if complex {
            &[Self::Decibel, Self::Phase, Self::Magnitude, Self::Real, Self::Imaginary]
        } else {
            &[Self::Magnitude, Self::Decibel]
        }
    }

    /// A short name, empty for a plain real value.
    pub(crate) const fn name(self, complex: bool) -> &'static str {
        match self {
            Self::Magnitude if complex => "magnitude",
            Self::Magnitude => "",
            Self::Decibel => "dB",
            Self::Phase => "phase",
            Self::Real => "real",
            Self::Imaginary => "imaginary",
            Self::Bus(radix) => radix.name(),
        }
    }

    /// How the numbers of buses are written.
    pub(crate) const fn radix(self) -> Option<Radix> {
        if let Self::Bus(radix) = self { Some(radix) } else { None }
    }

    fn of(self, re: f64, im: f64) -> f64 {
        match self {
            Self::Magnitude => re.hypot(im),
            Self::Decibel => 20.0 * re.hypot(im).log10(),
            Self::Phase => im.atan2(re).to_degrees(),
            Self::Real | Self::Bus(_) => re,
            Self::Imaginary => im,
        }
    }
}

/// The unit of a quantity.
pub(crate) const fn unit(quantity: Quantity) -> Unit {
    match quantity {
        Quantity::Time => Unit::Scaled("s"),
        Quantity::Frequency => Unit::Scaled("Hz"),
        Quantity::Voltage => Unit::Scaled("V"),
        Quantity::Current => Unit::Scaled("A"),
        Quantity::Temperature => Unit::Plain("°C"),
        // The table does not say whether the density is of volts or amperes.
        Quantity::NoiseDensity => Unit::Scaled("/√Hz"),
        Quantity::Power => Unit::Scaled("W"),
        Quantity::Energy => Unit::Scaled("J"),
        Quantity::Percent => Unit::Plain("%"),
        _ => Unit::Scaled(""),
    }
}

/// What signals must share to stand in one pane, and below one heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// They measure the same thing.
    Of(Quantity),
    /// They are buses.
    Bus,
}

/// A column prepared for drawing.
#[derive(Clone, Debug, Default)]
struct Series {
    /// The values, when they are not simply a column of the table.
    derived: Option<Vec<f64>>,
    pyramid: Pyramid,
}

/// A result table that can grow, with cached bounds for its visible columns.
#[derive(Clone, Debug)]
pub(crate) struct WaveData {
    table: Table,
    /// The scale of a complex table, whose values come in pairs.
    real_scale: Option<Vec<f64>>,
    scale_bounds: Pyramid,
    smallest_positive: Option<f64>,
    runs: Runs,
    series: HashMap<(usize, Component), Series>,
    /// Their variables come after those of the table.
    buses: Vec<BusData>,
}

impl WaveData {
    /// An empty table about to receive rows.
    pub(crate) fn new(info: TableInfo) -> Self {
        let columns = vec![Vec::new(); info.variables.len()];
        Self::from_table(Table { info, columns, complete: false, openings: Openings::default() })
    }

    /// Wraps a table. Columns that are missing or shorter than others limit
    /// the number of rows; see [`WaveData::defect`].
    pub(crate) fn from_table(table: Table) -> Self {
        let mut data = Self {
            real_scale: table.info.complex.then(Vec::new),
            table,
            scale_bounds: Pyramid::default(),
            smallest_positive: None,
            runs: Runs::default(),
            series: HashMap::new(),
            buses: Vec::new(),
        };
        data.update_scale(0);
        data
    }

    /// What is wrong with the shape of the table, if anything.
    pub(crate) fn defect(&self) -> Option<String> {
        let (columns, variables) = (self.table.columns.len(), self.table.info.variables.len());
        if columns != variables {
            return Some(format!("the table has {columns} columns for {variables} variables"));
        }
        let first = self.table.columns.first()?.len();
        let odd = self.table.columns.iter().position(|column| column.len() != first)?;
        let name = &self.table.info.variables[odd].name;
        Some(format!("`{name}` has a different number of values than the first column"))
    }

    /// Adds complete rows, given one after the other.
    pub(crate) fn push_rows(&mut self, rows: &[f64]) {
        let before = self.len();
        let width = self.width();
        for row in rows.chunks_exact((self.table.columns.len() * width).max(1)) {
            for (column, values) in self.table.columns.iter_mut().zip(row.chunks_exact(width)) {
                column.extend_from_slice(values);
            }
        }
        self.update_scale(before);
    }

    /// Notes when nothing drives a digital node.
    pub(crate) fn set_opening(&mut self, at: f64, column: usize, is_open: bool) {
        self.table.openings.set(column, at, is_open);
    }

    /// Adds a bus and gives its variable. `written` is what the user made it of. A bus with the
    /// name of a signal takes no place of its own.
    pub(crate) fn add_bus(&mut self, bus: Bus, written: Option<String>) -> usize {
        let is_same = |variable: &usize| self.name(*variable).eq_ignore_ascii_case(&bus.name);
        if let Some(known) = self.signals().find(is_same) {
            return known;
        }
        self.buses.push(BusData::new(bus, written));
        self.table.info.variables.len() + self.buses.len() - 1
    }

    /// The buses, each with its variable.
    pub(crate) fn buses(&self) -> impl Iterator<Item = (usize, &BusData)> {
        (self.table.info.variables.len()..).zip(&self.buses)
    }

    /// The bus that a variable stands for, if it is one.
    pub(crate) fn bus(&self, variable: usize) -> Option<&BusData> {
        self.buses.get(variable.checked_sub(self.table.info.variables.len())?)
    }

    /// Reads the values of a bus, and those of its bits if it is open.
    pub(crate) fn prepare_bus(&mut self, variable: usize, is_open: bool) {
        let place = variable.checked_sub(self.table.info.variables.len());
        if let Some(bus) = place.and_then(|place| self.buses.get_mut(place)) {
            bus.prepare(&self.table, is_open);
        }
    }

    /// The states of a bus, or of its bit at a place, at a time within the table.
    pub(crate) fn states_at(&self, variable: usize, bit: Option<usize>, at: f64) -> Option<&[u8]> {
        let trace = self.bus(variable)?.trace(bit)?;
        self.x().last().filter(|end| at <= **end)?;
        Some(trace.states(trace.at(at)?))
    }

    /// Marks the table as finished.
    pub(crate) fn finish(&mut self) {
        self.table.complete = true;
    }

    /// The table itself.
    pub(crate) const fn table(&self) -> &Table {
        &self.table
    }

    /// Whether the table lists single values without a scale.
    pub(crate) fn is_point(&self) -> bool {
        !self.table.info.has_scale()
    }

    /// Whether values are complex.
    pub(crate) const fn is_complex(&self) -> bool {
        self.table.info.complex
    }

    const fn width(&self) -> usize {
        if self.table.info.complex { 2 } else { 1 }
    }

    /// The number of complete rows.
    pub(crate) fn len(&self) -> usize {
        if self.table.columns.len() < self.table.info.variables.len() {
            return 0;
        }
        self.table.columns.iter().map(Vec::len).min().unwrap_or(0) / self.width()
    }

    /// The variables that can be drawn: all but the scale, and then the buses.
    pub(crate) fn signals(&self) -> std::ops::Range<usize> {
        usize::from(!self.is_point())..self.table.info.variables.len() + self.buses.len()
    }

    /// The name of a variable.
    pub(crate) fn name(&self, variable: usize) -> &str {
        match (self.table.info.variables.get(variable), self.bus(variable)) {
            (Some(variable), _) => &variable.name,
            (None, bus) => bus.map_or("", |bus| &bus.bus.name),
        }
    }

    /// What a variable measures.
    pub(crate) fn quantity(&self, variable: usize) -> Quantity {
        self.table.info.variables.get(variable).map_or(Quantity::Other, |found| found.quantity)
    }

    /// What a variable must share with others to stand beside them.
    pub(crate) fn kind(&self, variable: usize) -> Kind {
        if self.bus(variable).is_some() { Kind::Bus } else { Kind::Of(self.quantity(variable)) }
    }

    /// The unit of a component of a variable.
    pub(crate) fn unit(&self, variable: usize, component: Component) -> Unit {
        match component {
            Component::Decibel => Unit::Plain("dB"),
            Component::Phase => Unit::Plain("°"),
            Component::Bus(_) => Unit::Plain(""),
            _ => unit(self.quantity(variable)),
        }
    }

    /// The scale, one value per row.
    pub(crate) fn x(&self) -> &[f64] {
        if self.is_point() {
            return &[];
        }
        let values = match &self.real_scale {
            Some(values) => values,
            None => self.table.columns.first().map_or(&[][..], Vec::as_slice),
        };
        &values[..self.len().min(values.len())]
    }

    /// The stretches in which the scale does not turn back.
    pub(crate) fn runs(&self) -> &[Run] {
        self.runs.as_slice()
    }

    fn update_scale(&mut self, before: usize) {
        if self.is_point() {
            return;
        }
        let len = self.len();
        let Some(column) = self.table.columns.first() else {
            return;
        };
        if let Some(values) = &mut self.real_scale {
            values.extend(column[2 * before..2 * len].iter().step_by(2));
        }
        let x = match &self.real_scale {
            Some(values) => &values[..],
            None => &column[..len],
        };
        self.scale_bounds.extend(x);
        self.runs.extend(x);
        let positive = x[before..].iter().copied().filter(|x| *x > 0.0 && x.is_finite());
        self.smallest_positive = positive.chain(self.smallest_positive).reduce(f64::min);
    }

    /// The axis that shows every row, unless there is nothing to show.
    pub(crate) fn full_axis(&self, scale: Scale) -> Option<Axis> {
        let x = self.x();
        let (low, high) = self.scale_bounds.bounds(x, 0, x.len())?;
        let low = match scale {
            Scale::Linear => low,
            Scale::Log => self.smallest_positive?,
        };
        Some(Axis::new(scale, low, high))
    }

    /// Prepares a component of a variable for drawing. Only rows added since
    /// the last call cost time.
    pub(crate) fn prepare(&mut self, variable: usize, component: Component) {
        let len = self.len();
        let complex = self.is_complex();
        let Some(column) = self.table.columns.get(variable) else {
            return;
        };
        let series = self.series.entry((variable, component)).or_default();
        if complex {
            let values = series.derived.get_or_insert_default();
            let (pairs, _) = column[2 * values.len()..2 * len].as_chunks::<2>();
            values.extend(pairs.iter().map(|[re, im]| component.of(*re, *im)));
        } else if component != Component::Magnitude {
            let values = series.derived.get_or_insert_default();
            values.extend(column[values.len()..len].iter().map(|v| component.of(*v, 0.0)));
        }
        let values = series.derived.as_deref().unwrap_or(&column[..len]);
        series.pyramid.extend(values);
    }

    /// The prepared values of a variable and their bounds.
    pub(crate) fn series(&self, key: (usize, Component)) -> Option<(&[f64], &Pyramid)> {
        let series = self.series.get(&key)?;
        let values = match &series.derived {
            Some(values) => values,
            None => self.table.columns.get(key.0)?.get(..self.len())?,
        };
        Some((values, &series.pyramid))
    }

    /// The smallest and largest value of a trace within `axis`.
    pub(crate) fn bounds(&self, key: (usize, Component), axis: &Axis) -> Option<(f64, f64)> {
        let (values, pyramid) = self.series(key)?;
        let x = self.x();
        let mut found: Option<(f64, f64)> = None;
        for run in self.runs() {
            let (start, end) = visible(x, run, axis);
            if let Some((min, max)) = pyramid.bounds(values, start, end) {
                let old = found.unwrap_or((min, max));
                found = Some((old.0.min(min), old.1.max(max)));
            }
        }
        found
    }

    /// The first run that covers `x`, and how many do.
    pub(crate) fn covering(&self, x: f64) -> (Option<Run>, usize) {
        let values = self.x();
        let mut covering = self.runs().iter().filter(|run| {
            let (a, b) = (values[run.start], values[run.end - 1]);
            a.min(b) <= x && x <= a.max(b)
        });
        let first = covering.next().copied();
        (first, usize::from(first.is_some()) + covering.count())
    }

    /// The value of a trace at `x`, on the line drawn between its samples.
    /// Where several curves cover `x` it is taken from the first.
    pub(crate) fn value_at(&self, key: (usize, Component), x: f64, axis: &Axis) -> Option<f64> {
        let (values, _) = self.series(key)?;
        let scale = self.x();
        let run = self.covering(x).0?;
        let after = position(scale, &run, x);
        if scale[after] == x || after == run.start {
            return Some(values[after]);
        }
        let point = |index: usize| (scale[index], values[index]);
        Some(axis.interpolate(x, point(after - 1), point(after)))
    }

    /// The scale value of the sample next to `x`, towards larger values when
    /// `up` is true.
    pub(crate) fn neighbour(&self, x: f64, up: bool) -> Option<f64> {
        let scale = self.x();
        let run = self.covering(x).0?;
        let beyond = |value: f64| if up { value > x } else { value < x };
        if up == run.rising {
            let index = first_from(run.start, run.end, |index| beyond(scale[index]));
            (index < run.end).then(|| scale[index])
        } else {
            let index = first_from(run.start, run.end, |index| !beyond(scale[index]));
            (index > run.start).then(|| scale[index - 1])
        }
    }
}

/// The first sample of `run` at or past `x`, in the direction of the run. `x`
/// must lie within the run.
fn position(scale: &[f64], run: &Run, x: f64) -> usize {
    let past = |index: usize| if run.rising { scale[index] >= x } else { scale[index] <= x };
    first_from(run.start, run.end, past).min(run.end - 1)
}

/// The samples of `run` within `axis`, or the two around it when it lies
/// between samples.
fn visible(x: &[f64], run: &Run, axis: &Axis) -> (usize, usize) {
    let (near, far) = if run.rising { (axis.low, axis.high) } else { (axis.high, axis.low) };
    let reached = |index: usize| if run.rising { x[index] >= near } else { x[index] <= near };
    let passed = |index: usize| if run.rising { x[index] > far } else { x[index] < far };
    let start = first_from(run.start, run.end, reached);
    let end = first_from(start, run.end, passed);
    if start == end && start > run.start && end < run.end {
        return (start - 1, end + 1);
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{ac_table, table};

    const LINEAR: Axis = Axis { scale: Scale::Linear, low: 0.0, high: 1.0 };
    const VALUE: (usize, Component) = (1, Component::Magnitude);

    fn sweep(x: &[f64], y: &[f64]) -> WaveData {
        let mut data = WaveData::from_table(table("dc", "v(out)", x, y));
        data.prepare(1, Component::Magnitude);
        data
    }

    #[test]
    fn growing_in_pieces_gives_the_same_as_all_at_once() {
        let whole = ac_table(200);
        let mut grown = WaveData::new(whole.info.clone());
        for row in 0..200 {
            let values: Vec<f64> = whole
                .columns
                .iter()
                .flat_map(|column| column[2 * row..2 * row + 2].iter().copied())
                .collect();
            grown.push_rows(&values);
            grown.prepare(1, Component::Phase);
        }
        let mut whole = WaveData::from_table(whole);
        whole.prepare(1, Component::Phase);
        assert_eq!(grown.table().columns, whole.table().columns);
        assert_eq!(grown.x(), whole.x());
        assert_eq!(grown.runs(), whole.runs());
        let key = (1, Component::Phase);
        assert_eq!(grown.series(key).unwrap().0, whole.series(key).unwrap().0);
        assert_eq!(grown.full_axis(Scale::Log), whole.full_axis(Scale::Log));
    }

    #[test]
    fn components_of_a_complex_value() {
        for (component, expected) in [
            (Component::Magnitude, 5.0),
            (Component::Decibel, 20.0 * 5f64.log10()),
            (Component::Phase, 126.869_897_645_844),
            (Component::Real, -3.0),
            (Component::Imaginary, 4.0),
        ] {
            assert!((component.of(-3.0, 4.0) - expected).abs() < 1e-9, "{component:?}");
        }
    }

    #[test]
    fn values_are_interpolated_in_rising_and_falling_sweeps() {
        for data in
            [sweep(&[0.0, 1.0, 3.0], &[0.0, 2.0, 6.0]), sweep(&[3.0, 1.0, 0.0], &[6.0, 2.0, 0.0])]
        {
            for x in [0.0, 0.25, 1.0, 2.0, 3.0] {
                assert_eq!(data.value_at(VALUE, x, &LINEAR), Some(2.0 * x), "{x}");
            }
            assert_eq!(data.value_at(VALUE, 3.1, &LINEAR), None);
            assert_eq!(data.value_at(VALUE, -0.1, &LINEAR), None);
        }
    }

    #[test]
    fn stepping_visits_samples_both_ways() {
        for data in [sweep(&[0.0, 1.0, 3.0], &[0.0; 3]), sweep(&[3.0, 1.0, 0.0], &[0.0; 3])] {
            assert_eq!(data.neighbour(1.0, true), Some(3.0));
            assert_eq!(data.neighbour(1.0, false), Some(0.0));
            assert_eq!(data.neighbour(2.0, false), Some(1.0));
            assert_eq!(data.neighbour(3.0, true), None);
            assert_eq!(data.neighbour(0.0, false), None);
        }
    }

    #[test]
    fn nested_sweeps_report_how_many_curves_cover_a_point() {
        let data = sweep(&[0.0, 1.0, 2.0, 0.0, 1.0, 2.0], &[0.0, 1.0, 2.0, 5.0, 6.0, 7.0]);
        assert_eq!(data.covering(0.5).1, 2);
        assert_eq!(data.value_at(VALUE, 0.5, &LINEAR), Some(0.5));
        assert_eq!(data.covering(2.5), (None, 0));
    }

    #[test]
    fn bounds_follow_the_visible_part() {
        let data = sweep(&[0.0, 1.0, 2.0, 3.0], &[9.0, 1.0, 2.0, -5.0]);
        let axis = |low, high| Axis { scale: Scale::Linear, low, high };
        assert_eq!(data.bounds(VALUE, &axis(0.0, 3.0)), Some((-5.0, 9.0)));
        assert_eq!(data.bounds(VALUE, &axis(0.9, 2.1)), Some((1.0, 2.0)));
        assert_eq!(data.bounds(VALUE, &axis(1.2, 1.4)), Some((1.0, 2.0)));
        assert_eq!(data.bounds(VALUE, &axis(4.0, 5.0)), None);
    }

    #[test]
    fn a_log_axis_starts_at_the_first_positive_value() {
        let data = sweep(&[0.0, 1e-3, 1.0], &[0.0; 3]);
        let axis = data.full_axis(Scale::Log).unwrap();
        assert_eq!((axis.low, axis.high), (1e-3, 1.0));
        assert_eq!(sweep(&[-1.0, 0.0], &[0.0; 2]).full_axis(Scale::Log), None);
    }

    #[test]
    fn malformed_tables_are_described_and_do_not_panic() {
        let mut short = table("tran", "v(out)", &[0.0, 1.0], &[1.0, 2.0]);
        short.columns[1].pop();
        let mut data = WaveData::from_table(short.clone());
        data.prepare(1, Component::Decibel);
        assert_eq!(data.len(), 1);
        assert!(data.defect().unwrap().contains("v(out)"));
        short.columns.pop();
        let mut data = WaveData::from_table(short);
        data.prepare(1, Component::Decibel);
        assert_eq!(data.len(), 0);
        assert!(data.defect().is_some());
        assert_eq!(sweep(&[], &[]).defect(), None);
    }
}
