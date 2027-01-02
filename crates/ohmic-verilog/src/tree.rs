//! What the text says, before anything has a meaning.

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_veriloga::text::Token;
use ohmic_veriloga::{Place, Problem};

use crate::bits::Bit;
use crate::number::Literal;
use crate::primitive::Table;

/// A name with its place.
#[derive(Clone, Debug)]
pub struct Word {
    /// The name, without the backslash of an escaped one.
    pub text: Arc<str>,
    /// Where it stands.
    pub place: Place,
}

/// An expression.
#[derive(Clone, Debug)]
pub(crate) struct Expr {
    pub(crate) kind: ExprKind,
    pub(crate) place: Place,
    /// The number of expressions inside each other.
    pub(crate) height: u16,
}

#[derive(Clone, Debug)]
pub(crate) enum ExprKind {
    Number(Literal),
    Text(Arc<str>),
    /// A name, with the elements and bits that are chosen.
    Name(Word, Vec<Choice>),
    Unary(Unary, Box<Expr>),
    Binary(Binary, Box<[Expr; 2]>),
    /// A condition and the two values.
    Conditional(Box<[Expr; 3]>),
    Concat(Vec<Expr>),
    /// So many times the rest.
    Repeat(Box<Expr>, Vec<Expr>),
    Call(Word, Vec<Expr>),
    /// `$name(...)`
    System(Word, Vec<Expr>),
    /// So many bits of an expression from a bit on, for one element of an array of instances.
    Slice(Box<Expr>, u32, u32),
    /// `V(a, b)` or another value of the analog half, as it is written. In an event control also
    /// an event of it.
    Probe(Arc<[Token]>),
    /// `'0`, `'1`, `'x` or `'z`, which fills all bits.
    Fill(Bit),
    /// `10ns`: a number, and its unit as a power of ten of a second.
    Time(f64, i32),
    /// A type where a value could stand as well, as in `$bits(logic [7:0])`.
    Type(Arc<Type>),
    Cast(Cast, Box<Expr>),
    /// `'{a, b}`
    Pattern(Arc<Pattern>),
    /// `value inside {a, [b:c]}`
    Inside(Box<Expr>, Vec<Choice>),
    /// `{<<8{a, b}}`
    Stream(Arc<Stream>),
    /// `state.next(2)`: a name, and a function of its type or of the scope that it names.
    Method(Box<Expr>, Word, Vec<Expr>),
    /// `list.find with (item > 3)`: a method, and what follows it.
    With(Box<Expr>, Box<Expr>),
    /// `new[count]`, perhaps with an old array in parentheses.
    New(Box<Expr>, Option<Box<Expr>>),
    /// `new(...)`, which makes an object.
    Create(Vec<Expr>),
    Null,
    /// `$` in the index of a queue: its last element.
    Last,
    /// `.name(value)` among the arguments of a function, or an argument that is left out.
    Argument(Option<Word>, Option<Box<Expr>>),
}

/// What a value becomes by `kind'(value)`.
#[derive(Clone, Debug)]
pub(crate) enum Cast {
    /// A type, or a number of bits.
    To(Box<Expr>),
    Signed(bool),
}

/// The values for the parts of a structure or an array.
#[derive(Clone, Debug)]
pub(crate) struct Pattern {
    /// The type in front, if there is one.
    pub(crate) kind: Option<Expr>,
    /// How often the values repeat.
    pub(crate) count: Option<Expr>,
    pub(crate) items: Vec<(Key, Expr)>,
}

/// Which part a value in a pattern belongs to.
#[derive(Clone, Debug)]
pub(crate) enum Key {
    /// The next one.
    Next,
    /// The member with this name, the element with this index, or all parts of this type.
    Of(Expr),
    Default,
}

