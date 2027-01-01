//! All elements of a circuit with one module as their model.

use std::collections::HashMap;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, Unknown as Place};
use ohmic_device::outside::Allowance;
use ohmic_device::{
    DeviceBatch, ElementSpec, EvalContext, Layout, NoiseSource, Options, ParamValue, Recall,
    Record, Remark, RemarkKind, Sink, Stamps, Tunable,
};
use ohmic_models::kit::{CELSIUS, device_error};

use super::Variant;
use super::instance::Instance;
use super::lanes::{Group, LANES, Member, Purpose, Sorter};
use super::model::{Card, Model};
use super::names::Named;
use super::recall::Recorder;
use super::variant::Occasion;
use crate::form::{Multiplicity, PrintKind, Spectrum};
use crate::graph::Shape;
use crate::trace::write;

/// A limited value within this distance is the value itself, in volts or relative to it.
const SAME: f64 = 1e-12;

/// A device takes half a microsecond or more if its program has so many calculations.
const SLOW: usize = 1000;

/// The devices, sorted into groups with the same programs.
#[derive(Clone, Debug)]
pub(crate) struct ModelBatch {
    model: Arc<Model>,
    pub(super) options: Options,
    pub(super) instances: Vec<Instance>,
    pub(super) groups: Vec<Group>,
}

