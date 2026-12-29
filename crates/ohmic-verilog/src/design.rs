//! A module with everything inside it, written out for one instance in a netlist.
//!
//! There are no names and no hierarchy any more. All values lie in numbered signals; arrays are
//! signals with their elements one after the other. A statement is a list of steps with jumps.

use std::collections::BTreeSet;
use std::sync::Arc;

use ohmic_base::vcd::Declaration;
use ohmic_veriloga::{Models, Place};

use crate::bits::{Bits, LIMB, limbs};
use crate::elaborate::Data;
use crate::objects::{Inquiry, Request};
use crate::pooled::{Hop, Pooled, Pop, Texts, Walk};
use crate::primitive::Table;
use crate::random::Distribution;
use crate::rule::{History, Rule};
use crate::tree::{Binary, CaseKind, Edge, Join, Moment, NetKind, Strength, Strengths, Unary};

/// Makes a type of indices into one of the lists of a [`Design`].
macro_rules! index {
    ($($name:ident)*) => {
        $(
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
            pub(crate) struct $name(pub(crate) u32);

            impl $name {
                pub(crate) const fn index(self) -> usize {
                    self.0 as usize
                }
            }
        )*
    };
}

index! { SignalId ExprId CodeId SiteId AssignId DriverId FunctionId }

/// What an expression calculates. Operands have the width that the operation needs.
#[derive(Clone, Debug)]
pub(crate) enum Node {
    Constant(Bits),
    /// A whole signal.
    Signal(SignalId),
    Read(Box<Location>),
    Unary(Unary, ExprId),
    /// The operands have one width, except for shifts and powers. The flag says whether they are
    /// signed.
    Binary(Binary, ExprId, ExprId, bool),
    Conditional([ExprId; 3]),
    /// The highest part first.
    Concat(Box<[ExprId]>),
    Repeat(ExprId, u32),
    /// The same with another width; the flag says whether the sign fills new bits.
    Resize(ExprId, bool),
    Call(FunctionId, Box<[ExprId]>),
    /// Something with real numbers, which are vectors of 64 bits.
    Real(RealOp, Box<[ExprId]>),
    /// The time, in units of so many steps of the precision.
    Time(u64),
    /// The output of a user-defined primitive for all levels of its inputs.
    Table(Arc<[u8]>, Box<[ExprId]>),
    /// A system function that does more than to calculate.
    Effect(Arc<Effect>),
    /// Something with texts, lists and maps.
    Pooled(Box<Pooled>, Box<[ExprId]>),
    /// A buffer with an enable.
    Switched {
        data: ExprId,
        enable: ExprId,
        active: bool,
        inverts: bool,
        /// An enable that is not known leaves one of the levels open or unknown. It makes only
        /// this level unknown, and another driver has the other one.
        level: bool,
    },
    /// The part of what a switch lets through that has this level and strength.
    Passed(Source, Gateway, bool, Strength),
}

/// What a switch gets.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Source {
    /// A bit of a signal, with its strength.
    Net(SignalId, u32),
    /// Something else, which is strong.
    Value(ExprId),
}

/// When a switch conducts: always, or while an expression has a level.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gateway {
    pub(crate) enable: Option<(ExprId, bool)>,
    pub(crate) is_resistive: bool,
}

/// Bits of nets that switches connect in both directions.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub(crate) terminals: Vec<Terminal>,
    pub(crate) links: Vec<Link>,
    pub(crate) place: Place,
}

impl Group {
    pub(crate) fn has(&self, net: SignalId) -> bool {
        self.terminals.iter().any(|terminal| terminal.net == net)
    }
}

/// One bit, and the drivers for each level and strength that it can get from the others.
#[derive(Clone, Debug)]
pub(crate) struct Terminal {
    pub(crate) net: SignalId,
    pub(crate) bit: u32,
    pub(crate) drivers: Vec<(DriverId, bool, Strength)>,
}

/// A switch between two terminals of a group.
#[derive(Clone, Debug)]
pub(crate) struct Link {
    pub(crate) ends: [usize; 2],
    pub(crate) gateway: Gateway,
}

/// What a system function reads and changes. The first operand of those about files is the number of
/// the file. All of them give 32 bits.
#[derive(Clone, Debug)]
pub(crate) enum Effect {
    /// Opens a file whose name is a text.
    Open(ExprId, OpenMode),
    /// A random number, and where its seed is.
    Random(Distribution, SignalId, u32, Vec<ExprId>),
    /// `$fgetc`
    Character(ExprId),
    /// `$ungetc`: the character first.
    Return(ExprId, ExprId),
    /// `$fgets`
    Line(ExprId, Target),
    /// `$fscanf` and `$sscanf`
    Scan(Scanned, Vec<ScanPiece>),
    /// `$feof`
    IsAtEnd(ExprId),
    /// `$ftell`
    Position(ExprId),
    /// `$fseek`: the distance, and from where it counts. `$rewind` has neither.
    Move(ExprId, Option<(ExprId, ExprId)>),
    /// `$ferror`, which clears a text, because nothing is known about errors.
    Error(ExprId, Target),
    /// `pop_front` and `pop_back`, whose result has the width of the element.
    Pop(Pop),
    /// `first`, `last`, `next` and `prev` of a map.
    Walk(Walk),
    /// `$urandom`, perhaps with a new seed.
    Dice(Option<ExprId>),
    /// `$urandom_range`: the two ends.
    DiceBetween(ExprId, ExprId),
    /// A function of a mailbox, a semaphore or a process.
    Inquire(Inquiry),
    /// Whether the event of a clock has come at this time.
    Ticked(u32),
}

