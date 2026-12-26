//! Groups statements into subcircuits and conditions.

use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Severity, Span};

use crate::card::Card;
use crate::code;
use crate::expr::Expr;
use crate::scan::Scanner;
use crate::statement::{Definition, Statement, Word, dot_keyword, parse_statement};

/// How deeply blocks may nest. This bounds the recursion of everything that
/// walks the tree.
const MAX_DEPTH: usize = 64;

/// A statement or a block of statements.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// A single statement.
    Statement(Statement),
    /// `.subckt` to `.ends`.
    Subcircuit(Arc<Subcircuit>),
    /// `.if` to `.endif`.
    If(Conditional),
}

/// A subcircuit definition.
#[derive(Clone, Debug, PartialEq)]
pub struct Subcircuit {
    /// Its name.
    pub name: Word,
    /// The nodes that connect it to the outside.
    pub ports: Vec<Word>,
    /// Further ports after `optional:`, with the node that each one means when
    /// an instance leaves it out.
    pub optional: Vec<(Word, Word)>,
    /// Parameters with their default values.
    pub params: Vec<(Word, Arc<Expr>)>,
    /// The statements inside.
    pub body: Vec<Node>,
}

/// The branches of an `.if` block.
#[derive(Clone, Debug, PartialEq)]
pub struct Conditional {
    /// Conditions and what they select, in order. `.else` has no condition.
    pub branches: Vec<(Option<Arc<Expr>>, Vec<Node>)>,
}

/// The result of [`parse_blocks`].
#[derive(Clone, Debug, Default)]
pub struct Tree {
    /// The outermost statements and blocks.
    pub nodes: Vec<Node>,
    /// Statements that could not be understood, and unmatched blocks.
    pub diagnostics: Vec<Diagnostic>,
    /// Whether one of them is an error in a statement with a dot. Names that seem to be
    /// missing may then have been defined there.
    pub lost_definition: bool,
}

/// Parses cards into statements and blocks.
#[must_use]
pub fn parse_blocks<'a>(cards: impl IntoIterator<Item = &'a Card>) -> Tree {
    let mut builder = Builder::default();
    for card in cards {
        builder.card(card);
    }
    builder.finish()
}

/// A block whose end has not been reached.
enum Open {
    Subcircuit { header: Header, span: Span },
    If { done: Vec<(Option<Arc<Expr>>, Vec<Node>)>, condition: Option<Arc<Expr>>, span: Span },
}

#[derive(Default)]
struct Header {
    name: Option<Word>,
    ports: Vec<Word>,
    optional: Vec<(Word, Word)>,
    params: Vec<(Word, Arc<Expr>)>,
}

#[derive(Default)]
struct Builder {
    /// Open blocks, each with the statements collected before it started.
    open: Vec<(Open, Vec<Node>)>,
    /// Statements of the innermost open block.
    current: Vec<Node>,
    /// Blocks that were too deep to open, whose ends must be skipped.
    skipped: usize,
    diagnostics: Vec<Diagnostic>,
    lost_definition: bool,
}

impl Builder {
    fn card(&mut self, card: &Card) {
        let keyword = dot_keyword(card);
        let result = match keyword.as_ref().map(|(word, end)| (word.text.as_str(), *end)) {
            Some(("subckt" | "macro", end)) => {
                let header = header(card, end);
                self.push_block(header, card, |header| Open::Subcircuit {
                    header,
                    span: card.whole(),
                })
            }
            Some(("if", end)) => {
                let condition = condition(card, end).map(Some);
                self.push_block(condition, card, |condition| Open::If {
                    done: Vec::new(),
                    condition,
                    span: card.whole(),
                })
            }
            Some(("ends" | "eom", end)) => self.close_subcircuit(card, end),
            Some(("elseif", end)) => {
                let condition = condition(card, end);
                self.next_branch(card, condition.map(Some))
            }
            Some(("else", end)) => {
                let result = Scanner::new(card, end).finish();
                self.next_branch(card, result.map(|()| None))
            }
            Some(("endif", end)) => {
                let result = Scanner::new(card, end).finish();
                self.close_if(card).and(result)
            }
            _ => parse_statement(card, &mut self.diagnostics).map(|statement| {
                self.current.push(Node::Statement(statement));
            }),
        };
        let problem = result.err();
        // A warning leaves nothing out.
        let lost = problem.as_ref().is_some_and(|problem| problem.severity == Severity::Error);
        self.lost_definition |= keyword.is_some() && lost;
        self.diagnostics.extend(problem);
    }

