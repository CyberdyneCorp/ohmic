//! Transmission lines: the lossless `T`, the lossy `O` and `Y`, and the coupled
//! `P`.
//!
//! - `cards` reads their models.
//! - `law` has the equations of a line at rest and for small signals.
//! - `growth` has the losses that grow with the frequency.
//! - `kernel` has its responses to a pulse over time, and `bessel` the functions
//!   that these need. `inversion` finds the responses that no formula gives, and
//!   `table` keeps them.
//! - `track` remembers the waveforms at both ends, `tail` adds up what a lossy
//!   line still sends of older ones, and `memory` makes the numbers for the
//!   next step from both. It is one of the [timers](crate::timer).
//! - `modes` takes several conductors apart into lines with one, on `matrix`.
//!   Where that is not exact, `scatter` tells how good it is, and `exact` has the
//!   equations for small signals.
//!   `lumps` has the shared losses that grow with the frequency.
//! - `sampled` has lines from tables over the frequency, and `foster` finds the closest
//!   line that has an answer over time.
//! - `guide` has lines whose impedance and delay follow the frequency.
//! - `ring` says how a direct current divides in a loop of lines without losses.
//! - `wiring` connects all of this with the unknowns of the circuit, and `device`
//!   puts the numbers into its equations.

mod bessel;
mod cards;
mod device;
mod exact;
mod foster;
mod growth;
mod guide;
mod inversion;
mod kernel;
mod law;
mod lumps;
mod matrix;
mod memory;
mod modes;
mod ring;
mod sampled;
mod scatter;
mod table;
mod tail;
mod track;
mod tuning;
mod wiring;

use std::sync::Arc;

use ohmic_base::{CancelToken, DriveSlot, SimResult, Unknown};
use ohmic_device::{Layout, ModelCard, Options};

pub(crate) use device::Line;
use device::Thread;
use exact::{Exact, Source};
pub(crate) use guide::{Guide, Mode, Wave, guided};
use law::Telegraph;
use lumps::{Kind, Link, Lumps};
pub(crate) use memory::Memory;
use memory::Waves;
use modes::{Plan, Totals};
pub(crate) use ring::close;
use sampled::Model;
pub use sampled::{LineTable, LineTables};
use tuning::Tuning;
use wiring::Strand;

use crate::params::device_error;

/// Numbers that a [`Memory`] sets for one conductor or mode of its [`Line`].
const DRIVES: usize = 5;
/// The most conductors of a line. The time to take it apart grows with the cube.
const MOST_CONDUCTORS: usize = 64;

/// What a line is made of.
#[derive(Clone, Debug)]
pub enum LineLaw {
    /// `T`: no losses.
    Lossless {
        /// Characteristic impedance in ohms.
        impedance: f64,
        /// Delay from one end to the other in seconds, for each unit of the
        /// length if there is one.
        delay: f64,
    },
    /// `O` or `Y`: a model of type `ltra` or `txl`.
    Lossy(Arc<ModelCard>),
    /// `P`: a model of type `cpl`.
    Coupled(Arc<ModelCard>),
    /// `W` with matrices that a table gives for some frequencies.
    Sampled(Arc<LineTables>),
}

impl LineLaw {
    /// The model, if there is one.
    #[must_use]
    pub fn card(&self) -> Option<&Arc<ModelCard>> {
        match self {
            Self::Lossless { .. } => None,
            Self::Lossy(card) | Self::Coupled(card) => Some(card),
            Self::Sampled(tables) => Some(&tables.card),
        }
    }
}

/// A transmission line.
#[derive(Clone, Debug)]
pub struct LineInstance {
    /// The element name, with its subcircuit path.
    pub name: String,
    /// The conductors at the first end and the node through which their currents
    /// return, then the same at the second end.
    pub nodes: Vec<Unknown>,
    /// What it is made of.
    pub law: LineLaw,
    /// The length, in place of that of the model. A line without losses may do
    /// without.
    pub length: Option<f64>,
    /// `ic`: voltage and current at the first end, then at the second one, for
    /// `uic`. Only for one conductor.
    pub start: Option<[f64; 4]>,
    /// How many of these lines lie in parallel.
    pub copies: f64,
}

