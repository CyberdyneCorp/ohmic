//! `.losses`: adds up the heat of every device while an analysis runs.
//!
//! The power of a device is the sum over its equations of a voltage or current times a rate, see
//! [`ohmic_device::LossPlan`]. Over one time step both factors are taken as straight lines. What the
//! sources give is then not exactly the heat and the change of the stored energy. The rest tells how
//! good the time steps are for this purpose.

use std::sync::Arc;

use ohmic_base::{SimResult, SimWarning};
use ohmic_device::{Circuit, LossDevice, LossPlan};
use ohmic_results::{LOSSES, Observer, Quantity, Run, TableInfo, Variable};

use crate::currents::Currents;

/// The name that messages about the statement have.
const STATEMENT: &str = ".losses";

/// The factor of one equation, its static part, and its charge.
type Product = [f64; 3];

/// What one device or subcircuit has lost so far.
#[derive(Clone, Copy, Debug, Default)]
struct Loss {
    energy: f64,
    /// The highest power and its time.
    peak: Option<(f64, f64)>,
}

impl Loss {
    fn add(&mut self, energy: f64, [(first, start), (last, end)]: [(f64, f64); 2]) {
        self.energy += energy;
        for (power, time) in [(first, start), (last, end)] {
            if self.peak.is_none_or(|(peak, _)| power > peak) {
                self.peak = Some((power, time));
            }
        }
    }
}

/// The energy and the power at both ends of a part of a step, for one device.
#[derive(Clone, Copy, Debug, Default)]
struct Share {
    heat: f64,
    stored: f64,
    powers: [f64; 2],
}

/// Follows a transient analysis.
pub(crate) struct Meter {
    plan: Arc<LossPlan>,
    /// The time from which and up to which energy counts.
    from: f64,
    to: f64,
    stop: f64,
    /// The time of the last point and the products there, device after device.
    last: Option<(f64, Vec<Product>)>,
    /// Whether the static parts at the last point are not known, as at a start with `uic`.
    is_blind: bool,
    now: Vec<Product>,
    shares: Vec<Share>,
    devices: Vec<Loss>,
    groups: Vec<Loss>,
    stored: f64,
    /// How long it has added up, in seconds.
    length: f64,
    has_failed: bool,
}

fn read(plan: &LossPlan, currents: &Currents<'_>, out: &mut Vec<Product>) {
    let (x, f, q) = currents.point();
    out.clear();
    out.extend(plan.devices.iter().flat_map(|device| &device.parts).map(|part| {
        let [plus, minus] = part.factor.map(|unknown| x[unknown.index()]);
        [plus - minus, f[part.row.index()], q[part.row.index()]]
    }));
}

fn power(products: &[Product]) -> f64 {
    products.iter().map(|[factor, rate, _]| factor * rate).sum()
}

/// The values at a place between two points, from 0 to 1.
fn between(first: &Product, last: &Product, place: f64) -> Product {
    std::array::from_fn(|index| first[index] + (last[index] - first[index]) * place)
}

impl Share {
    /// What one device does from `start` to `end`, which are places in a step of `step` seconds.
    fn of(pairs: impl Iterator<Item = (Product, Product)>, step: f64, ends: [f64; 2]) -> Self {
        let mut share = Self::default();
        let length = (ends[1] - ends[0]) * step;
        for (first, last) in pairs {
            let [v0, f0, q0] = between(&first, &last, ends[0]);
            let [v1, f1, q1] = between(&first, &last, ends[1]);
            // The integral of the product of two straight lines.
            share.heat += length / 6.0 * (v0 * (2.0 * f0 + f1) + v1 * (f0 + 2.0 * f1));
            share.stored += 0.5 * (v0 + v1) * (q1 - q0);
            share.powers[0] += v0 * f0;
            share.powers[1] += v1 * f1;
        }
        share
    }
}

impl Meter {
    /// For an analysis from `start` to `stop`, if the netlist has the statement. `is_blind` says
    /// that it starts from given voltages.
    pub(crate) fn new(circuit: &Circuit, [start, stop]: [f64; 2], is_blind: bool) -> Option<Self> {
        let plan = Arc::clone(circuit.detached.as_ref()?.losses.as_ref()?);
        let [from, to] = plan.window;
        Some(Self {
            from: from.unwrap_or(start),
            to: to.unwrap_or(stop),
            stop,
            last: None,
            is_blind,
            now: Vec::new(),
            shares: Vec::new(),
            devices: vec![Loss::default(); plan.devices.len()],
            groups: vec![Loss::default(); plan.groups.len()],
            stored: 0.0,
            length: 0.0,
            has_failed: false,
            plan,
        })
    }

