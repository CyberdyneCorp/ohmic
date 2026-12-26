//! A steady state that can be followed again on steps of another size.

use ohmic_base::{CancelToken, SimResult};
use ohmic_device::Circuit;
use ohmic_engine::toolkit::Point;

use super::mesh::Mesh;
use super::pass::{Cargo, Marcher, Origin, Span};

/// What a period follows from: the circuit, the state at its start and the steps
/// that were fine enough for the waveforms.
pub(crate) struct Cycle {
    circuit: Circuit,
    span: Span,
    origin: Origin,
    mesh: Mesh,
}

impl Cycle {
    pub(super) const fn new(circuit: Circuit, span: Span, origin: Origin, mesh: Mesh) -> Self {
        Self { circuit, span, origin, mesh }
    }

    /// The circuit as [`settings::prepare`](crate::settings::prepare) made it.
    pub(crate) const fn circuit(&self) -> &Circuit {
        &self.circuit
    }

    /// The steps of the steady state.
    pub(crate) const fn mesh(&self) -> &Mesh {
        &self.mesh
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
