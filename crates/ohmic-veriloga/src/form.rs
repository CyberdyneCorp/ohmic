//! The checked form of a model, which later stages work on.
//!
//! No syntax is left in it: every name is resolved to an index, every conversion
//! between whole and real numbers is written out, and every part of the source that
//! means something is there. A module is a flat list of expressions, where operands
//! come before what uses them, and two trees of statements that refer to the list.

use std::sync::Arc;

use ohmic_base::Distribution;

use crate::print::Format;
use crate::problem::Problem;
use crate::source::{Place, Sources};

/// Declares an index into one of the lists of a [`Module`].
macro_rules! indices {
    ($($(#[$doc:meta])* $name:ident)*) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
            pub struct $name(u32);

            impl $name {
                /// The index for position `at`.
                #[must_use]
                pub const fn new(at: usize) -> Self {
                    Self(at as u32)
                }

                /// The position in the list.
                #[must_use]
                pub const fn index(self) -> usize {
                    self.0 as usize
                }
            }
        )*
    };
}

indices! {
    /// An entry of [`Module::disciplines`].
    DisciplineId
    /// An entry of [`Module::nodes`].
    NodeId
    /// An entry of [`Module::branches`].
    BranchId
    /// An entry of [`Module::parameters`].
    ParameterId
    /// An entry of [`Module::variables`].
    VariableId
    /// An entry of [`Module::functions`].
    FunctionId
    /// An entry of [`Module::noise`].
    NoiseId
    /// An entry of [`Module::exprs`].
    ExprId
}

/// What a file contains.
#[derive(Debug)]
pub struct Library {
    /// The modules in the order of the file.
    pub modules: Vec<Module>,
    /// What the author of the model should know.
    pub warnings: Vec<Problem>,
    /// The texts that every [`Place`] refers to.
    pub sources: Sources,
}

/// One model.
#[derive(Debug)]
pub struct Module {
    /// Its name.
    pub name: String,
    /// Where its name is given.
    pub place: Place,
    /// Kinds of nodes.
    pub disciplines: Vec<Discipline>,
    /// The terminals in their order, then the internal nodes. Ground is not listed.
    pub nodes: Vec<Node>,
    /// How many of the nodes are terminals.
    pub terminals: usize,
    /// Pairs of nodes that the model reads or drives.
    pub branches: Vec<Branch>,
    /// Parameters in the order of the file. The expressions of one use only those
    /// before it.
    pub parameters: Vec<Parameter>,
    /// Other names for the number of parallel devices, `$mfactor`.
    pub multiplier_aliases: Vec<String>,
    /// All variables, also those of blocks and functions.
    pub variables: Vec<Variable>,
    /// Functions in the order of the file. None calls itself, nor through others.
    pub functions: Vec<Function>,
    /// Noise sources.
    pub noise: Vec<NoiseSource>,
    /// All expressions. Operands come before what uses them.
    pub exprs: Vec<Expr>,
    /// What `analog initial` does, once before the first evaluation of an analysis.
    pub initial: Vec<Stmt>,
    /// What every evaluation does.
    pub analog: Vec<Stmt>,
    /// The texts, if messages of a running device may name a place in them.
    pub sources: Option<Arc<Sources>>,
}

/// A kind of node.
#[derive(Clone, Debug, PartialEq)]
pub struct Discipline {
    /// Its name, such as `electrical`.
    pub name: String,
    /// The quantity of a node, such as a voltage.
    pub potential: Option<Nature>,
    /// The quantity that adds up to zero at a node, such as a current.
    pub flow: Option<Nature>,
}

/// A physical quantity.
#[derive(Clone, Debug, PartialEq)]
pub struct Nature {
    /// Its name, such as `Voltage`.
    pub name: String,
    /// The function that reads it, such as `V`.
    pub access: String,
    /// Its unit.
    pub units: String,
    /// The smallest value that matters.
    pub abstol: f64,
}

/// A terminal or internal node.
#[derive(Clone, Debug)]
pub struct Node {
    /// Its name.
    pub name: String,
    /// Its kind.
    pub discipline: DisciplineId,
    /// Where it is declared.
    pub place: Place,
}

/// Two nodes with a quantity across and one through.
#[derive(Clone, Debug)]
pub struct Branch {
    /// The name, unless the branch is only known by its nodes. There is one unnamed
    /// branch for a pair of nodes; its use with swapped nodes is negated.
    pub name: Option<String>,
    /// The node where a positive flow enters the branch, or nothing for ground.
    pub high: Option<NodeId>,
    /// The node where it leaves.
    pub low: Option<NodeId>,
    /// Its kind, which both nodes agree with.
    pub discipline: DisciplineId,
    /// What the model does with it anywhere.
    pub uses: Uses,
}

/// Ways to use a branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// Its potential is read.
    pub reads_potential: bool,
    /// Its flow is read.
    pub reads_flow: bool,
    /// Something contributes to its potential.
    pub drives_potential: bool,
    /// Something contributes to its flow.
    pub drives_flow: bool,
}