    /// Takes the start of the analysis, or a point from which it goes on with other values.
    /// Without `currents` nothing can be found.
    pub(crate) fn begin(&mut self, currents: Option<&Currents<'_>>, time: f64) {
        let Some(currents) = currents else { return self.has_failed = true };
        let mut products = self.last.take().map_or_else(Vec::new, |(_, products)| products);
        read(&self.plan, currents, &mut products);
        self.last = Some((time, products));
    }

    /// Takes the next point.
    pub(crate) fn step(&mut self, currents: Option<&Currents<'_>>, time: f64) {
        let Some(currents) = currents else { return self.has_failed = true };
        read(&self.plan, currents, &mut self.now);
        let Some((start, mut before)) = self.last.take() else { return };
        if std::mem::take(&mut self.is_blind) {
            for (before, now) in before.iter_mut().zip(&self.now) {
                (before[0], before[1]) = (now[0], now[1]);
            }
        }
        let step = time - start;
        let [first, last] =
            [self.from, self.to].map(|edge| ((edge - start) / step).clamp(0.0, 1.0));
        if last > first {
            self.add(&before, [start, time], [first, last]);
        }
        std::mem::swap(&mut before, &mut self.now);
        self.last = Some((time, before));
    }

    fn add(&mut self, before: &[Product], [start, end]: [f64; 2], ends: [f64; 2]) {
        let step = end - start;
        let times = ends.map(|place| if place == 1.0 { end } else { start + place * step });
        let plan = &*self.plan;
        let mut pairs = before.iter().copied().zip(self.now.iter().copied());
        self.shares.clear();
        for (device, loss) in plan.devices.iter().zip(&mut self.devices) {
            let share = Share::of(pairs.by_ref().take(device.parts.len()), step, ends);
            loss.add(share.heat, [(share.powers[0], times[0]), (share.powers[1], times[1])]);
            if !device.is_source {
                self.stored += share.stored;
            }
            self.shares.push(share);
        }
        for ((_, members), loss) in plan.groups.iter().zip(&mut self.groups) {
            let mut whole = Share::default();
            for share in members.iter().map(|&member| &self.shares[member]) {
                whole.heat += share.heat;
                whole.powers[0] += share.powers[0];
                whole.powers[1] += share.powers[1];
            }
            loss.add(whole.heat, [(whole.powers[0], times[0]), (whole.powers[1], times[1])]);
        }
        self.length += times[1] - times[0];
    }

    /// Writes the table at the end of the analysis.
    pub(crate) fn write(&self, circuit: &Circuit, run: &mut Run<'_>) -> SimResult<()> {
        if self.has_failed {
            warn(run.observer, "there are no results, because a current of a device was not found");
            return Ok(());
        }
        if self.length <= 0.0 {
            warn(run.observer, "there are no results, because no step is within `from` and `to`");
            return Ok(());
        }
        if self.to > self.stop {
            warn(run.observer, "`to` is after the end of the analysis, where the energy ends, too");
        }
        warn_of_unknown(&self.plan, run.observer);
        let mut table = Columns::default();
        let sum = |is_source: bool| -> f64 {
            let pairs = self.plan.devices.iter().zip(&self.devices);
            let chosen = pairs.filter(|(device, _)| device.is_source == is_source);
            chosen.map(|(_, loss)| loss.energy).sum::<f64>()
        };
        let (given, lost) = (0.0 - sum(true), sum(false));
        table.push("from", Quantity::Time, self.from);
        table.push("to", Quantity::Time, self.from + self.length);
        table.push("power_given", Quantity::Power, given / self.length);
        table.push("power_lost", Quantity::Power, lost / self.length);
        table.push("energy_given", Quantity::Energy, given);
        table.push("energy_lost", Quantity::Energy, lost);
        table.push("energy_stored", Quantity::Energy, self.stored);
        table.push("energy_missing", Quantity::Energy, given - lost - self.stored);
        let groups = self.plan.groups.iter().zip(&self.groups);
        let groups = groups.map(|((name, _), loss)| (name, false, loss));
        let devices = self.plan.devices.iter().zip(&self.devices);
        let devices = devices.map(|(device, loss)| (&device.name, device.is_source, loss));
        for (name, is_source, loss) in groups.chain(devices) {
            if is_source {
                table.of("given", name, Quantity::Power, 0.0 - loss.energy / self.length);
                table.of("energy", name, Quantity::Energy, 0.0 - loss.energy);
                continue;
            }
            let (peak, time) = loss.peak.unwrap_or_default();
            table.of("loss", name, Quantity::Power, loss.energy / self.length);
            table.of("peak", name, Quantity::Power, peak);
            table.of("peaktime", name, Quantity::Time, time);
            table.of("energy", name, Quantity::Energy, loss.energy);
        }
        table.write(circuit, LOSSES, run)
    }
}