#[derive(Clone, Debug)]
pub(crate) enum OpenMode {
    /// Writes, and can be one of several files in a number.
    Many,
    Write,
    /// Reads what the file had when the model was loaded, if there is such a file.
    Read(Option<Arc<[u8]>>),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Scanned {
    File(ExprId),
    Text(ExprId),
}

/// A part of a format for reading.
#[derive(Clone, Debug)]
pub(crate) enum ScanPiece {
    /// Any number of blanks, also none.
    Blank,
    Exact(u8),
    /// A value of at most so many characters. Without a target it is skipped.
    Value(ScanKind, Option<usize>, Option<(Target, bool)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScanKind {
    /// Digits of this base: 2, 8, 10 or 16.
    Digits(u8),
    Real,
    /// A time in the unit of `$timeformat`, for a module whose unit has so many steps of the
    /// precision.
    Time(u64),
    Text,
    Character,
}

/// An operation with real numbers.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RealOp {
    /// The number that a vector stands for, with a sign or without. Unknown bits count as 0.
    OfBits(bool),
    /// The nearest whole number as a vector.
    Round,
    One(fn(f64) -> f64),
    Two(fn(f64, f64) -> f64),
    Test(fn(f64, f64) -> bool),
    /// The time, in units of so many steps of the precision.
    Time(f64),
}

#[derive(Clone, Debug)]
pub(crate) struct Expr {
    pub(crate) node: Node,
    pub(crate) width: u32,
    pub(crate) signed: bool,
    /// The number of nodes below each other.
    pub(crate) height: u32,
    /// Whether it is the number of a text in the pool.
    pub(crate) is_text: bool,
}

/// An index into an array.
#[derive(Clone, Debug)]
pub(crate) struct Element {
    pub(crate) index: ExprId,
    /// The index of the first element in the signal.
    pub(crate) first: i64,
    /// Whether indices fall from there on.
    pub(crate) falls: bool,
    pub(crate) count: u32,
    /// The distance of two elements, in bits.
    pub(crate) stride: u32,
}

/// Bits of a signal, whose place may depend on values.
#[derive(Clone, Debug)]
pub(crate) struct Location {
    pub(crate) signal: SignalId,
    /// Where the vector begins, or the first one of an array.
    pub(crate) start: u32,
    pub(crate) elements: Vec<Element>,
    /// The width of the vector. Bits beyond it are unknown, and cannot be written.
    pub(crate) vector: u32,
    /// The lowest bit of the part inside the vector: this, and an index to add or to subtract.
    pub(crate) shift: i64,
    pub(crate) select: Option<(ExprId, bool)>,
    pub(crate) width: u32,
    /// The way from here on, if a number in the pool is here. The width is that of its end.
    pub(crate) hops: Vec<Hop>,
}

impl Location {
    /// One bit of a signal.
    pub(crate) fn bit(signal: SignalId, vector: u32, bit: u32) -> Self {
        Self { vector, shift: i64::from(bit), width: 1, ..Self::whole(signal, 1) }
    }

    /// The first bits of a signal.
    pub(crate) fn whole(signal: SignalId, width: u32) -> Self {
        let (elements, select) = (Vec::new(), None);
        let hops = Vec::new();
        Self { signal, start: 0, elements, vector: width, shift: 0, select, width, hops }
    }

    /// The first bit in the signal, if that is known and the whole part lies in the vector.
    pub(crate) fn fixed(&self) -> Option<u32> {
        let is_inside =
            self.shift >= 0 && self.shift + i64::from(self.width) <= i64::from(self.vector);
        (self.elements.is_empty() && self.select.is_none() && is_inside && self.hops.is_empty())
            .then(|| self.start + self.shift as u32)
    }

    /// Goes through the expressions that decide which bits it means.
    fn for_each_index(&self, visit: &mut impl FnMut(ExprId)) {
        self.elements.iter().for_each(|element| visit(element.index));
        self.select.iter().for_each(|(index, _)| visit(*index));
        for hop in &self.hops {
            visit(hop.index);
            hop.inside.for_each_index(visit);
        }
    }
}

/// Where an assignment writes: the highest part first.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub(crate) parts: Vec<Location>,
    pub(crate) width: u32,
    /// Whether it is a text in the pool.
    pub(crate) is_text: bool,
}

/// What a signal is before anything has set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fill {
    Zero,
    One,
    Unknown,
    Open,
}

/// Who has to know when a signal changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Watch {
    Assign(AssignId),
    /// A term of a place where a process waits.
    Site(SiteId, u32),
    /// The monitor with this number, and which of its values.
    Monitor(u32, u32),
    /// A `force` or a procedural `assign`.
    Hold(u32),
    /// The primitive with this number, and which of its inputs.
    Primitive(u32, u32),
    /// Nets that switches connect in both directions.
    Group(u32),
    /// The input of a path through a module.
    Origin(u32),
}

#[derive(Clone, Debug)]
pub(crate) struct Signal {
    /// Its first limb in the store.
    pub(crate) limb: u32,
    pub(crate) width: u32,
    pub(crate) fill: Fill,
    /// Whether it is a net, and of which kind.
    pub(crate) net: Option<NetKind>,
    /// Whether it holds real numbers.
    pub(crate) is_real: bool,
    /// Whether all of its bits have two states.
    pub(crate) settles: bool,
    pub(crate) watches: Vec<Watch>,
    /// For a net where several drivers compete for a bit: those that reach each limb.
    pub(crate) rivals: Vec<Vec<DriverId>>,
    /// Who wants to know when a driver changes, even if the value stays the same.
    pub(crate) graded: Vec<Watch>,
    /// What `force` and the like need, if there is one for this signal.
    pub(crate) holding: Option<Box<Holding>>,
}