/// What a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    /// A number of 64 bits with a fraction.
    Real,
    /// A whole number of 32 bits.
    Integer,
    /// A text.
    Text,
}

/// The elements of an array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Elements {
    /// The smallest index.
    pub first: i32,
    /// How many there are.
    pub count: usize,
}

/// Something that the user of the model sets.
#[derive(Clone, Debug)]
pub struct Parameter {
    /// Its name.
    pub name: String,
    /// Other names for it.
    pub aliases: Vec<String>,
    /// What it holds.
    pub value_type: Type,
    /// Whether the file gives the type. If not, it is that of the default value, and
    /// a user who gives another type must get an error and no rounded value.
    pub is_type_declared: bool,
    /// Its elements if it is an array.
    pub elements: Option<Elements>,
    /// The default value, or one for each element from the smallest index on.
    pub defaults: Vec<ExprId>,
    /// Which values are allowed, by the rules of [`Allowed`].
    pub allowed: Vec<Allowed>,
    /// Nobody can set it: a `localparam`.
    pub is_local: bool,
    /// It belongs to each device rather than to the model.
    pub is_instance: bool,
    /// What it means.
    pub description: String,
    /// Its unit.
    pub units: String,
    /// Where it is declared.
    pub place: Place,
}

/// A set of values for a parameter. A value must be in one of those with
/// `is_excluded` unset, if there are any, and in none of the others.
#[derive(Clone, Debug)]
pub struct Allowed {
    /// The values are forbidden.
    pub is_excluded: bool,
    /// The values.
    pub set: AllowedSet,
}

/// Values for [`Allowed`]. Their type is that of the parameter.
#[derive(Clone, Debug)]
pub enum AllowedSet {
    /// All between two ends. An end that is missing is infinite.
    Interval {
        /// The lower end.
        low: Option<Bound>,
        /// The upper end.
        high: Option<Bound>,
    },
    /// Only these.
    Values(Vec<ExprId>),
}

/// The end of an interval.
#[derive(Clone, Copy, Debug)]
pub struct Bound {
    /// Its value.
    pub value: ExprId,
    /// Whether the value itself is in the interval.
    pub is_included: bool,
}

/// A variable of the module, of a named or unnamed block, or of a function.
///
/// A function starts with zeros for all its variables on every call. Other variables
/// have their initial value at the beginning of an evaluation.
#[derive(Clone, Debug)]
pub struct Variable {
    /// Its name, with the names of its blocks or function and points in front.
    pub name: String,
    /// The function that it belongs to.
    pub function: Option<FunctionId>,
    /// What it holds.
    pub value_type: Type,
    /// Its elements if it is an array.
    pub elements: Option<Elements>,
    /// Values at the beginning, from the smallest index on. Without any, the
    /// variable is zero or an empty text.
    pub initial: Vec<ExprId>,
    /// The user can read it: a variable of the module with a description or unit.
    pub is_output: bool,
    /// An event reads it before the text sets it, and gets the value of the last point.
    pub is_recalled: bool,
    /// It is read before any statement sets it, and no event has to do with it.
    pub is_early: bool,
    /// What the digital half of the module does with it, if it does anything.
    pub border: Option<Side>,
    /// What it means.
    pub description: String,
    /// Its unit.
    pub units: String,
    /// What parallel devices do to an output variable.
    pub multiplicity: Multiplicity,
    /// Where it is declared.
    pub place: Place,
}

/// What the digital half of a module does with a variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// It sets the variable.
    Outside,
    /// It reads the variable, which keeps its value from point to point.
    Shared,
    /// The same for the number of times that an event has happened.
    Counter,
}

