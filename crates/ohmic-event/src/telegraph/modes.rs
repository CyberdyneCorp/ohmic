//! Lines with several conductors, taken apart into lines with one.
//!
//! The telegraph equations `dv/dx = -(R + s L) i` and `di/dx = -(G + s C) v`
//! now have matrices. With `u = W v`, `b = V i` and `V = W^-T`, which keeps the
//! power, they become those of modes `u` and `b`. There is always a `W` that
//! makes `L` and `C` diagonal, or `R` and `C` without inductance (Paul, "Analysis
//! of Multiconductor Transmission Lines", chapters 4 and 7). If it makes the
//! rest diagonal as well, the modes know nothing of each other, and each is a
//! [`Telegraph`] of its own. This is so for two equal conductors, without
//! losses, and for equal wires in one material.
//!
//! In other lines the losses pass waves from mode to mode all along the way.
//! These are cut into equal sections, with the losses that the modes share in
//! lumps at both ends of each: the symmetric splitting of Strang, whose error
//! falls with the square of the length for smooth signals. All parts are
//! passive, so the whole is. [`scatter`](super::scatter) tells how many sections
//! are enough.

use ohmic_base::{CancelToken, SimResult};

use super::growth::{Growth, Relaxation};
use super::law::Telegraph;
use super::matrix::Matrix;
use super::scatter;
use crate::params::device_error;

/// Shares of the delay below which two modes count as equally fast. Their
/// directions then may turn to suit the losses. The first one is rounding.
const TOLERANCES: [f64; 5] = [1e-9, 1e-5, 1e-4, 1e-3, 1e-2];
/// Cells beside the diagonal below this share of the trace are rounding.
const NEGLIGIBLE: f64 = 1e-10;
/// Mixes `R` and `G` so that directions that suit the mixture suit both, if
/// there are any that do.
const MIXTURE: f64 = 0.618;
/// The most sections, as a power of two.
const MOST_DOUBLINGS: u32 = 6;
/// The error that needs no more sections as a share of `reltol`, and at most.
/// See [`scatter::errors`].
const SMALL_ERROR: f64 = 0.3;
const LARGEST_SMALL_ERROR: f64 = 1e-3;

/// Relaxations whose sizes are matrices, of the impedance and of the admittance.
pub(super) type Relaxations = [Vec<Relaxation<Matrix<f64>>>; 2];

/// Changes the matrices of all impedances, which are part 0, and of all admittances.
fn changed(
    relaxations: &Relaxations,
    by: impl Fn(usize, &Matrix<f64>) -> Matrix<f64>,
) -> Relaxations {
    [0, 1].map(|part| {
        let terms = relaxations[part].iter();
        terms.map(|term| Relaxation { rate: term.rate, size: by(part, &term.size) }).collect()
    })
}

/// A line with several conductors by its totals from end to end.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Totals {
    /// Ohms.
    pub(super) resistance: Matrix<f64>,
    /// Henries.
    pub(super) inductance: Matrix<f64>,
    /// Siemens.
    pub(super) conductance: Matrix<f64>,
    /// Farads. With losses of the dielectric, those at the highest frequencies.
    pub(super) capacitance: Matrix<f64>,
    /// `Rs` in ohms per square root of a hertz. See [`Growth`].
    pub(super) skin: Matrix<f64>,
    /// `Gd` in siemens per hertz.
    pub(super) leak: Matrix<f64>,
    /// `fgd` in hertz.
    pub(super) cutoff: f64,
    /// See [`Growth`].
    pub(super) relaxations: Relaxations,
}

impl Totals {
    /// The same line for `u = W v` and `b = V i`.
    pub(super) fn seen_by(&self, modes: &Modes) -> Self {
        Self {
            resistance: modes.voltages.around(&self.resistance),
            inductance: modes.voltages.around(&self.inductance),
            conductance: modes.currents.around(&self.conductance),
            capacitance: modes.currents.around(&self.capacitance),
            skin: modes.voltages.around(&self.skin),
            leak: modes.currents.around(&self.leak),
            cutoff: self.cutoff,
            relaxations: changed(&self.relaxations, |part, size| {
                [&modes.voltages, &modes.currents][part].around(size)
            }),
        }
    }

