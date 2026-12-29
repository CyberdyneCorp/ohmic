//! What a module says about mailboxes, semaphores and processes, IEEE 1800-2017, chapter 15 and 9.7.
//!
//! A variable of these classes has the number of an object, or 0 for `null`. The objects themselves
//! are in the machine.

use std::sync::Arc;

use crate::design::{ExprId, Target};
use crate::elaborate::Data;

/// A message with the number of its type in [`Design::kinds`](crate::design::Design::kinds).
#[derive(Clone, Debug)]
pub(crate) struct Letter {
    pub(crate) mailbox: ExprId,
    pub(crate) kind: u32,
    pub(crate) value: ExprId,
}

/// Where a message goes. `stays` says that the mailbox keeps it, as `peek` does.
#[derive(Clone, Debug)]
pub(crate) struct Fetch {
    pub(crate) mailbox: ExprId,
    pub(crate) kind: u32,
    pub(crate) target: Target,
    pub(crate) stays: bool,
}

/// A step that can wait, or that changes a process.
#[derive(Clone, Debug)]
pub(crate) enum Request {
    Put(Letter),
    Get(Fetch),
    /// `get` of a semaphore, with the number of keys.
    Take(ExprId, ExprId),
    /// `put` of a semaphore.
    Give(ExprId, ExprId),
    /// `await`
    Await(ExprId),
    Kill(ExprId),
    Suspend(ExprId),
    Resume(ExprId),
}

/// A function with a value that does not wait.
#[derive(Clone, Debug)]
pub(crate) enum Inquiry {
    /// `new` with the greatest number of messages, where 0 means any number.
    NewMailbox(Option<ExprId>),
    /// `new` with a number of keys.
    NewSemaphore(Option<ExprId>),
    /// `process::self()`
    Own,
    /// `num`
    Count(ExprId),
    TryPut(Letter),
    TryGet(Fetch),
    /// `try_get` of a semaphore.
    TryTake(ExprId, ExprId),
    /// `status`
    Status(ExprId),
}

impl Request {
    pub(crate) fn for_each_expr(&self, visit: &mut impl FnMut(ExprId)) {
        match self {
            Self::Put(letter) => letter.for_each_expr(visit),
            Self::Get(fetch) => fetch.for_each_expr(visit),
            Self::Take(a, b) | Self::Give(a, b) => [a, b].into_iter().for_each(|id| visit(*id)),
            Self::Await(id) | Self::Kill(id) | Self::Suspend(id) | Self::Resume(id) => visit(*id),
        }
    }
}

impl Inquiry {
    pub(crate) fn for_each_expr(&self, visit: &mut impl FnMut(ExprId)) {
        match self {
            Self::NewMailbox(id) | Self::NewSemaphore(id) => id.iter().for_each(|id| visit(*id)),
            Self::Own => {}
            Self::Count(id) | Self::Status(id) => visit(*id),
            Self::TryPut(letter) => letter.for_each_expr(visit),
            Self::TryGet(fetch) => fetch.for_each_expr(visit),
            Self::TryTake(a, b) => [a, b].into_iter().for_each(|id| visit(*id)),
        }
    }
}

impl Letter {
    fn for_each_expr(&self, visit: &mut impl FnMut(ExprId)) {
        visit(self.mailbox);
        visit(self.value);
    }
}

impl Fetch {
    fn for_each_expr(&self, visit: &mut impl FnMut(ExprId)) {
        visit(self.mailbox);
        self.target.for_each_index(visit);
    }
}

/// The class of an object.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Class {
    /// A mailbox, whose messages have one type or any.
    Mailbox(Option<Arc<Data>>),
    Semaphore,
    Process,
}

impl Class {
    pub(crate) const fn name(&self) -> &'static str {
        match self {
            Self::Mailbox(_) => "a mailbox",
            Self::Semaphore => "a semaphore",
            Self::Process => "a process",
        }
    }
}
