//! Compares the programs with the direct evaluation of the form, at random points and
//! with random parameters.
//!
//! With `OHMIC_VERILOGA_MODELS` set to a folder, all models in it are compared too.

use std::collections::BTreeMap;
use std::path::Path;

use super::Variant;
use crate::environment::{ANALYSES, FIXED};
use crate::form::{
    AllowedSet, Analysis, BranchId, ExprKind, Module, NodeId, Parameter, ParameterId, Type,
};
use crate::graph::Source;
use crate::program::{Program, Registers};
use crate::reference::{self, Device, Dual, Outcome, Point, Value};
use crate::settings::Given;
use crate::structure::Extra;
use crate::trace::Unknown;
use crate::{Options, compile, coverage};

const GMIN: f64 = 1e-12;
/// As on the server and in the browser.
const LARGEST: usize = 1_000_000;

/// The position of an additional unknown.
fn extra(variant: &Variant, wanted: Extra) -> Option<usize> {
    let index = variant.structure.extras.iter().position(|extra| *extra == wanted)?;
    variant.unknowns.binary_search(&Unknown::Extra(index as u32)).ok()
}

/// Numbers without a pattern (SplitMix64).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        0.5 + 0.5 * ohmic_device::scatter(self.0)
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.next()
    }
}

/// Values and derivatives of the equations by row and column.
#[derive(Default)]
struct Sums {
    /// By row and column, or without a column for the value itself.
    parts: BTreeMap<(usize, Option<usize>, bool), [f64; 2]>,
}

impl Sums {
    fn add(&mut self, row: usize, column: Option<usize>, is_charge: bool, value: f64) {
        let part = self.parts.entry((row, column, is_charge)).or_default();
        part[0] += value;
        part[1] += value.abs();
    }
}

/// The equations as the reference sees them.
struct Judge<'a> {
    module: &'a Module,
    device: &'a Device<'a>,
    variant: &'a Variant,
    point: &'a Point,
    sums: Sums,
}

impl Judge<'_> {
    fn node(&self, node: Option<NodeId>) -> Option<usize> {
        let root = self.variant.structure.roots[node?.index()]?;
        self.variant.unknowns.binary_search(&Unknown::Node(root)).ok()
    }

    /// The position of an unknown of the reference among those of the variant.
    fn column(&self, index: usize) -> Option<usize> {
        let nodes = self.module.nodes.len();
        if index < nodes {
            return self.node(Some(NodeId::new(index)));
        }
        let mut extras = self.variant.structure.extras.iter();
        let found = extras.find(|extra| self.reference(extra) == Some(index))?;
        extra(self.variant, *found)
    }

    fn reference(&self, extra: &Extra) -> Option<usize> {
        Some(self.device.unknown(match extra {
            Extra::Flow(branch) => reference::Unknown::Flow(*branch),
            Extra::Terminal(node) => reference::Unknown::TerminalFlow(*node),
            Extra::Integral(id, _) => reference::Unknown::Integral(*id),
            _ => return None,
        }))
    }

    fn add(&mut self, row: Option<usize>, dual: &Dual, is_charge: bool, sign: f64) {
        let Some(row) = row else { return };
        self.sums.add(row, None, is_charge, sign * dual.value);
        for (index, slope) in dual.slopes.iter().enumerate().filter(|(_, slope)| **slope != 0.0) {
            if let Some(column) = self.column(index) {
                self.sums.add(row, Some(column), is_charge, sign * slope);
            }
        }
    }

    /// The value of an unknown as a number with derivatives.
    fn unknown(&self, unknown: reference::Unknown) -> Dual {
        let at = self.device.unknown(unknown);
        let mut slopes = vec![0.0; self.point.values.len()];
        slopes[at] = 1.0;
        Dual { value: self.point.values[at], slopes }
    }

    fn all(&mut self, outcome: &Outcome) {
        for index in 0..self.module.branches.len() {
            let id = BranchId::new(index);
            let branch = &self.module.branches[index];
            let ends = [self.node(branch.high), self.node(branch.low)];
            let drive = outcome.drive(id);
            let flow = self.unknown(reference::Unknown::Flow(id));
            if let Some(row) = extra(self.variant, Extra::Flow(id)) {
                self.add(ends[0], &flow, false, 1.0);
                self.add(ends[1], &flow, false, -1.0);
                self.equation(row, id, outcome);
            } else if let Some(drive) = drive.filter(|drive| !drive.is_potential) {
                for (end, sign) in ends.into_iter().zip([1.0, -1.0]) {
                    self.add(end, &drive.value.still, false, sign);
                    if let Some(charge) = &drive.value.charge {
                        self.add(end, charge, true, sign);
                    }
                }
            }
        }
        for integral in &outcome.integrals {
            let row = extra(self.variant, Extra::Integral(integral.expr, 0));
            self.add(row, &integral.slope, false, -1.0);
            let value = self.unknown(reference::Unknown::Integral(integral.expr));
            self.add(row, &value, true, 1.0);
        }
    }

    fn equation(&mut self, row: usize, id: BranchId, outcome: &Outcome) {
        let branch = &self.module.branches[id.index()];
        let flow = self.unknown(reference::Unknown::Flow(id));
        let row = Some(row);
        let drive = outcome.drive(id);
        if drive.is_some_and(|drive| drive.is_potential) {
            for (end, sign) in [(branch.high, 1.0), (branch.low, -1.0)] {
                if let Some(node) = end {
                    let potential = self.unknown(reference::Unknown::Potential(node));
                    self.add(row, &potential, false, sign);
                }
            }
        } else {
            self.add(row, &flow, false, 1.0);
        }
        if let Some(drive) = drive {
            self.add(row, &drive.value.still, false, -1.0);
            if let Some(charge) = &drive.value.charge {
                self.add(row, charge, true, -1.0);
            }
        }
    }
}

