//! The circuit along its steady state: small-signal derivatives and noise
//! generators at the times that the equations for small signals need.

use std::collections::HashMap;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimResult};
use ohmic_device::{Circuit, NoiseSource};
use ohmic_engine::toolkit::{Evaluator, Matrix, Point, Surroundings, noise_sources};

use crate::settings;
use crate::shooting::Cycle;
use crate::shooting::mesh::Mesh;
use crate::shooting::pass::DIAGONAL;

/// One time at which the circuit is evaluated.
pub(super) struct Stage {
    /// The time since the start of the period, as a share of it.
    pub(super) turn: f64,
    /// The weight in an integral over the period, whose weights add up to 1.
    pub(super) weight: f64,
    /// `1 / (d h)` of the step it belongs to.
    pub(super) rate: f64,
    /// Derivatives of the currents and charges, in the order of the matrix.
    pub(super) conductances: Vec<f64>,
    pub(super) capacitances: Vec<f64>,
    /// How fast the charges change, by unknown without ground.
    pub(super) flow: Vec<f64>,
}

/// A noise generator over the period.
pub(crate) struct Generator {
    /// The element and the mechanism, such as `q1.shot_base`.
    pub(crate) name: String,
    /// What it does at each stage. Nothing where it is silent.
    pub(crate) at: Vec<Option<NoiseSource>>,
}

/// Everything about the circuit on one set of steps.
///
/// The equations for small signals run backwards in time. The step from `b` back
/// to `a` has a stage at `b - d h` and one at `a`, and they come in this order:
/// stage `2 n` and `2 n + 1` belong to step `n`.
pub(super) struct Samples {
    pub(super) matrix: Matrix,
    pub(super) mesh: Mesh,
    pub(super) stages: Vec<Stage>,
    pub(super) generators: Vec<Generator>,
}

impl Samples {
    /// Follows the steady state on the steps of `mesh`.
    pub(super) fn new(cycle: &Cycle, mesh: Mesh, cancel: &CancelToken) -> SimResult<Self> {
        let circuit = cycle.circuit();
        // The factors of a stage take about as much as its samples.
        settings::check_storage(circuit, 8 * mesh.len())?;
        let points = cycle.follow(&mesh.divided(1.0 - DIAGONAL), cancel)?;
        let matrix = Matrix::new(&circuit.topology);
        let mut lists = Vec::with_capacity(points.len());
        let mut stages = Vec::with_capacity(points.len());
        let mut look =
            Look { circuit, matrix: &matrix, evaluator: Evaluator::new(&circuit.topology) };
        let (span, starts) = (cycle.span(), mesh.starts());
        for (step, start) in starts.into_iter().enumerate() {
            cancel.check()?;
            let width = mesh.step(step).width;
            // The period ends where it starts, but only its end is a point.
            let begin = if step == 0 { 1.0 } else { start };
            let before = (2 * step + points.len() - 1) % points.len();
            let inner = (start + (1.0 - DIAGONAL) * width, 1.0 - DIAGONAL, &points[2 * step]);
            for (turn, share, point) in [inner, (begin, DIAGONAL, &points[before])] {
                let around = Surroundings::new(circuit, span.begin + turn * span.period);
                let (stage, list) = look.at(&around, point)?;
                let rate = 1.0 / (DIAGONAL * width * span.period);
                stages.push(Stage { turn, weight: share * width, rate, ..stage });
                lists.push(list);
            }
        }
        Ok(Self { mesh, stages, generators: sort(lists), matrix })
    }
}

/// Evaluates one circuit at many times.
struct Look<'a> {
    circuit: &'a Circuit,
    matrix: &'a Matrix,
    evaluator: Evaluator,
}

impl Look<'_> {
    fn at(&mut self, around: &Surroundings, point: &Point) -> SimResult<(Stage, Vec<NoiseSource>)> {
        let Self { circuit, matrix, evaluator } = self;
        evaluator.begin(&point.state);
        evaluator.add(&circuit.batches, around, (&point.x, &point.state), false);
        // What the static currents do not balance is the change of the charges.
        let flow = evaluator.currents()[1..].iter().map(|current| -current).collect();
        evaluator.linearise(circuit, around, point);
        evaluator.check_finite(&circuit.topology)?;
        let (g, c) = (evaluator.conductances(), evaluator.capacitances());
        let mut conductances = vec![0.0; matrix.pattern().entry_count()];
        let mut capacitances = conductances.clone();
        matrix.assemble(g, c, 0.0, &mut conductances);
        matrix.assemble(c, c, 0.0, &mut capacitances);
        let list = noise_sources(circuit, around, point)?;
        let stage = Stage { turn: 0.0, weight: 0.0, rate: 0.0, conductances, capacitances, flow };
        Ok((stage, list))
    }
}

/// Finds the same generator in the lists of all times. Devices leave out those
/// that are silent. If a name comes up twice in a list, the order tells.
pub(crate) fn sort(lists: Vec<Vec<NoiseSource>>) -> Vec<Generator> {
    let count = lists.len();
    let mut generators: Vec<Generator> = Vec::new();
    let mut known: HashMap<(String, usize), usize> = HashMap::new();
    for (stage, list) in lists.into_iter().enumerate() {
        let mut seen: HashMap<String, usize> = HashMap::new();
        for source in list {
            let number = seen.entry(source.name.clone()).or_default();
            *number += 1;
            let at = *known.entry((source.name.clone(), *number)).or_insert_with(|| {
                generators.push(Generator { name: source.name.clone(), at: vec![None; count] });
                generators.len() - 1
            });
            generators[at].at[stage] = Some(source);
        }
    }
    generators
}

/// What reaches the output from a current that flows from one node to another,
/// given by the transfer from every unknown but ground.
pub(crate) fn transfer(adjoint: &[Complex64], [from, to]: [ohmic_base::Unknown; 2]) -> Complex64 {
    let value = |node: ohmic_base::Unknown| match node.index() {
        0 => Complex64::ZERO,
        at => adjoint[at - 1],
    };
    value(to) - value(from)
}

#[cfg(test)]
mod tests {
    use ohmic_base::Unknown;

    use super::*;

    #[test]
    fn generators_are_found_again_where_others_are_silent() {
        let source = |name: &str, white: f64| NoiseSource {
            name: name.to_owned(),
            from: Unknown(0),
            to: Unknown(1),
            white,
            flicker: 0.0,
            exponent: 1.0,
            induced: None,
        };
        let lists = vec![
            vec![source("d1.shot", 1.0)],
            vec![source("r1.thermal", 2.0), source("d1.shot", 3.0), source("d1.shot", 4.0)],
        ];
        let found = sort(lists);
        let white: Vec<(&str, Vec<Option<f64>>)> = found
            .iter()
            .map(|one| {
                (one.name.as_str(), one.at.iter().map(|s| Some(s.as_ref()?.white)).collect())
            })
            .collect();
        let expected = [
            ("d1.shot", vec![Some(1.0), Some(3.0)]),
            ("r1.thermal", vec![None, Some(2.0)]),
            ("d1.shot", vec![None, Some(4.0)]),
        ];
        assert_eq!(white, expected);
    }
}
