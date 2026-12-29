//! Mailboxes, semaphores and the objects of processes. See [`crate::objects`].

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use ohmic_veriloga::Place;

use super::State;
use super::step::Flow;
use crate::bits::Bits;
use crate::design::{Design, ExprId};
use crate::elaborate::Data;
use crate::limits::OBJECTS;
use crate::objects::{Fetch, Inquiry, Request};
use crate::pooled::NUMBER_WIDTH;
use crate::sequence::Sequence;

/// The values of `process::state`.
const FINISHED: i64 = 0;
const RUNNING: i64 = 1;
const WAITING: i64 = 2;
const SUSPENDED: i64 = 3;
const KILLED: i64 = 4;

/// A value with the number of its type.
type Message = (u32, Bits);

/// A process that stands in a queue. If its turn has changed, it is not there any more.
#[derive(Clone, Debug)]
struct Waiter<T> {
    thread: u32,
    turn: u32,
    wish: T,
}

type Queue<T> = VecDeque<Waiter<T>>;

#[derive(Clone, Debug, Default)]
struct Mailbox {
    /// The most messages, if there is such a number.
    most: Option<usize>,
    messages: Sequence<Message>,
    /// Those that want a message: its type, and whether it stays.
    getters: Queue<(u32, bool)>,
    /// Those whose message has no room yet.
    putters: Queue<Message>,
}

#[derive(Clone, Debug, Default)]
struct Semaphore {
    keys: i64,
    takers: Queue<i64>,
}

#[derive(Clone, Debug)]
enum Fate {
    /// The number of its thread.
    Alive(u32),
    Finished,
    Killed,
}

#[derive(Clone, Debug)]
enum Object {
    Mailbox(Mailbox),
    Semaphore(Semaphore),
    /// A process, and who waits for its end.
    Process(Fate, Queue<()>),
}

/// All objects that `new` and `process::self` have made. They stay until the end.
#[derive(Clone, Debug, Default)]
pub(super) struct Objects {
    all: Vec<Arc<Object>>,
    /// Messages for processes that go on in a moment.
    gifts: BTreeMap<u32, Message>,
}

impl Objects {
    /// All values, with the numbers of their types.
    pub(super) fn values(&self) -> impl Iterator<Item = &Message> {
        let boxes = self.all.iter().filter_map(|object| match &**object {
            Object::Mailbox(mailbox) => Some(mailbox),
            _ => None,
        });
        let kept = boxes.flat_map(|mailbox| {
            mailbox.messages.iter().chain(mailbox.putters.iter().map(|putter| &putter.wish))
        });
        kept.chain(self.gifts.values())
    }

    fn get_mut(&mut self, number: u64) -> Option<&mut Object> {
        let at = usize::try_from(number).ok()?.checked_sub(1)?;
        self.all.get_mut(at).map(Arc::make_mut)
    }
}

/// Whether a message of one type can go to a variable of another one. What has no type of its own,
/// such as a number, fits by its width.
fn fits(design: &Design, kind: u32, other: u32) -> bool {
    let (a, b) = (&design.kinds[kind as usize], &design.kinds[other as usize]);
    kind == other || a.fits(b) || a.is_bits() && b.is_bits() && a.width() == b.width()
}

impl State {
    fn objects(&mut self) -> &mut Objects {
        Arc::make_mut(&mut self.objects)
    }

    /// Wakes those that wait for the value of a function of an object.
    fn pulse(&mut self, design: &Design) {
        if let Some(signal) = design.pulse {
            let flipped = self.store.whole(design.signal(signal)).not();
            self.write(design, signal, 0, &flipped);
        }
    }

    fn enter_object(&mut self, object: Object) -> u64 {
        if self.objects.all.len() >= OBJECTS {
            self.fail(format!("a module has at most {OBJECTS} objects"), Place::START);
            return 0;
        }
        let objects = self.objects();
        objects.all.push(Arc::new(object));
        objects.all.len() as u64
    }

    /// The object behind a variable.
    fn object(&mut self, design: &Design, id: ExprId, place: Place) -> Option<(u64, &mut Object)> {
        let number = self.eval(design, id).to_u64().unwrap_or(0);
        if number == 0 {
            self.fail("this variable is `null`; it needs an object from `new`", place);
            return None;
        }
        self.objects().get_mut(number).map(|object| (number, object))
    }

