//! The one expression language of Ohmic.
//!
//! Text is parsed once into an [`Expr`]. An expression of constants gives a
//! number with [`Expr::eval`]. An expression that depends on voltages, currents
//! or time becomes a [`Program`], which also computes exact derivatives.
//!
//! From tightest to loosest, the operators are `^` and `**` (which group from
//! the left, as in ngspice), unary `-`, `+` and `!`, then `*` `/` `%`, `+` `-`,
//! `<` `<=` `>` `>=`, `==` `!=`, `&&`, `||` and `?:`. Truth is 1 and anything
//! but zero is true.
//!
//! ```
//! use ohmic_base::{SourceId, Span};
//! use ohmic_syntax::Expr;
//!
//! let text = "gain * max(2, 1k)";
//! let expr = Expr::parse(text, Span::new(SourceId(0), 0, text.len() as u32))?;
//! let value = expr.eval(|name| (name == "gain").then_some(3.0))?;
//! assert_eq!(value, 3000.0);
//! # Ok::<(), ohmic_base::Diagnostic>(())
//! ```

mod argument;
mod compile;
mod complex;
mod dialect;
mod growing;
mod memory;
mod operator;
mod parser;
mod program;
mod random;
mod rational;

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span};

pub use compile::{Environment, Probe, Symbol};
pub use complex::ComplexProgram;
pub use growing::GrowingLoss;
pub use memory::{Memory, SLOPE, no_memory};
pub(crate) use parser::{Origin, Purpose, parse_braced, parse_prefix};
pub use program::{Inputs, Program};
pub use random::Distribution;
pub use rational::TransferFunction;

/// A parsed expression.
///
/// The tree is stored as a list in which every operand comes before its
/// operator. Expressions with thousands of terms therefore need no recursion.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    nodes: Vec<Node>,
    /// The dialect that its functions follow.
    dialect: Dialect,
}

#[derive(Clone, Debug, PartialEq)]
struct Node {
    kind: NodeKind,
    span: Span,
}

/// Index of an operand in [`Expr::nodes`].
type NodeId = usize;

#[derive(Clone, Debug, PartialEq)]
enum NodeKind {
    /// `is_plain` tells that it was written with nothing but digits.
    Number {
        value: f64,
        is_plain: bool,
    },
    Name(String),
    /// `v(first)` or `v(first, second)`.
    Voltage(String, Option<String>),
    /// `i(element)`.
    Current(String),
    /// `@device[quantity]`.
    Quantity(String, String),
    Unary(operator::Unary, NodeId),
    Binary(operator::Binary, NodeId, NodeId),
    Ternary(NodeId, NodeId, NodeId),
    Call(String, Vec<NodeId>),
    /// The text of a parameter such as `table="0110"`, which has no value.
    Text(String),
    /// Texts one after the other, as in `both=first{second}`.
    Join(Vec<NodeId>),
}

/// A part of a parameter that is text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextPart<'a> {
    /// The text itself.
    Literal(&'a str),
    /// The name of the parameter that has it.
    Parameter(&'a str),
}

/// A user function from `.func`.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// Its name in lower case.
    pub name: String,
    /// The names of its arguments.
    pub arguments: Vec<String>,
    /// The expression it stands for.
    pub body: Expr,
    /// Where its name is written.
    pub span: Span,
}

/// Operators that build an expression from parts, for polynomials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combine {
    /// The sum of both.
    Add,
    /// The product of both.
    Multiply,
    /// The first over the second.
    Divide,
}

impl Expr {
    /// Parses all of `text`. `span` says where the text is; when it is as long
    /// as the text, diagnostics point at the exact character.
    pub fn parse(text: &str, span: Span) -> Result<Self, Diagnostic> {
        Self::parse_as(Dialect::Ngspice, text, span)
    }

    /// Like [`parse`](Self::parse), with the operators and functions of a dialect.
    pub fn parse_as(dialect: Dialect, text: &str, span: Span) -> Result<Self, Diagnostic> {
        parser::parse_all(text, &Origin::Flat(span, text.len(), dialect))
    }

    fn leaf(kind: NodeKind, span: Span) -> Self {
        Self { nodes: vec![Node { kind, span }], dialect: Dialect::Ngspice }
    }

    /// A constant.
    #[must_use]
    pub fn number(value: f64, span: Span) -> Self {
        Self::leaf(NodeKind::Number { value, is_plain: false }, span)
    }

    /// Text in double quotes.
    pub(crate) fn text(text: &str, span: Span) -> Self {
        Self::leaf(NodeKind::Text(text.to_owned()), span)
    }

    /// The texts of these parameters one after the other.
    pub(crate) fn join(names: impl IntoIterator<Item = (String, Span)>, span: Span) -> Self {
        let leaf = |(name, span)| Node { kind: NodeKind::Name(name), span };
        let mut nodes: Vec<Node> = names.into_iter().map(leaf).collect();
        nodes.push(Node { kind: NodeKind::Join((0..nodes.len()).collect()), span });
        Self { nodes, dialect: Dialect::Ngspice }
    }