/// A stream of bits.
#[derive(Clone, Debug)]
pub(crate) struct Stream {
    /// Whether slices come in the opposite order, by `<<`.
    pub(crate) turns: bool,
    /// The number of bits in a slice, or a type that has as many.
    pub(crate) slice: Option<Expr>,
    pub(crate) parts: Vec<Expr>,
}

/// What stands in brackets after a name, or behind a point.
#[derive(Clone, Debug)]
pub(crate) enum Choice {
    /// A member of a structure, or something in the scope with the name before.
    Field(Word),
    One(Expr),
    /// `[a:b]`
    Range(Expr, Expr),
    /// `[a +: b]`
    Up(Expr, Expr),
    /// `[a -: b]`
    Down(Expr, Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unary {
    Plus,
    Minus,
    /// `!`
    Not,
    /// `~`
    Invert,
    And,
    Nand,
    Or,
    Nor,
    Xor,
    Xnor,
    /// Makes 0 of `x` and `z`, as a type with two states does.
    Settle,
    /// The number of bits that are 1.
    Ones,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
    And,
    Or,
    Xor,
    Xnor,
    AndAlso,
    OrElse,
    Equal,
    NotEqual,
    Same,
    NotSame,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    ShiftLeft,
    ShiftRight,
    ShiftRightSigned,
    /// `==?` and `!=?`, where `x` and `z` on the right side fit everything.
    Fits,
    FitsNot,
    /// How `casez` and `casex` compare.
    Open,
    Unknown,
}

/// What a procedural statement waits for.
#[derive(Clone, Debug)]
pub(crate) enum Timing {
    Delay(Expr),
    Events(Vec<EventTerm>),
    /// `@*`
    Reads,
    /// `repeat (n) @(...)` on the right side of an assignment.
    Repeat(Box<Expr>, Box<Self>),
    /// `##n`
    Cycles(Box<Expr>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Edge {
    Any,
    Rising,
    Falling,
}

#[derive(Clone, Debug)]
pub(crate) struct EventTerm {
    pub(crate) edge: Edge,
    pub(crate) value: Expr,
    /// Behind `iff`: only events count while this is true.
    pub(crate) condition: Option<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaseKind {
    Exact,
    /// `casez`
    Open,
    /// `casex`
    Unknown,
}

#[derive(Clone, Debug)]
pub(crate) struct Statement {
    pub(crate) kind: StatementKind,
    pub(crate) place: Place,
}

#[derive(Clone, Debug)]
pub(crate) struct Assignment {
    pub(crate) target: Expr,
    pub(crate) value: Expr,
}

#[derive(Clone, Debug)]
pub(crate) struct CaseItem {
    /// Nothing for `default`.
    pub(crate) labels: Vec<Expr>,
    pub(crate) body: Statement,
}

#[derive(Clone, Debug)]
pub(crate) enum StatementKind {
    Empty,
    Block(Option<Word>, Vec<Declaration>, Vec<Statement>),
    /// `fork ... join` and its relatives.
    Fork(Option<Word>, Vec<Declaration>, Vec<Statement>, Join),
    /// `=` or `<=`, with the timing on its right side.
    Assign {
        assignment: Assignment,
        waits: Option<Timing>,
        is_blocking: bool,
    },
    If(Expr, Box<Statement>, Option<Box<Statement>>),
    Case(CaseKind, Expr, Vec<CaseItem>),
    For {
        first: Assignment,
        condition: Expr,
        next: Assignment,
        body: Box<Statement>,
    },
    While(Expr, Box<Statement>),
    Repeat(Expr, Box<Statement>),
    Forever(Box<Statement>),
    Timed(Timing, Box<Statement>),
    Wait(Expr, Box<Statement>),
    Task(Word, Vec<Expr>),
    /// `$name(...)`, where an argument can be empty.
    System(Word, Vec<Option<Expr>>),
    Disable(Word),
    /// `disable fork`
    DisableFork,
    /// `wait fork`
    WaitFork,
    /// `force` or the procedural `assign`.
    Hold {
        assignment: Assignment,
        is_force: bool,
    },
    /// `release` or `deassign`
    Release {
        target: Expr,
        is_force: bool,
    },
    Trigger(Word),
    /// `for` with declarations or several assignments.
    Loop(Box<Loop>),
    DoWhile(Box<Statement>, Expr),
    /// `foreach (array[i, j])`
    Foreach(Expr, Vec<Option<Word>>, Box<Statement>),
    Return(Option<Expr>),
    Break,
    Continue,
    /// `case (value) inside`
    CaseInside(Expr, Vec<(Vec<Choice>, Statement)>),
    /// `unique`, `unique0` or `priority` in front of an `if` or a `case`.
    Checked(Check, Box<Statement>),
    /// `void'(f(x));`
    Discard(Expr),
    /// The function of a value or of a scope alone, with its name in the text.
    Method(Box<Expr>, Word),
    /// `assert (condition) ... else ...`
    Claim(Box<Claim>),
}

/// An assertion about a property.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    /// Its kind, its name and what it does. The condition means nothing.
    pub(crate) claim: Claim,
    /// Its clock, or nothing if that is the default one.
    pub(crate) events: Option<Vec<EventTerm>>,
    /// `disable iff (condition)`
    pub(crate) disable: Option<Expr>,
    pub(crate) property: Property,
    pub(crate) place: Place,
}

#[derive(Clone, Debug)]
pub(crate) enum Property {
    /// The sequence is found from here on.
    Sequence(Sequence),
    /// It is never found from here on.
    Not(Sequence),
    /// `a |-> b`, or `a |=> b` if it does not overlap.
    Implies(Sequence, bool, Box<Self>),
    And(Vec<Self>),
    If(Expr, Box<Self>, Option<Box<Self>>),
}

#[derive(Clone, Debug)]
pub(crate) enum Sequence {
    Value(Expr),
    /// `a ##1 b ##2 c`
    Chain(Option<Box<Self>>, Vec<(Span, Self)>),
    Repeat(Box<Self>, Repetition, Span),
    Throughout(Expr, Box<Self>),
    Or(Vec<Self>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Repetition {
    /// `[*n]`
    Straight,
    /// `[->n]`
    Goto,
    /// `[=n]`
    Loose,
}

/// `2:3` in the brackets of a sequence.
#[derive(Clone, Debug)]
pub(crate) struct Span {
    pub(crate) least: Least,
    pub(crate) most: SpanEnd,
}

#[derive(Clone, Debug)]
pub(crate) enum Least {
    Zero,
    One,
    Value(Expr),
}

#[derive(Clone, Debug)]
pub(crate) enum SpanEnd {
    /// There is one number alone.
    Same,
    Value(Expr),
    /// `$`
    Open,
}

/// `clocking name @(posedge clk); ... endclocking`
#[derive(Clone, Debug)]
pub(crate) struct Clocking {
    pub(crate) name: Option<Word>,
    pub(crate) is_default: bool,
    pub(crate) events: Vec<EventTerm>,
    pub(crate) members: Vec<ClockMember>,
    pub(crate) place: Place,
}

/// A signal of a clocking block.
#[derive(Clone, Debug)]
pub(crate) struct ClockMember {
    pub(crate) direction: Direction,
    pub(crate) input: Option<Skew>,
    pub(crate) output: Option<Skew>,
    pub(crate) name: Word,
    /// What it stands for, if that has another name.
    pub(crate) value: Option<Expr>,
}

/// How long before or after its event a clocking block looks or drives.
#[derive(Clone, Debug)]
pub(crate) enum Skew {
    /// `#1step`: the value from before the present time.
    Step,
    Delay(Expr),
}

/// What a `fork` waits for: the end of all its parts, of the first one, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Join {
    All,
    Any,
    None,
}

impl Statement {
    /// The statements inside of it.
    fn for_each_part<'s>(&'s self, visit: &mut impl FnMut(&'s Self)) {
        match &self.kind {
            StatementKind::Block(_, _, all) | StatementKind::Fork(_, _, all, _) => {
                all.iter().for_each(visit);
            }
            StatementKind::If(_, yes, no) => {
                visit(yes);
                no.iter().for_each(|no| visit(no));
            }
            StatementKind::Case(_, _, items) => items.iter().for_each(|item| visit(&item.body)),
            StatementKind::CaseInside(_, items) => items.iter().for_each(|(_, body)| visit(body)),
            StatementKind::For { body, .. }
            | StatementKind::While(_, body)
            | StatementKind::Repeat(_, body)
            | StatementKind::Forever(body)
            | StatementKind::Timed(_, body)
            | StatementKind::Wait(_, body)
            | StatementKind::DoWhile(body, _)
            | StatementKind::Foreach(_, _, body)
            | StatementKind::Checked(_, body) => visit(body),
            StatementKind::Loop(parts) => visit(&parts.body),
            StatementKind::Claim(claim) => {
                claim.pass.iter().chain(&claim.fail).for_each(visit);
            }
            _ => {}
        }
    }

    /// Whether a `fork` is in it whose parts can still run when the statement has ended.
    pub(crate) fn has_loose_fork(&self) -> bool {
        let mut found = matches!(&self.kind, StatementKind::Fork(.., join) if *join != Join::All);
        self.for_each_part(&mut |part| found = found || part.has_loose_fork());
        found
    }
}

/// An immediate assertion.
#[derive(Clone, Debug)]
pub(crate) struct Claim {
    pub(crate) kind: ClaimKind,
    pub(crate) when: Moment,
    pub(crate) name: Option<Word>,
    pub(crate) condition: Expr,
    /// What happens if the condition is true, and if not.
    pub(crate) pass: Option<Statement>,
    pub(crate) fail: Option<Statement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClaimKind {
    Assert,
    Assume,
    Cover,
}

impl ClaimKind {
    /// What a message calls it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Assert => "assertion",
            Self::Assume => "assumption",
            Self::Cover => "cover",
        }
    }
}

/// When a message about something counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moment {
    Now,
    /// When all signals have settled: `#0`.
    Settled,
    /// At the end of the point of time: `final`.
    AtEnd,
}

/// The parts of a `for` statement.
#[derive(Clone, Debug)]
pub(crate) struct Loop {
    pub(crate) declarations: Vec<Declaration>,
    pub(crate) first: Vec<Statement>,
    pub(crate) condition: Option<Expr>,
    pub(crate) next: Vec<Statement>,
    pub(crate) body: Statement,
}

/// What has to be true of the branches of an `if` or a `case`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Check {
    /// Exactly one fits.
    Unique,
    /// One fits at most.
    UniqueOrNone,
    /// One fits at least.
    Priority,
}

impl Check {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Unique => "unique",
            Self::UniqueOrNone => "unique0",
            Self::Priority => "priority",
        }
    }
}