/// How a value depends on the number of parallel devices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Multiplicity {
    /// Not at all.
    #[default]
    None,
    /// It is multiplied, like a current.
    Multiply,
    /// It is divided, like a resistance.
    Divide,
}

/// A function of the model.
#[derive(Clone, Debug)]
pub struct Function {
    /// Its name.
    pub name: String,
    /// The variable that holds its result at the end.
    pub result: VariableId,
    /// Its arguments in order.
    pub arguments: Vec<Argument>,
    /// What it does.
    pub body: Vec<Stmt>,
}

/// An argument of a function.
#[derive(Clone, Copy, Debug)]
pub struct Argument {
    /// The variable that holds it.
    pub variable: VariableId,
    /// The caller gives a value.
    pub is_input: bool,
    /// The caller gets the value back.
    pub is_output: bool,
}

/// A source of small random signals.
#[derive(Clone, Debug)]
pub struct NoiseSource {
    /// The name under which its contribution is reported.
    pub name: Option<String>,
    /// How its power depends on the frequency.
    pub spectrum: Spectrum,
    /// Where it is used.
    pub place: Place,
}

/// A power density over the frequency.
#[derive(Clone, Debug)]
pub enum Spectrum {
    /// The same at every frequency.
    White {
        /// The density.
        power: ExprId,
    },
    /// `power / frequency ^ exponent`
    Flicker {
        /// The density at 1 Hz.
        power: ExprId,
        /// The exponent.
        exponent: ExprId,
    },
    /// Straight lines between points.
    Table {
        /// Frequencies and densities.
        points: Vec<(ExprId, ExprId)>,
        /// The lines are straight on logarithmic axes.
        is_logarithmic: bool,
    },
}

/// One operation.
#[derive(Clone, Debug)]
pub struct Expr {
    /// What it does.
    pub kind: ExprKind,
    /// What it results in.
    pub value_type: Type,
    /// Where it is written.
    pub place: Place,
}

/// A variable or one element of it.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// The variable.
    pub variable: VariableId,
    /// The index of the element as in the source, not from zero.
    pub item: Option<ExprId>,
}

/// An operation. All operands are real unless something else is said.
#[derive(Clone, Debug)]
pub enum ExprKind {
    /// A constant.
    Real(f64),
    /// A constant.
    Integer(i32),
    /// A constant.
    Text(Arc<str>),
    /// A parameter, or the element of it with this whole number.
    Parameter(ParameterId, Option<ExprId>),
    /// A variable.
    Variable(Target),
    /// A whole number as a real one.
    ToReal(ExprId),
    /// A real number rounded to a whole one, halves away from zero.
    ToInteger(ExprId),
    /// An operation on a number.
    Unary(Unary, ExprId),
    /// An operation on two values of the same type.
    Binary(Binary, ExprId, ExprId),
    /// One of two values of the type of the result. Only that one is evaluated.
    Choose {
        /// A whole number: the first value is taken unless it is zero.
        condition: ExprId,
        /// The first value.
        yes: ExprId,
        /// The second value.
        no: ExprId,
    },
    /// A function of real numbers.
    Math(Math, ExprId),
    /// A function of the model.
    Call {
        /// The function.
        function: FunctionId,
        /// As many as the function has.
        arguments: Vec<Passed>,
    },
    /// The potential of the high node of a branch over that of the low one.
    Potential(BranchId),
    /// The flow through a branch.
    Flow(BranchId),
    /// The flow into the device through a terminal.
    TerminalFlow(NodeId),
    /// The derivative of a value by time.
    TimeDerivative {
        /// The value.
        value: ExprId,
        /// The smallest change that matters.
        tolerance: Option<ExprId>,
    },
    /// The integral of a value over time.
    TimeIntegral(Box<TimeIntegral>),
    /// A value filtered by a rational function of the frequency.
    Laplace(Box<Laplace>),
    /// A value that changes in steps, with straight edges in their place.
    Transition(Box<Transition>),
    /// A value that follows another one with a limited rate of change.
    Slew {
        /// The other value.
        value: ExprId,
        /// The fastest rise, above zero. Without it, nothing is limited.
        rise: Option<ExprId>,
        /// The fastest fall, below zero. Without it, the negative of `rise`.
        fall: Option<ExprId>,
    },
    /// A value as it was some time ago.
    Delay {
        /// The value.
        value: ExprId,
        /// How long ago, in seconds.
        delay: ExprId,
        /// The most that `delay` may become. Without it, `delay` stays as it is at first.
        longest: Option<ExprId>,
    },
    /// When a value was zero last, or a negative time.
    LastCrossing {
        /// The value.
        value: ExprId,
        /// A whole number, see [`Event::Cross`].
        direction: Option<ExprId>,
    },
    /// The derivative of a value by a node potential or branch flow, while all other
    /// potentials and flows are constant.
    PartialDerivative {
        /// The value.
        value: ExprId,
        /// What it is derived by.
        by: Quantity,
    },
    /// The present value of a noise source, which is zero except in small signal
    /// noise analysis.
    Noise(NoiseId),
    /// A potential or flow that may change only so much between two iterations. At
    /// the solution it is the value itself.
    Limit {
        /// A [`Self::Potential`] or [`Self::Flow`], or its negative.
        value: ExprId,
        /// How it is limited.
        method: Limiting,
        /// More values for the method.
        arguments: Vec<ExprId>,
    },
    /// A random number by the algorithm of the standard.
    Random(Random),
    /// Whether one of these analyses runs, as a whole number.
    Analysis(Vec<Analysis>),
    /// A setting of the simulator by its name, a number or text.
    SimulatorValue {
        /// The name.
        name: Arc<str>,
        /// What to use if there is no such setting. Without it that is an error.
        default: Option<ExprId>,
    },
    /// Whether the user has set the parameter, as a whole number.
    IsGiven(ParameterId),
    /// Whether the terminal is connected, as a whole number.
    IsConnected(NodeId),
    /// The temperature of the device in kelvin.
    Temperature,
    /// The thermal voltage at a temperature in kelvin, or at that of the device.
    ThermalVoltage(Option<ExprId>),
    /// The time of the simulation.
    Time,
    /// The number of parallel devices.
    Multiplier,
}

