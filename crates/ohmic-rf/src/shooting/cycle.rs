//! A steady state that can be followed again on steps of another size.

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::Circuit;
use ohmic_engine::toolkit::Point;

use super::mesh::{Mesh, Step};
use super::moves;
use super::pass::{Cargo, Marcher, Origin, Span};
use crate::settings::{self, Tolerances};

/// The share of its swing that an unknown may cross in one step.
const LARGEST_MOVE: f64 = 0.2;
/// An edge within this share of the period is a jump.
const SHORTEST_EDGE: f64 = 1e-9;
/// The parts of a step with an edge.
const PIECES: usize = 8;

/// What a period follows from: the circuit, the state at its start and the steps
/// that were fine enough for the waveforms.
pub(crate) struct Cycle {
    circuit: Circuit,
    span: Span,
    origin: Origin,
    mesh: Mesh,
    /// The tolerances of the user.
    accuracy: Tolerances,
}

/// Steps that show every edge, and an unknown that jumps however short they are.
pub(crate) struct Resolved {
    pub(crate) mesh: Mesh,
    pub(crate) jump: Option<String>,
}

impl Cycle {
    pub(super) const fn new(
        circuit: Circuit,
        span: Span,
        origin: Origin,
        mesh: Mesh,
        accuracy: Tolerances,
    ) -> Self {
        Self { circuit, span, origin, mesh, accuracy }
    }

    /// The circuit as [`settings::prepare`](crate::settings::prepare) made it.
    pub(crate) const fn circuit(&self) -> &Circuit {
        &self.circuit
    }

    /// The steps of the steady state, divided until none takes an unknown through
    /// a large part of its swing. An edge without a charge of its own does not
    /// matter to the steady state, but noise may enter the circuit there.
    pub(crate) fn resolved(&self, cancel: &CancelToken) -> SimResult<Resolved> {
        let mut mesh = self.mesh.clone();
        let mut is_first = true;
        loop {
            let topology = &self.circuit.topology;
            let moves = moves(topology, &self.accuracy, &self.follow(&mesh, cancel)?);
            let (mut jump, mut pieces) = (None, vec![1; mesh.len()]);
            for (step, &(moved, unknown)) in moves.iter().enumerate() {
                let Step { width, at_corner } = mesh.step(step);
                // Behind the corner of a source a current may jump, which shows
                // in the first step for ever.
                if moved <= LARGEST_MOVE || (at_corner && !is_first) {
                    continue;
                }
                if width < SHORTEST_EDGE {
                    jump.get_or_insert_with(|| topology.unknowns[unknown].name.clone());
                } else {
                    pieces[step] = PIECES;
                }
            }
            if pieces.iter().all(|&pieces| pieces == 1) {
                return Ok(Resolved { mesh, jump });
            }
            mesh = mesh.split(&pieces);
            settings::check_storage(&self.circuit, mesh.len())?;
            is_first = false;
        }
    }

    /// Start and length of the period in seconds.
    pub(crate) const fn span(&self) -> Span {
        self.span
    }

    /// The solution at the end of each step of `mesh`.
    pub(crate) fn follow(&self, mesh: &Mesh, cancel: &CancelToken) -> SimResult<Vec<Point>> {
        let mut taken = mesh.clone();
        let mut marcher = Marcher::new(&self.circuit)?;
        let mut cargo = Cargo::default();
        let trace = marcher.period(self.span, &mut taken, &self.origin, &mut cargo, cancel)?;
        if taken.len() == mesh.len() {
            return Ok(trace.points);
        }
        // Some steps were halved on the way. Their ends are still among the points.
        let mut ends = taken.starts().into_iter().skip(1).chain([1.0]).zip(trace.points);
        let wanted = mesh.starts().into_iter().skip(1).chain([1.0]);
        let half = 0.5 * taken.shortest();
        let at = |end: f64| ends.find(|(time, _)| *time > end - half).map(|(_, point)| point);
        Ok(wanted.filter_map(at).collect())
    }
}
