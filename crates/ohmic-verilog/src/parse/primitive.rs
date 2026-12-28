//! User-defined primitives.

use std::sync::Arc;

use ohmic_veriloga::text::Kind as Token;
use ohmic_veriloga::{Place, Problem, code};

use super::{Parser, written};
use crate::elaborate::declarations;
use crate::number::Literal;
use crate::primitive::{Cell, Row, Table, level};
use crate::problem::Checked;
use crate::tree::{Declaration, Direction, Expr, ExprKind, Item, Kind, Primitive, Word};

/// The value in the declaration of a port.
fn first_value(items: &[Item], port: &Word) -> Option<Expr> {
    let mut declared = declarations(items).filter_map(|declaration| match declaration {
        Declaration::Signals { names, .. } => {
            names.iter().find(|declared| declared.name.text == port.text)
        }
        _ => None,
    });
    declared.find_map(|declared| declared.value.clone())
}

/// The most inputs of a primitive without a state, and of one with it.
const MOST_INPUTS: [usize; 2] = [10, 9];

/// The most rows that are compared with each other.
const MOST_ROWS: usize = 5000;

impl Parser {
    pub(super) fn primitive(&mut self) -> Checked<Primitive> {
        self.at += 1;
        let name = self.name()?;
        self.expect("(")?;
        let mut items = Vec::new();
        let ports = self.ports(&mut items)?;
        self.expect(";")?;
        while !self.is_word("table") && !self.is_word("initial") {
            self.attributes()?;
            let Some(declaration) = self.declaration()? else {
                return Err(self.expected("`table`"));
            };
            self.expect(";")?;
            items.push(Item::Declaration(declaration));
        }
        let is_sequential = self.check_ports(&name, &ports, &items)?;
        let mut start = first_value(&items, &ports[0]);
        if self.accept_word("initial") {
            let given = self.assignment()?;
            self.expect(";")?;
            let is_output =
                matches!(&given.target.kind, ExprKind::Name(word, _) if word.text == ports[0].text);
            if !is_output {
                let message = "the first state belongs to the output";
                return Err(Problem::error(code::SYNTAX, given.target.place, message).into());
            }
            start = Some(given.value);
        }
        let first = match start {
            None => 2,
            Some(Expr { kind: ExprKind::Number(Literal::Vector { bits, .. }), .. })
                if is_sequential =>
            {
                level(bits.bit(0))
            }
            Some(value) => {
                let message =
                    "the first state is a bit, and only an output that is a `reg` has one";
                return Err(Problem::error(code::SYNTAX, value.place, message).into());
            }
        };
        self.expect_word("table")?;
        let (mut rows, mut places) = (Vec::new(), Vec::new());
        while !self.accept_word("endtable") {
            let start = self.place();
            rows.push(self.row(ports.len() - 1, is_sequential)?);
            places.push(start.to(self.last_place()));
        }
        self.check_rows(&name, &rows, &places);
        self.expect_word("endprimitive")?;
        let table = Table { rows, is_sequential, first };
        Ok(Primitive { name, inputs: ports.len() - 1, table: Arc::new(table) })
    }

    /// The first port is the output, and all of them are bits. Returns whether there is a state.
    fn check_ports(&self, name: &Word, ports: &[Word], items: &[Item]) -> Checked<bool> {
        let mut is_sequential = false;
        let mut directions = vec![None; ports.len()];
        let wrong = |message: &str| {
            let message = format!("the primitive `{}` {message}", name.text);
            Err(Problem::error(code::SYNTAX, name.place, message).into())
        };
        for item in items {
            let Item::Declaration(Declaration::Signals { direction, kind, names, .. }) = item
            else {
                return wrong("declares only its ports");
            };
            if kind.range.is_some() || !matches!(kind.kind, None | Some(Kind::Reg | Kind::Net(_))) {
                return wrong("has ports with one bit each");
            }
            for declared in names {
                let Some(at) = ports.iter().position(|port| port.text == declared.name.text) else {
                    return wrong("declares only its ports");
                };
                is_sequential |= kind.kind == Some(Kind::Reg) && at == 0;
                directions[at] = direction.or(directions[at]);
            }
        }
        let inputs = ports.len().saturating_sub(1);
        if inputs == 0 || directions[0] != Some(Direction::Output) {
            return wrong("needs an output as its first port, and inputs after it");
        }
        if directions[1..].iter().any(|direction| *direction != Some(Direction::Input)) {
            return wrong("has one output, and the other ports are inputs");
        }
        if inputs > MOST_INPUTS[usize::from(is_sequential)] {
            return wrong("has more inputs than 10, or 9 with a state");
        }
        Ok(is_sequential)
    }