    /// The parts of a text, or the one parameter that this names, which may be text.
    /// `None` means that it is an expression with a value.
    #[must_use]
    pub fn text_parts(&self) -> Option<Vec<TextPart<'_>>> {
        fn part(node: &Node) -> Option<TextPart<'_>> {
            match &node.kind {
                NodeKind::Text(text) => Some(TextPart::Literal(text)),
                NodeKind::Name(name) => Some(TextPart::Parameter(name)),
                _ => None,
            }
        }
        match &self.nodes.last()?.kind {
            NodeKind::Join(ids) => ids.iter().map(|id| part(&self.nodes[*id])).collect(),
            _ => Some(vec![part(self.nodes.last()?)?]),
        }
    }

    /// Whether the expression is nothing but this name.
    #[must_use]
    pub fn is_name(&self, name: &str) -> bool {
        matches!(&self.nodes[..], [Node { kind: NodeKind::Name(only), .. }] if only == name)
    }

    /// Whether the expression is a number, with or without a sign, or a text.
    #[must_use]
    pub fn is_literal(&self) -> bool {
        let is_value =
            |node: &Node| matches!(node.kind, NodeKind::Number { .. } | NodeKind::Text(_));
        match &self.nodes[..] {
            [only] => is_value(only),
            [value, Node { kind: NodeKind::Unary(operator::Unary::Negate, _), .. }] => {
                is_value(value)
            }
            _ => false,
        }
    }

    /// The voltage between two nodes.
    #[must_use]
    pub fn voltage(first: &str, second: &str, span: Span) -> Self {
        Self::leaf(NodeKind::Voltage(first.to_owned(), Some(second.to_owned())), span)
    }

    /// The current through an element.
    #[must_use]
    pub fn current(element: &str, span: Span) -> Self {
        Self::leaf(NodeKind::Current(element.to_owned()), span)
    }

    /// A quantity of a device.
    #[must_use]
    pub fn quantity(device: &str, quantity: &str, span: Span) -> Self {
        Self::leaf(NodeKind::Quantity(device.to_owned(), quantity.to_owned()), span)
    }

    /// Joins two expressions with an operator. Parts that were not parsed have
    /// no dialect of their own and take that of the other.
    #[must_use]
    pub fn combine(mut self, operator: Combine, other: &Self) -> Self {
        let (left, offset) = (self.nodes.len() - 1, self.nodes.len());
        self.dialect = common([self.dialect, other.dialect]);
        let span = self.span();
        self.nodes.extend(other.nodes.iter().map(|node| node.shifted(offset)));
        let operator = match operator {
            Combine::Add => operator::Binary::Add,
            Combine::Multiply => operator::Binary::Multiply,
            Combine::Divide => operator::Binary::Divide,
        };
        let kind = NodeKind::Binary(operator, left, self.nodes.len() - 1);
        self.nodes.push(Node { kind, span });
        self
    }

    /// The expression with `other` in the place of the variable `name`.
    #[must_use]
    pub fn replaced(&self, name: &str, other: &Self) -> Self {
        self.with_other(other, |kind| matches!(kind, NodeKind::Name(found) if found == name))
    }

    /// The expression with `other` in the place of the current of `element`.
    #[must_use]
    pub fn replaced_current(&self, element: &str, other: &Self) -> Self {
        self.with_other(other, |kind| matches!(kind, NodeKind::Current(found) if found == element))
    }

    /// The expression with `other` in the place of the leaves that `is_replaced` names.
    fn with_other(&self, other: &Self, is_replaced: impl Fn(&NodeKind) -> bool) -> Self {
        let mut nodes: Vec<Node> = Vec::with_capacity(self.nodes.len());
        let mut places: Vec<NodeId> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            if is_replaced(&node.kind) {
                let offset = nodes.len();
                nodes.extend(other.nodes.iter().map(|node| node.shifted(offset)));
            } else {
                nodes.push(node.moved(|id| places[id]));
            }
            places.push(nodes.len() - 1);
        }
        Self { nodes, dialect: self.dialect }
    }

    /// A call of the function `name`.
    #[must_use]
    pub fn call(name: &str, arguments: impl IntoIterator<Item = Self>, span: Span) -> Self {
        let mut nodes: Vec<Node> = Vec::new();
        let mut roots = Vec::new();
        let mut dialect = Dialect::Ngspice;
        for argument in arguments {
            dialect = common([dialect, argument.dialect]);
            let offset = nodes.len();
            nodes.extend(argument.nodes.iter().map(|node| node.shifted(offset)));
            roots.push(nodes.len() - 1);
        }
        nodes.push(Node { kind: NodeKind::Call(name.to_owned(), roots), span });
        Self { nodes, dialect }
    }

    /// Where the expression is.
    #[must_use]
    pub fn span(&self) -> Span {
        // Every constructor adds at least one node, and the root is the last.
        self.nodes[self.nodes.len() - 1].span
    }

    /// The names the expression reads, with repetitions. Names used by the
    /// functions it calls are not included.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Name(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// The nodes whose voltages the expression reads, with repetitions.
    pub fn voltages(&self) -> impl Iterator<Item = &str> {
        self.nodes
            .iter()
            .flat_map(|node| match &node.kind {
                NodeKind::Voltage(first, second) => [Some(first.as_str()), second.as_deref()],
                _ => [None, None],
            })
            .flatten()
    }

    /// The elements whose currents or quantities the expression reads, with repetitions.
    pub fn devices(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Current(name) | NodeKind::Quantity(name, _) => Some(name.as_str()),
            _ => None,
        })
    }

    /// The names of the functions the expression calls, with repetitions.
    pub fn calls(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Call(name, _) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Whether the expression itself draws a random number, as with `agauss`.
    #[must_use]
    pub fn draws(&self) -> bool {
        self.nodes.iter().any(|node| match &node.kind {
            NodeKind::Call(name, arguments) => {
                let is_common = random::Draw::from_name(name, arguments.len()).is_some();
                match self.dialect {
                    // It takes the nominal values.
                    Dialect::Hspice => false,
                    Dialect::Ltspice => {
                        is_common || matches!(name.as_str(), "gauss" | "flat" | "mc")
                    }
                    Dialect::Ngspice | Dialect::NgspiceHs | Dialect::Pspice => is_common,
                }
            }
            _ => false,
        })
    }

    /// Whether the expression reads a voltage, a current or a quantity of a
    /// device itself.
    #[must_use]
    pub fn has_probes(&self) -> bool {
        self.nodes.iter().any(|node| node.is_probe())
    }

    /// Whether the expression is only a voltage, a current, a quantity of a
    /// device or a part of one, such as `vdb(a)` and `ph(v(a,b))`.
    pub(crate) fn is_signal(&self) -> bool {
        match &self.nodes[..] {
            [node] => node.is_probe(),
            [node, Node { kind: NodeKind::Unary(function, 0), .. }] => {
                node.is_probe() && complex::is_part(*function)
            }
            [node, Node { kind: NodeKind::Call(name, _), .. }] => {
                node.is_probe()
                    && !matches!(node.kind, NodeKind::Quantity(..))
                    && operator::Unary::part(name).is_some()
            }
            _ => false,
        }
    }

    /// Whether the expression uses this name, in lower case.
    #[must_use]
    pub fn mentions(&self, name: &str) -> bool {
        self.nodes.iter().any(|node| matches!(&node.kind, NodeKind::Name(found) if found == name))
    }

    /// Evaluates an expression of constants and the names that `lookup` knows.
    /// `pi` and `e` are known unless `lookup` redefines them.
    pub fn eval(&self, lookup: impl Fn(&str) -> Option<f64>) -> Result<f64, Diagnostic> {
        self.eval_in(&mut Lookup(lookup))
    }

    /// Evaluates an expression that is constant in `environment`.
    pub fn eval_in(&self, environment: &mut dyn Environment) -> Result<f64, Diagnostic> {
        let program = self.compile(environment)?;
        program.constant().ok_or_else(|| {
            let message = "this expression changes during the simulation; a constant is needed";
            Diagnostic::error(crate::code::PROBE_NOT_ALLOWED, message, self.span())
        })
    }

    /// Resolves names in `environment` and prepares repeated evaluation.
    pub fn compile(&self, environment: &mut dyn Environment) -> Result<Program, Diagnostic> {
        compile::compile(self, environment)
    }
}

