//! Random numbers.
//!
//! A number and the seed after it are calculated from the seed before it, by operations without
//! a side effect. The seed is a variable like others: it stands still while a point is
//! calculated, and changes when the point is accepted. So neither an iteration nor a step that is
//! repeated can use up a number, and every run has the same ones.
//!
//! What stands outside of events is drawn anew at each point in time. Points at rest use up no
//! number: those of `.dc` share one, and small signals belong to the operating point before them.

use std::collections::{BTreeSet, HashMap};

use ohmic_base::Distribution;

use super::{Cell, Event, Part, Tracer};
use crate::form::{ExprId, PrintKind, Random, Seed, Type};
use crate::graph::{Graph, Id, Node, Operation, Source};
use crate::problem::{Checked, Problem, code};
use crate::source::Place;

impl Tracer<'_> {
    pub(super) fn random(&mut self, id: ExprId, random: &Random) -> Checked<Cell> {
        let place = self.place(id);
        let mut arguments = [Id::ZERO; 2];
        for (value, argument) in arguments.iter_mut().zip(random.arguments) {
            if let Some(argument) = argument {
                *value = self.real_number(argument)?;
            }
        }
        let seed = match random.seed {
            Seed::Value(value) => self.whole_number(value)?,
            Seed::Variable(target) => {
                self.note_seed(target.variable);
                self.variable(target, place)?.id().unwrap_or(Id::ZERO)
            }
        };
        let is_new_each_time = self.check_seed(seed, place)?;
        self.check_arguments(random.distribution, arguments, place)?;
        let is_real = self.module.expr(id).value_type == Type::Real;
        let (value, next) = self.drawn(random.distribution, is_real, seed, arguments);
        if let Seed::Variable(target) = random.seed {
            let next = if is_new_each_time {
                self.graph().binary(Operation::Advance, next, seed)
            } else {
                next
            };
            self.assign(target, Cell::Whole(next))?;
        }
        Ok(if is_real { Cell::real(value) } else { Cell::Whole(value) })
    }

    /// The number, and the seed for the next one.
    fn drawn(&mut self, kind: Distribution, is_real: bool, seed: Id, [a, b]: [Id; 2]) -> (Id, Id) {
        let graph = self.graph();
        let one = |graph: &mut Graph| graph.unary(Operation::SeedAfterOne, seed);
        let (value, next) = match kind {
            Distribution::Any => {
                let ends = [i32::MIN, i32::MAX].map(|end| graph.literal(f64::from(end)));
                return (graph.apply(Operation::RandomWhole, [seed, ends[0], ends[1]]), one(graph));
            }
            Distribution::Uniform if !is_real => {
                return (graph.apply(Operation::RandomWhole, [seed, a, b]), one(graph));
            }
            Distribution::Uniform => {
                let share = graph.unary(Operation::RandomUniform, seed);
                let range = graph.subtract(b, a);
                let part = graph.multiply(range, share);
                (graph.add(part, a), one(graph))
            }
            Distribution::Normal => {
                let unit = graph.unary(Operation::RandomNormal, seed);
                let part = graph.multiply(unit, b);
                (graph.add(part, a), graph.unary(Operation::SeedAfterNormal, seed))
            }
            Distribution::Exponential => {
                let unit = graph.unary(Operation::RandomExponential, seed);
                (graph.multiply(unit, a), one(graph))
            }
            Distribution::Poisson => (
                graph.binary(Operation::RandomPoisson, seed, a),
                graph.binary(Operation::SeedAfterPoisson, seed, a),
            ),
            Distribution::ChiSquare => (
                graph.binary(Operation::RandomChiSquare, seed, a),
                graph.binary(Operation::SeedAfterChiSquare, seed, a),
            ),
            Distribution::Student => (
                graph.binary(Operation::RandomStudent, seed, a),
                graph.binary(Operation::SeedAfterStudent, seed, a),
            ),
            Distribution::Erlang => {
                let sum = graph.binary(Operation::RandomErlang, seed, a);
                let sum = graph.multiply(b, sum);
                (graph.divide(sum, a), graph.binary(Operation::SeedAfterErlang, seed, a))
            }
        };
        (if is_real { value } else { graph.unary(Operation::Round, value) }, next)
    }

    /// Refuses arguments for which the manual or the algorithm has no numbers.
    fn check_arguments(
        &mut self,
        kind: Distribution,
        [a, b]: [Id; 2],
        place: Place,
    ) -> Checked<()> {
        let (what, is_counted) = match kind {
            Distribution::Any | Distribution::Normal => return Ok(()),
            Distribution::Uniform => {
                let is_right = self.graph().binary(Operation::Less, a, b);
                let message = "the start of a uniform distribution must be below its end";
                return self.demand(is_right, place, message);
            }
            Distribution::Exponential | Distribution::Poisson => ("the mean", false),
            Distribution::ChiSquare | Distribution::Student => ("the degrees of freedom", true),
            Distribution::Erlang => ("the number of stages", true),
        };
        let is_positive = self.graph().binary(Operation::Less, Id::ZERO, a);
        self.demand(is_positive, place, &format!("{what} of a random number must be above zero"))?;
        if kind == Distribution::Erlang {
            let is_positive = self.graph().binary(Operation::Less, Id::ZERO, b);
            self.demand(is_positive, place, "the mean of a random number must be above zero")?;
        }
        if kind == Distribution::Exponential {
            return Ok(());
        }
        let largest = kind.largest_shape();
        let end = self.graph().literal(largest);
        let is_small = self.graph().binary(Operation::LessEqual, a, end);
        let message = format!("{what} of a random number is {largest} at most here");
        self.demand(is_small, place, &message)?;
        if is_counted {
            let floor = self.graph().unary(Operation::Floor, a);
            let is_whole = self.graph().binary(Operation::Equal, a, floor);
            let message = format!("{what} of a random number must be a whole number");
            self.demand(is_whole, place, &message)?;
        }
        Ok(())
    }

    /// Reports a mistake where a condition does not hold.
    fn demand(&mut self, condition: Id, place: Place, message: &str) -> Checked<()> {
        match self.graph().decide(condition) {
            Some(true) => Ok(()),
            Some(false) => self.fault(place, message),
            None => {
                self.outside_live_loops(place, "a random number with such arguments")?;
                let fails = self.graph().unary(Operation::Not, condition);
                self.mistake(fails, place, message.to_owned());
                Ok(())
            }
        }
    }

    /// Refuses a seed that moves with the solution, and warns where every point in time has a new
    /// number. Returns whether that is so.
    fn check_seed(&mut self, seed: Id, place: Place) -> Checked<bool> {
        if self.is_setup || self.at_event {
            return Ok(false);
        }
        let sources = self.origins_of(seed);
        if sources.iter().any(|source| matches!(source, Source::Axis(_) | Source::Last(_))) {
            let message = "the seed of a random number changes with the solution here";
            return Err(Box::new(
                Problem::error(code::BAD_VALUE, place, message)
                    .with_help("set the seed at an event, such as `initial_step` or `timer`"),
            ));
        }
        let is_new = sources.iter().any(|source| matches!(source, Source::Memory(_)));
        if is_new {
            self.outside_live_loops(place, "a random number for every point")?;
            self.draws_always = true;
            self.warn_of_points(place);
        }
        Ok(is_new)
    }

    /// What a variable keeps: at rest the value without the random numbers of every point.
    pub(super) fn at_rest_without_draws(&mut self, next: Id) -> Id {
        if !self.draws_always {
            return next;
        }
        let resting = self.without_draws(next, &mut HashMap::new());
        let moves = self.graph().live(Source::Moving);
        self.graph().select(moves, next, resting)
    }

    fn without_draws(&mut self, id: Id, known: &mut HashMap<Id, Id>) -> Id {
        if let Some(result) = known.get(&id) {
            return *result;
        }
        let result = match self.out.graph.node(id) {
            Node::Apply(Operation::Advance, [_, before, _]) => self.without_draws(before, known),
            // Only a choice passes a seed on.
            Node::Apply(Operation::Select, [condition, yes, no]) => {
                let sides = [yes, no].map(|side| self.without_draws(side, known));
                self.graph().select(condition, sides[0], sides[1])
            }
            _ => id,
        };
        known.insert(id, result);
        result
    }

    fn warn_of_points(&mut self, place: Place) {
        let mut message = "this random number is a new one at every point in time, and the points \
                           follow from the time steps; draw it at an event, such as \
                           `initial_step` or `timer`, to keep it"
            .to_owned();
        if let Some(sources) = &self.module.sources {
            message = format!("{}: {message}", sources.describe(place.span));
        }
        let begins = self.graph().live(Source::Begin);
        // Several calls in a loop have one place.
        let is_known = |(_, event): &(Id, Event)| {
            matches!(event, Event::Print(PrintKind::Warning, parts)
                if matches!(&parts[..], [Part::Text(known)] if *known == message))
        };
        if !self.out.events.iter().any(is_known) {
            let text = vec![Part::Text(message)];
            self.out.events.push((begins, Event::Print(PrintKind::Warning, text)));
        }
    }

    /// What a seed is made from. The conditions that choose between two seeds do not count, as
    /// those of any `if`.
    fn origins_of(&self, seed: Id) -> Vec<Source> {
        let graph = &self.out.graph;
        let (mut waiting, mut known, mut found) = (vec![seed], BTreeSet::new(), Vec::new());
        while let Some(id) = waiting.pop() {
            if !graph.is_live(id) || !known.insert(id) {
                continue;
            }
            match graph.node(id) {
                Node::Live(source) => found.push(source),
                Node::Limited(axis, _) => found.push(Source::Axis(axis)),
                Node::Apply(Operation::Select, [_, yes, no]) => waiting.extend([yes, no]),
                Node::Apply(operation, operands) => {
                    waiting.extend(&operands[..operation.arity()]);
                }
                Node::Carried(which, index) | Node::Final(which, index) => {
                    waiting.extend(graph.find_loop(which).carried[index as usize]);
                }
                _ => {}
            }
        }
        found
    }
}