/// The two ends in brackets.
#[derive(Clone, Debug)]
pub(crate) struct Range {
    pub(crate) left: Expr,
    pub(crate) right: Expr,
    pub(crate) form: RangeForm,
}

/// What stands in the brackets of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RangeForm {
    /// Two ends.
    Ends,
    /// Only a number of elements, as `[4]` for `[0:3]`, or a type, which the keys of a map have.
    /// The left end has what is there, and the right end one less.
    Length,
    /// `[]`
    Open,
    /// `[$]`, or `[$:9]` with the greatest index in the right end.
    Queue { is_bounded: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NetKind {
    Wire,
    And,
    Or,
    /// `tri0`, `tri1`
    Pulled(bool),
    /// `supply0`, `supply1`
    Supply(bool),
    /// `uwire`, which has one driver.
    Single,
    /// `trireg` with its charge, which keeps its value when nothing drives it.
    Stored(Strength),
    /// `wreal`, whose values are real numbers.
    Real,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Input,
    Output,
    Inout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Net(NetKind),
    Reg,
    /// `integer`
    Integer,
    /// `time`
    Time,
    /// `real` and `realtime`
    Real,
    Event,
}

/// The type in a declaration.
#[derive(Clone, Debug, Default)]
pub(crate) struct Type {
    /// Nothing if a port says only its direction.
    pub(crate) kind: Option<Kind>,
    pub(crate) signed: bool,
    pub(crate) range: Option<Range>,
    /// The discipline of a net in Verilog-AMS, and whether that is a continuous one.
    pub(crate) discipline: Option<(Arc<str>, bool)>,
    /// A type that only SystemVerilog has, with all of its packed ranges.
    pub(crate) shape: Option<(Shape, Vec<Range>)>,
    /// `automatic` or `static` in front of a variable.
    pub(crate) is_automatic: Option<bool>,
    /// `const`: only its declaration gives it a value.
    pub(crate) is_constant: bool,
}

impl Type {
    pub(crate) fn of(kind: Kind) -> Self {
        Self { kind: Some(kind), ..Self::default() }
    }
}

/// The types of SystemVerilog.
#[derive(Clone, Debug)]
pub(crate) enum Shape {
    /// Bits: how many a word such as `int` stands for, and whether they have two states.
    Bits {
        width: Option<u32>,
        is_two_state: bool,
    },
    /// The name of a type or of an interface.
    Named(Word),
    /// `bus.master`, or `interface` alone.
    Interface(Option<Word>, Option<Word>),
    Record(Arc<Record>),
    Enum(Arc<Enum>),
    /// `string`
    Text,
    /// `mailbox #(type)`
    Mailbox(Arc<Type>),
    /// `type(value)`
    Of(Arc<Expr>),
}

/// `struct` or `union`
#[derive(Clone, Debug)]
pub(crate) struct Record {
    pub(crate) place: Place,
    pub(crate) is_union: bool,
    pub(crate) is_packed: bool,
    pub(crate) members: Vec<(Type, Vec<Declared>)>,
}

#[derive(Clone, Debug)]
pub(crate) struct Enum {
    pub(crate) place: Place,
    pub(crate) base: Option<Type>,
    pub(crate) members: Vec<EnumMember>,
}

/// `A`, `A = 3`, `A[4]` or `A[2:5]`
#[derive(Clone, Debug)]
pub(crate) struct EnumMember {
    pub(crate) name: Word,
    pub(crate) range: Option<(Expr, Option<Expr>)>,
    pub(crate) value: Option<Expr>,
}

/// One declared name.
#[derive(Clone, Debug)]
pub(crate) struct Declared {
    pub(crate) name: Word,
    /// The ranges of an array.
    pub(crate) array: Vec<Range>,
    pub(crate) value: Option<Expr>,
}

/// The strength of a driver for 0 and for 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Strengths {
    pub(crate) zero: Strength,
    pub(crate) one: Strength,
}