/// The dialect of an expression made of two parts.
fn common(parts: [Dialect; 2]) -> Dialect {
    parts.into_iter().find(|part| *part != Dialect::Ngspice).unwrap_or_default()
}

impl Node {
    fn is_probe(&self) -> bool {
        matches!(self.kind, NodeKind::Voltage(..) | NodeKind::Current(_) | NodeKind::Quantity(..))
    }

    fn shifted(&self, offset: usize) -> Self {
        self.moved(|id| id + offset)
    }

    /// The same node with other places for its operands.
    fn moved(&self, place: impl Fn(NodeId) -> NodeId) -> Self {
        let kind = match &self.kind {
            NodeKind::Unary(operator, a) => NodeKind::Unary(*operator, place(*a)),
            NodeKind::Binary(operator, a, b) => NodeKind::Binary(*operator, place(*a), place(*b)),
            NodeKind::Ternary(a, b, c) => NodeKind::Ternary(place(*a), place(*b), place(*c)),
            NodeKind::Call(name, arguments) => {
                NodeKind::Call(name.clone(), arguments.iter().map(|id| place(*id)).collect())
            }
            NodeKind::Join(parts) => NodeKind::Join(parts.iter().map(|id| place(*id)).collect()),
            leaf => leaf.clone(),
        };
        Self { kind, span: self.span }
    }
}

/// The environment of [`Expr::eval`].
struct Lookup<F>(F);

impl<F: Fn(&str) -> Option<f64>> Environment for Lookup<F> {
    fn name(&mut self, name: &str) -> Option<Symbol> {
        (self.0)(name).map(Symbol::Constant)
    }

    fn function(&mut self, _name: &str) -> Option<Arc<Function>> {
        None
    }
}

#[cfg(test)]
mod tests;
