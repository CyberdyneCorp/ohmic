//! Evaluation of all devices at one guess.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, Details, DeviceBatch, EvalContext, Stamps, Topology};

use crate::records::{Links, Records, reach};
use crate::snapshot::Tape;

/// A solution with the device state that belongs to it.
#[derive(Clone, Debug)]
pub(crate) struct Solution {
    /// Every unknown, ground included.
    pub(crate) x: Vec<f64>,
    /// Device state of the last iteration.
    pub(crate) state: Vec<f64>,
    /// The values that the event side has set.
    pub(crate) drives: Vec<f64>,
}

impl Solution {
    /// Takes over another solution without giving up storage.
    pub(crate) fn copy_from(&mut self, other: &Self) {
        self.x.clone_from(&other.x);
        self.state.clone_from(&other.state);
        self.drives.clone_from(&other.drives);
    }

    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>) -> SimResult<()> {
        tape.numbers(&mut self.x)?;
        tape.numbers(&mut self.state)
    }

    /// The circuit at rest.
    pub(crate) fn zero(topology: &Topology) -> Self {
        Self {
            x: vec![0.0; topology.unknowns.len()],
            state: vec![0.0; topology.states],
            drives: vec![0.0; topology.drives],
        }
    }
}

/// The surroundings of an evaluation: everything but the guess itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Conditions {
    /// Time in seconds.
    pub(crate) time: f64,
    /// Whether sources follow their waveform.
    pub(crate) transient: bool,
    /// Conductance across every junction.
    pub(crate) gmin: f64,
    /// Factor on every independent source.
    pub(crate) source_scale: f64,
    /// Whether the derivatives are for AC or noise analysis.
    pub(crate) small_signal: bool,
}

impl Conditions {
    /// Full sources at time zero.
    pub(crate) const fn new(circuit: &Circuit, transient: bool) -> Self {
        Self {
            time: 0.0,
            transient,
            gmin: circuit.options.gmin,
            source_scale: 1.0,
            small_signal: false,
        }
    }

    /// What a device sees at `solution`.
    pub(crate) fn at<'a>(&self, solution: &'a Solution, first_iteration: bool) -> EvalContext<'a> {
        EvalContext {
            x: &solution.x,
            state: &solution.state,
            accepted: None,
            time: self.time,
            slow_time: None,
            transient: self.transient,
            first_iteration,
            from_initial_conditions: false,
            at_rest: false,
            small_signal: self.small_signal,
            gmin: self.gmin,
            source_scale: self.source_scale,
            drives: &solution.drives,
        }
    }
}

/// What the devices returned.
#[derive(Debug)]
pub(crate) struct Evaluation {
    /// Static currents and branch equations.
    pub(crate) f: Vec<f64>,
    /// The size of the currents that meet in each equation: the sum of the
    /// magnitudes that each batch adds to `f`. Devices of one batch may cancel
    /// each other, so this never overestimates.
    pub(crate) flow: Vec<f64>,
    /// Charges and fluxes by unknown, followed by the charges that devices
    /// report one by one.
    pub(crate) q: Vec<f64>,
    /// Derivatives of the reported charges.
    pub(crate) charge_slopes: Vec<f64>,
    /// Derivatives of `f` by matrix slot.
    pub(crate) g: Vec<f64>,
    /// Derivatives of `q` by matrix slot.
    pub(crate) c: Vec<f64>,
    /// State for the next iteration.
    pub(crate) next_state: Vec<f64>,
    /// Whether a device evaluated itself away from the guess.
    pub(crate) limited: bool,
    /// The contribution of one batch to `f`.
    part: Vec<f64>,
    /// What slow devices have added last, in a circuit with many of them.
    records: Option<(Records, Links)>,
    /// Whether these are the steps of a transient analysis, in which devices may rest.
    may_rest: bool,
}