/// How strongly something drives a net, from the weakest one up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    /// Not at all.
    Open,
    /// A `trireg` with a small charge.
    Small,
    /// A `trireg` with a medium charge.
    Medium,
    /// `weak0` and `weak1`
    Weak,
    /// A `trireg` with a large charge.
    Large,
    /// `pull0` and `pull1`, as a resistor to a supply does.
    Pull,
    /// What reaches a pin from outside through a resistor or an analog node. It wins over
    /// resistors inside, and an output of the module wins over it.
    Outside,
    /// `strong0` and `strong1`, which gates and assignments have.
    Strong,
    /// `supply0` and `supply1`
    Supply,
}

impl Strength {
    pub(crate) const ALL: [Self; 9] = [
        Self::Open,
        Self::Small,
        Self::Medium,
        Self::Weak,
        Self::Large,
        Self::Pull,
        Self::Outside,
        Self::Strong,
        Self::Supply,
    ];

    /// What `%v` calls it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Open => "Hi",
            Self::Small => "Sm",
            Self::Medium => "Me",
            Self::Weak => "We",
            Self::Large => "La",
            Self::Pull | Self::Outside => "Pu",
            Self::Strong => "St",
            Self::Supply => "Su",
        }
    }

    /// Its number in the standard.
    pub(crate) const fn digit(self) -> u8 {
        match self {
            Self::Open => 0,
            Self::Small => 1,
            Self::Medium => 2,
            Self::Weak => 3,
            Self::Large => 4,
            Self::Pull | Self::Outside => 5,
            Self::Strong => 6,
            Self::Supply => 7,
        }
    }

    /// What is left of it behind a switch, by 7.12 and 7.13 of the standard.
    pub(crate) const fn passed(self, is_resistive: bool) -> Self {
        match (is_resistive, self) {
            (false, Self::Supply) => Self::Strong,
            (false, _) | (true, Self::Open | Self::Small) => self,
            (true, Self::Medium) => Self::Small,
            (true, Self::Weak | Self::Large) => Self::Medium,
            (true, Self::Pull | Self::Outside) => Self::Weak,
            (true, Self::Strong | Self::Supply) => Self::Pull,
        }
    }
}

