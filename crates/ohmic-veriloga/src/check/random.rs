//! `$random`, `$arandom`, and the distributions of 9.13 in the manual.

use ohmic_base::Distribution;

use super::{Checker, Entity, Part};
use crate::form::{
    ExprId, ExprKind, Multiplicity, Random, Seed, Target, Type, Variable, VariableId,
};
use crate::names::Name;
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::token::Sign;
use crate::tree::{NodeId, NodeKind, Word};

/// Where a hidden seed belongs: the instance, the function and the place of the call. All calls
/// without a seed share one, which has no place. A loop over a `genvar` repeats a place, and goes on
/// with its seed.
pub(super) type Site = Option<(Option<Name>, Part, Place)>;

/// The distribution of a system function, and whether its result is a real number.
pub(super) fn find(name: &str) -> Option<(Distribution, bool)> {
    if name == "$arandom" {
        return Some((Distribution::Any, false));
    }
    let whole = name.replacen("$rdist_", "$dist_", 1);
    Distribution::of(&whole).map(|(distribution, _)| (distribution, whole != name))
}

impl Checker<'_> {
    /// `$rdist_normal(seed, mean, deviation)` and its relatives.
    pub(super) fn random(
        &mut self,
        (distribution, is_real): (Distribution, bool),
        name: Word,
        arguments: &[Option<NodeId>],
        place: Place,
    ) -> Checked<ExprId> {
        let text = self.text(name);
        let count = Distribution::of(&text.replacen("$rdist_", "$dist_", 1)).map_or(0, |of| of.1);
        let least = if distribution == Distribution::Any { 0 } else { count + 1 };
        // The last argument belongs to `paramset`, and is no number that is missing.
        let has_kind = is_real || text == "$arandom";
        let mut given =
            self.arguments(name, arguments, least, count + 1 + usize::from(has_kind))?;
        if given.len() > count + 1 {
            return Err(self.refuse_kind(given[count + 1]));
        }
        let seed = if given.is_empty() { None } else { Some(given.remove(0)) };
        let seed = self.seed(seed, name)?;
        let value_type = if is_real { Type::Real } else { Type::Integer };
        let mut numbers = [None; 2];
        for (number, argument) in numbers.iter_mut().zip(given) {
            *number = Some(self.expression_as(argument, value_type)?);
        }
        let random = Random { distribution, seed, arguments: numbers };
        Ok(self.add(ExprKind::Random(random), value_type, place))
    }

    /// `"global"` or `"instance"`, which the manual allows in a `paramset` only.
    fn refuse_kind(&self, id: NodeId) -> Box<Problem> {
        let place = self.tree.node(id).place;
        let known = match self.literal(id, "the kind of a random number") {
            Ok(known) => known,
            Err(problem) => return problem,
        };
        if !matches!(&*known, "global" | "instance") {
            let message = "the kind of a random number is \"global\" or \"instance\"";
            return Problem::error(code::BAD_ARGUMENTS, place, message).into();
        }
        let what = format!("\"{known}\", which is for random numbers in a `paramset`,");
        let help = "leave it out, and give each device a seed of its own as a parameter";
        Problem::unsupported(place, what).with_help(help).into()
    }

    /// The seed of a random number, which is a whole number.
    fn seed(&mut self, seed: Option<NodeId>, name: Word) -> Checked<Seed> {
        let Some(id) = seed else {
            if self.part == Part::Constant {
                let message = format!("`{}` needs a seed in a declaration", self.text(name));
                return Err(Problem::error(code::BAD_ARGUMENTS, name.place, message).into());
            }
            return Ok(self.hidden_seed(None, None, name));
        };
        if self.is_variable(id)? {
            if self.part == Part::Constant {
                let message = "the seed in a declaration is a parameter or a constant";
                let place = self.tree.node(id).place;
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            }
            let target = self.target(id)?;
            if self.module.variables[target.variable.index()].value_type != Type::Integer {
                return Err(self.wrong_seed(id));
            }
            self.note_seed(target.variable);
            return Ok(Seed::Variable(target));
        }
        let value = self.expression(id)?;
        if self.type_of(value) != Type::Integer {
            return Err(self.wrong_seed(id));
        }
        if self.part == Part::Constant {
            return Ok(Seed::Value(value));
        }
        let site = Some((self.owner, self.part, name.place));
        Ok(self.hidden_seed(site, Some(value), name))
    }

    /// Whether a seed is a variable. Anything else must be a parameter or a constant.
    fn is_variable(&self, id: NodeId) -> Checked<bool> {
        let node = self.tree.node(id);
        match &node.kind {
            NodeKind::Name(name) => self.is_variable_name(Word { name: *name, place: node.place }),
            NodeKind::Item(name, _) => self.is_variable_name(*name),
            NodeKind::Integer(_) | NodeKind::Real(_) => Ok(false),
            NodeKind::Unary(Sign::Plus | Sign::Minus, value)
                if matches!(self.tree.node(*value).kind, NodeKind::Integer(_)) =>
            {
                Ok(false)
            }
            _ => Err(self.wrong_seed(id)),
        }
    }

    fn is_variable_name(&self, name: Word) -> Checked<bool> {
        match self.find(name)? {
            Entity::Variable(_) => Ok(true),
            Entity::Parameter(_) => Ok(false),
            other => Err(self.wrong_kind(name, other, "a variable, a parameter or a constant")),
        }
    }

    fn wrong_seed(&self, id: NodeId) -> Box<Problem> {
        let message = "the seed is an `integer` variable, an `integer` parameter or a whole number";
        Problem::error(code::BAD_ARGUMENTS, self.tree.node(id).place, message).into()
    }

    /// The variable that the manual calls the internal seed. It begins with the parameter or the
    /// constant, and every number changes it.
    fn hidden_seed(&mut self, site: Site, first: Option<ExprId>, name: Word) -> Seed {
        let next = VariableId::new(self.module.variables.len());
        let variable = *self.seeds.entry(site).or_insert(next);
        if variable == next {
            self.module.variables.push(Variable {
                name: format!("the seed of {}", self.text(name)),
                function: None,
                value_type: Type::Integer,
                elements: None,
                initial: first.into_iter().collect(),
                is_output: false,
                is_recalled: false,
                is_early: false,
                border: None,
                description: String::new(),
                units: String::new(),
                multiplicity: Multiplicity::None,
                place: name.place,
            });
        }
        self.note_seed(variable);
        Seed::Variable(Target { variable, item: None })
    }
}
