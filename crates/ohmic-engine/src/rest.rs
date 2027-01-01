//! An oscillator that never starts.
//!
//! The operating point of a ring of equal inverters, or of a latch, can be one that the
//! smallest disturbance would end. Solved without an error there is none, and the
//! circuit rests for as long as an analysis takes. The result is correct, but hardly
//! what was asked for.

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_device::Circuit;
use ohmic_linalg::Pattern;

use crate::ac::Linearised;
use crate::blocks::{self, Entry};
use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::matrix::MatrixMap;
use crate::snapshot::Tape;
use crate::solver;

/// Most unknowns of a circuit that is examined. The work grows with the third power, and
/// should stay below that of the analysis itself.
const MOST_UNKNOWNS: usize = 200;
/// How often a disturbance has to grow by `e` during the analysis: enough to make a
/// signal from the last digit of a voltage.
const GROWTHS: f64 = 40.0;
/// A rate below this share of the largest one may be a rounding error.
const ROUNDING: f64 = 1e-12;
/// How far from a rate, relative to it, the equations are looked at. At the rate itself they
/// have no solution.
const BESIDE: f64 = 1e-6;
/// The same where oscillations that grow slowly, such as those of a crystal, count too. Very
/// close to a rate, the equations may have no solution in the digits that there are.
const CLOSE_BESIDE: [f64; 3] = [1e-9, 1e-6, 1e-3];

/// Watches whether anything moves.
#[derive(Clone, Debug)]
pub(crate) struct Rest {
    start: Vec<f64>,
    is_still: bool,
}

impl Rest {
    /// The analysis starts at `solution`.
    pub(crate) fn new(solution: &Solution) -> Self {
        Self { start: solution.x.clone(), is_still: true }
    }

    pub(crate) fn exchange(&mut self, tape: &mut Tape<'_>) -> SimResult<()> {
        tape.numbers(&mut self.start)?;
        tape.flag(&mut self.is_still)
    }

    /// Compares the next point with the start.
    pub(crate) fn watch(&mut self, circuit: &Circuit, solution: &Solution) {
        if !self.is_still {
            return;
        }
        let options = &circuit.options;
        let values = solution.x.iter().zip(&self.start);
        self.is_still = values.zip(&circuit.topology.unknowns).all(|((now, start), info)| {
            (now - start).abs() <= info.floor(options) + options.reltol * start.abs()
        });
    }

    /// Whether nothing has moved for `duration`, although a disturbance would have grown.
    /// Circuits with lines and delays are not examined, and neither are large ones.
    pub(crate) fn is_unstable(
        &self,
        circuit: &Circuit,
        map: &MatrixMap,
        solution: &Solution,
        duration: f64,
        cancel: &CancelToken,
    ) -> SimResult<bool> {
        let topology = &circuit.topology;
        if !self.is_still || topology.unknowns.len() > MOST_UNKNOWNS {
            return Ok(false);
        }
        let conditions = Conditions { small_signal: true, ..Conditions::new(circuit, true) };
        let cx = conditions.at(solution, false);
        if circuit.batches.iter().any(|batch| batch.dispersive(&cx).is_some()) {
            return Ok(false);
        }
        let mut evaluation = Evaluation::new(topology);
        evaluation.run(&circuit.batches, &cx);
        let pairs = map.assemble_pairs(&evaluation.g, &evaluation.c);
        let pencil = SparsePencil { pattern: map.pattern(), pairs: &pairs };
        let rates = match blocks::roots(pencil.pattern.size, &pencil.entries(), cancel) {
            Ok(Ok(rates)) => rates,
            Err(SimError::Cancelled) => return Err(SimError::Cancelled),
            // The results are there, and only the warning is not possible.
            Ok(Err(_)) | Err(_) => return Ok(false),
        };
        let least = GROWTHS / duration;
        let largest = rates.iter().map(|rate| rate.norm()).fold(0.0, f64::max);
        let least = least.max(ROUNDING * largest);
        for rate in rates.into_iter().filter(|rate| rate.re > least) {
            cancel.check()?;
            if pencil.grows_near(rate, BESIDE)? == Some(true) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether a small disturbance of the operating point grows, however slowly. Nothing is known
/// about large circuits, and about those with lines, delays and responses to each frequency.
pub(crate) fn grows(linearised: &Linearised<'_>, cancel: &CancelToken) -> SimResult<Option<bool>> {
    let circuit = linearised.circuit;
    let is_given = circuit.batches.iter().any(|batch| batch.needs_frequency().is_some());
    if circuit.topology.unknowns.len() > MOST_UNKNOWNS
        || is_given
        || linearised.dispersive().is_some()
    {
        return Ok(None);
    }
    let (pattern, pairs) = linearised.pencil();
    let pencil = SparsePencil { pattern, pairs };
    let Ok(rates) = blocks::roots(pattern.size, &pencil.entries(), cancel)? else {
        return Ok(None);
    };
    let mut is_known = true;
    for rate in rates.into_iter().filter(|rate| rate.re > 0.0) {
        cancel.check()?;
        let mut answer = None;
        for beside in CLOSE_BESIDE {
            match pencil.grows_near(rate, beside)? {
                Some(true) => return Ok(Some(true)),
                other => answer = answer.or(other),
            }
        }
        is_known &= answer.is_some();
    }
    Ok(is_known.then_some(false))
}

/// `G + s C` with the few entries that are not zero.
struct SparsePencil<'a> {
    pattern: &'a Pattern,
    /// `G` and `C` as real and imaginary parts.
    pairs: &'a [Complex64],
}

impl SparsePencil<'_> {
    /// The places of the entries, by columns: row, column and position.
    fn places(&self) -> impl Iterator<Item = (usize, usize, usize)> {
        let columns = self.pattern.column_starts.windows(2).enumerate();
        columns.flat_map(move |(column, ends)| {
            (ends[0]..ends[1]).map(move |at| (self.pattern.rows[at] as usize, column, at))
        })
    }

    fn entries(&self) -> Vec<Entry> {
        let entry = |(row, column, at): (usize, usize, usize)| {
            (row, column, self.pairs[at].re, self.pairs[at].im)
        };
        self.places().map(entry).collect()
    }

    /// Whether there is a root in the right half plane near `rate`, which was found as one.
    ///
    /// Rates of very different sizes spoil each other, so that even a circuit of resistors
    /// and capacitors can seem to have one that grows. The sum of `1 / (s - root)` over all
    /// roots is the trace of `(G + s C)^-1 C`, which the original equations give. If it is
    /// larger than their number divided by the real part of `s`, one of them is closer to
    /// `s` than the imaginary axis. `None` if the equations have no solution there.
    fn grows_near(&self, rate: Complex64, beside: f64) -> SimResult<Option<bool>> {
        let near = rate * (1.0 + beside);
        let values: Vec<_> = self.pairs.iter().map(|pair| pair.re + near * pair.im).collect();
        let mut solver = solver::prepare::<Complex64>(self.pattern)?;
        if solver.factor(&values).is_err() {
            return Ok(None);
        }
        let size = self.pattern.size;
        let mut columns = vec![vec![Complex64::ZERO; size]; size];
        for (row, column, at) in self.places() {
            columns[column][row] = self.pairs[at].im.into();
        }
        let mut trace = Complex64::ZERO;
        for (index, column) in columns.iter_mut().enumerate() {
            solver.solve(column);
            trace += column[index];
        }
        Ok(Some(trace.norm() * near.re > size as f64))
    }
}