impl Strengths {
    pub(crate) const STRONG: Self = Self { zero: Strength::Strong, one: Strength::Strong };
    pub(crate) const PULL: Self = Self { zero: Strength::Pull, one: Strength::Pull };
    pub(crate) const SUPPLY: Self = Self { zero: Strength::Supply, one: Strength::Supply };

    /// For one level alone. The other one is open.
    pub(crate) const fn only(level: bool, strength: Strength) -> Self {
        if level {
            Self { zero: Strength::Open, one: strength }
        } else {
            Self { zero: strength, one: Strength::Open }
        }
    }

    /// The same for one of the two levels.
    pub(crate) const fn half(self, level: bool) -> Self {
        Self::only(level, if level { self.one } else { self.zero })
    }
}

/// A parameter with its value.
#[derive(Clone, Debug)]
pub(crate) struct Preset {
    pub(crate) name: Word,
    pub(crate) value: Expr,
    /// `from (0:inf)` and the like, for the analog compiler.
    pub(crate) allowed: Arc<[Token]>,
}

#[derive(Clone, Debug)]
pub(crate) enum Declaration {
    Signals {
        direction: Option<Direction>,
        kind: Type,
        names: Vec<Declared>,
        /// Of the assignments in a declaration of nets.
        strengths: Strengths,
        delays: Vec<Expr>,
    },
    Parameters {
        is_local: bool,
        kind: Type,
        values: Vec<Preset>,
    },
    Genvar(Vec<Word>),
    /// `typedef`
    Named(Type, Declared),
    /// `parameter type`
    Types {
        is_local: bool,
        values: Vec<(Word, Option<Type>)>,
    },
    /// `import name::*;` or `import name::x;`
    Import(Vec<(Word, Option<Word>)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// A logic gate with one output, and whether that is inverted.
    And(bool),
    Or(bool),
    Xor(bool),
    /// `buf` and `not` with several outputs.
    Buffer(bool),
    /// `bufif0` and its relatives: the level that enables, and whether it inverts.
    Switched {
        active: bool,
        inverts: bool,
    },
    /// `pullup` and `pulldown`
    Pull(bool),
    /// `nmos` and its relatives: the level that enables, or none for a `cmos`, and whether it is
    /// resistive.
    Switch(Option<bool>, bool),
    /// `tran` and its relatives: the level that enables, if it has such an input, and whether it
    /// is resistive.
    Tie(Option<bool>, bool),
}

/// What an instance connects.
#[derive(Clone, Debug)]
pub(crate) enum Connections {
    Ordered(Vec<Option<Expr>>),
    Named(Vec<(Word, Option<Expr>)>),
    /// The same with `.*`, which connects all other ports to what has their name.
    Rest(Vec<(Word, Option<Expr>)>, Place),
}

#[derive(Clone, Debug)]
pub(crate) struct Instance {
    /// Empty if it has none, as a primitive may.
    pub(crate) name: Word,
    /// The range of an array of instances.
    pub(crate) range: Option<Range>,
    pub(crate) connections: Connections,
}

/// `(a => b) = 3;` in a `specify` block.
#[derive(Clone, Debug)]
pub(crate) struct Path {
    pub(crate) edge: Edge,
    pub(crate) inputs: Vec<Expr>,
    pub(crate) outputs: Vec<Expr>,
    /// Whether every bit of the inputs reaches every bit of the outputs.
    pub(crate) is_full: bool,
    pub(crate) when: When,
    pub(crate) delays: Vec<Expr>,
}

/// When a path counts.
#[derive(Clone, Debug)]
pub(crate) enum When {
    Always,
    If(Expr),
    /// `ifnone`: when no condition of another path holds.
    Otherwise,
}

/// One gate, or an array of them.
#[derive(Clone, Debug)]
pub(crate) struct Gates {
    pub(crate) place: Place,
    pub(crate) range: Option<Range>,
    pub(crate) ends: Vec<Expr>,
}

/// A part of a module.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    Declaration(Declaration),
    Assign {
        strengths: Strengths,
        delays: Vec<Expr>,
        assignments: Vec<Assignment>,
    },
    /// Something that only the analog compiler reads.
    Analog(Analog),
    Always(Statement),
    Initial(Statement),
    /// `always_comb` and its relatives, and `final`.
    Special(Special, Statement),
    Clocking(Box<Clocking>),
    /// The name of a `sequence` or `property`. Its text stands where it is used.
    Sequence(Word),
    /// `default clocking name;`
    DefaultClocking(Word),
    /// `default disable iff (condition);`
    DefaultDisable(Expr),
    /// `assert property (...)`
    Rule(Box<Rule>),
    /// The views of an interface.
    Modports(Vec<Modport>),
    Function(Arc<Routine>),
    Task(Arc<Routine>),
    Gates {
        gate: Gate,
        strengths: Strengths,
        delays: Vec<Expr>,
        instances: Vec<Gates>,
    },
    /// The delay of a path in a `specify` block.
    Path(Path),
    /// `defparam`, whose targets are parameters of other modules.
    Overrides(Vec<(Word, Expr)>),
    Instances {
        module: Word,
        /// Of a primitive.
        strengths: Option<Strengths>,
        /// Values for parameters, or the delays of a primitive.
        parameters: Connections,
        instances: Vec<Instance>,
    },
    For {
        variable: Word,
        /// Whether the `genvar` is declared here.
        is_new: bool,
        first: Expr,
        condition: Expr,
        next: Assignment,
        body: Block,
    },
    If {
        condition: Expr,
        yes: Block,
        no: Block,
    },
    Case {
        value: Expr,
        items: Vec<(Vec<Expr>, Block)>,
    },
    Block(Block),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Special {
    Combinational,
    Latch,
    Registers,
    Final,
    /// `$error(...);` outside of procedures, which speaks while the design is built.
    Message,
}

impl Special {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Combinational => "always_comb",
            Self::Latch => "always_latch",
            Self::Registers => "always_ff",
            Self::Final => "final",
            Self::Message => "a message",
        }
    }
}

