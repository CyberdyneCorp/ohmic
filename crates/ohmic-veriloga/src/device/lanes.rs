//! Devices with the same programs, side by side.

use std::cell::Cell;
use std::sync::Arc;

use ohmic_device::EvalContext;

use super::Variant;
use super::instance::Instance;
use crate::environment::ANALYSES;
use crate::form::Analysis;
use crate::graph::Source;
use crate::program::{Program, Registers};

/// Devices that run the same programs.
#[derive(Clone, Debug)]
pub(super) struct Group {
    pub(super) variant: Arc<Variant>,
    blocks: Vec<Block>,
}

/// Some of these devices with their tables, interleaved.
#[derive(Clone, Debug)]
struct Block {
    /// Positions of the devices.
    members: Vec<usize>,
    table: Table,
}

#[derive(Clone, Debug)]
enum Table {
    One(Vec<[f64; 1]>),
    Four(Vec<[f64; 4]>),
    Eight(Vec<[f64; 8]>),
}

/// Registers that evaluations use again and again.
#[derive(Default)]
struct Scratch {
    one: Registers<1>,
    four: Registers<4>,
    eight: Registers<8>,
}

thread_local! {
    static SCRATCH: Cell<Scratch> = Cell::default();
}

/// Gets the position of a device and a way to read its results.
type Take<'a> = &'a mut dyn FnMut(usize, &dyn Fn(usize) -> f64);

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

impl Group {
    /// Arranges devices with their positions and tables.
    pub(super) fn new(variant: Arc<Variant>, devices: &[(usize, Vec<f64>)]) -> Self {
        let mut blocks = Vec::new();
        let mut rest = devices;
        while !rest.is_empty() {
            let lanes = match rest.len() {
                1 => 1,
                2..=4 => 4,
                5 => 4,
                _ => 8,
            };
            let (some, others) = rest.split_at(rest.len().min(lanes));
            rest = others;
            let table = match lanes {
                1 => Table::One(interleave(some)),
                4 => Table::Four(interleave(some)),
                _ => Table::Eight(interleave(some)),
            };
            blocks.push(Block { members: some.iter().map(|(index, _)| *index).collect(), table });
        }
        Self { variant, blocks }
    }

    /// Runs a program for all devices, or for one of them. `take` gets the position of
    /// each and a way to read its results.
    pub(super) fn run(
        &self,
        program: &Program,
        (instances, only): (&[Instance], Option<usize>),
        (cx, purpose): (&EvalContext<'_>, Purpose),
        take: Take<'_>,
    ) {
        if program.count() == 0 {
            return;
        }
        let mut scratch = SCRATCH.take();
        // After a loop without end the evaluation is lost, so others need not try.
        let mut may_loop = true;
        for block in &self.blocks {
            if only.is_some_and(|only| !block.members.contains(&only)) {
                continue;
            }
            let mut take = |index: usize, read: &dyn Fn(usize) -> f64| {
                if only.is_none_or(|only| only == index) {
                    take(index, read);
                }
            };
            let work = Work {
                variant: &self.variant,
                program,
                members: &block.members,
                instances,
                cx,
                purpose,
                may_loop,
            };
            may_loop &= match &block.table {
                Table::One(table) => work.run(&mut scratch.one, table, &mut take),
                Table::Four(table) => work.run(&mut scratch.four, table, &mut take),
                Table::Eight(table) => work.run(&mut scratch.eight, table, &mut take),
            }
        }
        SCRATCH.set(scratch);
    }

    /// The fixed number at a place of the table of a device.
    pub(super) fn number(&self, device: usize, place: usize) -> Option<f64> {
        self.blocks.iter().find_map(|block| {
            let lane = block.members.iter().position(|member| *member == device)?;
            Some(match &block.table {
                Table::One(table) => table[place][lane],
                Table::Four(table) => table[place][lane],
                Table::Eight(table) => table[place][lane],
            })
        })
    }

    /// Whether the device belongs to this group.
    pub(super) fn has(&self, device: usize) -> bool {
        self.blocks.iter().any(|block| block.members.contains(&device))
    }
}

/// Lanes without a device repeat the last one.
fn interleave<const N: usize>(devices: &[(usize, Vec<f64>)]) -> Vec<[f64; N]> {
    let count = devices.first().map_or(0, |(_, table)| table.len());
    let at = |place: usize, lane: usize| devices[lane.min(devices.len() - 1)].1[place];
    (0..count).map(|place| std::array::from_fn(|lane| at(place, lane))).collect()
}

struct Work<'a> {
    variant: &'a Variant,
    program: &'a Program,
    members: &'a [usize],
    instances: &'a [Instance],
    cx: &'a EvalContext<'a>,
    purpose: Purpose,
    may_loop: bool,
}

impl Work<'_> {
    fn run<const N: usize>(
        &self,
        registers: &mut Registers<N>,
        table: &[[f64; N]],
        take: Take<'_>,
    ) -> bool {
        let inputs = registers.inputs(self.program).iter_mut();
        for (input, source) in inputs.zip(&self.program.inputs) {
            *input = match source {
                Source::Axis(axis) => {
                    let ends = self.variant.axes[*axis as usize];
                    self.each(|instance| {
                        let [high, low] =
                            ends.map(|end| end.map_or(0.0, |end| self.cx.at(instance.places[end])));
                        high - low
                    })
                }
                Source::Last(axis) => {
                    let place = self.variant.limited.iter().position(|known| known == axis);
                    let place = place.unwrap_or(0);
                    self.each(|instance| self.cx.state[instance.states[place].index()])
                }
                Source::Memory(slot) => self.each(|instance| {
                    // Without a recall, as in harmonic balance, there is nothing to remember.
                    let slot = instance.memory + *slot as usize;
                    self.cx.drives.get(slot).copied().unwrap_or(0.0)
                }),
                other => [self.shared(*other); N],
            };
        }
        let is_right = self.program.run(registers, table, self.may_loop);
        for (lane, member) in self.members.iter().enumerate() {
            take(*member, &|index| self.program.result(registers, table, index)[lane]);
        }
        is_right
    }

    fn each<const N: usize>(&self, value: impl Fn(&Instance) -> f64) -> [f64; N] {
        let mut lanes = [0.0; N];
        for (lane, member) in lanes.iter_mut().zip(self.members) {
            *lane = value(&self.instances[*member]);
        }
        let last = lanes[self.members.len() - 1];
        lanes[self.members.len()..].fill(last);
        lanes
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
