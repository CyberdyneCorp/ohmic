//! SPICE lexer, spanned syntax tree and expressions.
//!
//! Reading a netlist takes three steps. [`split_cards`] joins continuation
//! lines and removes comments. [`parse_blocks`] turns the cards into a tree of
//! statements, subcircuits and conditions, in which every expression is
//! parsed. The circuit compiler then gives the tree its meaning.
//!
//! Every node of the tree knows its place in the source, and names are in
//! lower case. Problems never stop the reading: each becomes a diagnostic with
//! a code from [`code`], and the statement that has it is left out.

pub mod behavior;
pub mod card;
pub mod code;
pub mod expr;
mod numerical;
mod scan;
pub mod settings;
pub mod statement;
pub mod tree;

pub use card::{Card, Cards, split_cards};
pub use expr::{
    Combine, ComplexProgram, Distribution, Environment, Expr, Function, GrowingLoss, Inputs,
    Memory, Probe, Program, Symbol, TextPart, TransferFunction,
};
pub use ohmic_base::{Dialect, parse_number};
pub use statement::{Arg, Command, Definition, Element, Group, Key, Statement, Value, Word};
pub use tree::{Conditional, Node, Subcircuit, Tree, parse_blocks};
