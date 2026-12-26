//! All elements that share a model card, as one batch of devices.

use std::sync::{Mutex, MutexGuard, PoisonError};

use num_complex::Complex64;
use ohmic_base::{SimResult, Unknown};
use ohmic_device::{
    DeviceBatch, ElementSpec, EvalContext, Layout, ModelCard, NoiseSource, Options, ParamValue,
    Stamps,
};

use crate::abi::{
    ANALYSIS_AC, ANALYSIS_DC, ANALYSIS_IC, ANALYSIS_NOISE, ANALYSIS_STATIC, ANALYSIS_TRAN,
    CALC_NOISE, CALC_OP, CALC_REACT_JACOBIAN, CALC_REACT_LIM_RHS, CALC_REACT_RESIDUAL,
    CALC_RESIST_JACOBIAN, CALC_RESIST_LIM_RHS, CALC_RESIST_RESIDUAL, ENABLE_LIM, INIT_LIM,
    RETURN_FATAL, RETURN_FINISH, RETURN_LIMITED, RETURN_STOP,
};
use crate::instance::{CELSIUS, Instance};
use crate::messages;
use crate::native::{Matrix, Memory, Module, Point, SimValues, Target};
use crate::noise;
use crate::parameters::{convert, device_error, find};

/// Smallest saturation current of ngspice, which some models ask for.
const EPSMIN: f64 = 1e-28;

/// Everything an evaluation needs.
const CALC_ALL: u32 =
    CALC_RESIST_RESIDUAL | CALC_REACT_RESIDUAL | CALC_RESIST_JACOBIAN | CALC_REACT_JACOBIAN;
/// Limiting, and the corrections that belong to it.
const LIMIT: u32 = ENABLE_LIM | CALC_RESIST_LIM_RHS | CALC_REACT_LIM_RHS;

/// A model card with its elements.
///
/// A module writes results into the data of an instance even when it is only
/// evaluated, so the data sits behind a lock. Threads that run points of a
/// sweep have copies of their own, and a lock that nobody waits for costs
/// little next to an evaluation.
pub(crate) struct OsdiBatch(Mutex<Core>);

#[derive(Clone)]
struct Core {
    module: &'static Module,
    model_name: String,
    model: Memory,
    instances: Vec<Instance>,
    options: Options,
    work: Work,
}

/// Storage that evaluations use again and again.
#[derive(Clone, Default)]
struct Work {
    matrix: Matrix,
    /// Vectors over all unknowns, zero between evaluations.
    static_rhs: Vec<f64>,
    full_rhs: Vec<f64>,
}

impl OsdiBatch {
    /// Builds the elements that use `card`, a model of `module`.
    pub(crate) fn new(
        module: &'static Module,
        card: &ModelCard,
        elements: &[&ElementSpec],
        options: &Options,
        layout: &mut dyn Layout,
    ) -> SimResult<Self> {
        let mut core = Core {
            module,
            model_name: card.name.clone(),
            model: module.model(),
            instances: Vec::with_capacity(elements.len()),
            options: options.clone(),
            work: Work::default(),
        };
        let blame = elements.first().map_or(card.name.as_str(), |spec| spec.name.as_str());
        core.read_card(card).map_err(|message| core.model_error(blame, &message))?;
        core.setup_model(blame)?;
        if module.has_step_bound {
            let name = &module.name;
            messages::warn(format!("`{name}` uses `$bound_step`, which has no effect"));
        }
        let simparams = simparams(options, options.gmin, 1.0, false);
        for spec in elements {
            let model = (&mut core.model, &simparams);
            core.instances.push(Instance::new(module, spec, model, options, layout)?);
        }
        Ok(Self(Mutex::new(core)))
    }

    fn lock(&self) -> MutexGuard<'_, Core> {
        // A thread that panicked cannot leave data that the next evaluation
        // would not overwrite.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn core(&mut self) -> &mut Core {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Core {
    fn model_error(&self, instance: &str, message: &str) -> ohmic_base::SimError {
        device_error(instance, format!("model `{}`: {message}", self.model_name))
    }

    /// Sets the parameters of the card. An instance parameter there is the
    /// default of all elements.
    fn read_card(&mut self, card: &ModelCard) -> Result<(), String> {
        for (name, value) in card.params.iter() {
            let id = find(self.module, name)?
                .filter(|id| *id < self.module.settable)
                .ok_or_else(|| format!("`{}` has no parameter `{name}`", self.module.name))?;
            let value = convert(name, &self.module.parameters[id], value)?;
            self.module
                .set(Target::Model(&mut self.model), id, &value)
                .map_err(|problem| format!("`{name}`: {problem}"))?;
        }
        Ok(())
    }