impl ModelBatch {
    /// Builds elements with this model.
    pub(crate) fn new(
        model: Arc<Model>,
        elements: &[&ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
        allowance: &mut Allowance,
    ) -> SimResult<Self> {
        let mut cards: Vec<(*const ohmic_device::ModelCard, Arc<Card>)> = Vec::new();
        let mut instances = Vec::new();
        let mut sorter = Sorter::default();
        for spec in elements {
            allowance.cancel.check()?;
            let Some(written) = &spec.model else {
                return Err(device_error(&spec.name, "this element needs a model"));
            };
            let known = cards.iter().find(|(known, _)| *known == Arc::as_ptr(written));
            let card = match known {
                Some((_, card)) => Arc::clone(card),
                None => {
                    let card = model.card(written).map(Arc::new).map_err(|message| {
                        device_error(&spec.name, format!("model `{}`: {message}", written.name))
                    })?;
                    cards.push((Arc::as_ptr(written), Arc::clone(&card)));
                    card
                }
            };
            let mut instance = Instance::new(&model, card, spec)?;
            let (variant, table) = instance.setup(&model, options, &mut allowance.values)?;
            instance.connect(&model, &variant, &spec.terminals, layout);
            sorter.add(instances.len(), variant, table);
            instances.push(instance);
        }
        Ok(Self { model, options: options.clone(), instances, groups: sorter.groups() })
    }

    /// Runs a program of every group for some of its members.
    pub(super) fn run(
        &self,
        members: impl Fn(&Group) -> &[Member],
        (cx, purpose): (&EvalContext<'_>, Purpose),
        choose: impl Fn(&Variant) -> &crate::program::Program,
        mut take: impl FnMut(&Variant, &Instance, &mut [f64]),
    ) {
        for group in &self.groups {
            let devices = (&self.instances[..], members(group));
            let program = choose(&group.variant);
            group.run(program, devices, (cx, purpose), &mut |index, results| {
                take(&group.variant, &self.instances[index], results);
            });
        }
    }

    fn evaluate(&self, only: Option<usize>, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.run(
            |group| only.map_or(&group.by_table, |device| group.only(device)),
            (cx, Purpose::of_equations(cx)),
            |variant| variant.equations(cx),
            |variant, instance, results| stamp(variant, instance, cx.at_rest, results, out),
        );
    }

    /// Finds the programs and fixed numbers of all devices again.
    fn prepare(&mut self, options: &Options) -> SimResult<()> {
        let (model, mut left) = (&self.model, self.model.largest);
        let mut sorter = Sorter::default();
        for (index, instance) in self.instances.iter_mut().enumerate() {
            let (variant, table) = instance.setup(model, options, &mut left)?;
            sorter.add(index, variant, table);
        }
        self.groups = sorter.groups();
        Ok(())
    }

    /// Calls `visit` for each `absdelay`, with the place of its derivative and the delay.
    fn each_delay<'a>(
        &'a self,
        cx: &EvalContext<'_>,
        visit: &mut dyn FnMut(&'a Instance, usize, f64),
    ) {
        for group in &self.groups {
            let Some(plan) = &group.variant.memory else { continue };
            if plan.pasts.is_empty() {
                continue;
            }
            let devices = (&self.instances[..], &group.members[..]);
            group.run(&plan.program, devices, (cx, Purpose::default()), &mut |index, results| {
                for past in &plan.pasts {
                    visit(&self.instances[index], past.entry, results[past.delay]);
                }
            });
        }
    }

    fn find(&self, instance: &str) -> Option<usize> {
        self.instances.iter().position(|known| known.name == instance)
    }

    /// Lists the noise sources. Those with a table have their density at `frequency`,
    /// and only those are listed if there is one.
    fn add_noise(&self, cx: &EvalContext<'_>, frequency: Option<f64>, out: &mut Vec<NoiseSource>) {
        let purpose = Purpose { is_noise: true, ..Purpose::default() };
        let module = self.model.module();
        self.run(
            |group| &group.members,
            (cx, purpose),
            |variant| &variant.noise,
            |variant, instance, results| {
                let read = |index: usize| results[index];
                let mut next = 0;
                for part in &variant.noise_parts {
                    let (factor, first) = (read(next), next + 1);
                    next = first + part.values;
                    let source = &module.noise[part.source.index()];
                    let is_table = matches!(source.spectrum, Spectrum::Table { .. });
                    if is_table != frequency.is_some() {
                        continue;
                    }
                    let power = |power: f64| if factor == 0.0 { 0.0 } else { factor * power };
                    let (white, flicker, exponent) = match &source.spectrum {
                        Spectrum::White { .. } => (power(read(first)), 0.0, 1.0),
                        Spectrum::Flicker { .. } => (0.0, power(read(first)), read(first + 1)),
                        Spectrum::Table { is_logarithmic, .. } => {
                            let values: Vec<f64> = (first..next).map(read).collect();
                            let density =
                                interpolate(&values, frequency.unwrap_or(1.0), *is_logarithmic);
                            (power(density), 0.0, 1.0)
                        }
                    };
                    let m = instance.multiplier();
                    // The unknown of an equation is that of one of the parallel devices, whose
                    // sources are independent of each other.
                    let scale = if part.is_extra { 1.0 / m } else { m };
                    let ends =
                        part.ends.map(|end| end.map_or(Place::GROUND, |end| instance.places[end]));
                    // Flicker noise turns with the current, whose direction is that of the
                    // voltage in a channel or junction. Some models, such as PSP, say so
                    // by a negative power.
                    let is_reversed = flicker < 0.0
                        || (flicker > 0.0 && !part.is_extra && cx.across(ends[0], ends[1]) < 0.0);
                    let [from, to] = if is_reversed { [ends[1], ends[0]] } else { ends };
                    let label = source.name.as_ref().map_or_else(
                        || format!("noise{}", part.source.index() + 1),
                        |name| name.to_lowercase(),
                    );
                    out.push(NoiseSource {
                        name: format!("{}.{label}", instance.name),
                        from,
                        to,
                        white: white.abs() * scale,
                        flicker: flicker.abs() * scale,
                        exponent,
                        induced: None,
                    });
                }
            },
        );
    }

    /// The value of a parameter or output variable.
    fn read(&self, index: usize, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let instance = &self.instances[index];
        let group = self.groups.iter().find(|group| group.find(index).is_some())?;
        match self.model.names.find_at_element(name).ok()? {
            Some(Named::Parameter(id)) => {
                let places = &group.variant.parameters[id.index()];
                // A list or text is no number.
                let [place] = places[..] else { return None };
                group.number(index, place)
            }
            Some(Named::Multiplier) => Some(instance.multiplier()),
            Some(Named::Output(id)) => {
                let place = group.variant.output_names.iter().position(|known| *known == id)?;
                if group.variant.recalling[place] {
                    // Nobody has written down what the device remembered at that point.
                    return None;
                }
                let mut value = None;
                self.run(
                    |group| group.only(index),
                    (cx, Purpose::default()),
                    |variant| &variant.outputs,
                    |_, _, results| value = Some(results[place]),
                );
                let m = instance.multiplier();
                Some(match self.model.module().variables[id.index()].multiplicity {
                    Multiplicity::None => value?,
                    Multiplicity::Multiply => value? * m,
                    Multiplicity::Divide => value? / m,
                })
            }
            None if name == "temp" => Some(instance.kelvin(&self.options) - CELSIUS),
            None => None,
        }
    }
}

/// Adds the results of the main program for one device. Those of its charges are scaled in place.
fn stamp(
    variant: &Variant,
    instance: &Instance,
    at_rest: bool,
    results: &mut [f64],
    out: &mut impl Sink,
) {
    let m = instance.multiplier();
    let order = &variant.order;
    let mut rest = results;
    let mut take = |count: usize| {
        let (these, others) = std::mem::take(&mut rest).split_at_mut(count);
        rest = others;
        these
    };
    let row = |row: &usize| (instance.places[*row], if variant.is_node(*row) { m } else { 1.0 });
    let entry = |at: &usize| {
        let (place, is_node) = variant.entries[*at];
        (instance.slots[place], if is_node { m } else { 1.0 })
    };
    for ((row, scale), value) in order.f.iter().map(row).zip(take(order.f.len())) {
        out.add_f(row, scale * *value);
    }
    for ((slot, scale), value) in order.g.iter().map(entry).zip(take(order.g.len())) {
        out.add_g(slot, scale * *value);
    }
    let limits = take(2 * order.limits).as_chunks::<2>().0;
    for (state, [plain, limited]) in instance.states.iter().zip(limits) {
        out.limit((plain - limited).abs() > SAME * plain.abs().max(1.0));
        out.save(*state, *limited);
    }
    out.limit(take(usize::from(order.has_unsettled)).iter().any(|value| *value != 0.0));
    if at_rest {
        return;
    }
    for ((row, scale), value) in order.q.iter().map(row).zip(take(order.q.len())) {
        out.add_q(row, scale * *value);
    }
    for ((slot, scale), value) in order.c.iter().map(entry).zip(take(order.c.len())) {
        out.add_c(slot, scale * *value);
    }
    for (slot, slopes) in instance.charges.iter().zip(&order.stored) {
        let values = take(1 + slopes);
        values.iter_mut().for_each(|value| *value *= m);
        out.store(*slot, values[0], &values[1..]);
    }
}

/// The density between points of frequency and power.
fn interpolate(points: &[f64], frequency: f64, is_logarithmic: bool) -> f64 {
    let mut points: Vec<(f64, f64)> =
        points.as_chunks::<2>().0.iter().map(|pair| (pair[0], pair[1])).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let after = points.partition_point(|(at, _)| *at <= frequency);
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return 0.0 };
    if after == 0 {
        return first.1;
    }
    if after == points.len() {
        return last.1;
    }
    let ((f0, p0), (f1, p1)) = (points[after - 1], points[after]);
    if is_logarithmic && f0 > 0.0 && p0 > 0.0 && p1 > 0.0 {
        let share = (frequency / f0).ln() / (f1 / f0).ln();
        return p0 * (p1 / p0).powf(share);
    }
    p0 + (p1 - p0) * (frequency - f0) / (f1 - f0)
}

/// What a device says on some occasions, from the results of their program.
pub(super) fn remarks(
    occasions: &[(usize, Occasion)],
    instance: &Instance,
    results: &[f64],
    out: &mut Vec<Remark>,
) {
    let read = |index: usize| results[index];
    let mut longest: Option<f64> = None;
    for (number, (condition, occasion)) in occasions.iter().enumerate() {
        if read(*condition) == 0.0 {
            continue;
        }
        let kind = match occasion {
            Occasion::Finish => RemarkKind::Finish,
            Occasion::Turn => RemarkKind::Turn(number),
            Occasion::BoundStep(place) => {
                let step = read(*place);
                longest = Some(longest.map_or(step, |longest| longest.min(step)));
                continue;
            }
            Occasion::Print(kind, parts) => {
                let text = write(parts, &instance.name, |place| Some(read(*place)));
                let text = text.unwrap_or_default();
                match kind {
                    PrintKind::Strobe | PrintKind::Debug | PrintKind::Info => {
                        RemarkKind::Text(text)
                    }
                    PrintKind::Write => RemarkKind::Text(text),
                    PrintKind::Monitor => RemarkKind::Change(number, text),
                    PrintKind::Warning => RemarkKind::Warning(text),
                    PrintKind::Error => RemarkKind::Failure(text),
                    PrintKind::Fatal => RemarkKind::Error(text),
                }
            }
        };
        out.push(Remark { instance: instance.name.clone(), kind });
    }
    if let Some(step) = longest {
        let kind = RemarkKind::LongestStep(step);
        out.push(Remark { instance: instance.name.clone(), kind });
    }
}

impl DeviceBatch for ModelBatch {
    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        if self.options == *options {
            return Ok(());
        }
        self.prepare(options)?;
        self.options = options.clone();
        Ok(())
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.evaluate(None, cx, out);
    }