impl Signal {
    /// Whether it keeps its value when nothing drives it.
    pub(crate) const fn is_stored(&self) -> bool {
        matches!(self.net, Some(NetKind::Stored(_)))
    }
}

/// A user-defined primitive with a state.
#[derive(Clone, Debug)]
pub(crate) struct Sequential {
    pub(crate) table: Arc<Table>,
    pub(crate) inputs: Vec<ExprId>,
    /// The inputs as they were, the first one lowest.
    pub(crate) last: SignalId,
    pub(crate) state: SignalId,
}

/// The signals behind one that can be held.
#[derive(Clone, Debug)]
pub(crate) struct Holding {
    /// Ones for the bits that `force` holds, and for those of `assign`.
    pub(crate) forced: SignalId,
    pub(crate) assigned: SignalId,
    /// The value from drivers and ordinary assignments.
    pub(crate) beneath: SignalId,
    /// The value from `assign`.
    pub(crate) given: SignalId,
    /// Who holds it: numbers in [`Design::holds`], and which part of the target it is there.
    pub(crate) holds: Vec<(u32, u32)>,
}

/// A `force` or a procedural `assign`.
#[derive(Clone, Debug)]
pub(crate) struct Hold {
    pub(crate) parts: Vec<HoldPart>,
    pub(crate) value: ExprId,
    pub(crate) is_force: bool,
    pub(crate) place: Place,
    /// Ones for the bits of the value that it holds at present.
    pub(crate) mine: SignalId,
}

/// Bits of a signal that something holds, and the lowest bit of the value that they get.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HoldPart {
    pub(crate) signal: SignalId,
    pub(crate) start: u32,
    pub(crate) width: u32,
    pub(crate) low: u32,
}

/// One step of a process, function or initial value.
#[derive(Clone, Debug)]
pub(crate) enum Op {
    Assign(Box<Target>, ExprId),
    /// A non-blocking assignment, perhaps with a delay.
    Later(Box<Target>, ExprId, Option<Delay>),
    Jump(u32),
    /// Jumps unless the condition is true.
    Unless(ExprId, u32),
    Case(Box<Case>),
    Wait(Delay),
    /// Waits until something happens.
    Await(SiteId),
    /// Waits until something has happened as many times as the value says, and then assigns like
    /// `Later`. The process goes on at once.
    LaterAt(Box<Target>, ExprId, ExprId, SiteId),
    /// `force` and the procedural `assign`, by their number in [`Design::holds`].
    Hold(u32),
    /// `release`, or `deassign` if the flag is not set.
    Release(Box<Target>, bool),
    /// Lets a named event happen.
    Trigger(SignalId),
    /// Starts the processes of a `fork`, and goes on at the step when enough of them have ended.
    Fork(Box<[u32]>, u32, Join),
    /// `wait fork` and `disable fork`
    WaitFork,
    DisableFork,
    /// Begins a life of the variables with this number in [`Design::frames`].
    Enter(u32),
    /// Something with a mailbox, a semaphore or a process that can take time.
    Request(Box<Request>),
    /// The event of a clock has come.
    Tick(u32),
    /// A value for an output of a clocking block.
    Drive(Box<Drive>),
    /// The assertion with this number forgets what it follows.
    Disarm(u32),
    /// Ends the program with this number.
    Exit(u32),
    /// Ends all processes in a block or task with this number in [`Design::extents`].
    Disable(u32),
    Display(Arc<Message>),
    /// `$monitor` and `$fmonitor`: shows a text whenever one of its values has changed.
    Monitor(Arc<Message>, u32),
    /// `$monitoron` and `$monitoroff`
    MonitorSwitch(bool),
    /// `$sformat` and `$swrite`: writes a text into a variable.
    Format(Box<Target>, Arc<Message>),
    /// `$timeformat`
    TimeFormat(Arc<TimeFormat>),
    /// `$fclose`
    Close(ExprId),
    /// `$writememh` and `$writememb`
    Store(Arc<Listing>),
    /// Ends the simulation.
    Finish,
    Load(Arc<Contents>),
    Dump(DumpTask),
    /// Says that no branch fits, or more than one, unless the process runs again at this time.
    Report(Arc<str>),
    /// `$info` and its relatives, and what an assertion says.
    Say(Arc<Say>),
    /// The end of a function, or of a process that runs once.
    End,
}

#[derive(Clone, Debug)]
pub(crate) struct Case {
    pub(crate) kind: CaseKind,
    pub(crate) subject: ExprId,
    /// The labels, and where to go on.
    pub(crate) items: Vec<(ExprId, u32)>,
    pub(crate) other: u32,
    /// Whether the labels are all values that there are.
    pub(crate) is_full: bool,
}

/// A time to wait, in steps of the precision.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Delay {
    Fixed(u64),
    /// A value times so many steps.
    Scaled(ExprId, u64),
}

/// The delays of a continuous assignment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Delays {
    pub(crate) rise: Delay,
    pub(crate) fall: Delay,
    /// Without one it is the shorter of the others.
    pub(crate) off: Option<Delay>,
}

/// A list of steps with their places in the text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Code {
    pub(crate) ops: Vec<Op>,
    pub(crate) places: Vec<Place>,
}

impl Code {
    /// Adds a step and returns its number.
    pub(crate) fn push(&mut self, op: Op, place: Place) -> usize {
        self.ops.push(op);
        self.places.push(place);
        self.ops.len() - 1
    }

    /// The number of the next step.
    pub(crate) fn next(&self) -> u32 {
        self.ops.len() as u32
    }