    fn has_waves(&self) -> bool {
        !self.inductance.is_zero()
    }

    /// The line at `factor` times its length.
    pub(super) fn scaled(&self, factor: f64) -> Self {
        let Self { resistance, inductance, conductance, capacitance, skin, leak, .. } = self;
        let [resistance, inductance, conductance, capacitance, skin, leak] =
            [resistance, inductance, conductance, capacitance, skin, leak]
                .map(|part| part.scaled(factor));
        let relaxations = changed(&self.relaxations, |_, size| size.scaled(factor));
        let cutoff = self.cutoff;
        Self { resistance, inductance, conductance, capacitance, skin, leak, cutoff, relaxations }
    }

    /// The longest delay or, without inductance, a time that diffusion takes.
    pub(super) fn duration(&self) -> f64 {
        let series = self.inductance.trace();
        let capacitance = self.capacitance.trace();
        if series > 0.0 {
            return (series * capacitance).sqrt();
        }
        self.resistance.trace() * capacitance
    }

    /// The longest time that anything on the line takes: a wave, or the change
    /// of a charge through all resistances or of a flux by all conductances.
    pub(super) fn slowest(&self) -> f64 {
        let charge = self.resistance.trace() * self.capacitance.trace();
        let flux = self.conductance.trace() * self.inductance.trace();
        self.duration().max(charge).max(flux)
    }
}

/// How the conductors become modes.
#[derive(Clone, Debug)]
pub(super) struct Modes {
    /// `W`. Every mode has a characteristic impedance of 1 ohm or, without
    /// inductance, a resistance of 1 ohm.
    pub(super) voltages: Matrix<f64>,
    /// `V`.
    pub(super) currents: Matrix<f64>,
    /// The modes on the whole length, with the losses that are their own.
    pub(super) laws: Vec<Telegraph>,
    /// The resistances that modes share, on the whole length.
    pub(super) series: Matrix<f64>,
    /// The conductances that modes share.
    pub(super) shunt: Matrix<f64>,
    /// What modes share of `Rs` and `Gd`, with `fgd`.
    pub(super) skin: Matrix<f64>,
    pub(super) leak: Matrix<f64>,
    pub(super) cutoff: f64,
    /// What modes share of the other relaxations.
    pub(super) relaxations: Relaxations,
}

impl Modes {
    /// Whether no mode feels another one.
    fn are_apart(&self) -> bool {
        let constant = [&self.series, &self.shunt, &self.skin, &self.leak];
        constant.iter().all(|shared| shared.is_zero()) && self.relaxations.iter().all(Vec::is_empty)
    }
}

/// The modes and the number of sections.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub(super) modes: Modes,
    pub(super) sections: usize,
    /// Nothing if this is the exact solution, and otherwise an estimate of the
    /// largest error of an answer to a step, as a share of the step.
    pub(super) error: Option<f64>,
}

impl Plan {
    /// Whether more sections would be better.
    fn is_coarse(&self, small: f64) -> bool {
        self.error.is_some_and(|error| error > small)
    }

    /// The error, if it is larger than the usual tolerances allow.
    pub(super) fn large_error(&self) -> Option<f64> {
        self.error.filter(|&error| error > LARGEST_SMALL_ERROR)
    }
}

/// Takes a line apart, with errors that suit `reltol`. The error of this
/// function says which matrix is impossible.
pub(super) fn plan(
    name: &str,
    totals: &Totals,
    reltol: f64,
    cancel: &CancelToken,
) -> SimResult<Plan> {
    let refusal = |message| device_error(name, message);
    let small = (SMALL_ERROR * reltol).min(LARGEST_SMALL_ERROR);
    let basis = Basis::new(totals).map_err(refusal)?;
    let mut best: Option<Plan> = None;
    let mut tried = Vec::new();
    for tolerance in TOLERANCES {
        let groups = basis.groups(tolerance);
        if groups == tried {
            continue;
        }
        let modes = basis.modes(totals, &groups).map_err(refusal)?;
        if best.is_none() && modes.are_apart() {
            return Ok(Plan { modes, sections: 1, error: None });
        }
        let errors = scatter::errors(totals, &modes, MOST_DOUBLINGS, cancel)?;
        let enough = errors.iter().position(|&error| error <= small);
        let doublings = enough.unwrap_or(errors.len() - 1);
        let (sections, error) = (1 << doublings, errors[doublings]);
        let is_better = best.as_ref().is_none_or(|best| {
            let known = best.error.unwrap_or(0.0);
            if best.is_coarse(small) {
                error < known
            } else {
                sections < best.sections && enough.is_some()
            }
        });
        if is_better {
            best = Some(Plan { modes, sections, error: Some(error) });
        }
        tried = groups;
    }
    best.filter(|best| best.error.is_some_and(f64::is_finite))
        .ok_or_else(|| refusal("the numbers in its matrices are too far apart"))
}