    /// Opens a block even when its header is wrong, so that its end matches.
    fn push_block<T: Default>(
        &mut self,
        header: Result<T, Diagnostic>,
        card: &Card,
        open: impl FnOnce(T) -> Open,
    ) -> Result<(), Diagnostic> {
        if self.open.len() == MAX_DEPTH {
            self.skipped += 1;
            let message = format!("blocks nest more than {MAX_DEPTH} levels deep");
            return Err(Diagnostic::error(code::BLOCKS_TOO_DEEP, message, card.whole()));
        }
        let (header, error) = match header {
            Ok(header) => (header, None),
            Err(error) => (T::default(), Some(error)),
        };
        self.open.push((open(header), std::mem::take(&mut self.current)));
        error.map_or(Ok(()), Err)
    }

    fn close_subcircuit(&mut self, card: &Card, end: usize) -> Result<(), Diagnostic> {
        if self.skipped > 0 {
            self.skipped -= 1;
            return Ok(());
        }
        // An `.if` left open inside the subcircuit ends with it.
        while let Some((Open::If { span, .. }, _)) = self.open.last()
            && self.open.iter().any(|(open, _)| matches!(open, Open::Subcircuit { .. }))
        {
            self.diagnostics.push(unclosed(".if", ".endif", *span));
            self.finish_if();
        }
        let Some((Open::Subcircuit { header, .. }, outer)) =
            self.open.pop_if(|(open, _)| matches!(open, Open::Subcircuit { .. }))
        else {
            return Err(unmatched(card, ".subckt"));
        };
        let body = std::mem::replace(&mut self.current, outer);
        let mut scanner = Scanner::new(card, end);
        let closed = scanner.word();
        // Without a name the header was already reported.
        let Some(name) = header.name else { return Ok(()) };
        let mismatch = closed.filter(|word| word.text != name.text).map(|word| {
            let message = format!("this ends `{}`, but `{}` is open", word.text, name.text);
            Diagnostic::warning(code::OTHER_NAME_AT_END, message, word.span)
        });
        let Header { ports, optional, params, .. } = header;
        let subcircuit = Subcircuit { name, ports, optional, params, body };
        self.current.push(Node::Subcircuit(Arc::new(subcircuit)));
        // As in ngspice the name is only a remark.
        mismatch.map_or_else(|| scanner.finish(), Err)
    }

    fn next_branch(
        &mut self,
        card: &Card,
        next: Result<Option<Arc<Expr>>, Diagnostic>,
    ) -> Result<(), Diagnostic> {
        if self.skipped > 0 {
            return Ok(());
        }
        let Some((Open::If { done, condition, .. }, _)) = self.open.last_mut() else {
            return Err(unmatched(card, ".if"));
        };
        // Only `.else` has no condition; the first branch always exists.
        if condition.is_none() && !done.is_empty() {
            let message = "`.else` must be the last branch of its `.if`";
            return Err(Diagnostic::error(code::UNMATCHED_CLOSE, message, card.whole()));
        }
        let (next, error) = match next {
            Ok(next) => (next, None),
            Err(error) => (None, Some(error)),
        };
        done.push((std::mem::replace(condition, next), std::mem::take(&mut self.current)));
        error.map_or(Ok(()), Err)
    }

    fn close_if(&mut self, card: &Card) -> Result<(), Diagnostic> {
        if self.skipped > 0 {
            self.skipped -= 1;
            return Ok(());
        }
        if self.finish_if() { Ok(()) } else { Err(unmatched(card, ".if")) }
    }

    /// Closes the innermost block if it is an `.if`.
    fn finish_if(&mut self) -> bool {
        let Some((Open::If { mut done, condition, .. }, outer)) =
            self.open.pop_if(|(open, _)| matches!(open, Open::If { .. }))
        else {
            return false;
        };
        done.push((condition, std::mem::replace(&mut self.current, outer)));
        self.current.push(Node::If(Conditional { branches: done }));
        true
    }