    /// Lets the jump at `op` go to the next step.
    pub(crate) fn land(&mut self, op: usize) {
        let next = self.next();
        if let Some(Op::Jump(to) | Op::Unless(_, to)) = self.ops.get_mut(op) {
            *to = next;
        }
    }
}

/// One term of an event control.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Term {
    /// Any change of the signal itself.
    Change,
    /// An edge of one bit of it.
    Bit(Edge, u32),
    /// A change of an expression, whose last value is kept in a signal.
    Edge { edge: Edge, value: ExprId, last: SignalId },
}

/// A sequence of steps that runs beside others: an `initial`, an `always` or a part of a `fork`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Process {
    pub(crate) code: CodeId,
    /// Its first step.
    pub(crate) start: u32,
    /// The process whose `fork` starts it. Others begin at time zero.
    pub(crate) parent: Option<u32>,
    /// Its own variables, if it can run several times at once.
    pub(crate) frame: Option<u32>,
    /// The program that it belongs to.
    pub(crate) program: Option<u32>,
}

/// An event that clocking blocks and properties count.
#[derive(Clone, Debug)]
pub(crate) struct Clock {
    /// Changes when the event has come and the samples are taken.
    pub(crate) event: SignalId,
    pub(crate) samples: Vec<Sample>,
    /// The numbers of the assertions that it leads.
    pub(crate) rules: Vec<u32>,
    pub(crate) histories: Vec<History>,
}

/// An input of a clocking block.
#[derive(Clone, Debug)]
pub(crate) struct Sample {
    pub(crate) target: Target,
    pub(crate) value: ExprId,
    /// The signals that it reads with those that have their values from before the present time, or
    /// nothing if it is about the present.
    pub(crate) before: Arc<[(SignalId, SignalId)]>,
}

/// A value for an output of a clocking block.
#[derive(Clone, Debug)]
pub(crate) struct Drive {
    pub(crate) clock: u32,
    pub(crate) target: Target,
    pub(crate) value: ExprId,
    /// After so many events.
    pub(crate) cycles: Option<ExprId>,
    /// The skew in ticks.
    pub(crate) delay: u64,
}

/// The steps of a named block or a task in one process, without the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extent {
    pub(crate) process: u32,
    pub(crate) start: u32,
    pub(crate) end: u32,
}

/// A place where a process waits for events. Tasks are written out for every use, so each belongs
/// to one process.
#[derive(Clone, Debug, Default)]
pub(crate) struct Site {
    pub(crate) process: u32,
    /// Whether not the process waits, but values of [`Op::LaterAt`].
    pub(crate) holds_values: bool,
    /// Whether it belongs to `wait (condition)`, which looks again, and not to an event control.
    pub(crate) is_condition: bool,
    pub(crate) terms: Vec<Term>,
    /// Terms that count only while a value is true.
    pub(crate) conditions: Vec<(u32, ExprId)>,
}

/// The input of a path through a module.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Origin {
    pub(crate) signal: SignalId,
    pub(crate) start: u32,
    pub(crate) edge: Edge,
    /// Its value before.
    pub(crate) last: SignalId,
    /// The time of its last change, plus 1.
    pub(crate) moment: SignalId,
}

/// The delays from one input to one bit of an output.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PathDelay {
    pub(crate) origin: u32,
    pub(crate) condition: Option<ExprId>,
    /// Whether it counts only if the condition of no other path holds.
    pub(crate) is_otherwise: bool,
    /// By the change of the output.
    pub(crate) delays: [u64; 12],
}

/// A continuous assignment, or a gate.
#[derive(Clone, Debug)]
pub(crate) struct Assign {
    pub(crate) value: ExprId,
    /// The driver, and the lowest bit of the value that it gets.
    pub(crate) drivers: Vec<(DriverId, u32)>,
    /// The delays, the signal with the value that is on its way, and the one that counts changes of mind.
    pub(crate) delays: Option<(Delays, SignalId, SignalId)>,
    /// If there are any, they decide the delay.
    pub(crate) paths: Vec<PathDelay>,
    pub(crate) place: Place,
}

/// What gives a value to a part of a net.
#[derive(Clone, Debug)]
pub(crate) struct Driver {
    pub(crate) net: SignalId,
    pub(crate) start: u32,
    pub(crate) width: u32,
    pub(crate) strengths: Strengths,
    pub(crate) place: Place,
    /// Its own value, if the net has others that it competes with.
    pub(crate) own: Option<SignalId>,
    /// Whether the netlist outside is the driver.
    pub(crate) is_outside: bool,
    /// Whether it is what switches in both directions bring from other nets.
    pub(crate) is_linked: bool,
}

impl Driver {
    /// The limbs of the net that it reaches.
    pub(crate) const fn limbs(&self) -> std::ops::Range<usize> {
        (self.start / LIMB) as usize..(self.start + self.width).div_ceil(LIMB) as usize
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Function {
    pub(crate) arguments: Vec<SignalId>,
    pub(crate) result: SignalId,
    pub(crate) signed: bool,
    /// All its variables, if it is automatic and gets them anew for every call.
    pub(crate) locals: Option<Vec<SignalId>>,
    pub(crate) code: CodeId,
    /// How deep its expressions are.
    pub(crate) height: u32,
    /// Whether more than its arguments may decide its result: a signal outside, or the time.
    pub(crate) varies: bool,
}

/// The words that `$readmemh` puts into an array.
#[derive(Clone, Debug)]
pub(crate) struct Contents {
    pub(crate) signal: SignalId,
    /// The first bit and the value of each word.
    pub(crate) words: Vec<(u32, Bits)>,
}

/// A task about the file with the changes of signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DumpTask {
    /// Names the file.
    File(Arc<str>),
    /// Begins with the signals of [`Design::dumps`] under this number.
    Variables(usize),
    On,
    Off,
    All,
    Flush,
    /// The most bytes of the file.
    Limit(u64),
}

/// The signals that one `$dumpvars` writes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Dump {
    pub(crate) names: Vec<Declaration>,
    /// By the numbers in `names`.
    pub(crate) signals: Vec<Dumped>,
}