/// Modes that make `L` and `C` diagonal, or `R` and `C` without inductance.
struct Basis {
    /// See [`Modes`], but each inductance is 1 here.
    voltages: Matrix<f64>,
    currents: Matrix<f64>,
    /// The capacitances of the modes, in rising order.
    squares: Vec<f64>,
}

impl Basis {
    fn new(totals: &Totals) -> Result<Self, &'static str> {
        let (series, message) = if totals.has_waves() {
            (&totals.inductance, "`l` must be positive definite, or zero")
        } else {
            (&totals.resistance, "without `l`, `r` must be positive definite")
        };
        let [root, inverse] = series.root().ok_or(message)?;
        let (squares, turn) = root.transposed().around(&totals.capacitance).eigen();
        if !squares.iter().all(|&square| square > 0.0) || totals.capacitance.root().is_none() {
            return Err("`c` must be positive definite");
        }
        let (voltages, currents) = (turn.times(&inverse), turn.times(&root.transposed()));
        Ok(Self { voltages, currents, squares })
    }

    /// The sizes of the groups of modes that are equally fast.
    fn groups(&self, tolerance: f64) -> Vec<usize> {
        // The squares of delays differ twice as much as the delays.
        let are_near = |a: &f64, b: &f64| *b <= a * (1.0 + 2.0 * tolerance);
        self.squares.chunk_by(are_near).map(<[f64]>::len).collect()
    }

    fn modes(&self, totals: &Totals, groups: &[usize]) -> Result<Modes, &'static str> {
        let nothing = Matrix::new(self.squares.len(), |_, _| 0.0);
        let mut modes = Modes {
            voltages: self.voltages.clone(),
            currents: self.currents.clone(),
            laws: Vec::new(),
            series: nothing.clone(),
            shunt: nothing.clone(),
            skin: nothing.clone(),
            leak: nothing,
            cutoff: totals.cutoff,
            relaxations: Relaxations::default(),
        };
        align(&mut modes, totals, &self.squares, groups);
        let seen = totals.seen_by(&modes);
        let scale = |k| if totals.has_waves() { seen.capacitance.at(k, k).powf(0.25) } else { 1.0 };
        let scales: Vec<f64> = (0..self.squares.len()).map(scale).collect();
        let by = |factor: fn(f64) -> f64| {
            Matrix::diagonal(&scales.iter().map(|&scale| factor(scale)).collect::<Vec<_>>())
        };
        modes.voltages = by(|scale| scale).times(&modes.voltages);
        modes.currents = by(f64::recip).times(&modes.currents);
        let seen = totals.seen_by(&modes);
        share_losses(&mut modes, &seen)?;
        Ok(modes)
    }
}