/// Writes the table of an operating point, if the netlist has the statement.
pub(crate) fn write_at_rest(
    circuit: &Circuit,
    currents: Option<&Currents<'_>>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    let plan = circuit.detached.as_ref().and_then(|detached| detached.losses.as_deref());
    let Some(plan) = plan else { return Ok(()) };
    let Some(currents) = currents else {
        warn(run.observer, "there are no results, because a current of a device was not found");
        return Ok(());
    };
    warn_of_unknown(plan, run.observer);
    let mut products = Vec::new();
    read(plan, currents, &mut products);
    let mut rest = &products[..];
    let mut take = |device: &LossDevice| {
        let (own, others) = rest.split_at(device.parts.len());
        rest = others;
        power(own)
    };
    let powers: Vec<f64> = plan.devices.iter().map(&mut take).collect();
    let sum = |is_source: bool| -> f64 {
        let pairs = plan.devices.iter().zip(&powers);
        pairs
            .filter(|(device, _)| device.is_source == is_source)
            .map(|(_, power)| power)
            .sum::<f64>()
    };
    let (given, lost) = (0.0 - sum(true), sum(false));
    let mut table = Columns::default();
    table.push("power_given", Quantity::Power, given);
    table.push("power_lost", Quantity::Power, lost);
    table.push("power_missing", Quantity::Power, given - lost);
    for (name, members) in &plan.groups {
        let power = members.iter().map(|&member| powers[member]).sum::<f64>();
        table.of("loss", name, Quantity::Power, power);
    }
    for (device, power) in plan.devices.iter().zip(&powers) {
        if device.is_source {
            table.of("given", &device.name, Quantity::Power, 0.0 - power);
        } else {
            table.of("loss", &device.name, Quantity::Power, *power);
        }
    }
    table.write(circuit, LOSSES, run)
}

fn warn(observer: &mut dyn Observer, message: &str) {
    let (instance, message) = (STATEMENT.to_owned(), message.to_owned());
    observer.warning(&SimWarning::Model { instance, message });
}

/// Names the elements whose power nobody finds.
fn warn_of_unknown(plan: &LossPlan, observer: &mut dyn Observer) {
    const NAMED: usize = 5;
    if let Some(node) = &plan.mixed {
        let message = format!(
            "resistors or sources connect `{node}` with a thermal network, so that its voltage counts \
             as a temperature and what they connect is missing here; give the network a source of its own"
        );
        warn(observer, &message);
    }
    if plan.unknown.is_empty() {
        return;
    }
    let names: Vec<_> = plan.unknown.iter().take(NAMED).map(|name| format!("`{name}`")).collect();
    let more = match plan.unknown.len().saturating_sub(NAMED) {
        0 => String::new(),
        count => format!(" and {count} more"),
    };
    let message = format!(
        "the power of lines and digital devices is not known and counts as missing: {}{more}",
        names.join(", ")
    );
    warn(observer, &message);
}

/// A table of single values under construction.
#[derive(Default)]
pub(crate) struct Columns {
    variables: Vec<Variable>,
    values: Vec<f64>,
}

impl Columns {
    pub(crate) fn push(&mut self, name: impl Into<String>, quantity: Quantity, value: f64) {
        self.variables.push(Variable { name: name.into(), quantity });
        self.values.push(value);
    }

    fn of(&mut self, what: &str, device: &str, quantity: Quantity, value: f64) {
        self.push(format!("{what}({device})"), quantity, value);
    }

    pub(crate) fn write(
        self,
        circuit: &Circuit,
        analysis: &'static str,
        run: &mut Run<'_>,
    ) -> SimResult<()> {
        let Self { variables, values } = self;
        let title = circuit.title.clone();
        run.sink.begin(&TableInfo { analysis, title, complex: false, variables })?;
        run.sink.row(&values)?;
        run.sink.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_step_has_the_integral_of_two_straight_lines() {
        // v = 1 + 2 t and i = 3 - t over one second, and q = t.
        let pair = ([1.0, 3.0, 0.0], [3.0, 2.0, 1.0]);
        let whole = Share::of([pair].into_iter(), 1.0, [0.0, 1.0]);
        let integral = |t: f64| 3.0 * t + 2.5 * t * t - 2.0 / 3.0 * t * t * t;
        assert!((whole.heat - integral(1.0)).abs() < 1e-14);
        assert!((whole.stored - 2.0).abs() < 1e-14);
        assert_eq!(whole.powers, [3.0, 6.0]);
        let part = Share::of([pair].into_iter(), 1.0, [0.25, 0.5]);
        assert!((part.heat - (integral(0.5) - integral(0.25))).abs() < 1e-14);
        assert!((part.stored - 0.25 * 1.75).abs() < 1e-14);
    }
}
