//! `$dumpvars` and its relatives: which signals a module writes to a file for waveform viewers.

use std::collections::{HashMap, HashSet};

use ohmic_base::vcd::{Declaration, Kind};
use ohmic_veriloga::{Place, Problem, code};

use super::path::last;
use super::scope::{Role, ScopeId, Symbol, View};
use super::{Elaborator, Routine};
use crate::design::{Dump, DumpTask, Dumped};
use crate::problem::Checked;
use crate::tree::{Expr, ExprKind, Word};

/// What one `$dumpvars` asks for. The parts of the module may not be known yet where it stands.
pub(super) struct DumpRequest {
    /// Scopes, and how many levels of each; `None` is all of them.
    scopes: Vec<(ScopeId, Option<u64>)>,
    /// Signals with their scopes and names.
    signals: Vec<(ScopeId, String, View)>,
    place: Place,
}

impl Elaborator<'_> {
    /// The step for one of the tasks about a file with the changes of signals.
    pub(super) fn dump_task(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[Option<Expr>],
    ) -> Checked<DumpTask> {
        if self.routine.is_some_and(Routine::is_in_function) {
            let message = format!("a function cannot have `{}`", word.text);
            return Err(Problem::error(code::NOT_HERE, word.place, message).into());
        }
        let given: Vec<&Expr> = arguments.iter().flatten().collect();
        let wrong = |message: &str| {
            let message = format!("`{}` {message}", word.text);
            Err(Problem::error(code::BAD_ARGUMENTS, word.place, message).into())
        };
        let task = match (&*word.text, &given[..]) {
            ("$dumpfile", [Expr { kind: ExprKind::Text(name), .. }]) if !name.is_empty() => {
                return Ok(DumpTask::File(name.clone()));
            }
            ("$dumpfile", _) => return wrong("needs the name of a file as a text"),
            ("$dumplimit", [size]) => {
                let size = self.whole_constant(scope, size)?;
                return match u64::try_from(size) {
                    Ok(size) => Ok(DumpTask::Limit(size)),
                    Err(_) => wrong("needs a number of bytes"),
                };
            }
            ("$dumplimit", _) => return wrong("needs a number of bytes"),
            ("$dumpvars", given) => return self.dump_request(scope, word, given),
            ("$dumpon", []) => DumpTask::On,
            ("$dumpoff", []) => DumpTask::Off,
            ("$dumpall", []) => DumpTask::All,
            // Everything is passed on at the end of its time anyway.
            ("$dumpflush", []) => DumpTask::Flush,
            ("$dumpon" | "$dumpoff" | "$dumpall" | "$dumpflush", _) => {
                return wrong("has no arguments");
            }
            (name, _) => return Err(Problem::unsupported(word.place, format!("`{name}`")).into()),
        };
        Ok(task)
    }

    fn dump_request(
        &mut self,
        scope: ScopeId,
        word: &Word,
        arguments: &[&Expr],
    ) -> Checked<DumpTask> {
        let mut request =
            DumpRequest { scopes: Vec::new(), signals: Vec::new(), place: word.place };
        let own = self.module_around(scope);
        if let Some((levels, rest)) = arguments.split_first() {
            let levels = self.whole_constant(scope, levels)?;
            let levels = match u64::try_from(levels) {
                Ok(0) => None,
                Ok(levels) => Some(levels),
                Err(_) => {
                    let message = "`$dumpvars` begins with a number of levels, or 0 for all";
                    return Err(Problem::error(code::BAD_ARGUMENTS, word.place, message).into());
                }
            };
            if rest.is_empty() {
                request.scopes.push((own, levels));
            }
            for expr in rest {
                self.dumped_name(scope, expr, levels, &mut request)?;
            }
        } else {
            request.scopes.push((ScopeId(0), None));
        }
        self.dumps.push(request);
        Ok(DumpTask::Variables(self.dumps.len() - 1))
    }

    /// Adds a signal, an instance or block, or a module around the task under its own name.
    fn dumped_name(
        &self,
        scope: ScopeId,
        expr: &Expr,
        levels: Option<u64>,
        request: &mut DumpRequest,
    ) -> Checked<()> {
        let ExprKind::Name(word, choices) = &expr.kind else {
            let message = "`$dumpvars` takes names of signals and instances after the levels";
            return Err(Problem::error(code::BAD_ARGUMENTS, expr.place, message).into());
        };
        if !choices.is_empty() {
            let what = "a part of a signal in `$dumpvars`";
            return Err(Problem::unsupported(expr.place, what)
                .with_help("name the whole signal")
                .into());
        }
        match self.find(scope, &word.text) {
            Some((at, Symbol::Signal(view)))
                if view.arrays.is_empty() && !Self::is_changing(view) =>
            {
                request.signals.push((at, last(&word.text).to_owned(), view.clone()));
            }
            Some((_, Symbol::Signal(_))) => {
                let what = "a memory, a string or a list in `$dumpvars`";
                return Err(Problem::unsupported(expr.place, what).into());
            }
            Some((_, Symbol::Block(inner, _))) => request.scopes.push((*inner, levels)),
            Some(_) => {
                return Err(Self::wrong_kind(word.place, &word.text, "a signal or an instance"));
            }
            // The module in the netlist is the root of the hierarchy, and has its own name.
            None if *self.scope(ScopeId(0)).path == *word.text => {
                request.scopes.push((ScopeId(0), levels));
            }
            None => return Err(Self::unknown_name(word)),
        }
        Ok(())
    }

    /// Whether a variable has strings or lists, which a file with waves cannot show.
    fn is_changing(view: &View) -> bool {
        view.data.as_ref().is_some_and(|data| data.is_pooled())
    }

    /// The module that a block belongs to.
    pub(super) fn module_around(&self, mut scope: ScopeId) -> ScopeId {
        while let Some(parent) = self.scope(scope).parent {
            scope = parent;
        }
        scope
    }

    /// Finds the signals of every `$dumpvars`, once all parts of the module are written out.
    pub(super) fn finish_dumps(&mut self) -> Checked<()> {
        if self.dumps.is_empty() {
            return Ok(());
        }
        let inside = self.scopes_inside();
        for request in std::mem::take(&mut self.dumps) {
            let mut found = request.signals;
            for (scope, levels) in request.scopes {
                self.signals_below(&inside, scope, levels, &mut found);
            }
            let mut list = DumpList::default();
            for (scope, name, view) in found {
                self.count(1, request.place)?;
                self.count_text(self.scope(scope).path.len() + name.len(), request.place)?;
                let kind = if self.is_real(view.signal) {
                    Kind::Real
                } else if view.role == Role::Variable || self.owned.contains_key(&view.signal) {
                    Kind::Reg
                } else {
                    Kind::Wire
                };
                list.add((scope, &self.scope(scope).path), name, &view, kind);
            }
            self.design.dumps.push(list.dump);
        }
        Ok(())
    }

    /// The instances and blocks right inside each scope, without functions and tasks.
    fn scopes_inside(&self) -> Vec<Vec<ScopeId>> {
        let mut inside = vec![Vec::new(); self.scopes.len()];
        for (index, scope) in self.scopes.iter().enumerate() {
            let instances = scope.names.values().filter_map(|symbol| match symbol {
                Symbol::Block(inner, _) if self.scope(*inner).parent.is_none() => Some(*inner),
                _ => None,
            });
            inside[index].extend(instances);
            let Some(parent) = scope.parent else { continue };
            let name = scope.path.rsplit('.').next().unwrap_or_default();
            let symbol = self.scope(parent).names.get(name);
            if !matches!(symbol, Some(Symbol::Function(..) | Symbol::Task(..))) {
                inside[parent.0].push(ScopeId(index));
            }
        }
        inside
    }

    /// Collects the signals of a scope and those of so many levels below it, in the order of their
    /// names. Memories, events, parameters and what tasks and functions declare are left out.
    fn signals_below(
        &self,
        inside: &[Vec<ScopeId>],
        scope: ScopeId,
        levels: Option<u64>,
        found: &mut Vec<(ScopeId, String, View)>,
    ) {
        let mut names: Vec<_> = self.scope(scope).names.iter().collect();
        names.sort_by_key(|(name, _)| *name);
        for (name, symbol) in names {
            if let Symbol::Signal(view) = symbol
                && view.arrays.is_empty()
                && !Self::is_changing(view)
                && !name.ends_with(super::clock::OUTSIDE)
                && !self.state.iterators.contains_key(&view.signal)
            {
                found.push((scope, name.to_string(), view.clone()));
            }
        }
        if levels != Some(1) {
            for block in &inside[scope.0] {
                self.signals_below(inside, *block, levels.map(|levels| levels - 1), found);
            }
        }
    }
}

/// A list that grows, with what is in it.
#[derive(Default)]
struct DumpList {
    dump: Dump,
    names: HashSet<(ScopeId, String)>,
    numbers: HashMap<Dumped, usize>,
}

impl DumpList {
    fn add(&mut self, (scope, path): (ScopeId, &str), name: String, view: &View, kind: Kind) {
        if !self.names.insert((scope, name.clone())) {
            return;
        }
        let dumped = Dumped { signal: view.signal, start: view.start, width: view.width() };
        let next = self.dump.signals.len();
        let number = *self.numbers.entry(dumped).or_insert(next);
        if number == next {
            self.dump.signals.push(dumped);
        }
        self.dump.names.push(Declaration {
            path: path.split('.').map(str::to_owned).chain([name]).collect(),
            kind,
            width: if kind == Kind::Real { 1 } else { dumped.width },
            range: view
                .vector
                .filter(|_| kind != Kind::Real)
                .map(|vector| (vector.left, vector.right)),
            number,
        });
    }
}