/// A signal in a file, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Dumped {
    pub(crate) signal: SignalId,
    pub(crate) start: u32,
    pub(crate) width: u32,
}

/// What a display task writes.
#[derive(Clone, Debug)]
pub(crate) struct Message {
    pub(crate) pieces: Vec<Piece>,
    /// Whether the line ends.
    pub(crate) ends_line: bool,
    /// Whether it shows the values at the end of the present time.
    pub(crate) waits: bool,
    /// The number of the file that it goes to, instead of the output of the simulation.
    pub(crate) to: Option<ExprId>,
}

/// How bad something is that a module says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Severity {
    /// A text without a place, as that of `$display`.
    Plain,
    Info,
    Warning,
    Error,
    /// This also ends the simulation.
    Fatal,
}

/// A message with its place and time.
#[derive(Clone, Debug)]
pub(crate) struct Say {
    pub(crate) severity: Severity,
    /// The place in the text, and what speaks there.
    pub(crate) before: String,
    pub(crate) message: Message,
    pub(crate) when: Moment,
}

impl Message {
    pub(crate) fn for_each_expr(&self, visit: &mut impl FnMut(ExprId)) {
        self.to.iter().for_each(|to| visit(*to));
        for piece in &self.pieces {
            let Piece::Value(shown, _) = piece else { continue };
            if let Shown::Vector(id) | Shown::Real(id) | Shown::Text(id) | Shown::Pattern(id, _) =
                shown
            {
                visit(*id);
            }
        }
    }
}

/// How `%t` shows the time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TimeFormat {
    /// The unit, as a power of ten of a second.
    pub(crate) unit: i32,
    pub(crate) digits: usize,
    pub(crate) suffix: Arc<str>,
    pub(crate) width: usize,
}

/// Words of a memory that are written to a file.
#[derive(Clone, Debug)]
pub(crate) struct Listing {
    pub(crate) name: ExprId,
    pub(crate) signal: SignalId,
    pub(crate) style: Style,
    /// The first bit of each word in the signal.
    pub(crate) words: Vec<u32>,
    pub(crate) width: u32,
}

#[derive(Clone, Debug)]
pub(crate) enum Piece {
    Text(String),
    Value(Shown, Format),
}

/// A value in a text.
#[derive(Clone, Debug)]
pub(crate) enum Shown {
    Vector(ExprId),
    Real(ExprId),
    /// A text in the pool.
    Text(ExprId),
    /// Anything, as `%p` shows it.
    Pattern(ExprId, Arc<Data>),
    /// One bit of a signal with its strength.
    Strength(SignalId, u32),
}

/// The letter behind the percent sign and what stands between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Format {
    pub(crate) style: Style,
    /// The least number of characters, or that of the greatest value.
    pub(crate) width: Option<usize>,
    /// Digits behind the point of a real number.
    pub(crate) digits: Option<usize>,
    pub(crate) is_left: bool,
    pub(crate) fills_with_zeros: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Style {
    Decimal,
    Binary,
    Octal,
    Hexadecimal,
    Character,
    Text,
    /// Steps of the precision in the unit of the module.
    Time(u64),
    /// `e`, `f` or `g`, or a blank for numbers without a format.
    Real(char),
}

/// A port of the module that a netlist places.
#[derive(Clone, Debug)]
pub(crate) struct Port {
    pub(crate) name: String,
    pub(crate) signal: SignalId,
    pub(crate) start: u32,
    pub(crate) width: u32,
    /// The numbers of the first and the last bit of a vector.
    pub(crate) range: Option<(i64, i64)>,
    /// The drivers for what comes from outside, a strong one and a weaker one.
    pub(crate) inputs: Vec<DriverId>,
    pub(crate) is_output: bool,
    /// Whether it has real numbers, each on a pin of its own.
    pub(crate) is_real: bool,
}

impl Port {
    /// How many pins it has.
    pub(crate) const fn pins(&self) -> u32 {
        if self.is_real { self.width / LIMB } else { self.width }
    }
}

/// A port that the netlist connects.
#[derive(Clone, Debug)]
pub(crate) enum Connection {
    /// The number of a digital port.
    Port(usize),
    /// Terminals of the analog half, from the left bit of the port.
    Nodes { name: String, first: usize, count: usize },
}

/// A hidden pin at a node of the analog half.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Joint {
    /// The path of the port that is there.
    pub name: String,
    /// The number of the terminal.
    pub terminal: usize,
}

/// What a node of the netlist is connected to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The pin with this number.
    Pin(usize),
    /// The terminal of the analog half with this number.
    Terminal(usize),
}

/// A number that the analog half of the module sets.
#[derive(Clone, Debug)]
pub struct Heard {
    /// The variable of the analog half, and which of its elements.
    pub variable: String,
    /// See above.
    pub element: u32,
    pub(crate) signal: SignalId,
    pub(crate) start: u32,
    pub(crate) width: u32,
    pub(crate) is_real: bool,
    /// It counts events, so a change of it is one.
    pub(crate) is_event: bool,
}

/// A number that the analog half reads.
#[derive(Clone, Debug)]
pub struct Told {
    /// The variable of the analog half, and which of its elements.
    pub variable: String,
    /// See above.
    pub element: u32,
    pub(crate) value: ExprId,
    pub(crate) is_real: bool,
}

