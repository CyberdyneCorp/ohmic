//! The current into every terminal, from devices that touch no other.
//!
//! The devices of [`Detached`] are evaluated once more at each finished point.
//! Their charges are integrated with the formula of the step, so the currents
//! at a node add up to what the solver made zero. Nothing here acts on the
//! solution: where a current cannot be found, the analysis goes on without them.

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{Circuit, Detached, Integration};
use ohmic_results::Run;

use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::integrate::{Formula, History};
use crate::stepper::Proposal;

/// The currents of a circuit, point after point.
pub(crate) struct Currents<'a> {
    detached: &'a Detached,
    evaluation: Evaluation,
    solution: Solution,
    /// The state of the devices at the point before.
    accepted: Vec<f64>,
    /// The unknowns at which currents are read, one after the other for every
    /// terminal. The charges and rates below have an entry for each.
    parts: Vec<Unknown>,
    charges: Vec<f64>,
    rates: Vec<f64>,
    /// See [`Options::damping`](ohmic_device::Options::damping).
    damping: f64,
    /// Empty until a transient analysis begins.
    integration: Option<(History, Formula)>,
    values: Vec<f64>,
}

impl<'a> Currents<'a> {
    /// Prepares for a circuit, if it has detached devices.
    pub(crate) fn new(circuit: &'a Circuit) -> Option<Self> {
        let detached = circuit.detached.as_deref()?;
        let topology = &detached.circuit.topology;
        let parts: Vec<Unknown> =
            detached.terminals.iter().flat_map(|terminal| terminal.parts.iter().copied()).collect();
        Some(Self {
            detached,
            evaluation: Evaluation::new(topology),
            solution: Solution::zero(topology),
            accepted: vec![0.0; topology.states],
            charges: Vec::with_capacity(parts.len()),
            rates: vec![0.0; parts.len()],
            parts,
            damping: circuit.options.damping,
            integration: None,
            values: Vec::with_capacity(detached.terminals.len()),
        })
    }

    /// Finds the currents of an operating point.
    pub(crate) fn at_rest(
        &mut self,
        conditions: &Conditions,
        solution: &Solution,
    ) -> SimResult<()> {
        self.take(solution);
        self.evaluation.settle(&self.detached.circuit, conditions, &mut self.solution)?;
        self.sum();
        Ok(())
    }

    /// Starts a transient analysis at the operating point that
    /// [`at_rest`](Self::at_rest) was given.
    pub(crate) fn begin(&mut self, longest: f64) {
        self.read_charges();
        let history = History::new(&[], &self.charges, longest);
        self.integration = Some((
            history,
            Formula::new(self.charges.len(), Vec::new(), Vec::new()).damped(self.damping),
        ));
    }

    /// Starts one from given voltages. There are no currents before the first step.
    pub(crate) fn begin_from(
        &mut self,
        conditions: &Conditions,
        solution: &Solution,
        longest: f64,
    ) -> SimResult<()> {
        self.take(solution);
        let circuit = &self.detached.circuit;
        // These charges are the ones that the evaluation keeps.
        self.evaluation.initial_charges(circuit, conditions, &mut self.solution)?;
        self.begin(longest);
        Ok(())
    }

    /// Finds the currents at the end of a step, whose solution is new.
    /// `accepted` is the device state at its start.
    pub(crate) fn step(
        &mut self,
        proposal: &Proposal,
        method: Integration,
        conditions: &Conditions,
        solution: &Solution,
        accepted: &[f64],
    ) -> SimResult<()> {
        self.take(solution);
        let states = self.accepted.len();
        self.accepted.copy_from_slice(&accepted[..states]);
        let circuit = &self.detached.circuit;
        let mut cx = conditions.at(&self.solution, false);
        cx.accepted = Some(&self.accepted);
        self.evaluation.run(&circuit.batches, &cx);
        self.evaluation.check_finite(&circuit.topology)?;
        self.read_charges();
        if let Some((history, formula)) = &mut self.integration {
            formula.prepare(method, proposal.order, proposal.time, history);
            formula.rates(&self.charges, &mut self.rates);
        }
        self.sum();
        if let Some((history, _)) = &mut self.integration {
            history.push(proposal.time, &[], &mut self.charges, &mut self.rates);
        }
        Ok(())
    }

    /// Sends the currents of the present point.
    pub(crate) fn write(&self, run: &mut Run<'_>, time: f64) -> SimResult<()> {
        run.sink.terminal_currents(time, &self.values)
    }

    /// The unknowns of the detached devices at the present point, with the static part of each
    /// equation and its charge.
    pub(crate) fn point(&self) -> (&[f64], &[f64], &[f64]) {
        (&self.solution.x, &self.evaluation.f, &self.evaluation.q)
    }

    /// Takes over a solution of the original circuit.
    fn take(&mut self, solution: &Solution) {
        for (value, origin) in self.solution.x.iter_mut().zip(&self.detached.origins) {
            *value = solution.x[origin.index()];
        }
        let states = self.solution.state.len();
        self.solution.state.copy_from_slice(&solution.state[..states]);
        // The slots of devices that remember come first, in the same order.
        let drives = self.solution.drives.len();
        self.solution.drives.copy_from_slice(&solution.drives[..drives]);
    }

    fn read_charges(&mut self) {
        self.charges.clear();
        self.charges.extend(self.parts.iter().map(|part| self.evaluation.q[part.index()]));
    }

    /// Adds the static and the charging current of every terminal.
    fn sum(&mut self) {
        let currents = self.parts.iter().zip(&self.rates);
        let mut currents = currents.map(|(part, rate)| self.evaluation.f[part.index()] + rate);
        self.values.clear();
        let sizes = self.detached.terminals.iter().map(|terminal| terminal.parts.len());
        self.values.extend(sizes.map(|size| currents.by_ref().take(size).sum::<f64>()));
    }
}
