//! Devices with the same programs, side by side.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use ohmic_device::EvalContext;

use super::Variant;
use super::instance::Instance;
use crate::environment::ANALYSES;
use crate::form::Analysis;
use crate::graph::Source;
use crate::program::{Program, Registers};

/// The most devices side by side.
pub(super) const LANES: usize = 16;

/// Devices that run the same programs.
#[derive(Clone, Debug)]
pub(super) struct Group {
    pub(super) variant: Arc<Variant>,
    /// Fixed numbers. Equal devices, of which a chip has many, share a table.
    tables: Vec<Vec<f64>>,
    /// In the order of the netlist, in which they write their messages.
    pub(super) members: Vec<Member>,
    /// The same with equal devices next to each other, so that most lanes have one table.
    pub(super) by_table: Vec<Member>,
}

/// A device of a group.
#[derive(Clone, Copy, Debug)]
pub(super) struct Member {
    /// Its position in the batch.
    pub(super) device: usize,
    /// The position of its table in the group.
    table: usize,
}

/// Memory that evaluations use again and again.
#[derive(Default)]
struct Scratch {
    one: Registers<1>,
    four: Registers<4>,
    eight: Registers<8>,
    sixteen: Registers<LANES>,
    results: Vec<f64>,
}

thread_local! {
    static SCRATCH: Cell<Scratch> = Cell::default();
}

/// Gets the position of a device and its results, which it may change.
type Take<'a> = &'a mut dyn FnMut(usize, &mut [f64]);

/// What an evaluation is for.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Purpose {
    /// Voltages may be limited.
    pub(super) limits: bool,
    /// The noise of the device is wanted.
    pub(super) is_noise: bool,
    /// This is the first point of an analysis.
    pub(super) is_first: bool,
}

/// Sorts devices into groups.
#[derive(Debug, Default)]
pub(super) struct Sorter {
    groups: Vec<Group>,
    /// The position of each table in its group, by that of the group and the bits.
    known: HashMap<(usize, Vec<u64>), usize>,
}

impl Sorter {
    /// Adds the next device of the batch, with its table.
    pub(super) fn add(&mut self, device: usize, variant: Arc<Variant>, table: Vec<f64>) {
        let known = self.groups.iter().position(|group| Arc::ptr_eq(&group.variant, &variant));
        let place = known.unwrap_or(self.groups.len());
        if known.is_none() {
            let (tables, members, by_table) = Default::default();
            self.groups.push(Group { variant, tables, members, by_table });
        }
        let group = &mut self.groups[place];
        let bits = table.iter().map(|value| value.to_bits()).collect();
        let table = *self.known.entry((place, bits)).or_insert_with(|| {
            group.tables.push(table);
            group.tables.len() - 1
        });
        group.members.push(Member { device, table });
    }

    /// All groups, in the order of their first devices.
    pub(super) fn groups(mut self) -> Vec<Group> {
        for group in &mut self.groups {
            group.by_table.clone_from(&group.members);
            group.by_table.sort_by_key(|member| member.table);
        }
        self.groups
    }
}

impl Purpose {
    /// The equations of a circuit.
    pub(super) fn of_equations(cx: &EvalContext<'_>) -> Self {
        Self { limits: !(cx.from_initial_conditions || cx.small_signal), ..Self::default() }
    }
}

impl Group {
    /// The member that stands for a device of the batch.
    pub(super) fn find(&self, device: usize) -> Option<&Member> {
        self.members.iter().find(|member| member.device == device)
    }

    /// Only this device, if it is one of the group.
    pub(super) fn only(&self, device: usize) -> &[Member] {
        self.find(device).map(std::slice::from_ref).unwrap_or_default()
    }

    /// Runs a program for some members. `take` gets the position of each device and its
    /// results.
    pub(super) fn run(
        &self,
        program: &Program,
        (instances, members): (&[Instance], &[Member]),
        (cx, purpose): (&EvalContext<'_>, Purpose),
        take: Take<'_>,
    ) {
        if program.count() == 0 {
            return;
        }
        let mut scratch = SCRATCH.take();
        let Scratch { one, four, eight, sixteen, results } = &mut scratch;
        // After a loop without end the evaluation is lost, so others need not try.
        let mut work = Work { group: self, program, instances, cx, purpose, may_loop: true };
        let mut rest = members;
        while !rest.is_empty() {
            let lanes = match rest.len() {
                1 => 1,
                2..=5 => 4,
                6..=8 => 8,
                _ => LANES,
            };
            let (some, others) = rest.split_at(rest.len().min(lanes));
            rest = others;
            work.may_loop &= match lanes {
                1 => work.run(some, one, results, take),
                4 => work.run(some, four, results, take),
                8 => work.run(some, eight, results, take),
                _ => work.run(some, sixteen, results, take),
            }
        }
        SCRATCH.set(scratch);
    }

    /// The fixed number at a place of the table of a device.
    pub(super) fn number(&self, device: usize, place: usize) -> Option<f64> {
        Some(self.tables[self.find(device)?.table][place])
    }
}

struct Work<'a> {
    group: &'a Group,
    program: &'a Program,
    instances: &'a [Instance],
    cx: &'a EvalContext<'a>,
    purpose: Purpose,
    may_loop: bool,
}