/// A module that is ready to run. Everything that changes is in a [`Machine`](crate::Machine).
#[derive(Clone, Debug, Default)]
pub struct Design {
    pub(crate) name: String,
    /// The precision of time, as a power of ten of a second.
    pub(crate) precision: i32,
    pub(crate) signals: Vec<Signal>,
    /// Those with numbers in the pool, and their types.
    pub(crate) pooled: Vec<(SignalId, Arc<Data>)>,
    pub(crate) texts: Texts,
    /// The size of the store.
    pub(crate) limbs: usize,
    pub(crate) exprs: Vec<Expr>,
    pub(crate) codes: Vec<Code>,
    /// Every process, in the order of the text.
    pub(crate) processes: Vec<Process>,
    /// What runs at the end of the simulation.
    pub(crate) finals: Vec<CodeId>,
    /// The text for each `cover`, and the signal that counts how often it was true.
    pub(crate) covers: Vec<(String, SignalId)>,
    /// What each [`Op::Disable`] ends.
    pub(crate) extents: Vec<Vec<Extent>>,
    /// The variables that several processes have at the same time, each for itself.
    pub(crate) frames: Vec<Vec<SignalId>>,
    /// Whether there is a `join_any` or `join_none`.
    pub(crate) has_loose_forks: bool,
    pub(crate) clocks: Vec<Clock>,
    pub(crate) rules: Vec<Rule>,
    /// Signals, each with one that has its value from before the present time.
    pub(crate) shadows: Vec<(SignalId, SignalId)>,
    /// How many `initial` each program has.
    pub(crate) programs: Vec<u32>,
    /// Changes with every mailbox and process, for those that wait for the value of a function of
    /// them.
    pub(crate) pulse: Option<SignalId>,
    /// The types of messages in mailboxes.
    pub(crate) kinds: Vec<Arc<Data>>,
    pub(crate) holds: Vec<Hold>,
    pub(crate) primitives: Vec<Sequential>,
    pub(crate) groups: Vec<Group>,
    pub(crate) origins: Vec<Origin>,
    /// The initial values in declarations, which come before all processes.
    pub(crate) setup: Code,
    pub(crate) sites: Vec<Site>,
    pub(crate) assigns: Vec<Assign>,
    pub(crate) drivers: Vec<Driver>,
    pub(crate) functions: Vec<Function>,
    pub(crate) ports: Vec<Port>,
    pub(crate) heard: Vec<Heard>,
    pub(crate) told: Vec<Told>,
    /// The ports for the netlist, in their order.
    pub(crate) connections: Vec<Connection>,
    /// Where nodes of the analog half meet pins that the netlist does not see. These pins come
    /// after all others.
    pub(crate) joints: Vec<Joint>,
    /// The analog half, and how many terminals it has.
    pub(crate) models: Option<Arc<Models>>,
    pub(crate) terminals: usize,
    pub(crate) dumps: Vec<Dump>,
    /// Calculations at one point of time.
    pub(crate) most_work: u64,
    pub(crate) bits: usize,
    pub(crate) parts: usize,
}

impl Design {
    pub(crate) fn signal(&self, id: SignalId) -> &Signal {
        &self.signals[id.index()]
    }

    pub(crate) fn expr(&self, id: ExprId) -> &Expr {
        &self.exprs[id.index()]
    }

    /// Enters a signal. The caller counts its bits.
    pub(crate) fn add_signal(&mut self, width: u32, fill: Fill, net: Option<NetKind>) -> SignalId {
        let limb = self.limbs as u32;
        self.limbs += limbs(width);
        let (watches, rivals) = (Vec::new(), Vec::new());
        self.signals.push(Signal {
            limb,
            width,
            fill,
            net,
            is_real: false,
            settles: false,
            watches,
            rivals,
            graded: Vec::new(),
            holding: None,
        });
        SignalId(self.signals.len() as u32 - 1)
    }

    /// Everything that `id` reads. Functions count with their arguments alone.
    pub(crate) fn reads(&self, id: ExprId, found: &mut Vec<SignalId>) {
        match &self.expr(id).node {
            Node::Signal(signal) => found.push(*signal),
            Node::Read(location) => found.push(location.signal),
            Node::Passed(Source::Net(signal, _), ..) => found.push(*signal),
            Node::Effect(effect) if matches!(**effect, Effect::Inquire(_)) => {
                found.extend(self.pulse);
            }
            _ => {}
        }
        for_each_operand(&self.expr(id).node, |operand| self.reads(operand, found));
    }

    /// Whether an expression is the same at all times.
    pub(crate) fn reads_nothing(&self, id: ExprId) -> bool {
        !self.varies(id, None)
    }

    /// Whether the value of an expression can change. In a function, its own signals and calls of
    /// itself do not count: these are the signals from a number on.
    pub(crate) fn varies(&self, id: ExprId, inside: Option<(FunctionId, u32)>) -> bool {
        let is_outside = |signal: SignalId| inside.is_none_or(|(_, first)| signal.0 < first);
        let node = &self.expr(id).node;
        let mut found = match node {
            Node::Time(_) | Node::Real(RealOp::Time(_), _) | Node::Effect(_) => true,
            Node::Pooled(op, _) if matches!(**op, Pooled::Shuffle | Pooled::Search(_)) => true,
            Node::Signal(signal) => is_outside(*signal),
            Node::Read(location) => is_outside(location.signal),
            Node::Call(function, _) if inside.is_some_and(|(own, _)| own == *function) => false,
            Node::Call(function, _) => self.functions[function.index()].varies,
            _ => false,
        };
        for_each_operand(node, |operand| found = found || self.varies(operand, inside));
        found
    }