    fn slow_devices(&self) -> usize {
        let is_slow = |group: &Group| group.variant.main.calculations() >= SLOW;
        if self.groups.iter().all(is_slow) { self.instances.len() } else { 0 }
    }

    /// The devices count in the order of [`Group::by_table`], in which [`eval`](Self::eval) adds them.
    fn record(&self, index: usize, cx: &EvalContext<'_>, record: &mut Record) {
        self.record_some(&mut [(index, record)], cx);
    }

    fn at_once(&self) -> usize {
        LANES
    }

    fn record_some(&self, devices: &mut [(usize, &mut Record)], cx: &EvalContext<'_>) {
        let mut rest = devices;
        let mut first = 0;
        for group in &self.groups {
            let end = first + group.members.len();
            let count = rest.iter().take_while(|(index, _)| (first..end).contains(index)).count();
            let (own, others) = rest.split_at_mut(count);
            rest = others;
            let members: Vec<_> = own.iter().map(|(at, _)| group.by_table[at - first]).collect();
            first = end;
            let variant = &*group.variant;
            let mut records = own.iter_mut();
            group.run(
                variant.equations(cx),
                (&self.instances, &members),
                (cx, Purpose::of_equations(cx)),
                &mut |index, results| {
                    if let Some((_, record)) = records.next() {
                        stamp(variant, &self.instances[index], cx.at_rest, results, *record);
                    }
                },
            );
        }
    }