    /// Warns of rows for the same inputs with different outputs, which 8.1.4 of the standard forbids.
    fn check_rows(&mut self, name: &Word, rows: &[Row], places: &[Place]) {
        if rows.len() > MOST_ROWS {
            let message = format!(
                "the table of `{}` has more than {MOST_ROWS} rows, so nobody looks whether they \
                 contradict each other",
                name.text
            );
            self.warnings.push(Problem::warning(code::NO_EFFECT, name.place, message));
            return;
        }
        for (at, row) in rows.iter().enumerate() {
            let Some(before) = rows[..at].iter().position(|before| before.contradicts(row)) else {
                continue;
            };
            // As `Table::next` takes them.
            let winner = if row.has_edge() { "last" } else { "first" };
            let message = format!(
                "row {} of the table of `{}` gives another output than row {} for the same inputs",
                at + 1,
                name.text,
                before + 1
            );
            let help = format!("the standard forbids this; the {winner} of them counts here");
            let problem = Problem::warning(code::NO_EFFECT, places[at], message);
            self.warnings.push(problem.with_help(help));
        }
    }

    /// `0 1 : ? : 1;`
    fn row(&mut self, inputs: usize, is_sequential: bool) -> Checked<Row> {
        let place = self.place();
        let mut text = String::new();
        while !self.accept(";") {
            if matches!(self.kind(), Token::End) || self.is_word("endtable") {
                return Err(self.expected("`;`"));
            }
            text.push_str(&written(self.kind()));
            self.at += 1;
        }
        let place = place.to(self.last_place());
        parse_row(&text, inputs, is_sequential)
            .map_err(|message| Problem::error(code::SYNTAX, place, message).into())
    }
}

fn parse_row(text: &str, count: usize, is_sequential: bool) -> Result<Row, String> {
    let fields: Vec<&str> = text.split(':').collect();
    let (cells, state, next) = match fields[..] {
        [cells, next] if !is_sequential => (cells, "?", next),
        [cells, state, next] if is_sequential => (cells, state, next),
        _ if is_sequential => {
            return Err("a row of this table is `inputs : state : next state;`".to_owned());
        }
        _ => return Err("a row of this table is `inputs : output;`".to_owned()),
    };
    let (mut inputs, mut rest) = (Vec::new(), cells.as_bytes());
    while !rest.is_empty() {
        let read = Cell::read(rest);
        let (cell, after) =
            read.ok_or_else(|| format!("`{cells}` has something that is no level or edge"))?;
        inputs.push(cell);
        rest = after;
    }
    if inputs.len() != count {
        return Err(format!("this row has {} inputs, and the primitive has {count}", inputs.len()));
    }
    let edges = inputs.iter().filter(|cell| matches!(cell, Cell::Edge(_))).count();
    if edges > usize::from(is_sequential) {
        return Err("a row has one edge at most, and none without a state".to_owned());
    }
    let state = match Cell::read(state.as_bytes()) {
        Some((Cell::Level(state), [])) => state,
        _ => return Err(format!("`{state}` is no state")),
    };
    let next = match next.to_ascii_lowercase().as_str() {
        "0" => Some(0),
        "1" => Some(1),
        "x" => Some(2),
        "-" if is_sequential => None,
        _ => return Err(format!("`{next}` is no output")),
    };
    Ok(Row { inputs, state, next })
}