/// What a caller passes for an [`Argument`].
#[derive(Clone, Copy, Debug)]
pub struct Passed {
    /// The value, for an input.
    pub value: Option<ExprId>,
    /// Where the result goes, for an output.
    pub target: Option<Target>,
}

/// The operands of [`ExprKind::Random`].
#[derive(Clone, Copy, Debug)]
pub struct Random {
    /// The distribution, whose arguments follow in the order of the standard.
    pub distribution: Distribution,
    /// What the number follows from.
    pub seed: Seed,
    /// Up to two arguments. They are real for a real result, and whole numbers for a whole one.
    pub arguments: [Option<ExprId>; 2],
}

/// The seed of a random number.
#[derive(Clone, Copy, Debug)]
pub enum Seed {
    /// A variable, which gets the seed for the next number. If the text gives a parameter, a constant
    /// or nothing, it is a variable that the checker has made for it.
    Variable(Target),
    /// A whole number, in the value of a declaration, where nothing comes after it.
    Value(ExprId),
}

/// The operands of [`ExprKind::TimeIntegral`].
#[derive(Clone, Copy, Debug)]
pub struct TimeIntegral {
    /// What is integrated.
    pub value: ExprId,
    /// The integral at the beginning. Without it, the operating point finds one for
    /// which the value is zero.
    pub initial: Option<ExprId>,
    /// While this whole number is not zero, the integral has its initial value.
    pub reset: Option<ExprId>,
    /// The integral stays below this much over the offset by wrapping around.
    pub modulus: Option<ExprId>,
    /// The smallest value with a modulus, zero if it is missing.
    pub offset: Option<ExprId>,
    /// The smallest change that matters.
    pub tolerance: Option<ExprId>,
}

/// The operands of [`ExprKind::Transition`]. All times are in seconds.
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    /// What changes in steps.
    pub value: ExprId,
    /// The time from a step to its edge, zero if it is missing.
    pub delay: Option<ExprId>,
    /// How long a full rise takes.
    pub rise: Option<ExprId>,
    /// How long a full fall takes, or as long as a rise.
    pub fall: Option<ExprId>,
    /// How exactly points in time have to lie on the corners.
    pub tolerance: Option<ExprId>,
}

/// The operands of [`ExprKind::Laplace`].
#[derive(Clone, Debug)]
pub struct Laplace {
    /// The value to filter.
    pub value: ExprId,
    /// The upper part.
    pub numerator: Polynomial,
    /// The lower part.
    pub denominator: Polynomial,
    /// The smallest change that matters.
    pub tolerance: Option<ExprId>,
}