/// Turns the modes of each group so that their losses are their own.
fn align(modes: &mut Modes, totals: &Totals, squares: &[f64], groups: &[usize]) {
    let seen = totals.seen_by(modes);
    // Those losses that grow with the frequency count at a typical one.
    let typical = 1.0 / totals.duration();
    let growing = [MIXTURE.powi(2) * typical.sqrt(), MIXTURE.powi(3) * typical];
    let relaxed = seen.relaxations.each_ref().map(|terms| {
        let nothing = Matrix::new(squares.len(), |_, _| 0.0);
        terms.iter().fold(nothing, |sum, term| {
            let share = 1.0 / (1.0 + (term.rate / typical).powi(2));
            sum.plus(share, &term.size)
        })
    });
    let mut first = 0;
    for size in groups {
        let end = first + size;
        let losses = Matrix::new(end - first, |i, j| {
            let (i, j) = (first + i, first + j);
            let storage = (squares[i] * squares[j]).sqrt();
            let leak = seen.conductance.at(i, j) / storage;
            let growing = growing[0] * seen.skin.at(i, j)
                + growing[1] * seen.leak.at(i, j) / storage
                + MIXTURE.powi(2) * relaxed[0].at(i, j)
                + MIXTURE.powi(3) * relaxed[1].at(i, j) / storage;
            // Without inductance `R` is 1 for every mode already.
            seen.resistance.at(i, j) + MIXTURE * leak + growing
        });
        let (_, turn) = losses.eigen();
        let whole = Matrix::new(squares.len(), |i, j| {
            let is_inside = |k| (first..end).contains(&k);
            if is_inside(i) && is_inside(j) {
                turn.at(i - first, j - first)
            } else if i == j {
                1.0
            } else {
                0.0
            }
        });
        modes.voltages = whole.times(&modes.voltages);
        modes.currents = whole.times(&modes.currents);
        first = end;
    }
}

/// Gives every mode its own losses, and puts the others aside.
fn share_losses(modes: &mut Modes, seen: &Totals) -> Result<(), &'static str> {
    let (resistances, series) =
        apart(&seen.resistance).ok_or("`r` must not have a negative eigenvalue")?;
    let (conductances, shunt) =
        apart(&seen.conductance).ok_or("`g` must not have a negative eigenvalue")?;
    let (skins, skin) = apart(&seen.skin).ok_or("`rs` must not have a negative eigenvalue")?;
    let (leaks, leak) = apart(&seen.leak).ok_or("`gd` must not have a negative eigenvalue")?;
    let mut own: Vec<[Vec<Relaxation<f64>>; 2]> = vec![Default::default(); resistances.len()];
    for (part, terms) in seen.relaxations.iter().enumerate() {
        for &Relaxation { rate, ref size } in terms {
            let (sizes, rest) = apart(size).ok_or("a loss must not have a negative eigenvalue")?;
            for (own, size) in own.iter_mut().zip(sizes).filter(|(_, size)| *size > 0.0) {
                own[part].push(Relaxation { rate, size });
            }
            if !rest.is_zero() {
                modes.relaxations[part].push(Relaxation { rate, size: rest });
            }
        }
    }
    modes.laws = own
        .into_iter()
        .enumerate()
        .map(|(k, relaxations)| Telegraph {
            resistance: resistances[k],
            inductance: seen.inductance.at(k, k),
            conductance: conductances[k],
            capacitance: seen.capacitance.at(k, k),
            growth: Growth { skin: skins[k], leak: leaks[k], cutoff: seen.cutoff, relaxations },
        })
        .collect();
    (modes.series, modes.shunt, modes.skin, modes.leak) = (series, shunt, skin, leak);
    Ok(())
}