    /// Whether an expression uses a function.
    pub(crate) fn calls(&self, id: ExprId) -> bool {
        let node = &self.expr(id).node;
        let mut found = matches!(node, Node::Call(..));
        for_each_operand(node, |operand| found |= self.calls(operand));
        found
    }

    /// How many nodes lie below each other in an expression with this node on top.
    pub(crate) fn height_of(&self, node: &Node) -> u32 {
        let mut height = 0;
        for_each_operand(node, |operand| height = height.max(self.expr(operand).height));
        height + 1
    }

    /// The name of the module.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Bits of all signals and memories, of which every instance has its own copy.
    #[must_use]
    pub const fn bits(&self) -> usize {
        self.bits
    }

    /// Statements, operators and instances, as [`Limits`](crate::Limits) counts them.
    #[must_use]
    pub const fn parts(&self) -> usize {
        self.parts
    }

    /// The numbers that come from the analog half.
    #[must_use]
    pub fn heard(&self) -> &[Heard] {
        &self.heard
    }

    /// The numbers for the analog half.
    #[must_use]
    pub fn told(&self) -> &[Told] {
        &self.told
    }

    /// The step of time as a power of ten of a second.
    #[must_use]
    pub const fn precision(&self) -> i32 {
        self.precision
    }

    /// Every bit of every port that the netlist connects, in the order of the ports and the
    /// highest bit of a vector first: the name of the port, and what is behind it.
    pub fn ends(&self) -> impl Iterator<Item = (&str, End)> {
        let mut pin = 0;
        self.connections.iter().flat_map(move |connection| {
            let (name, count, first) = match connection {
                Connection::Nodes { name, first, count } => (name, *count, End::Terminal(*first)),
                Connection::Port(index) => {
                    let port = &self.ports[*index];
                    let count = port.pins() as usize;
                    pin += count;
                    (&port.name, count, End::Pin(pin - count))
                }
            };
            (0..count).map(move |at| match first {
                End::Pin(first) => (name.as_str(), End::Pin(first + at)),
                End::Terminal(first) => (name.as_str(), End::Terminal(first + at)),
            })
        })
    }

    /// What the last pins of [`Design::pins`] are joined to, in their order.
    #[must_use]
    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    /// The analog half, if there is one.
    #[must_use]
    pub const fn models(&self) -> Option<&Arc<Models>> {
        self.models.as_ref()
    }

    /// Whether anything happens outside of the analog half. Without that the module is a device
    /// like any other, and nobody has to run it.
    #[must_use]
    pub fn is_digital(&self) -> bool {
        let has_pins = !(self.ports.is_empty() && self.heard.is_empty() && self.told.is_empty());
        let has_code = !(self.processes.is_empty() && self.finals.is_empty());
        let has_drivers = !(self.drivers.is_empty() && self.assigns.is_empty());
        let has_parts = !(self.primitives.is_empty() && self.groups.is_empty());
        self.models.is_none() || has_pins || has_code || has_drivers || has_parts
    }

    /// How many terminals the analog half has.
    #[must_use]
    pub const fn terminals(&self) -> usize {
        self.terminals
    }

    /// The vectors among the ports: the name, the first and the last pin, and the numbers of the
    /// first and the last bit.
    pub fn buses(&self) -> impl Iterator<Item = (&str, std::ops::Range<usize>, (i64, i64))> {
        let mut end = 0;
        self.ports.iter().filter_map(move |port| {
            let start = end;
            end += port.pins() as usize;
            let range = port.range.filter(|_| port.pins() > 1 && !port.is_real)?;
            Some((&*port.name, start..end, range))
        })
    }

    /// Whether it uses what the machine only has for test benches: a `fork`, objects, clocks, assertions over time and programs.
    pub(crate) fn is_bench(&self) -> bool {
        let is_object = |expr: &Expr| matches!(expr.node, Node::Effect(_));
        let is_tie = |op: &Op| matches!(op, Op::Fork(..) | Op::Request(_));
        self.has_loose_forks
            || !(self.clocks.is_empty() && self.programs.is_empty() && self.frames.is_empty())
            || self.pulse.is_some()
            || self.codes.iter().any(|code| code.ops.iter().any(is_tie))
            || self.exprs.iter().any(is_object)
    }

    /// Whether it makes texts, lists or maps while it runs.
    pub(crate) fn has_pool(&self) -> bool {
        !self.pooled.is_empty()
            || self.exprs.iter().any(|expr| matches!(expr.node, Node::Pooled(..)))
    }

    /// The pins for the netlist: every bit of every port, in the order of the ports and the highest
    /// bit of a vector first.
    pub fn pins(&self) -> impl Iterator<Item = Pin<'_>> {
        self.ports.iter().flat_map(|port| {
            (0..port.pins()).rev().map(move |bit| Pin {
                port: &port.name,
                bit: (port.pins() > 1).then_some(bit),
                is_real: port.is_real,
                is_input: !port.inputs.is_empty(),
                is_output: port.is_output,
            })
        })
    }

    /// The numbers of the pins that switches in both directions connect, for each such network.
    pub fn tied_pins(&self) -> impl Iterator<Item = Vec<usize>> {
        self.groups.iter().map(|group| {
            let bits: BTreeSet<(u32, u32)> =
                group.terminals.iter().map(|end| (end.net.0, end.bit)).collect();
            let places = self.ports.iter().flat_map(|port| {
                (0..port.pins()).rev().map(|bit| (port.signal.0, port.start + bit))
            });
            places.enumerate().filter(|(_, bit)| bits.contains(bit)).map(|(pin, _)| pin).collect()
        })
    }
}