/// Fills in what the circuit provides, and runs a program.
fn run(program: &Program, variant: &Variant, table: &[f64], point: &Point, x: &[f64]) -> Vec<f64> {
    const LANES: usize = 4;
    let fixed: Vec<[f64; LANES]> = table.iter().map(|value| [*value; LANES]).collect();
    let mut registers = Registers::<LANES>::default();
    let sources = program.inputs.clone();
    for (input, source) in registers.inputs(program).iter_mut().zip(sources) {
        *input = [match source {
            Source::Axis(axis) => {
                let [high, low] =
                    variant.axes[axis as usize].map(|end| end.map_or(0.0, |end| x[end]));
                high - low
            }
            // Nothing moves, and what is remembered has not changed from zero.
            Source::Moving | Source::Memory(_) => 0.0,
            Source::Last(_) | Source::Limiting | Source::First | Source::Starting => 0.0,
            Source::Time => point.time,
            Source::Gmin => GMIN,
            Source::Ramp | Source::Begin => 1.0,
            Source::Analysis(index) => {
                f64::from(u8::from(point.analyses.contains(&ANALYSES[index as usize])))
            }
        }; LANES];
    }
    program.run(&mut registers, &fixed, true);
    let count = program.count();
    (0..count).map(|index| program.result(&registers, &fixed, index)[LANES - 1]).collect()
}

fn fixed_numbers(point: &Point) -> [f64; FIXED] {
    [point.temperature, point.multiplier, 27.0, 1e-3, 1e-6, 1e-12]
}

/// Compares one point. Returns the largest difference to the reference, relative to what
/// is summed, and the [error of the slopes](slope_error).
fn compare(
    module: &Module,
    device: &Device<'_>,
    given: &Given,
    dice: &mut Dice,
) -> Option<[f64; 2]> {
    let mut point = device.point();
    point.temperature = dice.between(240.0, 400.0);
    point.analyses = vec![Analysis::Transient];
    point.settings = vec![
        ("gmin".to_owned(), Value::Real(GMIN)),
        ("tnom".to_owned(), Value::Real(27.0)),
        ("scale".to_owned(), Value::Real(1.0)),
        ("shrink".to_owned(), Value::Real(0.0)),
        ("iniLim".to_owned(), Value::Integer(0)),
        ("epsmin".to_owned(), Value::Real(1e-28)),
    ];
    let subject = given.subject(fixed_numbers(&point), module.terminals, LARGEST);
    let variant = Variant::new(module, &subject);
    let largest = if dice.next() < 0.3 { 0.1 } else { 1.5 };
    for value in &mut point.values {
        *value = dice.between(-largest, largest);
    }
    let outcome = device.evaluate(&point);
    let variant = match (variant, &outcome) {
        (Ok(variant), _) => variant,
        (Err(_), Err(_)) => return None,
        (Err(problem), Ok(_)) => panic!("{}: {}", module.name, problem.message),
    };
    // The reference has no unknown for the noise of a source or for a derivative by time.
    let is_known = |extra: &Extra| matches!(extra, Extra::Flow(_) | Extra::Integral(..));
    if !variant.structure.extras.iter().all(is_known) {
        return None;
    }
    // Nodes that are one have one potential.
    let mut potential = Vec::new();
    for (index, _) in module.nodes.iter().enumerate() {
        potential.push(match variant.structure.roots[index] {
            Some(root) => point.values[root.index()],
            None => 0.0,
        });
    }
    point.values[..potential.len()].copy_from_slice(&potential);
    let outcome = device.evaluate(&point).ok()?;
    if outcome.is_finished {
        return None;
    }
    let mut judge =
        Judge { module, device, variant: &variant, point: &point, sums: Sums::default() };
    judge.all(&outcome);
    let x: Vec<f64> = variant
        .unknowns
        .iter()
        .map(|unknown| match unknown {
            Unknown::Node(node) => point.values[node.index()],
            Unknown::Extra(extra) => {
                let at = judge.reference(&variant.structure.extras[*extra as usize]);
                at.map_or(0.0, |at| point.values[at])
            }
        })
        .collect();
    let sums = judge.sums;
    // The programs leave out a product with a fixed zero. The reference does not, and has no
    // number if the other factor is none, as in a transistor without a channel.
    if sums.parts.values().any(|[value, _]| value.is_nan()) {
        return None;
    }
    let table = variant.table(&subject).unwrap();
    assert!(variant.refused(&table).is_none());
    let at = |x: &[f64]| run(&variant.main, &variant, &table, &point, x);
    let results = at(&x);
    let slope = slope_error(&variant, &at, &x, dice);
    Some([difference(module, &variant, &sums, &results), slope])
}

