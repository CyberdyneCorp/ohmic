//! Reading and driving branches.

use super::{Checker, Entity};
use crate::form::{
    Branch, BranchId, DisciplineId, ExprId, ExprKind, NodeId, Quantity, Type, Unary, Uses,
};
use crate::names::Name;
use crate::problem::{Checked, Problem, code};
use crate::source::Place;
use crate::tree::{self, NodeKind, Word};

/// `V(a, b)` or `I(b)` with its meaning.
#[derive(Clone, Copy, Debug)]
pub(super) struct Access {
    pub(super) branch: BranchId,
    pub(super) is_potential: bool,
    /// The branch is known with its nodes the other way around.
    pub(super) is_negative: bool,
}

/// An unnamed branch: the instance that uses it, and its nodes.
pub(super) type Pair = (Option<Name>, Option<NodeId>, Option<NodeId>);

/// The nodes of a branch, where nothing is ground, and its kind.
type BranchEnds = (Option<NodeId>, Option<NodeId>, DisciplineId);

impl Checker<'_> {
    fn node_entity(&self, word: Word) -> Checked<Option<NodeId>> {
        match self.find(word)? {
            Entity::Node(node) => Ok(node),
            other => Err(self.wrong_kind(word, other, "a node")),
        }
    }

    /// Finds the two nodes of a branch, which must be of one kind.
    pub(super) fn ends(&self, high: Word, low: Option<Word>) -> Checked<BranchEnds> {
        let first = self.node_entity(high)?;
        let second = low.map_or(Ok(None), |low| self.node_entity(low))?;
        let discipline =
            |node: Option<NodeId>| node.map(|node| self.module.nodes[node.index()].discipline);
        let place = low.map_or(high.place, |low| high.place.to(low.place));
        let (kind, other) = (discipline(first), discipline(second));
        let Some(kind) = kind.or(other).filter(|_| first != second) else {
            let message = "a branch needs two different nodes";
            return Err(Problem::error(code::BAD_DISCIPLINE, place, message).into());
        };
        if let Some(other) = other
            && other != kind
        {
            let (a, b) =
                (&self.module.disciplines[kind.index()], &self.module.disciplines[other.index()]);
            if a.potential != b.potential || a.flow != b.flow {
                let message = format!("`{}` and `{}` cannot form a branch", a.name, b.name);
                return Err(Problem::error(code::BAD_DISCIPLINE, place, message).into());
            }
        }
        Ok((first, second, kind))
    }

    /// Whether a function reads the potential, not the flow, of a discipline.
    fn quantity(&self, function: Word, discipline: DisciplineId) -> Checked<bool> {
        let name = self.text(function);
        let discipline = &self.module.disciplines[discipline.index()];
        let matches = |nature: &Option<crate::form::Nature>, general: &str| {
            nature.as_ref().is_some_and(|nature| nature.access == name || name == general)
        };
        if matches(&discipline.potential, "potential") {
            return Ok(true);
        }
        if matches(&discipline.flow, "flow") {
            return Ok(false);
        }
        let message = format!("`{name}` does not belong to the discipline `{}`", discipline.name);
        let known: Vec<_> = [&discipline.potential, &discipline.flow]
            .into_iter()
            .flatten()
            .map(|nature| format!("`{}`", nature.access))
            .collect();
        let help = format!("its functions are {}", known.join(" and "));
        Err(Problem::error(code::BAD_DISCIPLINE, function.place, message).with_help(help).into())
    }

    /// The names in the parentheses of an access function.
    fn access_words(&self, arguments: &[Option<tree::NodeId>], place: Place) -> Checked<Vec<Word>> {
        let mut words = Vec::new();
        for argument in arguments {
            let node = argument.map(|argument| self.tree.node(argument));
            let Some(tree::Node { kind: NodeKind::Name(name), place, .. }) = node else {
                let message = "the names of nodes or of a branch are needed here";
                let place = node.map_or(place, |node| node.place);
                return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
            };
            words.push(Word { name: *name, place: *place });
        }
        if !matches!(words.len(), 1 | 2) {
            let message = "one branch or node, or two nodes are needed here";
            return Err(Problem::error(code::BAD_ARGUMENTS, place, message).into());
        }
        Ok(words)
    }

    /// Finds the branch that `function(arguments)` means. An unnamed one is made when
    /// it is used for the first time.
    pub(super) fn access(
        &mut self,
        function: Word,
        arguments: &[Option<tree::NodeId>],
        place: Place,
    ) -> Checked<Access> {
        let words = self.access_words(arguments, place)?;
        if let [word] = words[..]
            && let Entity::Branch(branch) = self.find(word)?
        {
            let discipline = self.module.branches[branch.index()].discipline;
            let is_potential = self.quantity(function, discipline)?;
            return Ok(Access { branch, is_potential, is_negative: false });
        }
        let (high, low, discipline) = self.ends(words[0], words.get(1).copied())?;
        let is_potential = self.quantity(function, discipline)?;
        let (branch, is_negative) = if let Some(branch) = self.pairs.get(&(self.owner, high, low)) {
            (*branch, false)
        } else if let Some(branch) = self.pairs.get(&(self.owner, low, high)) {
            (*branch, true)
        } else {
            let branch = BranchId::new(self.module.branches.len());
            let uses = Uses::default();
            self.module.branches.push(Branch { name: None, high, low, discipline, uses });
            self.pairs.insert((self.owner, high, low), branch);
            (branch, false)
        };
        Ok(Access { branch, is_potential, is_negative })
    }

    /// The value of a potential or flow.
    pub(super) fn read_access(
        &mut self,
        function: Word,
        arguments: &[Option<tree::NodeId>],
        place: Place,
    ) -> Checked<ExprId> {
        self.needs_state(place, "a potential or flow")?;
        if let [Some(argument)] = arguments
            && let NodeKind::Name(name) = self.tree.node(*argument).kind
            && let Entity::Terminal(node) =
                self.find(Word { name, place: self.tree.node(*argument).place })?
        {
            return self.flow_into(function, node, place);
        }
        let access = self.access(function, arguments, place)?;
        let uses = &mut self.module.branches[access.branch.index()].uses;
        let kind = if access.is_potential {
            uses.reads_potential = true;
            ExprKind::Potential(access.branch)
        } else {
            uses.reads_flow = true;
            ExprKind::Flow(access.branch)
        };
        let value = self.add(kind, Type::Real, place);
        Ok(if access.is_negative {
            self.add(ExprKind::Unary(Unary::Negate, value), Type::Real, place)
        } else {
            value
        })
    }

    /// `I(<terminal>)`
    pub(super) fn terminal_flow(
        &mut self,
        function: Word,
        port: Word,
        place: Place,
    ) -> Checked<ExprId> {
        self.needs_state(place, "a potential or flow")?;
        let node = self.terminal(port)?;
        self.flow_into(function, node, place)
    }

    fn flow_into(&mut self, function: Word, node: NodeId, place: Place) -> Checked<ExprId> {
        let discipline = self.module.nodes[node.index()].discipline;
        if self.quantity(function, discipline)? {
            let message = "only the flow of a terminal can be read in this way";
            return Err(Problem::error(code::BAD_DISCIPLINE, place, message).into());
        }
        Ok(self.add(ExprKind::TerminalFlow(node), Type::Real, place))
    }

    /// `ddx(value, V(node))` or `ddx(value, I(branch))`
    pub(super) fn partial_derivative(
        &mut self,
        value: tree::NodeId,
        by: tree::NodeId,
        place: Place,
    ) -> Checked<ExprId> {
        self.needs_every_time(place, "`ddx`")?;
        let value = self.expression_as(value, Type::Real)?;
        let node = self.tree.node(by);
        let wrong = || {
            let message = "`ddx` needs the potential of one node or the flow of a branch";
            Problem::error(code::BAD_ARGUMENTS, node.place, message)
        };
        let NodeKind::Call(function, arguments) = &node.kind else { return Err(wrong().into()) };
        if let [word] = self.access_words(arguments, node.place)?[..]
            && let Entity::Node(Some(node)) = self.find(word)?
        {
            let discipline = self.module.nodes[node.index()].discipline;
            if self.quantity(*function, discipline)? {
                let by = Quantity::Potential(node);
                return Ok(self.add(ExprKind::PartialDerivative { value, by }, Type::Real, place));
            }
        }
        let access = self.access(*function, arguments, node.place)?;
        if access.is_potential {
            return Err(wrong().into());
        }
        self.module.branches[access.branch.index()].uses.reads_flow = true;
        let by = Quantity::Flow(access.branch);
        let result = self.add(ExprKind::PartialDerivative { value, by }, Type::Real, place);
        Ok(if access.is_negative {
            self.add(ExprKind::Unary(Unary::Negate, result), Type::Real, place)
        } else {
            result
        })
    }
}