    fn setup_model(&mut self, blame: &str) -> SimResult<()> {
        let simparams = simparams(&self.options, self.options.gmin, 1.0, false);
        self.module
            .setup_model(&self.model_name, &mut self.model, &simparams)
            .map_err(|message| self.model_error(blame, &message))
    }

    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.options = options.clone();
        let blame = self.instances.first().map_or(String::new(), |first| first.name.clone());
        self.setup_model(&blame)?;
        let simparams = simparams(options, options.gmin, 1.0, false);
        for instance in &mut self.instances {
            instance.setup(self.module, &mut self.model, options, &simparams)?;
        }
        Ok(())
    }

    fn eval(&mut self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        let Self { module, model, instances, options, work, .. } = self;
        let limiting = !(cx.from_initial_conditions || cx.small_signal);
        let mut flags = CALC_ALL | analysis(cx);
        if limiting {
            flags |= LIMIT;
        }
        if cx.first_iteration && limiting {
            flags |= INIT_LIM;
        }
        let first = flags & INIT_LIM != 0;
        let simparams = simparams(options, cx.gmin, cx.source_scale, first);
        for instance in instances {
            let point = Point {
                x: cx.x,
                state: cx.state,
                next_state: out.next_state,
                time: cx.time,
                simparams: &simparams,
                flags,
            };
            let returned = module.evaluate(&instance.name, (&mut instance.memory, model), point);
            report(instance, returned);
            let limited = returned & RETURN_LIMITED != 0;
            stamp(module, instance, model, (work, cx.x), limited, out);
            out.limited |= limited;
            if returned & RETURN_FATAL != 0
                && let Some(row) = instance.rows.first()
            {
                // An evaluation has no other way to fail. A message says why.
                out.add_f(*row, f64::NAN);
            }
        }
    }

    /// Evaluates one instance at a solution, without limiting.
    fn probe(&mut self, index: usize, cx: &EvalContext<'_>, extra: u32) {
        let simparams = simparams(&self.options, cx.gmin, cx.source_scale, false);
        let mut next_state = cx.state.to_vec();
        let point = Point {
            x: cx.x,
            state: cx.state,
            next_state: &mut next_state,
            time: cx.time,
            simparams: &simparams,
            flags: CALC_ALL | analysis(cx) | extra,
        };
        let instance = &mut self.instances[index];
        let data = (&mut instance.memory, &mut self.model);
        let returned = self.module.evaluate(&instance.name, data, point);
        report(instance, returned);
    }

    fn noise(&mut self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        if self.module.noise.is_empty() {
            return;
        }
        for index in 0..self.instances.len() {
            self.probe(index, cx, CALC_NOISE | ANALYSIS_NOISE);
            let instance = &mut self.instances[index];
            let samples = noise::FREQUENCIES.map(|frequency| {
                let data = (&mut instance.memory, &mut self.model);
                self.module.noise_densities(data, frequency)
            });
            for (number, source) in self.module.noise.iter().enumerate() {
                let at = |node: u32| instance.nodes[node as usize];
                let from = at(source.from);
                let to = source.to.map_or(Unknown::GROUND, at);
                if from == to {
                    continue;
                }
                let name = format!("{}.{}", instance.name, source.name.to_lowercase());
                let fitted = noise::fit([0, 1, 2].map(|sample: usize| samples[sample][number]));
                let (name, (white, flicker, exponent)) = match fitted {
                    Some(terms) if !source.is_table => (name, terms),
                    // The engine refuses such a density and shows the name.
                    _ => (format!("{name} (not white or flicker noise)"), (f64::NAN, 0.0, 1.0)),
                };
                // The interface does not tell the direction of the current that
                // flickers. In a channel or a junction it is that of the voltage.
                let is_reversed = flicker != 0.0 && cx.at(from) < cx.at(to);
                let (from, to) = if is_reversed { (to, from) } else { (from, to) };
                out.push(NoiseSource { name, from, to, white, flicker, exponent, induced: None });
            }
        }
    }

    /// Changes one parameter, or nothing when the new value is not accepted.
    fn set_parameter(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool> {
        let Some(index) = self.instances.iter().position(|known| known.name == instance) else {
            return Ok(false);
        };
        let mut next = self.instances[index].clone();
        if !next.assign(self.module, name, &ParamValue::Number(value))? {
            return Ok(false);
        }
        let simparams = simparams(&self.options, self.options.gmin, 1.0, false);
        next.setup(self.module, &mut self.model, &self.options, &simparams)?;
        self.instances[index] = next;
        Ok(true)
    }

    fn query(&mut self, instance: &str, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        let index = self.instances.iter().position(|known| known.name == instance)?;
        let Some(id) = find(self.module, name).ok()? else {
            let kelvin = self.instances[index].kelvin(&self.options);
            return (name == "temp").then_some(kelvin - CELSIUS);
        };
        if id >= self.module.settable {
            self.probe(index, cx, CALC_OP);
        }
        self.module.number(&mut self.instances[index].memory, &mut self.model, id)
    }
}

/// The analysis flags. The transient operating point counts as static and as
/// the search for initial conditions, as the Verilog-A manual asks.
fn analysis(cx: &EvalContext<'_>) -> u32 {
    match (cx.transient, cx.small_signal) {
        (true, _) if cx.time == 0.0 => ANALYSIS_TRAN | ANALYSIS_IC | ANALYSIS_STATIC,
        (true, _) => ANALYSIS_TRAN,
        (false, true) => ANALYSIS_AC,
        (false, false) => ANALYSIS_DC | ANALYSIS_STATIC,
    }
}