impl Op {
    /// Goes through the expressions of a step.
    pub(crate) fn for_each_expr(&self, mut visit: impl FnMut(ExprId)) {
        match self {
            Self::Assign(target, value) | Self::Later(target, value, _) => {
                visit(*value);
                target.for_each_index(&mut visit);
                if let Self::Later(_, _, Some(Delay::Scaled(delay, _))) = self {
                    visit(*delay);
                }
            }
            Self::LaterAt(target, value, count, _) => {
                visit(*value);
                visit(*count);
                target.for_each_index(&mut visit);
            }
            Self::Unless(condition, _) => visit(*condition),
            Self::Case(case) => {
                visit(case.subject);
                case.items.iter().for_each(|(label, _)| visit(*label));
            }
            Self::Wait(Delay::Scaled(delay, _)) => visit(*delay),
            Self::Display(message) | Self::Monitor(message, _) => message.for_each_expr(&mut visit),
            Self::Jump(_) | Self::Wait(_) | Self::Await(_) | Self::Trigger(_) => {}
            Self::WaitFork | Self::DisableFork | Self::Enter(_) => {}
            Self::Tick(_) | Self::Exit(_) | Self::Disarm(_) => {}
            Self::Drive(drive) => {
                visit(drive.value);
                drive.cycles.iter().for_each(|cycles| visit(*cycles));
                drive.target.for_each_index(&mut visit);
            }
            Self::Request(request) => request.for_each_expr(&mut visit),
            Self::Format(target, message) => {
                target.for_each_index(&mut visit);
                message.for_each_expr(&mut visit);
            }
            Self::Close(id) => visit(*id),
            Self::Store(listing) => visit(listing.name),
            Self::TimeFormat(_) => {}
            Self::Release(target, _) => target.for_each_index(&mut visit),
            Self::Hold(_) | Self::Fork(..) | Self::Disable(_) | Self::MonitorSwitch(_) => {}
            Self::Say(say) => say.message.for_each_expr(&mut visit),
            Self::Finish | Self::Load(_) | Self::Dump(_) | Self::Report(_) | Self::End => {}
        }
    }
}

impl Target {
    pub(crate) fn for_each_index(&self, visit: &mut impl FnMut(ExprId)) {
        self.parts.iter().for_each(|part| part.for_each_index(visit));
    }
}

impl Effect {
    fn for_each_expr(&self, visit: &mut impl FnMut(ExprId)) {
        match self {
            Self::Open(id, _) | Self::Character(id) | Self::IsAtEnd(id) | Self::Position(id) => {
                visit(*id);
            }
            Self::Random(_, _, _, numbers) => numbers.iter().for_each(|id| visit(*id)),
            Self::Return(a, b) => [a, b].into_iter().for_each(|id| visit(*id)),
            Self::Line(id, target) | Self::Error(id, target) => {
                visit(*id);
                target.for_each_index(visit);
            }
            Self::Scan(Scanned::File(id) | Scanned::Text(id), pieces) => {
                visit(*id);
                for piece in pieces {
                    if let ScanPiece::Value(_, _, Some((target, _))) = piece {
                        target.for_each_index(visit);
                    }
                }
            }
            Self::Move(id, distance) => {
                visit(*id);
                distance.iter().for_each(|(a, b)| [a, b].into_iter().for_each(|id| visit(*id)));
            }
            Self::Pop(pop) => {
                visit(pop.queue);
                pop.target.for_each_index(visit);
            }
            Self::Walk(walk) => {
                visit(walk.map);
                visit(walk.from);
                walk.target.for_each_index(visit);
            }
            Self::Dice(seed) => seed.iter().for_each(|seed| visit(*seed)),
            Self::Ticked(_) => {}
            Self::Inquire(inquiry) => inquiry.for_each_expr(visit),
            Self::DiceBetween(a, b) => [a, b].into_iter().for_each(|id| visit(*id)),
        }
    }
}

/// Goes through the operands of a node.
pub(crate) fn for_each_operand(node: &Node, mut visit: impl FnMut(ExprId)) {
    match node {
        Node::Constant(_) | Node::Time(_) | Node::Signal(_) => {}
        Node::Read(location) => location.for_each_index(&mut visit),
        Node::Effect(effect) => effect.for_each_expr(&mut visit),
        Node::Unary(_, value) | Node::Repeat(value, _) | Node::Resize(value, _) => visit(*value),
        Node::Binary(_, a, b, _) => [a, b].into_iter().for_each(|id| visit(*id)),
        Node::Conditional(all) => all.iter().for_each(|id| visit(*id)),
        Node::Concat(all) | Node::Call(_, all) | Node::Real(_, all) | Node::Table(_, all) => {
            all.iter().for_each(|id| visit(*id))
        }
        Node::Passed(source, gateway, ..) => {
            if let Source::Value(value) = source {
                visit(*value);
            }
            gateway.enable.iter().for_each(|(enable, _)| visit(*enable));
        }
        Node::Switched { data, enable, .. } => [data, enable].into_iter().for_each(|id| visit(*id)),
        Node::Pooled(op, all) => {
            all.iter().for_each(|id| visit(*id));
            match &**op {
                Pooled::Format(message) => message.for_each_expr(&mut visit),
                Pooled::Search(search) => search.with.iter().for_each(|id| visit(*id)),
                _ => {}
            }
        }
    }
}

/// One bit of a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin<'a> {
    /// The name of the port.
    pub port: &'a str,
    /// Its place in the port, if that has several bits, counted from the lowest one.
    pub bit: Option<u32>,
    /// Whether it has a real number instead of a level.
    pub is_real: bool,
    /// Whether it reads its node.
    pub is_input: bool,
    /// Whether it drives its node.
    pub is_output: bool,
}