/// A diagonal and the rest of a matrix, neither with a negative eigenvalue.
/// Nothing if the matrix itself has one.
fn apart(losses: &Matrix<f64>) -> Option<(Vec<f64>, Matrix<f64>)> {
    let size = losses.size();
    let trace = losses.trace();
    let diagonal: Vec<f64> = (0..size).map(|k| losses.at(k, k)).collect();
    let nothing = Matrix::new(size, |_, _| 0.0);
    if diagonal.iter().any(|&loss| loss < -NEGLIGIBLE * trace.abs()) || trace < 0.0 {
        return None;
    }
    if losses.largest_beside() <= NEGLIGIBLE * trace {
        return Some((diagonal.iter().map(|loss| loss.max(0.0)).collect(), nothing));
    }
    // The largest share of the diagonal that may be taken away.
    let floor = NEGLIGIBLE * trace;
    let relative = Matrix::new(size, |i, j| {
        let cell = if i == j { losses.at(i, i) + floor } else { losses.at(i, j) };
        cell / ((diagonal[i] + floor) * (diagonal[j] + floor)).sqrt()
    });
    let smallest = relative.eigen().0[0];
    if smallest < -1e-6 {
        return None;
    }
    let share = smallest.clamp(0.0, 1.0);
    let own: Vec<f64> = diagonal.iter().map(|loss| share * loss.max(0.0)).collect();
    let rest = losses.plus(-1.0, &Matrix::diagonal(&own));
    Some((own, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix<const N: usize>(cells: [[f64; N]; N]) -> Matrix<f64> {
        Matrix::new(N, |i, j| cells[i][j])
    }

    fn plan(totals: &Totals) -> Plan {
        super::plan("p1", totals, 1e-3, &CancelToken::default()).unwrap()
    }

    /// Three different wires above a plane, with a common return.
    fn uneven(resistance: f64) -> Totals {
        Totals {
            resistance: matrix([[1.2, 0.2, 0.2], [0.2, 2.2, 0.2], [0.2, 0.2, 1.6]])
                .scaled(resistance),
            inductance: matrix([[300.0, 80.0, 30.0], [80.0, 280.0, 90.0], [30.0, 90.0, 350.0]])
                .scaled(1e-9),
            conductance: matrix([[1.0, -0.2, 0.0], [-0.2, 1.5, -0.1], [0.0, -0.1, 0.8]])
                .scaled(1e-4),
            capacitance: matrix([[110.0, -20.0, -3.0], [-20.0, 130.0, -25.0], [-3.0, -25.0, 95.0]])
                .scaled(1e-12),
            skin: matrix([[0.0; 3]; 3]),
            leak: matrix([[0.0; 3]; 3]),
            cutoff: 1e13,
            relaxations: Relaxations::default(),
        }
    }

    /// The modes and what they share give the matrices of the conductors again.
    #[test]
    fn modes_describe_the_same_line() {
        let totals = uneven(3.0);
        let modes = Basis::new(&totals).unwrap().modes(&totals, &[1, 1, 1]).unwrap();
        let one = modes.voltages.times(&modes.currents.transposed());
        assert!(one.plus(-1.0, &Matrix::identity(3)).largest_beside() < 1e-13, "{one:?}");
        let seen = totals.seen_by(&modes);
        for (k, law) in modes.laws.iter().enumerate() {
            assert!((law.inductance / law.capacitance - 1.0).abs() < 1e-12, "{law:?}");
            let losses = law.resistance + modes.series.at(k, k);
            assert!((losses - seen.resistance.at(k, k)).abs() < 1e-12 && law.resistance > 0.0);
        }
        assert!(seen.inductance.largest_beside() < 1e-12 * seen.inductance.trace());
        assert!(modes.series.eigen().0[0] > -1e-9 * modes.series.trace());
    }

    #[test]
    fn most_lines_need_no_sections() {
        let zero = Matrix::new(3, |_, _| 0.0);
        let one = Matrix::identity(3);
        let uneven = uneven(1.0);
        let l = uneven.inductance.clone();
        // The capacitance of a uniform material follows from the inductance.
        let complex = Matrix::joined(&l, 0.0, &zero);
        let inverse = complex.solve(&Matrix::joined(&one, 0.0, &zero));
        let c = Matrix::new(3, |i, j| 4e-17 * inverse.at(i, j).re);
        let lossless =
            Totals { resistance: zero.clone(), conductance: zero.clone(), ..uneven.clone() };
        let equal_wires = Totals {
            resistance: one.scaled(5.0),
            conductance: c.scaled(1e7),
            inductance: l,
            capacitance: c,
            skin: one.scaled(1e-3),
            leak: zero.clone(),
            cutoff: 1e13,
            relaxations: Relaxations::default(),
        };
        let diffusive = Totals { inductance: zero.clone(), conductance: zero, ..uneven };
        for totals in [lossless, equal_wires, diffusive] {
            let plan = plan(&totals);
            assert_eq!((plan.sections, plan.error), (1, None), "{totals:?}");
        }
    }

    #[test]
    fn a_plan_can_be_stopped() {
        let cancel = CancelToken::default();
        cancel.cancel();
        let stopped = super::plan("p1", &uneven(30.0), 1e-3, &cancel);
        assert!(matches!(stopped, Err(ohmic_base::SimError::Cancelled)));
    }

    #[test]
    fn sections_grow_with_the_losses() {
        let sections =
            [0.1, 3.0, 30.0, 1000.0].map(|resistance| plan(&uneven(resistance)).sections);
        assert!(sections.is_sorted() && sections[0] < sections[3], "{sections:?}");
    }
}