    fn mailbox(&mut self, design: &Design, id: ExprId, place: Place) -> Option<&mut Mailbox> {
        match self.object(design, id, place)?.1 {
            Object::Mailbox(mailbox) => Some(mailbox),
            _ => None,
        }
    }

    fn semaphore(&mut self, design: &Design, id: ExprId, place: Place) -> Option<&mut Semaphore> {
        match self.object(design, id, place)?.1 {
            Object::Semaphore(semaphore) => Some(semaphore),
            _ => None,
        }
    }

    fn keys(&mut self, design: &Design, id: ExprId, place: Place) -> i64 {
        let signed = design.expr(id).signed;
        let keys = self.eval(design, id).to_i64(signed).unwrap_or(0);
        if keys < 0 {
            self.fail("a semaphore counts keys, whose number is not negative", place);
        }
        keys.max(0)
    }

    /// Whether a process still stands where it has begun to wait.
    fn stands<T>(&self, waiter: &Waiter<T>) -> bool {
        let thread = &self.threads[waiter.thread as usize];
        thread.is_alive && thread.turn == waiter.turn
    }

    fn waiter<T>(&self, thread: u32, wish: T) -> Waiter<T> {
        Waiter { thread, turn: self.threads[thread as usize].turn, wish }
    }

    #[inline(never)]
    pub(super) fn request(
        &mut self,
        design: &Design,
        (own, next): (u32, u32),
        request: &Request,
        place: Place,
    ) -> Flow {
        match request {
            Request::Put(letter) => {
                let message = (letter.kind, self.eval(design, letter.value));
                let waiter = self.waiter(own, message);
                let Some(mailbox) = self.mailbox(design, letter.mailbox, place) else {
                    return Flow::Next;
                };
                mailbox.putters.push_back(waiter);
                let has_room = self.serve_mailbox(design, letter.mailbox, Some(own), place);
                if has_room { Flow::Next } else { Flow::Join(next) }
            }
            Request::Get(fetch) => self.fetch(design, own, next - 1, fetch, place),
            Request::Take(semaphore, count) => {
                let count = self.keys(design, *count, place);
                let waiter = self.waiter(own, count);
                let Some(semaphore) = self.semaphore(design, *semaphore, place) else {
                    return Flow::Next;
                };
                if semaphore.keys >= count {
                    semaphore.keys -= count;
                    return Flow::Next;
                }
                semaphore.takers.push_back(waiter);
                Flow::Join(next)
            }
            Request::Give(semaphore, count) => {
                let count = self.keys(design, *count, place);
                self.give(design, *semaphore, count, place);
                Flow::Next
            }
            Request::Await(process) => {
                let waiter = self.waiter(own, ());
                match self.object(design, *process, place) {
                    Some((_, Object::Process(Fate::Alive(thread), _))) if *thread == own => {
                        self.fail("a process cannot wait for its own end", place);
                        Flow::Next
                    }
                    Some((_, Object::Process(Fate::Alive(_), waiters))) => {
                        waiters.push_back(waiter);
                        Flow::Join(next)
                    }
                    _ => Flow::Next,
                }
            }
            Request::Kill(process) | Request::Suspend(process) | Request::Resume(process) => {
                self.command(design, (own, next), (request, *process), place)
            }
        }
    }

    fn command(
        &mut self,
        design: &Design,
        (own, next): (u32, u32),
        (request, process): (&Request, ExprId),
        place: Place,
    ) -> Flow {
        let thread = match self.object(design, process, place) {
            Some((_, Object::Process(Fate::Alive(thread), _))) => *thread,
            _ => return Flow::Next,
        };
        match request {
            Request::Kill(_) => {
                self.stop(design, thread);
                // It can also have been a process around this one.
                if self.threads[own as usize].is_alive { Flow::Next } else { Flow::Gone }
            }
            Request::Suspend(_) => {
                self.threads[thread as usize].is_held = true;
                self.pulse(design);
                if thread != own {
                    return Flow::Next;
                }
                self.threads[thread as usize].is_due = true;
                Flow::Join(next)
            }
            _ => {
                let thread_state = &mut self.threads[thread as usize];
                thread_state.is_held = false;
                if std::mem::take(&mut thread_state.is_due) {
                    self.go_on(thread);
                }
                self.pulse(design);
                Flow::Next
            }
        }
    }