impl Evaluation {
    /// Reserves storage for a circuit.
    pub(crate) fn new(topology: &Topology) -> Self {
        let (unknowns, slots) = (topology.unknowns.len(), topology.entries.len());
        Self {
            f: vec![0.0; unknowns],
            flow: vec![0.0; unknowns],
            part: vec![0.0; unknowns],
            q: vec![0.0; unknowns + topology.charges],
            charge_slopes: vec![0.0; topology.charge_slopes.len()],
            g: vec![0.0; slots],
            c: vec![0.0; slots],
            next_state: vec![0.0; topology.states],
            limited: false,
            records: None,
            may_rest: false,
        }
    }

    /// The same for a circuit that will be evaluated many times: slow devices may use several
    /// threads. The circuits that [`run`](Self::run) gets have to be this one.
    pub(crate) fn often(circuit: &Circuit) -> Self {
        let records = Records::new(circuit).map(|records| (records, Links::new(&circuit.topology)));
        Self { records, ..Self::new(&circuit.topology) }
    }

    /// Lets devices rest in the time steps that follow, but not in the first, because their values
    /// may be others now.
    pub(crate) fn begin_steps(&mut self) {
        self.may_rest = true;
        if let Some((records, _)) = &mut self.records {
            records.forget();
        }
    }

    /// Evaluates every device of `batches` once.
    pub(crate) fn run(&mut self, batches: &[Box<dyn DeviceBatch>], cx: &EvalContext<'_>) {
        self.begin(cx.state);
        self.add(batches, cx);
    }

    /// The same for an iteration. If `may_rest`, devices may do so after
    /// [`begin_steps`](Self::begin_steps).
    pub(crate) fn iterate(&mut self, circuit: &Circuit, cx: &EvalContext<'_>, may_rest: bool) {
        self.begin(cx.state);
        let reach = reach(&circuit.options).filter(|_| may_rest && self.may_rest);
        self.add_with(&circuit.batches, (cx, reach), None);
    }

    /// Exchanges what resting devices go on from.
    pub(crate) fn exchange(&mut self, topology: &Topology, tape: &mut Tape<'_>) -> SimResult<()> {
        match &mut self.records {
            Some((records, links)) => records.exchange((topology, links), tape),
            None => Ok(()),
        }
    }

    /// The same, adding up `f`, `g` and `c` with all digits as well, from the
    /// zeros in `details`.
    pub(crate) fn run_in_detail(
        &mut self,
        batches: &[Box<dyn DeviceBatch>],
        cx: &EvalContext<'_>,
        details: Details<'_>,
    ) {
        self.begin(cx.state);
        self.add_with(batches, (cx, None), Some(details));
    }

    /// Clears the results. `state` is that of the last iteration.
    pub(crate) fn begin(&mut self, state: &[f64]) {
        for array in [&mut self.f, &mut self.flow, &mut self.q, &mut self.g, &mut self.c] {
            array.fill(0.0);
        }
        self.next_state.copy_from_slice(state);
        self.limited = false;
    }

    /// Adds the contributions of `batches`.
    pub(crate) fn add(&mut self, batches: &[Box<dyn DeviceBatch>], cx: &EvalContext<'_>) {
        self.add_with(batches, (cx, None), None);
    }

