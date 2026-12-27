//! What the parser makes: the grammar without any meaning.

use crate::names::Name;
use crate::source::Place;
use crate::token::Sign;

/// A name and where it stands.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Word {
    pub(crate) name: Name,
    pub(crate) place: Place,
}

/// An expression in [`Tree::exprs`]. Operands come before what uses them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NodeId(pub(crate) u32);

/// One operation of an expression.
#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) kind: NodeKind,
    pub(crate) place: Place,
    /// The longest way down to a leaf.
    pub(crate) depth: u16,
}

#[derive(Clone, Debug)]
pub(crate) enum NodeKind {
    Integer(i32),
    Real(f64),
    Text(Name),
    Name(Name),
    /// `a.b`
    Member,
    /// `a[b]`
    Item(Word, NodeId),
    Unary(Sign, NodeId),
    Binary(Sign, NodeId, NodeId),
    Choice(NodeId, NodeId, NodeId),
    /// `f(a, , b)`. An argument may be missing.
    Call(Word, Vec<Option<NodeId>>),
    /// `$f(a, b)`, or `$f` without parentheses.
    System(Word, Vec<Option<NodeId>>),
    /// `I(<port>)`
    PortFlow(Word, Word),
    /// `'{a, b}` or `{a, b}`
    List(Vec<NodeId>),
}

/// `(* name = value, ... *)`
#[derive(Clone, Copy, Debug)]
pub(crate) struct Attribute {
    pub(crate) name: Word,
    pub(crate) value: Option<NodeId>,
}

#[derive(Debug, Default)]
pub(crate) struct Tree {
    pub(crate) exprs: Vec<Node>,
    pub(crate) natures: Vec<Nature>,
    pub(crate) disciplines: Vec<Discipline>,
    pub(crate) modules: Vec<Module>,
}

impl Tree {
    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.exprs[id.0 as usize]
    }
}

#[derive(Debug)]
pub(crate) struct Nature {
    pub(crate) name: Word,
    /// The nature it is derived from.
    pub(crate) base: Option<Word>,
    pub(crate) entries: Vec<(Word, NodeId)>,
}

#[derive(Debug)]
pub(crate) struct Discipline {
    pub(crate) name: Word,
    pub(crate) potential: Option<Word>,
    pub(crate) flow: Option<Word>,
    pub(crate) is_discrete: bool,
}

#[derive(Debug)]
pub(crate) struct Module {
    pub(crate) name: Word,
    pub(crate) ports: Vec<Word>,
    pub(crate) items: Vec<Item>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    In,
    Out,
    Both,
}

/// The type in a declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TypeWord {
    Real,
    Integer,
    Text,
}

/// Something in a module, or in a function or block that declares it.
#[derive(Debug)]
pub(crate) enum Item {
    Ports(Direction, Vec<Word>),
    Nodes(Word, Vec<Word>),
    Ground(Vec<Word>),
    Branches(Ends, Vec<Word>),
    Parameters(Parameters),
    Alias(Word, AliasTarget),
    Variables(Variables),
    Function(Function),
    Analog(Statement),
    AnalogInitial(Statement),
    /// The statements after this belong to an instance with this name.
    Part(Name),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum AliasTarget {
    Parameter(Word),
    System(Word),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Ends {
    /// The second is ground if it is missing.
    Nodes(Word, Option<Word>),
    /// `(<port>)`
    Port(Word),
}

#[derive(Debug)]
pub(crate) struct Parameters {
    pub(crate) attributes: Vec<Attribute>,
    pub(crate) is_local: bool,
    pub(crate) kind: Option<TypeWord>,
    pub(crate) list: Vec<Parameter>,
}

/// `[first:last]`
pub(crate) type Range = (NodeId, NodeId);

#[derive(Debug)]
pub(crate) struct Parameter {
    pub(crate) name: Word,
    pub(crate) range: Option<Range>,
    pub(crate) value: NodeId,
    pub(crate) bounds: Vec<Bound>,
}

/// `from [a:b)` and the like.
#[derive(Debug)]
pub(crate) struct Bound {
    /// `from`, not `exclude`.
    pub(crate) is_allowed: bool,
    pub(crate) set: BoundSet,
}

#[derive(Debug)]
pub(crate) enum BoundSet {
    Interval { low: BoundEnd, high: BoundEnd },
    Values(Vec<NodeId>),
}

/// One end of an interval, which is infinite without a value.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BoundEnd {
    pub(crate) value: Option<NodeId>,
    pub(crate) is_included: bool,
}

#[derive(Debug)]
pub(crate) struct Variables {
    pub(crate) attributes: Vec<Attribute>,
    pub(crate) kind: TypeWord,
    pub(crate) list: Vec<Variable>,
}

#[derive(Debug)]
pub(crate) struct Variable {
    pub(crate) name: Word,
    pub(crate) range: Option<Range>,
    pub(crate) value: Option<NodeId>,
}

#[derive(Debug)]
pub(crate) struct Function {
    pub(crate) name: Word,
    pub(crate) kind: TypeWord,
    pub(crate) items: Vec<Item>,
    pub(crate) body: Statement,
}

#[derive(Debug)]
pub(crate) struct Statement {
    pub(crate) kind: StatementKind,
    pub(crate) place: Place,
}

#[derive(Debug)]
pub(crate) enum StatementKind {
    Empty,
    Block(Block),
    Assign(NodeId, NodeId),
    Contribute(NodeId, NodeId),
    /// `target : left == right`
    Indirect(NodeId, NodeId),
    If(NodeId, Box<Statement>, Option<Box<Statement>>),
    Case(NodeId, Vec<Arm>),
    While(NodeId, Box<Statement>),
    Repeat(NodeId, Box<Statement>),
    /// Start, condition, step and body.
    For(Box<Statement>, NodeId, Box<Statement>, Box<Statement>),
    /// Any of these events, and what happens then.
    Event(Vec<NodeId>, Box<Statement>),
    /// A system task.
    Task(NodeId),
}

#[derive(Debug)]
pub(crate) struct Block {
    pub(crate) name: Option<Word>,
    pub(crate) items: Vec<Item>,
    pub(crate) body: Vec<Statement>,
}

/// Statements for some values. Without values, for all others.
#[derive(Debug)]
pub(crate) struct Arm {
    pub(crate) labels: Vec<NodeId>,
    pub(crate) place: Place,
    pub(crate) body: Statement,
}