    /// `get` and `peek`, which the process runs again when its message has come.
    fn fetch(&mut self, design: &Design, own: u32, at: u32, fetch: &Fetch, place: Place) -> Flow {
        if let Some(message) = self.objects().gifts.remove(&own) {
            self.unpack(design, fetch, &message, place);
            return Flow::Next;
        }
        let waiter = self.waiter(own, (fetch.kind, fetch.stays));
        let Some(mailbox) = self.mailbox(design, fetch.mailbox, place) else { return Flow::Next };
        mailbox.getters.push_back(waiter);
        if self.serve_mailbox(design, fetch.mailbox, Some(own), place)
            && let Some(message) = self.objects().gifts.remove(&own)
        {
            self.unpack(design, fetch, &message, place);
            return Flow::Next;
        }
        Flow::Join(at)
    }

    fn unpack(&mut self, design: &Design, fetch: &Fetch, message: &Message, place: Place) {
        if !fits(design, message.0, fetch.kind) {
            let (found, wanted) =
                (&design.kinds[message.0 as usize], &design.kinds[fetch.kind as usize]);
            let text = format!(
                "the next message is {}, and not of the type of this variable, {}",
                found.name(),
                wanted.name()
            );
            return self.fail(text, place);
        }
        let settles = design.kinds[fetch.kind as usize].settles();
        let bits = if settles { message.1.settled() } else { message.1.clone() };
        self.assign(design, &fetch.target, &bits);
    }

    /// Lets those that wait at a mailbox have what is there, in their order. Returns whether `own`
    /// has got what it wants, which does not go on by itself then.
    fn serve_mailbox(
        &mut self,
        design: &Design,
        id: ExprId,
        own: Option<u32>,
        place: Place,
    ) -> bool {
        let Some(mailbox) = self.mailbox(design, id, place) else { return true };
        let mut mailbox = std::mem::take(mailbox);
        let mut is_served = false;
        let mut done = |state: &mut Self, thread: u32| {
            if own == Some(thread) {
                is_served = true;
            } else {
                state.go_on(thread);
            }
        };
        loop {
            self.work += 1;
            mailbox.getters.retain(|waiter| self.stands(waiter));
            mailbox.putters.retain(|waiter| self.stands(waiter));
            let has_room = mailbox.most.is_none_or(|most| mailbox.messages.len() < most);
            if has_room && let Some(putter) = mailbox.putters.pop_front() {
                let count = mailbox.messages.len();
                mailbox.messages = mailbox.messages.inserted(count, putter.wish);
                done(self, putter.thread);
                continue;
            }
            let Some(message) = mailbox.messages.get(0).cloned() else { break };
            let Some(getter) = mailbox.getters.pop_front() else { break };
            if !getter.wish.1 {
                mailbox.messages = mailbox.messages.without(0, 1);
            }
            self.objects().gifts.insert(getter.thread, message);
            done(self, getter.thread);
        }
        if let Some(place) = self.mailbox(design, id, place) {
            *place = mailbox;
        }
        self.pulse(design);
        is_served
    }

    fn give(&mut self, design: &Design, id: ExprId, count: i64, place: Place) {
        let Some(semaphore) = self.semaphore(design, id, place) else { return };
        semaphore.keys = semaphore.keys.saturating_add(count);
        let mut semaphore = std::mem::take(semaphore);
        while let Some(taker) = semaphore.takers.front() {
            if self.stands(taker) {
                if taker.wish > semaphore.keys {
                    break;
                }
                semaphore.keys -= taker.wish;
                self.go_on(taker.thread);
            }
            semaphore.takers.pop_front();
        }
        if let Some(place) = self.semaphore(design, id, place) {
            *place = semaphore;
        }
        self.pulse(design);
    }