/// A finished line, with the memories that it needs, and notes for the user.
pub(crate) type Built = (Line, Vec<Memory>, Vec<String>);

/// Creates the currents at both ends of a line. What [`build`] creates beyond
/// these belongs to the method.
pub(crate) fn create_currents(instance: &LineInstance, layout: &mut dyn Layout) {
    match &instance.law {
        LineLaw::Lossless { .. } | LineLaw::Lossy(_) => {
            wiring::currents_of_single(layout, &instance.name);
        }
        LineLaw::Coupled(_) | LineLaw::Sampled(_) => {
            let count = instance.nodes.len() / 2 - 1;
            for end in [0, 1] {
                wiring::currents_of_several(layout, &instance.name, end, count);
            }
        }
    }
}

/// Builds one line. `drive` creates a number that a memory sets.
pub(crate) fn build(
    instance: &LineInstance,
    layout: &mut dyn Layout,
    (options, cancel): (&Options, &CancelToken),
    drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
) -> SimResult<Built> {
    match &instance.law {
        LineLaw::Lossless { impedance, delay } => {
            let is_valid = |value: f64| value.is_finite() && value > 0.0;
            let length = instance.length.unwrap_or(1.0);
            if !is_valid(*impedance) || !is_valid(*delay) {
                let message = format!(
                    "a line needs an impedance and a delay above zero, not {impedance} Ω and \
                     {delay} s"
                );
                return Err(device_error(&instance.name, message));
            }
            let law = Telegraph::lossless(*impedance, delay * length);
            single((law, length, Vec::new()), instance, layout, options, drive)
        }
        LineLaw::Lossy(card) => {
            let law = cards::single(instance, card)?;
            single(law, instance, layout, options, drive)
        }
        LineLaw::Coupled(card) => {
            check_count(instance)?;
            let (totals, length, notes) = cards::coupled(instance, card)?;
            let plan = modes::plan(&instance.name, &totals, options.reltol, cancel)?;
            let exact = plan.error.map(|_| Source::Law(totals.seen_by(&plan.modes)));
            let line = Several { totals: &totals, length, notes, plan: &plan, exact };
            Ok(several(line, instance, layout, options, drive))
        }
        LineLaw::Sampled(tables) => {
            check_count(instance)?;
            let length = instance.length.unwrap_or(1.0);
            let Model { sampled, totals, notes } =
                sampled::model(&instance.name, tables, length, cancel)?;
            let plan = modes::plan(&instance.name, &totals, options.reltol, cancel)?;
            let exact = Some(Source::Tables(sampled, plan.modes.clone()));
            let line = Several { totals: &totals, length, notes, plan: &plan, exact };
            Ok(several(line, instance, layout, options, drive))
        }
    }
}

/// Refuses a line that would take too long to take apart.
fn check_count(instance: &LineInstance) -> SimResult<()> {
    let count = instance.nodes.len() / 2 - 1;
    if count > MOST_CONDUCTORS {
        let message = format!("a line has at most {MOST_CONDUCTORS} conductors, not {count}");
        return Err(device_error(&instance.name, message));
    }
    Ok(())
}

/// What a line with several conductors is made of.
struct Several<'a> {
    totals: &'a Totals,
    length: f64,
    notes: Vec<String>,
    plan: &'a Plan,
    /// For small signals, if the threads are not exact.
    exact: Option<Source>,
}