/// Compares the derivatives with the difference between two points close by, in a direction
/// at random. Returns the largest difference, relative to the terms of the equation.
fn slope_error(
    variant: &Variant,
    at: &dyn Fn(&[f64]) -> Vec<f64>,
    x: &[f64],
    dice: &mut Dice,
) -> f64 {
    const STEP: f64 = 1e-5;
    let order = &variant.order;
    let direction: Vec<f64> = x.iter().map(|_| dice.between(-1.0, 1.0)).collect();
    let moved = |by: f64| -> Vec<f64> {
        at(&x.iter().zip(&direction).map(|(x, along)| x + by * along).collect::<Vec<_>>())
    };
    let (middle, before, after) = (at(x), moved(-STEP), moved(STEP));
    let slopes = order.f.len();
    let charges = slopes + order.g.len() + 2 * order.limits + usize::from(order.has_unsettled);
    let parts =
        [(0, &order.f, slopes, &order.g), (charges, &order.q, charges + order.q.len(), &order.c)];
    let mut worst = 0.0;
    for (first, rows, slopes, entries) in parts {
        for (index, row) in rows.iter().enumerate() {
            let [mut sum, mut size] = [0.0, 0.0];
            for (entry, slope) in entries.iter().zip(&middle[slopes..]) {
                let (of, column) = variant.pattern[variant.entries[*entry]];
                if of == *row {
                    sum += slope * direction[column];
                    size += (slope * direction[column]).abs();
                }
            }
            let value = first + index;
            let measured = (after[value] - before[value]) / (2.0 * STEP);
            // The last digits of the values limit what a difference can tell.
            let rounding = 1e-15 * middle[value].abs().max(1e-12) / STEP;
            let error = (measured - sum).abs() / (size + 1e6 * rounding + 1e-20);
            worst = f64::max(worst, error);
        }
    }
    worst
}

fn difference(module: &Module, variant: &Variant, sums: &Sums, results: &[f64]) -> f64 {
    let mut found: BTreeMap<(usize, Option<usize>, bool), f64> = BTreeMap::new();
    let order = &variant.order;
    let mut results = results.iter().copied();
    let mut take = || results.next().unwrap();
    for row in &order.f {
        found.insert((*row, None, false), take());
    }
    for entry in &order.g {
        let (row, column) = variant.pattern[variant.entries[*entry]];
        found.insert((row, Some(column), false), take());
    }
    (0..order.limits * 2 + usize::from(order.has_unsettled)).for_each(|_| {
        take();
    });
    for row in &order.q {
        found.insert((*row, None, true), take());
    }
    for entry in &order.c {
        let (row, column) = variant.pattern[variant.entries[*entry]];
        found.insert((row, Some(column), true), take());
    }
    let mut worst = 0.0;
    let keys = found.keys().chain(sums.parts.keys());
    for key in keys {
        let value = found.get(key).copied().unwrap_or(0.0);
        let [expected, size] = sums.parts.get(key).copied().unwrap_or_default();
        let error = (value - expected).abs();
        if error == 0.0 || (value.is_nan() && expected.is_nan()) {
            continue;
        }
        // Terms of a derivative may cancel within the model as well.
        let row = sums.parts.iter().filter(|(other, _)| {
            (other.0, other.1.is_some(), other.2) == (key.0, key.1.is_some(), key.2)
        });
        let row = row.fold(0.0, |sum, (_, part)| sum + part[1]);
        let relative = error / (size + 1e-6 * row + if key.2 { 1e-20 } else { 1e-9 });
        if relative.is_nan() || relative > 1e-6 {
            let row = variant.unknowns[key.0];
            eprintln!(
                "{}: {row:?} by {:?}: {value:e}, not {expected:e}",
                module.name,
                key.1.map(|column| variant.unknowns[column])
            );
        }
        worst = if relative.is_nan() { f64::INFINITY } else { f64::max(worst, relative) };
    }
    worst
}