/// A polynomial of the complex frequency.
#[derive(Clone, Debug)]
pub enum Polynomial {
    /// Coefficients from that of the power 0 on.
    Coefficients(Vec<ExprId>),
    /// Real and imaginary parts of the roots in turn. A root `r` stands for
    /// `1 - s/r`, or `s` if it is zero.
    Roots(Vec<ExprId>),
}

/// Something that a model depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Quantity {
    /// The potential of a node against ground.
    Potential(NodeId),
    /// The flow through a branch.
    Flow(BranchId),
}

/// A method for [`ExprKind::Limit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Limiting {
    /// The simulator chooses. The model may recommend a method that is not known.
    Any(Option<Arc<str>>),
    /// The one of SPICE for junctions, `pnjlim`, with a step and a critical voltage.
    Junction,
    /// The one of SPICE for gates, `fetlim`, with a threshold voltage.
    Gate,
    /// A function of the model that gets the present value, the last limited value and
    /// the other arguments.
    Function(FunctionId),
}

/// An operation on one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    /// `-a` of a real or whole number.
    Negate,
    /// 1 if the whole number is zero, or else 0.
    Not,
    /// All bits of a whole number changed.
    Invert,
}

/// An operation on two values. Comparisons result in the whole number 1 or 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    /// Real or whole numbers. Whole numbers wrap around at 32 bits.
    Add,
    /// Real or whole numbers.
    Subtract,
    /// Real or whole numbers.
    Multiply,
    /// Real or whole numbers. Whole ones are rounded towards zero.
    Divide,
    /// Real or whole numbers. It has the sign of the first one.
    Remainder,
    /// Real numbers.
    Power,
    /// Real or whole numbers.
    Minimum,
    /// Real or whole numbers.
    Maximum,
    /// Real numbers: the angle of the point (b, a).
    ArcTangent,
    /// Real numbers: the length of the diagonal.
    Hypotenuse,
    /// Whole numbers.
    BitAnd,
    /// Whole numbers.
    BitOr,
    /// Whole numbers.
    BitXor,
    /// Whole numbers.
    BitXnor,
    /// Whole numbers.
    ShiftLeft,
    /// Whole numbers, filled up with zeros.
    ShiftRight,
    /// Whole numbers, filled up with the sign.
    ShiftRightSigned,
    /// Whole numbers. The second one is not evaluated if the first one is zero.
    And,
    /// Whole numbers. The second one is not evaluated if the first one is not zero.
    Or,
    /// Values of any type.
    Equal,
    /// Values of any type.
    NotEqual,
    /// Values of any type.
    Less,
    /// Values of any type.
    LessEqual,
    /// Values of any type.
    Greater,
    /// Values of any type.
    GreaterEqual,
}

impl Binary {
    /// Whether it results in 1 or 0.
    #[must_use]
    pub const fn is_logical(self) -> bool {
        matches!(
            self,
            Self::And
                | Self::Or
                | Self::Equal
                | Self::NotEqual
                | Self::Less
                | Self::LessEqual
                | Self::Greater
                | Self::GreaterEqual
        )
    }
}

/// A function of one real number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Math {
    /// `abs`, which is also for whole numbers
    Absolute,
    /// `exp`
    Exponential,
    /// `limexp`, which is `exp` up to an exponent of 80, and then goes on as its tangent
    LimitedExponential,
    /// `ln`
    Logarithm,
    /// `log`, to the base 10
    Logarithm10,
    /// `sqrt`
    SquareRoot,
    /// `floor`
    Floor,
    /// `ceil`
    Ceiling,
    /// `sin`
    Sine,
    /// `cos`
    Cosine,
    /// `tan`
    Tangent,
    /// `asin`
    ArcSine,
    /// `acos`
    ArcCosine,
    /// `atan`
    ArcTangent,
    /// `sinh`
    HyperbolicSine,
    /// `cosh`
    HyperbolicCosine,
    /// `tanh`
    HyperbolicTangent,
    /// `asinh`
    AreaSine,
    /// `acosh`
    AreaCosine,
    /// `atanh`
    AreaTangent,
}