/// Builds a line with one conductor.
fn single(
    (law, length, notes): (Telegraph, f64, Vec<String>),
    instance: &LineInstance,
    layout: &mut dyn Layout,
    options: &Options,
    drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
) -> SimResult<Built> {
    let has_sum = |[_, first, _, second]: [f64; 4]| (first + second).abs() > 1e-9 * first.abs();
    if law.blocks_even_current() && instance.start.is_some_and(has_sum) {
        let message = "the currents of `ic` must be opposite: what flows into one end of a line \
                       with `r` and without `g` flows out of the other when nothing changes";
        return Err(device_error(&instance.name, message));
    }
    let wiring = wiring::single(layout, &instance.name, &instance.nodes, instance.copies);
    let (threads, memory) = thread(layout, options, drive, &law, &wiring.strands, instance.start);
    let whose = (instance.name.as_str(), instance.copies);
    let tuning = Tuning::new(instance, Some(law), length);
    let line = Line::new(whose, wiring, threads, None, tuning);
    Ok((line, memory.into_iter().collect(), notes))
}

/// Builds a line with several conductors.
fn several(
    line: Several<'_>,
    instance: &LineInstance,
    layout: &mut dyn Layout,
    options: &Options,
    mut drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
) -> Built {
    let Several { totals, length, mut notes, plan, exact } = line;
    let name = instance.name.as_str();
    if let Some(error) = plan.large_error() {
        notes.push(format!(
            "the losses of these coupled lines mix the modes strongly. {} sections stand for them \
             in `.op`, `.dc` and `.tran`, where voltages can be off by about {:.1} % of the \
             signal, and by a few times as much between badly matched ends",
            plan.sections,
            100.0 * error
        ));
    }
    let wiring = wiring::several(layout, name, &instance.nodes, instance.copies, plan);
    let (mut threads, mut memories) = (Vec::new(), Vec::new());
    for (mode, law) in plan.modes.laws.iter().enumerate() {
        let law = law.shortened(plan.sections as f64);
        let strands = wiring.strands.iter().skip(mode).step_by(plan.modes.laws.len());
        let (of_mode, memory) = thread(layout, options, &mut drive, &law, strands, None);
        threads.extend(of_mode);
        memories.extend(memory);
    }
    let links: Vec<Link> = wiring
        .channels
        .iter()
        .map(|channel| Link::new(layout, channel.clone(), &mut drive))
        .collect();
    let limits = (totals.cutoff, totals.duration());
    let lumps = Kind::ALL.map(|kind| {
        let relaxations = match kind {
            Kind::Skin | Kind::Dielectric => &[][..],
            Kind::Series => &plan.modes.relaxations[0],
            Kind::Shunt => &plan.modes.relaxations[1],
        };
        let rates: Vec<f64> = relaxations.iter().map(|term| term.rate).collect();
        Lumps::new(kind, limits, &rates, links.iter())
    });
    memories.extend(lumps.into_iter().filter(|lumps| !lumps.is_empty()).map(Memory::Lumps));
    let exact = exact.map(|source| Exact::new(layout, source, &wiring));
    let tuning = Tuning::new(instance, None, length);
    let line = Line::new((name, instance.copies), wiring, threads, exact, tuning);
    (line.with_links(links), memories, notes)
}

/// Makes threads that all follow `law`, and the memory that they share.
fn thread<'a>(
    layout: &mut dyn Layout,
    options: &Options,
    mut drive: impl FnMut(&mut dyn Layout) -> DriveSlot,
    law: &Telegraph,
    strands: impl IntoIterator<Item = &'a Strand>,
    start: Option<[f64; 4]>,
) -> (Vec<Thread>, Option<Memory>) {
    let mut memory = law.is_reactive().then(|| Waves::new(law.clone(), options));
    let threads = strands.into_iter().map(|strand| {
        let slots = memory.as_mut().map(|memory| {
            let slots = [(); DRIVES].map(|()| drive(layout));
            memory.add(strand.probes.clone(), start, slots);
            slots
        });
        Thread::new(layout, law, strand, slots)
    });
    (threads.collect(), memory.map(|waves| Memory::Waves(Box::new(waves))))
}

#[cfg(test)]
mod tests;