    fn finish(mut self) -> Tree {
        // The statements of an open block are dropped, but it is an error anyway.
        while let Some((open, outer)) = self.open.pop() {
            self.diagnostics.push(match open {
                Open::Subcircuit { span, .. } => unclosed(".subckt", ".ends", span),
                Open::If { span, .. } => unclosed(".if", ".endif", span),
            });
            self.current = outer;
        }
        Tree {
            nodes: self.current,
            diagnostics: self.diagnostics,
            lost_definition: self.lost_definition,
        }
    }
}

fn unclosed(open: &str, close: &str, span: Span) -> Diagnostic {
    let message = format!("this `{open}` has no `{close}`");
    Diagnostic::error(code::UNCLOSED_BLOCK, message, span)
}

fn unmatched(card: &Card, open: &str) -> Diagnostic {
    let message = format!("`{}` has no matching `{open}`", card.keyword());
    Diagnostic::error(code::UNMATCHED_CLOSE, message, card.whole())
}

fn condition(card: &Card, end: usize) -> Result<Arc<Expr>, Diagnostic> {
    let mut scanner = Scanner::new(card, end);
    let expr = scanner.condition()?;
    scanner.finish()?;
    Ok(Arc::new(expr))
}

/// Parses `name ports [params:] [name=default ...]`.
fn header(card: &Card, end: usize) -> Result<Header, Diagnostic> {
    let mut scanner = Scanner::new(card, end);
    let Some(name) = scanner.word() else {
        return Err(scanner.error(code::MALFORMED_STATEMENT, "a subcircuit needs a name"));
    };
    let mut ports: Vec<Word> = Vec::new();
    let mut optional = Vec::new();
    let mut params = Vec::new();
    loop {
        while scanner.take(',') || scanner.take('(') || scanner.take(')') {}
        let before = scanner.position();
        let Some(word) = scanner.word() else { break };
        if card.dialect() == Dialect::Pspice && word.text == "text:" {
            let message = "`text:` of digital subcircuits is not supported";
            return Err(Diagnostic::error(code::UNSUPPORTED_PORTS, message, word.span));
        }
        if card.dialect() == Dialect::Pspice && word.text == "optional:" {
            optional = optional_ports(&mut scanner)?;
            continue;
        }
        if word.text == "params:" || scanner.peek() == Some('=') {
            if word.text != "params:" {
                scanner.rewind(before);
            }
            params = parameters(&mut scanner)?;
            break;
        }
        ports.push(word);
    }
    let names: Vec<&Word> = ports.iter().chain(optional.iter().map(|(port, _)| port)).collect();
    for (index, name) in names.iter().enumerate() {
        if names[..index].iter().any(|known| known.text == name.text) {
            let message = format!("the port `{}` appears twice", name.text);
            return Err(Diagnostic::error(code::MALFORMED_STATEMENT, message, name.span));
        }
    }
    scanner.finish()?;
    Ok(Header { name: Some(name), ports, optional, params })
}

/// Reads `port=node ...` after `optional:`, up to the next word with a colon.
fn optional_ports(scanner: &mut Scanner<'_>) -> Result<Vec<(Word, Word)>, Diagnostic> {
    let mut ports: Vec<(Word, Word)> = Vec::new();
    loop {
        while scanner.take(',') {}
        let before = scanner.position();
        let Some(port) = scanner.word() else { break };
        if port.text.ends_with(':') {
            scanner.rewind(before);
            break;
        }
        let node = if scanner.take('=') { scanner.word() } else { None };
        let Some(node) = node else {
            let message = "an optional port is written as `port=node`";
            return Err(Diagnostic::error(code::MALFORMED_STATEMENT, message, port.span));
        };
        ports.push((port, node));
    }
    Ok(ports)
}

fn parameters(scanner: &mut Scanner<'_>) -> Result<Vec<(Word, Arc<Expr>)>, Diagnostic> {
    if scanner.at_end() {
        return Ok(Vec::new());
    }
    let plain = |definition| match definition {
        Definition::Parameter(name, value) => Ok((name, value)),
        Definition::Function(function) => {
            let message = "a subcircuit parameter cannot be a function";
            Err(Diagnostic::error(code::MALFORMED_STATEMENT, message, function.span))
        }
    };
    scanner.definitions()?.into_iter().map(plain).collect()
}