    /// The value of a function of an object.
    pub(super) fn inquire(&mut self, design: &Design, inquiry: &Inquiry) -> Bits {
        // The step has the place.
        let place = Place::START;
        let number = |value: i64| Bits::number(32, value as u64).resized(32, false);
        let handle = |value: u64| Bits::number(NUMBER_WIDTH, value);
        match inquiry {
            Inquiry::NewMailbox(most) => {
                let most = most.map_or(0, |most| {
                    let signed = design.expr(most).signed;
                    self.eval(design, most).to_i64(signed).unwrap_or(0)
                });
                if most < 0 {
                    self.fail("the size of a mailbox is not negative", place);
                }
                let most = usize::try_from(most).ok().filter(|most| *most > 0);
                handle(self.enter_object(Object::Mailbox(Mailbox { most, ..Mailbox::default() })))
            }
            Inquiry::NewSemaphore(keys) => {
                let keys = keys.map_or(0, |keys| self.keys(design, keys, place));
                let semaphore = Semaphore { keys, ..Semaphore::default() };
                handle(self.enter_object(Object::Semaphore(semaphore)))
            }
            Inquiry::Own => handle(self.own_process()),
            Inquiry::Count(id) => {
                let count = self.mailbox(design, *id, place).map_or(0, |one| one.messages.len());
                number(count as i64)
            }
            Inquiry::TryPut(letter) => {
                let message = (letter.kind, self.eval(design, letter.value));
                let Some(mailbox) = self.mailbox(design, letter.mailbox, place) else {
                    return number(0);
                };
                let count = mailbox.messages.len();
                if mailbox.most.is_some_and(|most| count >= most) {
                    return number(0);
                }
                mailbox.messages = mailbox.messages.inserted(count, message);
                self.serve_mailbox(design, letter.mailbox, None, place);
                number(1)
            }
            Inquiry::TryGet(fetch) => number(self.try_get(design, fetch)),
            Inquiry::TryTake(semaphore, count) => {
                let count = self.keys(design, *count, place);
                let Some(semaphore) = self.semaphore(design, *semaphore, place) else {
                    return number(0);
                };
                let is_enough = semaphore.keys >= count;
                semaphore.keys -= if is_enough { count } else { 0 };
                number(i64::from(is_enough))
            }
            Inquiry::Status(process) => {
                let fate = match self.object(design, *process, place) {
                    Some((_, Object::Process(fate, _))) => fate.clone(),
                    _ => return number(0),
                };
                number(match fate {
                    Fate::Finished => FINISHED,
                    Fate::Killed => KILLED,
                    Fate::Alive(thread) if self.threads[thread as usize].is_held => SUSPENDED,
                    Fate::Alive(thread) if thread == self.running => RUNNING,
                    Fate::Alive(_) => WAITING,
                })
            }
        }
    }

    /// 1 if there was a message, 0 if not, and -1 if it has another type.
    fn try_get(&mut self, design: &Design, fetch: &Fetch) -> i64 {
        let Some(mailbox) = self.mailbox(design, fetch.mailbox, Place::START) else { return 0 };
        let Some(message) = mailbox.messages.get(0).cloned() else { return 0 };
        if !fits(design, message.0, fetch.kind) {
            return -1;
        }
        if !fetch.stays {
            mailbox.messages = mailbox.messages.without(0, 1);
            self.serve_mailbox(design, fetch.mailbox, None, Place::START);
        }
        self.unpack(design, fetch, &message, Place::START);
        1
    }

    /// The object of the present process, which is made when somebody asks for it first.
    fn own_process(&mut self) -> u64 {
        let own = self.running;
        let Some(thread) = self.bonds.get(own as usize) else { return 0 };
        if let Some(handle) = thread.handle {
            return handle;
        }
        let number = self.enter_object(Object::Process(Fate::Alive(own), Queue::new()));
        self.bonds[own as usize].handle = Some(number);
        number
    }

    /// Notes the end of a process, and lets those go on that wait for it.
    pub(super) fn close_process(&mut self, design: &Design, handle: u64, has_finished: bool) {
        let Some(Object::Process(fate, waiters)) = self.objects().get_mut(handle) else { return };
        *fate = if has_finished { Fate::Finished } else { Fate::Killed };
        for waiter in std::mem::take(waiters) {
            if self.stands(&waiter) {
                self.go_on(waiter.thread);
            }
        }
        self.pulse(design);
    }

    /// The messages with their types, for those that look what is still used.
    pub(super) fn letters<'d>(
        &'d self,
        design: &'d Design,
    ) -> impl Iterator<Item = (&'d Data, &'d Bits)> {
        self.objects.values().map(|(kind, bits)| (&*design.kinds[*kind as usize], bits))
    }
}