/// What a module may do with the names of an interface.
#[derive(Clone, Debug)]
pub(crate) struct Modport {
    pub(crate) name: Word,
    /// Nothing for the direction of a function or task.
    pub(crate) names: Vec<(Option<Direction>, Word)>,
}

/// The items of a generate block, and its name.
#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub(crate) name: Option<Word>,
    pub(crate) items: Vec<Item>,
}

/// A function or task.
#[derive(Clone, Debug)]
pub(crate) struct Routine {
    pub(crate) name: Word,
    pub(crate) is_automatic: bool,
    /// Whether it is a function, perhaps one without a result.
    pub(crate) is_function: bool,
    /// The arguments that are other names for what is given.
    pub(crate) references: Vec<Arc<str>>,
    /// The type of the result; that of a task has no meaning.
    pub(crate) kind: Type,
    pub(crate) declarations: Vec<Declaration>,
    pub(crate) body: Vec<Statement>,
}

/// Powers of ten of a second: the unit and the precision of delays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Timescale {
    pub(crate) unit: i32,
    pub(crate) precision: i32,
}

#[derive(Clone, Debug)]
pub(crate) struct Module {
    pub(crate) name: Word,
    pub(crate) ports: Vec<Word>,
    /// How the ports look from outside, if that is not one by one under their own names.
    pub(crate) faces: Vec<Face>,
    pub(crate) items: Vec<Item>,
    pub(crate) timescale: Timescale,
    /// Whether an unknown name in a connection becomes a wire.
    pub(crate) has_implicit_nets: bool,
    /// The level that pulls inputs of instances that nothing is connected to.
    pub(crate) idle_level: Option<bool>,
    /// The names in its digital code. Nets with them are digital, if no discipline says more.
    pub(crate) used: HashSet<Arc<str>>,
    /// Whether it is a `connectmodule`.
    pub(crate) connects: bool,
    pub(crate) form: Form,
}