    fn add_with(
        &mut self,
        batches: &[Box<dyn DeviceBatch>],
        (cx, reach): (&EvalContext<'_>, Option<f64>),
        mut details: Option<Details<'_>>,
    ) {
        let (q, charges) = self.q.split_at_mut(self.part.len());
        for (number, batch) in batches.iter().enumerate() {
            self.part.fill(0.0);
            let mut stamps = Stamps {
                f: &mut self.part,
                q,
                charges,
                charge_slopes: &mut self.charge_slopes,
                g: &mut self.g,
                c: &mut self.c,
                next_state: &mut self.next_state,
                limited: self.limited,
                details: details.as_mut().map(|Details { f, g, c }| Details { f, g, c }),
            };
            let records = self.records.as_mut().filter(|_| stamps.details.is_none());
            let is_done = records.is_some_and(|(records, links)| {
                records.run((number, &**batch), (cx, reach), links, &mut stamps)
            });
            if !is_done {
                batch.eval(cx, &mut stamps);
            }
            self.limited = stamps.limited;
            for ((f, flow), part) in self.f.iter_mut().zip(&mut self.flow).zip(&self.part) {
                *f += part;
                *flow += part.abs();
            }
        }
    }

    /// Evaluates every controlled source alone, and passes the derivatives of
    /// its `f` and of its `q` to `use_device`, by slot. A batch of other devices
    /// is taken as one.
    pub(crate) fn separately(
        &mut self,
        batches: &[Box<dyn DeviceBatch>],
        cx: &EvalContext<'_>,
        mut use_device: impl FnMut(&[(usize, f64)]),
    ) {
        for batch in batches {
            // Clears every array.
            self.run(&[], cx);
            let (q, charges) = self.q.split_at_mut(self.part.len());
            let mut stamps = Stamps {
                f: &mut self.f,
                q,
                charges,
                charge_slopes: &mut self.charge_slopes,
                g: &mut self.g,
                c: &mut self.c,
                next_state: &mut self.next_state,
                limited: false,
                details: None,
            };
            let mut found = Vec::new();
            let is_controlled = batch.eval_controlled(cx, &mut stamps, &mut |slots, stamps| {
                for values in [&mut *stamps.g, &mut *stamps.c] {
                    // A slot that is listed twice is zero the second time.
                    let taken = slots.iter().map(|slot| slot.index());
                    found.extend(taken.map(|slot| (slot, std::mem::take(&mut values[slot]))));
                    use_device(&found);
                    found.clear();
                }
            });
            if !is_controlled {
                self.run(std::slice::from_ref(batch), cx);
                for values in [&self.g, &self.c] {
                    found.extend(values.iter().copied().enumerate());
                    use_device(&found);
                    found.clear();
                }
            }
        }
    }

    /// Evaluates at a fixed solution until the state of every device has
    /// caught up with it, so that charges and derivatives belong to exactly
    /// that solution. Updates the state in `solution`.
    pub(crate) fn settle(
        &mut self,
        circuit: &Circuit,
        conditions: &Conditions,
        solution: &mut Solution,
    ) -> SimResult<()> {
        for _ in 0..circuit.options.itl1 {
            self.run(&circuit.batches, &conditions.at(solution, false));
            solution.state.copy_from_slice(&self.next_state);
            self.check_finite(&circuit.topology)?;
            if !self.limited {
                return Ok(());
            }
        }
        // No equation is to blame more than another; name the busiest one.
        let busiest = (1..self.flow.len()).max_by(|&a, &b| self.flow[a].total_cmp(&self.flow[b]));
        let worst = busiest.map_or("0", |row| circuit.topology.unknowns[row].name.as_str());
        Err(SimError::NoConvergence { iterations: circuit.options.itl1, worst: worst.to_owned() })
    }

    /// Finds the charges when a transient analysis starts from given voltages
    /// instead of an operating point. Updates the state in `solution`.
    ///
    /// The charge of a device with an `ic` parameter belongs to that value,
    /// and need not agree with the node voltages. So does its state, from which
    /// the first step goes on.
    pub(crate) fn initial_charges(
        &mut self,
        circuit: &Circuit,
        conditions: &Conditions,
        solution: &mut Solution,
    ) -> SimResult<Vec<f64>> {
        let cx = EvalContext { from_initial_conditions: true, ..conditions.at(solution, true) };
        self.run(&circuit.batches, &cx);
        self.check_finite(&circuit.topology)?;
        solution.state.copy_from_slice(&self.next_state);
        Ok(self.q.clone())
    }

    /// Fails with the name of the first equation that is not a number.
    pub(crate) fn check_finite(&self, topology: &Topology) -> SimResult<()> {
        let bad = |row: &usize| !(self.f[*row].is_finite() && self.q[*row].is_finite());
        match (1..self.f.len()).find(bad) {
            Some(row) => Err(SimError::NonFinite { unknown: topology.unknowns[row].name.clone() }),
            None => Ok(()),
        }
    }
}