/// Changes some parameters at random.
fn random_card(module: &Module, dice: &mut Dice, share: f64) -> Vec<(ParameterId, Value)> {
    let mut card = Vec::new();
    for (index, parameter) in module.parameters.iter().enumerate() {
        let is_open = !parameter.is_local && parameter.elements.is_none();
        if !is_open || parameter.value_type == Type::Text || dice.next() > share {
            continue;
        }
        let value = match (&module.expr(parameter.defaults[0]).kind, parameter.value_type) {
            (ExprKind::Real(value), Type::Real) => Value::Real(value * dice.between(0.8, 1.25)),
            (_, Type::Integer) => match choices(module, parameter) {
                Some((low, high)) => {
                    Value::Integer(dice.between(low, high + 1.0).floor().min(high) as i32)
                }
                None => continue,
            },
            _ => continue,
        };
        card.push((ParameterId::new(index), value));
    }
    card
}

/// The least and greatest value of a parameter that only has a few.
fn choices(module: &Module, parameter: &Parameter) -> Option<(f64, f64)> {
    let AllowedSet::Interval { low: Some(low), high: Some(high) } = &parameter.allowed.first()?.set
    else {
        return None;
    };
    let number = |id| match &module.expr(id).kind {
        ExprKind::Integer(value) => Some(f64::from(*value)),
        _ => None,
    };
    let (low, high) = (number(low.value)?, number(high.value)?);
    (high - low < 10.0).then_some((low, high))
}

/// Compares a module with many cards at many points. Returns the number of points, the
/// largest difference, and how many points have slopes that are 1e-4 or more from the
/// measured ones. A few have: a model may have a kink or a very sharp bend there.
fn compare_module(module: &Module, cards: usize) -> (usize, f64, usize) {
    let mut dice = Dice(7);
    let (mut count, mut worst, mut bent) = (0, 0.0_f64, 0);
    for round in 0..cards {
        let share = [0.0, 0.1, 0.4][round % 3];
        let card = random_card(module, &mut dice, share);
        let named: Vec<(&str, Value)> = card
            .iter()
            .map(|(id, value)| (module.parameters[id.index()].name.as_str(), value.clone()))
            .collect();
        let Ok(device) = Device::new(module, &named) else { continue };
        let mut given = Given::new(module);
        for (id, value) in &card {
            let number = match value {
                Value::Real(value) => *value,
                Value::Integer(value) => f64::from(*value),
                Value::Text(_) => continue,
            };
            given.set(module, *id, &[number]);
        }
        for _ in 0..3 {
            if let Some([error, slope]) = compare(module, &device, &given, &mut dice) {
                assert!(error < 1e-6, "{} with {named:?}: {error:e}", module.name);
                worst = worst.max(error);
                count += 1;
                bent += usize::from(slope > 1e-4);
            }
        }
    }
    (count, worst, bent)
}

#[test]
fn small_models_agree_with_the_reference_and_with_differences() {
    let parts = include_str!("../../../ohmic-session/tests/verilog/parts.va");
    let mos = include_str!("../../../ohmic-session/tests/verilog/mos.va");
    for text in [parts, mos] {
        let library = compile("own.va", text, &crate::NoFiles, &Options::default()).unwrap();
        for module in &library.modules {
            let (count, worst, bent) = compare_module(module, 30);
            eprintln!("{}: {count} points, {worst:.1e}, {bent} bent", module.name);
            assert!(count >= 60, "{}: only {count} points", module.name);
            assert!(bent <= count / 20, "{}: {bent} of {count} slopes differ", module.name);
        }
    }
}

#[test]
fn published_models_agree_with_the_reference() {
    let Some(folder) = std::env::var_os("OHMIC_VERILOGA_MODELS") else {
        eprintln!("skipped: OHMIC_VERILOGA_MODELS names no folder with models");
        return;
    };
    let mut paths = Vec::new();
    coverage::models(Path::new(&folder), &mut paths);
    for path in paths {
        let text = coverage::read(&path).unwrap();
        let name = path.display().to_string();
        let library = compile(&name, &text, &coverage::Folder, &Options::default()).unwrap();
        for module in &library.modules {
            let (count, worst, bent) = compare_module(module, 30);
            eprintln!("{}: {count} points, {worst:.1e}, {bent} bent", module.name);
            assert!(bent <= count / 10, "{}: {bent} of {count} slopes differ", module.name);
        }
    }
}