/// An analysis that a model can ask about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Analysis {
    /// `ac`: small signals over the frequency
    SmallSignal,
    /// `dc`: an operating point or sweep
    Direct,
    /// `noise`
    Noise,
    /// `tran`
    Transient,
    /// `ic`: the operating point before a transient analysis
    InitialPoint,
    /// `static`: any operating point
    Static,
    /// `nodeset`: a first solution with given node potentials
    NodeSet,
}

/// One statement.
#[derive(Clone, Debug)]
pub struct Stmt {
    /// What it does.
    pub kind: StmtKind,
    /// Where it is written.
    pub place: Place,
}

/// What a statement does.
#[derive(Clone, Debug)]
pub enum StmtKind {
    /// Changes a variable. The value has its type.
    Assign(Target, ExprId),
    /// Adds a real value to the potential or flow of a branch. A contribution to the
    /// one discards earlier contributions to the other. A branch with none
    /// is open, or a short circuit if its flow is read.
    ///
    /// There is one exception, which published models rely on: a flow that is noise
    /// alone does nothing if the branch has a potential contribution. It would not
    /// change the potential, and must not open the branch.
    Contribute {
        /// The branch.
        branch: BranchId,
        /// The value goes to its potential, not to its flow.
        is_potential: bool,
        /// The value is a sum of noise sources with factors, and nothing else.
        is_noise: bool,
        /// The value.
        value: ExprId,
    },
    /// Finds the potential or flow of a branch for which two real values are equal.
    Constrain {
        /// The branch.
        branch: BranchId,
        /// Its potential is found, not its flow.
        is_potential: bool,
        /// One value.
        left: ExprId,
        /// The other one.
        right: ExprId,
    },
    /// Runs the first statements if a whole number is not zero, or else the others.
    If(ExprId, Vec<Stmt>, Vec<Stmt>),
    /// Runs the first arm with a label that equals the selector.
    Case {
        /// What is compared.
        selector: ExprId,
        /// Labels of the same type as the selector, with their statements.
        arms: Vec<(Vec<ExprId>, Vec<Stmt>)>,
        /// Statements for all other values.
        default: Vec<Stmt>,
    },
    /// Runs the body and then the step as long as a whole number is not zero.
    Loop {
        /// The number.
        condition: ExprId,
        /// The body.
        body: Vec<Stmt>,
        /// What a `for` does after the body.
        step: Vec<Stmt>,
    },
    /// Runs the body as many times as a whole number says at the beginning.
    Repeat(ExprId, Vec<Stmt>),
    /// Runs the body at one of these events.
    At(Vec<Event>, Vec<Stmt>),
    /// Writes a text.
    Print(PrintKind, Vec<Piece>),
    /// Ends the simulation: `$finish`, or `$stop`, which asks the user before.
    Finish {
        /// It was `$stop`.
        is_stop: bool,
        /// How much to report, from 0 to 2.
        level: ExprId,
    },
    /// Limits the next time step to a real value in seconds.
    BoundStep(ExprId),
    /// A derivative of this order, a whole number, jumps here. With -1, the solution
    /// is not found yet.
    Discontinuity(ExprId),
}

/// When to run the body of [`StmtKind::At`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The first point of an analysis, or of one of these if there are any.
    InitialStep(Vec<Analysis>),
    /// The last point.
    FinalStep(Vec<Analysis>),
    /// A value passes zero in a transient analysis.
    Cross {
        /// The value.
        value: ExprId,
        /// A whole number: 1 for rising values only, -1 for falling ones, 0 or nothing for
        /// both. With any other number there is no event.
        direction: Option<ExprId>,
        /// How exactly it has to be found.
        tolerances: Tolerances,
        /// While this whole number is zero there is no event.
        enable: Option<ExprId>,
    },
    /// A value becomes greater than zero, or is so at the first point.
    Above {
        /// The value.
        value: ExprId,
        /// How exactly it has to be found.
        tolerances: Tolerances,
        /// While this whole number is zero there is no event.
        enable: Option<ExprId>,
    },
    /// Times that are known before.
    Timer {
        /// The first one, in seconds.
        start: ExprId,
        /// The time between two of them. Without it, or below zero, there is only one.
        period: Option<ExprId>,
        /// How far from the time the event may be.
        tolerance: Option<ExprId>,
        /// While this whole number is zero there is no event.
        enable: Option<ExprId>,
    },
    /// The digital half of the module has changed this number.
    Change(ExprId),
    /// A value has moved by more than a distance since the last such event (`absdelta`).
    Moved {
        /// The value.
        value: ExprId,
        /// The distance.
        delta: ExprId,
        /// The least time between two events, and the least distance after which a turn is one.
        tolerances: Tolerances,
        /// While this whole number is zero there is no event.
        enable: Option<ExprId>,
    },
}