    fn can_rest(&self) -> bool {
        self.groups.iter().all(|group| group.variant.can_rest)
    }

    fn recall(&self) -> Option<Box<dyn Recall>> {
        Recorder::new(self).map(|recorder| Box::new(recorder) as _)
    }

    /// A delay turns the phase of what goes through it.
    fn dispersion(&self, cx: &EvalContext<'_>, omega: f64, out: &mut Vec<(MatrixSlot, Complex64)>) {
        self.each_delay(cx, &mut |instance, entry, delay| {
            let factor = Complex64::from_polar(1.0, -omega * delay);
            out.push((instance.slots[entry], Complex64::ONE - factor));
        });
    }

    fn dispersive(&self, cx: &EvalContext<'_>) -> Option<&str> {
        let mut found = None;
        self.each_delay(cx, &mut |instance, _, delay| {
            if delay != 0.0 {
                found.get_or_insert(instance.name.as_str());
            }
        });
        found
    }

    fn is_linear(&self) -> bool {
        self.groups.iter().all(|group| group.variant.shape <= Shape::Linear)
    }

    fn is_proportional(&self) -> bool {
        self.groups.iter().all(|group| group.variant.shape <= Shape::Proportional)
    }

    /// So it is without `$limit` in the model.
    fn is_unlimited(&self) -> bool {
        let is_unlimited =
            |variant: &Variant| variant.shape == Shape::Curved && variant.order.limits == 0;
        self.groups.iter().any(|group| is_unlimited(&group.variant))
    }