/// What has the form of a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Module,
    Interface,
    Program,
    Package,
    /// Declarations outside of everything else.
    Unit,
}

/// A port as an instance sees it: `.x(a)` or `{a, b}`.
#[derive(Clone, Debug)]
pub(crate) struct Face {
    /// Without one, it is connected by its place alone.
    pub(crate) name: Option<Arc<str>>,
    /// How many of the ports inside are behind it, one after the other.
    pub(crate) count: usize,
}

/// A user-defined primitive.
#[derive(Clone, Debug)]
pub(crate) struct Primitive {
    pub(crate) name: Word,
    pub(crate) inputs: usize,
    pub(crate) table: Arc<Table>,
}

/// Analog code of a module, as it is written.
#[derive(Clone, Debug)]
pub(crate) struct Analog {
    pub(crate) kind: AnalogKind,
    pub(crate) tokens: Arc<[Token]>,
}

#[derive(Clone, Debug)]
pub(crate) enum AnalogKind {
    /// `analog ...` or `analog initial ...`
    Block,
    Function(Word),
    Branch(Vec<Word>),
    Ground,
}

/// What a file has beside its modules. All of it belongs to Verilog-AMS.
#[derive(Clone, Debug, Default)]
pub(crate) struct File {
    /// What the parser warns about.
    pub(crate) warnings: Vec<Problem>,
    pub(crate) modules: Vec<Module>,
    pub(crate) primitives: Vec<Primitive>,
    /// Natures and disciplines, as they are written.
    pub(crate) kinds: Vec<Token>,
    pub(crate) has_rules: bool,
    pub(crate) connects: Vec<Connect>,
    pub(crate) resolves: Vec<Resolve>,
}

/// `connect module ...;`
#[derive(Clone, Debug)]
pub(crate) struct Connect {
    pub(crate) module: Word,
    pub(crate) is_split: bool,
    pub(crate) parameters: Connections,
    pub(crate) ends: Option<ConnectEnds>,
}

/// The disciplines and directions that a rule gives to the ports of its module.
#[derive(Clone, Debug)]
pub(crate) struct ConnectEnds {
    pub(crate) directions: Option<[Direction; 2]>,
    pub(crate) disciplines: [Arc<str>; 2],
}

/// `connect a, b resolveto c;`, or `exclude` in place of a discipline.
#[derive(Clone, Debug)]
pub(crate) struct Resolve {
    pub(crate) disciplines: Vec<Arc<str>>,
    pub(crate) to: Option<Arc<str>>,
}