/// How exactly a crossing has to be found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tolerances {
    /// The longest time after the crossing, in seconds.
    pub time: Option<ExprId>,
    /// The greatest distance of the value from zero.
    pub value: Option<ExprId>,
}

impl Event {
    /// Whether it has to be looked for while a circuit is simulated.
    #[must_use]
    pub const fn is_monitored(&self) -> bool {
        matches!(
            self,
            Self::Cross { .. }
                | Self::Above { .. }
                | Self::Timer { .. }
                | Self::Change(_)
                | Self::Moved { .. }
        )
    }

    /// Calls `visit` for every argument.
    pub fn for_each_expr(&self, visit: &mut dyn FnMut(ExprId)) {
        let all = match self {
            Self::Change(value) => return visit(*value),
            Self::InitialStep(_) | Self::FinalStep(_) => return,
            Self::Cross { value, direction, tolerances, enable } => {
                [Some(*value), *direction, tolerances.time, tolerances.value, *enable]
            }
            Self::Above { value, tolerances, enable } => {
                [Some(*value), tolerances.time, tolerances.value, *enable, None]
            }
            Self::Moved { value, delta, tolerances, enable } => {
                [Some(*value), Some(*delta), tolerances.time, tolerances.value, *enable]
            }
            Self::Timer { start, period, tolerance, enable } => {
                [Some(*start), *period, *tolerance, *enable, None]
            }
        };
        all.into_iter().flatten().for_each(visit);
    }
}

/// When and how [`StmtKind::Print`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintKind {
    /// `$strobe` and `$display`: once for every accepted point.
    Strobe,
    /// `$write`: the same without a new line.
    Write,
    /// `$monitor`: only if something has changed.
    Monitor,
    /// `$debug`: for every iteration.
    Debug,
    /// `$info`
    Info,
    /// `$warning`
    Warning,
    /// `$error`: the simulation ends after the point.
    Error,
    /// `$fatal`: the simulation ends at once.
    Fatal,
}

/// A part of a text.
#[derive(Clone, Debug)]
pub enum Piece {
    /// As it is.
    Text(String),
    /// A value of any type.
    Value(ExprId, Format),
    /// The name of the device.
    InstanceName,
    /// The name of the module.
    ModuleName,
}

impl Module {
    /// The expression behind an index.
    #[must_use]
    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.exprs[id.index()]
    }
}

impl ExprKind {
    /// Calls `visit` for every operand, in the order of evaluation.
    pub fn for_each_operand(&self, visit: &mut dyn FnMut(ExprId)) {
        match self {
            Self::Real(_)
            | Self::Integer(_)
            | Self::Text(_)
            | Self::Potential(_)
            | Self::Flow(_)
            | Self::TerminalFlow(_)
            | Self::Noise(_)
            | Self::Analysis(_)
            | Self::IsGiven(_)
            | Self::IsConnected(_)
            | Self::Temperature
            | Self::Time
            | Self::Multiplier => {}
            Self::Parameter(_, item) | Self::Variable(Target { item, .. }) => {
                item.iter().copied().for_each(visit);
            }
            Self::ToReal(value)
            | Self::ToInteger(value)
            | Self::Unary(_, value)
            | Self::Math(_, value)
            | Self::PartialDerivative { value, .. } => visit(*value),
            Self::Binary(_, left, right) => {
                visit(*left);
                visit(*right);
            }
            Self::Choose { condition, yes, no } => {
                [*condition, *yes, *no].into_iter().for_each(visit)
            }
            Self::Call { arguments, .. } => {
                for passed in arguments {
                    let item = passed.target.and_then(|target| target.item);
                    passed.value.into_iter().chain(item).for_each(&mut *visit);
                }
            }
            Self::TimeDerivative { value, tolerance } => {
                [Some(*value), *tolerance].into_iter().flatten().for_each(visit);
            }
            Self::TimeIntegral(integral) => {
                let TimeIntegral { value, initial, reset, modulus, offset, tolerance } = **integral;
                let all = [Some(value), initial, reset, modulus, offset, tolerance];
                all.into_iter().flatten().for_each(visit);
            }
            Self::Laplace(filter) => {
                visit(filter.value);
                for polynomial in [&filter.numerator, &filter.denominator] {
                    let (Polynomial::Coefficients(values) | Polynomial::Roots(values)) = polynomial;
                    values.iter().copied().for_each(&mut *visit);
                }
                filter.tolerance.into_iter().for_each(visit);
            }
            Self::Transition(transition) => {
                let Transition { value, delay, rise, fall, tolerance } = **transition;
                let all = [Some(value), delay, rise, fall, tolerance];
                all.into_iter().flatten().for_each(visit);
            }
            Self::Slew { value, rise, fall } => {
                [Some(*value), *rise, *fall].into_iter().flatten().for_each(visit);
            }
            Self::Delay { value, delay, longest } => {
                [Some(*value), Some(*delay), *longest].into_iter().flatten().for_each(visit);
            }
            Self::LastCrossing { value, direction } => {
                [Some(*value), *direction].into_iter().flatten().for_each(visit);
            }
            Self::Limit { value, arguments, .. } => {
                visit(*value);
                arguments.iter().copied().for_each(visit);
            }
            Self::SimulatorValue { default: value, .. } | Self::ThermalVoltage(value) => {
                value.iter().copied().for_each(visit);
            }
            Self::Random(random) => random.operands().for_each(visit),
        }
    }
}

