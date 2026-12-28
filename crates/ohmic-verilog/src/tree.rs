//! What the text says, before anything has a meaning.

use std::collections::HashSet;
use std::sync::Arc;

use ohmic_veriloga::text::Token;
use ohmic_veriloga::{Place, Problem};

use crate::number::Literal;
use crate::primitive::Table;

/// A name with its place.
#[derive(Clone, Debug)]
pub(crate) struct Word {
    pub(crate) text: Arc<str>,
    pub(crate) place: Place,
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
}

/// What stands in brackets after a name.
#[derive(Clone, Debug)]
pub(crate) enum Choice {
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
    /// `fork ... join`
    Fork(Option<Word>, Vec<Declaration>, Vec<Statement>),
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
}

/// The two ends in brackets.
#[derive(Clone, Debug)]
pub(crate) struct Range {
    pub(crate) left: Expr,
    pub(crate) right: Expr,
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
#[derive(Clone, Debug)]
pub(crate) struct Type {
    /// Nothing if a port says only its direction.
    pub(crate) kind: Option<Kind>,
    pub(crate) signed: bool,
    pub(crate) range: Option<Range>,
    /// The discipline of a net in Verilog-AMS, and whether that is a continuous one.
    pub(crate) discipline: Option<(Arc<str>, bool)>,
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
