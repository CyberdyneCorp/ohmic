//! All elements of a circuit with one module as their model.

use std::collections::HashMap;
use std::sync::Arc;

use num_complex::Complex64;
use ohmic_base::{MatrixSlot, SimResult, Unknown as Place};
use ohmic_device::outside::Allowance;
use ohmic_device::{
    DeviceBatch, ElementSpec, EvalContext, Layout, NoiseSource, Options, ParamValue, Recall,
    Remark, RemarkKind, Stamps, Tunable,
};
use ohmic_models::kit::{CELSIUS, device_error};

use super::Variant;
use super::instance::Instance;
use super::lanes::{Group, Purpose};
use super::model::{Card, Model};
use super::names::Named;
use super::recall::Recorder;
use super::variant::Occasion;
use crate::form::{Multiplicity, PrintKind, Spectrum};
use crate::graph::Shape;
use crate::trace::{Unknown, write};

/// A limited value within this distance is the value itself, in volts or relative to it.
const SAME: f64 = 1e-12;

/// The devices, sorted into groups with the same programs.
#[derive(Clone, Debug)]
pub(crate) struct ModelBatch {
    model: Arc<Model>,
    pub(super) options: Options,
    pub(super) instances: Vec<Instance>,
    pub(super) groups: Vec<Group>,
}

/// A device with its variant and its table of fixed numbers.
type Prepared = (Arc<Variant>, Vec<f64>);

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
        let mut prepared = Vec::new();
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
            instances.push(instance);
            prepared.push((variant, table));
        }
        let groups = group(prepared);
        Ok(Self { model, options: options.clone(), instances, groups })
    }

    /// Runs a program of every group for all devices, or for one.
    pub(super) fn run(
        &self,
        only: Option<usize>,
        (cx, purpose): (&EvalContext<'_>, Purpose),
        choose: impl Fn(&Variant) -> &crate::program::Program,
        mut take: impl FnMut(&Variant, &Instance, &dyn Fn(usize) -> f64),
    ) {
        for group in &self.groups {
            let program = choose(&group.variant);
            group.run(program, (&self.instances, only), (cx, purpose), &mut |index, read| {
                take(&group.variant, &self.instances[index], read);
            });
        }
    }

    fn evaluate(&self, only: Option<usize>, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let limits = !(cx.from_initial_conditions || cx.small_signal);
        let purpose = Purpose { limits, ..Purpose::default() };
        self.run(
            only,
            (cx, purpose),
            |variant| if cx.at_rest { &variant.resting } else { &variant.main },
            |variant, instance, read| stamp(variant, instance, cx, read, out),
        );
    }

    /// Finds the programs and fixed numbers of all devices again.
    fn prepare(&mut self, options: &Options) -> SimResult<()> {
        let (model, mut left) = (&self.model, self.model.largest);
        let instances = self.instances.iter_mut();
        let prepared = instances.map(|instance| instance.setup(model, options, &mut left));
        self.groups = group(prepared.collect::<SimResult<_>>()?);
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
            let instances = (&self.instances[..], None);
            group.run(&plan.program, instances, (cx, Purpose::default()), &mut |index, read| {
                for past in &plan.pasts {
                    visit(&self.instances[index], past.entry, read(past.delay));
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
            None,
            (cx, purpose),
            |variant| &variant.noise,
            |variant, instance, read| {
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
        let group = self.groups.iter().find(|group| group.has(index))?;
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
                    Some(index),
                    (cx, Purpose::default()),
                    |variant| &variant.outputs,
                    |_, _, read| value = Some(read(place)),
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

/// The devices of a group, by position.
type Members = Vec<(usize, Vec<f64>)>;

/// Sorts devices by their variant.
fn group(prepared: Vec<Prepared>) -> Vec<Group> {
    let mut sorted: Vec<(Arc<Variant>, Members)> = Vec::new();
    for (index, (variant, table)) in prepared.into_iter().enumerate() {
        match sorted.iter_mut().find(|(known, _)| Arc::ptr_eq(known, &variant)) {
            Some((_, devices)) => devices.push((index, table)),
            None => sorted.push((variant, vec![(index, table)])),
        }
    }
    sorted.into_iter().map(|(variant, devices)| Group::new(variant, &devices)).collect()
}

/// Adds the results of the main program for one device.
fn stamp(
    variant: &Variant,
    instance: &Instance,
    cx: &EvalContext<'_>,
    read: &dyn Fn(usize) -> f64,
    out: &mut Stamps<'_>,
) {
    let m = instance.multiplier();
    let scale =
        |row: usize| if matches!(variant.unknowns[row], Unknown::Node(_)) { m } else { 1.0 };
    let order = &variant.order;
    let mut results = (0..).map(read);
    let mut next = || results.next().unwrap_or(f64::NAN);
    let entry = |at: usize| {
        let place = variant.entries[at];
        (instance.slots[place], scale(variant.pattern[place].0))
    };
    for &row in &order.f {
        out.add_f(instance.places[row], scale(row) * next());
    }
    for &at in &order.g {
        let (slot, scale) = entry(at);
        out.add_g(slot, scale * next());
    }
    for state in instance.states.iter().take(order.limits) {
        let (plain, limited) = (next(), next());
        out.limited |= (plain - limited).abs() > SAME * plain.abs().max(1.0);
        out.save(*state, limited);
    }
    if order.has_unsettled {
        out.limited |= next() != 0.0;
    }
    if cx.at_rest {
        return;
    }
    for &row in &order.q {
        out.add_q(instance.places[row], scale(row) * next());
    }
    for &at in &order.c {
        let (slot, scale) = entry(at);
        out.add_c(slot, scale * next());
    }
    for (slot, slopes) in instance.charges.iter().zip(&order.stored) {
        let charge = m * next();
        let slopes: Vec<f64> = (0..*slopes).map(|_| m * next()).collect();
        out.store(*slot, charge, &slopes);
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
    read: &dyn Fn(usize) -> f64,
    out: &mut Vec<Remark>,
) {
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
        let prepared =
            alone.setup(&self.model, &self.options, &mut self.model.largest.clone()).ok()?;
        Some(Box::new(Self {
            model: Arc::clone(&self.model),
            options: self.options.clone(),
            instances: vec![alone],
            groups: group(vec![prepared]),
        }))
    }

    fn remarks(&self, cx: &EvalContext<'_>, is_first: bool, out: &mut Vec<Remark>) {
        let purpose = Purpose { is_first, ..Purpose::default() };
        let mut found: Vec<Remark> = Vec::new();
        self.run(
            None,
            (cx, purpose),
            |variant| &variant.events,
            |variant, instance, read| {
                remarks(&variant.occasions, instance, read, &mut found);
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