impl Random {
    /// The index of the seed in its array or its value, and the arguments.
    fn operands(&self) -> impl Iterator<Item = ExprId> {
        let seed = match self.seed {
            Seed::Variable(target) => target.item,
            Seed::Value(value) => Some(value),
        };
        [seed, self.arguments[0], self.arguments[1]].into_iter().flatten()
    }
}

impl NoiseSource {
    /// Calls `visit` for every expression of the source.
    pub fn for_each_operand(&self, visit: &mut dyn FnMut(ExprId)) {
        match &self.spectrum {
            Spectrum::White { power } => visit(*power),
            Spectrum::Flicker { power, exponent } => {
                visit(*power);
                visit(*exponent);
            }
            Spectrum::Table { points, .. } => {
                points.iter().flat_map(|(frequency, power)| [*frequency, *power]).for_each(visit);
            }
        }
    }
}

impl Stmt {
    /// Calls `visit` for every expression that the statement uses itself, but not for
    /// those of statements inside it.
    pub fn for_each_expr(&self, visit: &mut dyn FnMut(ExprId)) {
        match &self.kind {
            StmtKind::Assign(target, value) => {
                target.item.into_iter().chain([*value]).for_each(visit);
            }
            StmtKind::Constrain { left, right, .. } => {
                visit(*left);
                visit(*right);
            }
            StmtKind::Case { selector, arms, .. } => {
                visit(*selector);
                arms.iter().flat_map(|(labels, _)| labels).copied().for_each(visit);
            }
            StmtKind::At(events, _) => {
                events.iter().for_each(|event| event.for_each_expr(&mut *visit));
            }
            StmtKind::Print(_, pieces) => {
                for piece in pieces {
                    if let Piece::Value(value, _) = piece {
                        visit(*value);
                    }
                }
            }
            StmtKind::Contribute { value, .. }
            | StmtKind::If(value, ..)
            | StmtKind::Loop { condition: value, .. }
            | StmtKind::Repeat(value, _)
            | StmtKind::Finish { level: value, .. }
            | StmtKind::BoundStep(value)
            | StmtKind::Discontinuity(value) => visit(*value),
        }
    }

    /// The lists of statements inside this one.
    #[must_use]
    pub fn bodies(&self) -> Vec<&[Stmt]> {
        match &self.kind {
            StmtKind::If(_, yes, no) => vec![yes, no],
            StmtKind::Case { arms, default, .. } => {
                arms.iter().map(|(_, body)| body.as_slice()).chain([default.as_slice()]).collect()
            }
            StmtKind::Loop { body, step, .. } => vec![body, step],
            StmtKind::Repeat(_, body) | StmtKind::At(_, body) => vec![body],
            _ => Vec::new(),
        }
    }

    /// Calls `visit` for the statement and all statements inside it, in the order of
    /// the file.
    pub fn walk<'a>(&'a self, visit: &mut dyn FnMut(&'a Self)) {
        visit(self);
        for inner in self.bodies().into_iter().flatten() {
            inner.walk(visit);
        }
    }
}