impl Work<'_> {
    /// Runs the program for up to `N` members. Lanes without one repeat the last.
    fn run<const N: usize>(
        &self,
        members: &[Member],
        memory: &mut Registers<N>,
        results: &mut Vec<f64>,
        take: Take<'_>,
    ) -> bool {
        let program = self.program;
        let lanes: [Member; N] = std::array::from_fn(|lane| members[lane.min(members.len() - 1)]);
        let tables = lanes.map(|member| &self.group.tables[member.table][..]);
        if lanes.iter().all(|member| member.table == lanes[0].table) {
            memory.share(program, tables[0]);
        } else {
            memory.load(program, tables);
        }
        let variant = &self.group.variant;
        let instances = lanes.map(|member| &self.instances[member.device]);
        for (input, source) in memory.inputs(program).iter_mut().zip(&program.inputs) {
            *input = match source {
                Source::Axis(axis) => {
                    let ends = variant.axes[*axis as usize];
                    instances.map(|instance| {
                        let [high, low] =
                            ends.map(|end| end.map_or(0.0, |end| self.cx.at(instance.places[end])));
                        high - low
                    })
                }
                Source::Last(axis) => {
                    let place = variant.limited.iter().position(|known| known == axis);
                    let place = place.unwrap_or(0);
                    instances.map(|instance| self.cx.state[instance.states[place].index()])
                }
                Source::Memory(slot) => instances.map(|instance| {
                    // Without a recall, as in harmonic balance, there is nothing to remember.
                    let slot = instance.memory + *slot as usize;
                    self.cx.drives.get(slot).copied().unwrap_or(0.0)
                }),
                other => [self.shared(*other); N],
            };
        }
        let is_right = program.run(memory, self.may_loop);
        // One pass over the memory finds the results of all lanes.
        let count = program.count();
        results.resize(count * N, 0.0);
        for index in 0..count {
            for (lane, value) in program.result(memory, index).iter().enumerate() {
                results[lane * count + index] = *value;
            }
        }
        for (member, results) in members.iter().zip(results.chunks_exact_mut(count)) {
            take(member.device, results);
        }
        is_right
    }

    /// A number that is the same for all devices.
    fn shared(&self, source: Source) -> f64 {
        let cx = self.cx;
        let is_true = match source {
            Source::Time => return cx.time,
            Source::Gmin => return cx.gmin,
            Source::Ramp => return cx.source_scale,
            Source::Limiting => self.purpose.limits,
            Source::First => cx.first_iteration && self.purpose.limits,
            Source::Begin => self.purpose.is_first,
            Source::Starting => cx.from_initial_conditions,
            Source::Analysis(index) => self.is_running(ANALYSES[index as usize]),
            Source::Moving => {
                cx.transient && cx.time > 0.0 && !cx.small_signal && !cx.drives.is_empty()
            }
            Source::Axis(_) | Source::Last(_) | Source::Memory(_) => false,
        };
        f64::from(u8::from(is_true))
    }

    /// Whether `analysis()` tells the model about this analysis. The operating point at
    /// the start of a transient analysis is also one of the others, as the standard asks.
    fn is_running(&self, analysis: Analysis) -> bool {
        let cx = self.cx;
        let is_start = cx.transient && cx.time == 0.0;
        let is_small = cx.small_signal || self.purpose.is_noise;
        match analysis {
            Analysis::Transient => cx.transient,
            Analysis::InitialPoint => is_start,
            Analysis::SmallSignal => !cx.transient && is_small && !self.purpose.is_noise,
            Analysis::Noise => self.purpose.is_noise,
            Analysis::Direct => !cx.transient && !is_small,
            Analysis::Static => is_start || (!cx.transient && !is_small),
            Analysis::NodeSet => false,
        }
    }
}