fn simparams(options: &Options, gmin: f64, source_scale: f64, first: bool) -> SimValues {
    let version = env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap_or(0.0);
    [
        f64::from(u8::from(first)),
        gmin,
        gmin,
        options.nominal_temperature - CELSIUS,
        version,
        source_scale,
        EPSMIN,
        options.reltol,
        options.vntol,
        options.abstol,
    ]
}

/// Tells the user about requests that have no effect.
fn report(instance: &Instance, returned: u32) {
    if returned & RETURN_FATAL != 0 {
        messages::warn(format!("{}: the model gave up with `$fatal`", instance.name));
    }
    for (flag, task) in [(RETURN_FINISH, "$finish"), (RETURN_STOP, "$stop")] {
        if returned & flag != 0 {
            messages::warn(format!("{}: `{task}` has no effect", instance.name));
        }
    }
}

/// Adds what the last evaluation of an instance found. When it was `limited`,
/// the results belong to other voltages and have to be expressed at `x`.
fn stamp(
    module: &Module,
    instance: &mut Instance,
    model: &mut Memory,
    (work, x): (&mut Work, &[f64]),
    limited: bool,
    out: &mut Stamps<'_>,
) {
    module.charges((&mut instance.memory, model), out.q);
    module.derivatives((&mut instance.memory, model), &mut work.matrix);
    let Matrix { resist, react } = &work.matrix;
    for (slot, (g, c)) in instance.slots.iter().zip(resist.iter().zip(react)) {
        out.add_g(*slot, *g);
        out.add_c(*slot, *c);
    }
    if limited {
        corrected(module, instance, model, (work, x), out);
    } else {
        module.currents((&mut instance.memory, model), out.f);
        if let Some(details) = &mut out.details {
            let currents = &mut work.static_rhs;
            currents.resize(x.len(), 0.0);
            module.currents((&mut instance.memory, model), currents);
            for row in instance.rows.iter().chain(&[Unknown::GROUND]) {
                details.f[row.index()].add(std::mem::take(&mut currents[row.index()]));
            }
        }
    }
}

/// Adds the currents of a limited instance, and corrects its charges.
///
/// The module offers the right-hand side of the SPICE equation `J x' = rhs`
/// for the next solution `x'`. The engine solves `J (x' - x) = -f` for the
/// same `x'`, so `f = J x - rhs`. With charges at rate 1 the right-hand side
/// also has `C x` and the correction of the charges, but not the charges.
fn corrected(
    module: &Module,
    instance: &mut Instance,
    model: &mut Memory,
    (work, x): (&mut Work, &[f64]),
    out: &mut Stamps<'_>,
) {
    let Work { matrix, static_rhs, full_rhs } = work;
    static_rhs.resize(x.len(), 0.0);
    full_rhs.resize(x.len(), 0.0);
    module.right_hand_side((&mut instance.memory, model), x, None, static_rhs);
    module.right_hand_side((&mut instance.memory, model), x, Some(1.0), full_rhs);
    let derivatives = matrix.resist.iter().zip(&matrix.react);
    for (&(row, column), (g, c)) in module.entries.iter().zip(derivatives) {
        let row = instance.nodes[row as usize].index();
        let value = x[instance.nodes[column as usize].index()];
        static_rhs[row] -= g * value;
        full_rhs[row] -= (g + c) * value;
    }
    for row in &instance.rows {
        out.add_f(*row, -static_rhs[row.index()]);
        out.add_q(*row, static_rhs[row.index()] - full_rhs[row.index()]);
    }
    for row in instance.rows.iter().chain(&[Unknown::GROUND]) {
        static_rhs[row.index()] = 0.0;
        full_rhs[row.index()] = 0.0;
    }
}

impl DeviceBatch for OsdiBatch {
    fn set_temperature(&mut self, options: &Options) -> SimResult<()> {
        self.core().set_temperature(options)
    }

    fn eval(&self, cx: &EvalContext<'_>, out: &mut Stamps<'_>) {
        self.lock().eval(cx, out);
    }

    /// The interface has no small-signal sources.
    fn ac_excitation(&self, _rhs: &mut [Complex64]) {}

    fn noise(&self, cx: &EvalContext<'_>, out: &mut Vec<NoiseSource>) {
        self.lock().noise(cx, out);
    }

    fn next_breakpoint(&self, _time: f64) -> Option<f64> {
        None
    }

    fn set_parameter(&mut self, instance: &str, name: &str, value: f64) -> SimResult<bool> {
        self.core().set_parameter(instance, name, value)
    }

    fn query(&self, instance: &str, name: &str, cx: &EvalContext<'_>) -> Option<f64> {
        self.lock().query(instance, name, cx)
    }

    fn clone_box(&self) -> Box<dyn DeviceBatch> {
        Box::new(Self(Mutex::new(self.lock().clone())))
    }
}
