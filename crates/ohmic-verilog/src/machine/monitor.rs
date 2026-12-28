//! `$monitor` and `$fmonitor`, by 17.1.3 of the standard.

use std::sync::Arc;

use super::State;
use super::files::bits_of;
use crate::bits::Bits;
use crate::design::{Design, ExprId, Message, Node, Piece, RealOp, Shown};

/// How many files `$fmonitor` can write at the same time.
const MOST: usize = 1000;
/// The bits for the three letters of a strength.
const STRENGTH: u32 = 24;

/// What is shown whenever it changes. The first one is that of `$monitor`, if there is one.
#[derive(Clone, Debug)]
pub(super) struct Monitors {
    list: Vec<Watched>,
    is_on: bool,
}

#[derive(Clone, Debug)]
struct Watched {
    message: Arc<Message>,
    /// Which use of `$monitor` it is.
    number: u32,
    values: Vec<Bits>,
    has_changed: bool,
}

impl Default for Monitors {
    fn default() -> Self {
        Self { list: Vec::new(), is_on: true }
    }
}

impl Monitors {
    /// `$monitoron` shows the values in any case.
    pub(super) fn switch(&mut self, is_on: bool) {
        self.is_on = is_on;
        self.list.iter_mut().filter(|_| is_on).for_each(|watched| watched.has_changed = true);
    }
}

impl State {
    pub(super) fn monitor(&mut self, design: &Design, message: &Arc<Message>, number: u32) {
        let list = &mut Arc::make_mut(&mut self.monitors).list;
        if message.to.is_none() {
            list.retain(|watched| watched.message.to.is_some());
        } else if list.len() >= MOST {
            let place = ohmic_veriloga::Place::START;
            return self.fail(format!("there are more than {MOST} uses of `$fmonitor`"), place);
        }
        let (message, values) = (message.clone(), self.values(design, message));
        Arc::make_mut(&mut self.monitors).list.push(Watched {
            message,
            number,
            values,
            has_changed: true,
        });
    }

    /// All values of a text. The time is left out, because its changes do not count.
    fn values(&mut self, design: &Design, message: &Message) -> Vec<Bits> {
        let mut values = Vec::new();
        message.for_each_expr(&mut |id| {
            values.push(if is_time(design, id) { Bits::zero(1) } else { self.eval(design, id) });
        });
        // Strengths come last, so that the places of the others are those in `look`.
        for piece in &message.pieces {
            if let Piece::Value(Shown::Strength(signal, bit), _) = piece {
                let text = self.seen(design, *signal, *bit).to_string();
                values.push(bits_of(text.as_bytes(), STRENGTH));
            }
        }
        values
    }

    /// Looks whether a value has changed. Every change counts, also if it is taken back.
    pub(super) fn look(&mut self, design: &Design, number: u32, value: usize) {
        for index in 0..self.monitors.list.len() {
            let watched = &self.monitors.list[index];
            if watched.number != number {
                continue;
            }
            let (mut at, mut found) = (0, None);
            watched.message.for_each_expr(&mut |id| {
                found = found.or((at == value).then_some(id));
                at += 1;
            });
            let Some(id) = found else { continue };
            let now = self.eval(design, id);
            let watched = &mut Arc::make_mut(&mut self.monitors).list[index];
            if watched.values[value] != now {
                (watched.values[value], watched.has_changed) = (now, true);
            }
        }
    }

    /// Shows what has changed at the end of a point of time.
    pub(super) fn show_monitors(&mut self, design: &Design) {
        if !self.monitors.is_on {
            return;
        }
        for index in 0..self.monitors.list.len() {
            let message = self.monitors.list[index].message.clone();
            // What a function reads is not watched.
            let values = self.values(design, &message);
            let watched = &mut Arc::make_mut(&mut self.monitors).list[index];
            if watched.has_changed || watched.values != values {
                (watched.values, watched.has_changed) = (values, false);
                self.display(design, &message);
            }
        }
    }
}

/// Whether an argument is the time alone, whose changes do not count.
fn is_time(design: &Design, id: ExprId) -> bool {
    match &design.expr(id).node {
        Node::Time(_) | Node::Real(RealOp::Time(_), _) => true,
        Node::Resize(inner, _) => is_time(design, *inner),
        _ => false,
    }
}