    /// Any model may be a controlled source.
    fn eval_controlled(
        &self,
        cx: &EvalContext<'_>,
        out: &mut Stamps<'_>,
        take: &mut dyn FnMut(Vec<MatrixSlot>, &mut Stamps<'_>),
    ) -> bool {
        for (index, instance) in self.instances.iter().enumerate() {
            self.evaluate(Some(index), cx, out);
            take(instance.slots.clone(), out);
        }
        true
    }

    /// The language has `ac_stim` for this, which the compiler refuses.
    fn ac_excitation(&self, _rhs: &mut [Complex64]) {}

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        self.add_noise(cx, None, out);
    }

    fn noise_at(&self, cx: &EvalContext<'_>, frequency: f64, out: &mut Vec<NoiseSource>) {
        self.add_noise(cx, Some(frequency), out);
    }

    fn next_breakpoint(&self, _time: f64) -> Option<f64> {
        None
    }

    fn set_parameter(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool> {
        let Some(index) = self.find(instance) else { return Ok(false) };
        let mut next = self.instances[index].clone();
        let is_known = next
            .assign(&self.model, name, &ParamValue::Number(value))
            .map_err(|message| device_error(instance, message))?;
        if !is_known {
            return Ok(false);
        }
        next.setup(&self.model, &self.options, &mut self.model.largest.clone())?;
        self.instances[index] = next;
        self.prepare(&self.options.clone())?;
        Ok(true)
    }

    fn tunables(&self) -> Vec<(String, Vec<Tunable>)> {
        let listed = self.instances.iter();
        let listed = listed.map(|one| (one.name.clone(), one.tunables(&self.model)));
        listed.filter(|(_, tunables)| !tunables.is_empty()).collect()
    }

    fn isolate(&self, instance: &str) -> Option<Box<dyn DeviceBatch>> {
        let mut alone = self.instances[self.find(instance)?].clone();
        let (variant, table) =
            alone.setup(&self.model, &self.options, &mut self.model.largest.clone()).ok()?;
        let mut sorter = Sorter::default();
        sorter.add(0, variant, table);
        Some(Box::new(Self {
            model: Arc::clone(&self.model),
            options: self.options.clone(),
            instances: vec![alone],
            groups: sorter.groups(),
        }))
    }

    fn remarks(&self, cx: &EvalContext<'_>, is_first: bool, out: &mut Vec<Remark>) {
        let purpose = Purpose { is_first, ..Purpose::default() };
        let mut found: Vec<Remark> = Vec::new();
        self.run(
            |group| &group.members,
            (cx, purpose),
            |variant| &variant.events,
            |variant, instance, results| {
                remarks(&variant.occasions, instance, results, &mut found);
            },
        );
        out.append(&mut found);
    }

    fn has_remarks(&self) -> bool {
        self.groups.iter().any(|group| !group.variant.occasions.is_empty())
    }

    fn query(&self, instance: &str, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        self.read(self.find(instance)?, name, cx)
    }

    /// Goes through the devices once, so that the time grows with their number and not its square.
    fn query_each(
        &self,
        instances: &HashMap<&str, usize>,
        name: &str,
        cx: &EvalContext<'_>,
        take: &mut dyn FnMut(usize, f64),
    ) {
        for (index, instance) in self.instances.iter().enumerate() {
            if let Some(&number) = instances.get(instance.name.as_str())
                && let Some(value) = self.read(index, name, cx)
            {
                take(number, value);
            }
        }
    }

    fn clone_box(&self) -> Box<dyn DeviceBatch> {
        Box::new(self.clone())
    }
}
