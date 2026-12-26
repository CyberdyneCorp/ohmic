//! Small-signal distortion: `.disto`.
//!
//! The equations are expanded about the operating point,
//! `f(x) = G x + F2(x, x) / 2 + F3(x, x, x) / 6 + ...`, and the same for the
//! charges. The response to the tones is linear. Products of the responses
//! then act as currents at the frequencies of the distortion, where the
//! linear circuit answers them. Amplitudes are those of cosines, so a product
//! of two tones brings a factor of one half, and equal tones share it.
//!
//! Devices give only first derivatives. The higher ones are differences of
//! the matrix along the responses.

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult};
use ohmic_device::{Circuit, FrequencySweep};
use ohmic_results::{DISTORTION, Quantity, Run};

use crate::ac::Linearised;
use crate::curvature::{Curvature, MatrixChange};
use crate::evaluate::{Conditions, Evaluation, Solution};
use crate::frequency;
use crate::output::{self, RowWriter};

/// Largest change of a voltage from one point of a difference to the next. The
/// error of the five-point formulas is about `(STEP / 26 mV)^4 / 30`, below 1e-7
/// for a junction. A smaller step would lose more digits of weak third-order
/// terms, whose rounding error grows with `1 / STEP^2`.
const STEP: f64 = 1e-3;
/// Weights of the points at -2, -1, 1 and 2 steps for a first and a second
/// derivative. The center has the rest, so that they add up to zero.
const FIRST: [f64; 4] = [1.0 / 12.0, -8.0 / 12.0, 8.0 / 12.0, -1.0 / 12.0];
const SECOND: [f64; 4] = [-1.0 / 12.0, 16.0 / 12.0, 16.0 / 12.0, -1.0 / 12.0];

/// Runs `.disto`. With `ratio`, a second tone stays at that fraction of the
/// first frequency.
pub(crate) fn run(
    circuit: &Circuit,
    sweep: &FrequencySweep,
    ratio: Option<f64>,
    run: &mut Run<'_>,
) -> SimResult<()> {
    crate::toolkit::forbid_frequency(circuit, "`.disto`")?;
    let frequencies = frequency::points(sweep, true)?;
    if ratio.is_some_and(|ratio| !(ratio > 0.0 && ratio < 1.0)) {
        let message = "the ratio of the frequencies of `.disto` must lie between 0 and 1";
        return Err(SimError::Request(message.to_owned()));
    }
    let first = tone(circuit, 0)?;
    let second = match ratio {
        Some(ratio) => Some((ratio * sweep.start, tone(circuit, 1)?)),
        None => None,
    };
    let linearised = Linearised::new(circuit, run.observer, run.cancel)?;
    let mut expansion = Expansion::new(linearised);

    let names = if second.is_some() { &DISTORTION[2..] } else { &DISTORTION[..2] };
    // Rows of every table but the first wait until it is complete.
    let mut waiting: Vec<Vec<Vec<Complex64>>> = vec![Vec::new(); names.len()];
    let info = |name| {
        output::table(circuit, name, true, Some(output::scale("frequency", Quantity::Frequency)))
    };
    let mut writer = RowWriter::of_unknowns(circuit);
    for (index, &frequency) in frequencies.iter().enumerate() {
        run.cancel.check()?;
        let products = match &second {
            None => expansion.harmonics(frequency, &first)?,
            Some((other, second)) => expansion.mixtures([frequency, *other], [&first, second])?,
        };
        if index == 0 {
            run.sink.begin(&info(names[0]))?;
        }
        for (table, product) in products.into_iter().enumerate() {
            match table {
                0 => writer.response(run, frequency, &product)?,
                _ => waiting[table].push(product),
            }
        }
        writer.progress(run, (index + 1) as f64 / frequencies.len() as f64);
    }
    run.sink.end()?;
    for (name, rows) in names.iter().zip(&waiting).skip(1) {
        run.sink.begin(&info(name))?;
        for (frequency, row) in frequencies.iter().zip(rows) {
            writer.response(run, *frequency, row)?;
        }
        run.sink.end()?;
    }
    Ok(())
}

/// The excitation by all sources that take part in a tone.
fn tone(circuit: &Circuit, index: usize) -> SimResult<Vec<Complex64>> {
    let mut excitation = vec![Complex64::ZERO; circuit.topology.unknowns.len()];
    circuit.batches.iter().for_each(|batch| batch.distortion_excitation(index, &mut excitation));
    if excitation.iter().all(|value| *value == Complex64::ZERO) {
        let message = format!("`.disto` needs a source with `distof{}`", index + 1);
        return Err(SimError::Request(message));
    }
    Ok(excitation)
}

/// Currents and charges that a product of responses produces.
struct Product {
    currents: Vec<Complex64>,
    charges: Vec<Complex64>,
}

impl Product {
    fn new(size: usize) -> Self {
        Self { currents: vec![Complex64::ZERO; size], charges: vec![Complex64::ZERO; size] }
    }

    fn add(&mut self, factor: f64, other: &Self) {
        for (sum, part) in
            [(&mut self.currents, &other.currents), (&mut self.charges, &other.charges)]
        {
            sum.iter_mut().zip(part).for_each(|(sum, part)| *sum += part * factor);
        }
    }
}

/// The circuit equations near the operating point.
struct Expansion<'a> {
    linearised: Linearised<'a>,
    center: Vec<f64>,
    solution: Solution,
    conditions: Conditions,
    around: Evaluation,
    curvature: Curvature,
}

impl<'a> Expansion<'a> {
    fn new(linearised: Linearised<'a>) -> Self {
        let topology = &linearised.circuit.topology;
        Self {
            center: linearised.solution.x.clone(),
            solution: linearised.solution.clone(),
            conditions: linearised.conditions,
            around: Evaluation::new(topology),
            curvature: Curvature::new(
                linearised.circuit,
                &linearised.conditions,
                &linearised.solution,
            ),
            linearised,
        }
    }

    /// Second and third harmonic of one tone.
    fn harmonics(&mut self, frequency: f64, tone: &[Complex64]) -> SimResult<Vec<Vec<Complex64>>> {
        let linear = self.linear(frequency, tone)?;
        let second = self.second_harmonic(frequency, &linear)?;
        let mut product = self.second_order(&linear, &second, 0.5);
        product.add(1.0 / 24.0, &self.third_order(&linear, &linear));
        let third = self.respond(3.0 * frequency, &product)?;
        Ok(vec![second, third])
    }

    fn second_harmonic(
        &mut self,
        frequency: f64,
        linear: &[Complex64],
    ) -> SimResult<Vec<Complex64>> {
        let product = self.second_order(linear, linear, 0.25);
        self.respond(2.0 * frequency, &product)
    }

    /// The products at `f1 + f2`, `f1 - f2` and `2 f1 - f2`.
    fn mixtures(
        &mut self,
        [f1, f2]: [f64; 2],
        [first, second]: [&[Complex64]; 2],
    ) -> SimResult<Vec<Vec<Complex64>>> {
        let first = self.linear(f1, first)?;
        let second = self.linear(f2, second)?;
        let conjugate: Vec<Complex64> = second.iter().map(Complex64::conj).collect();
        let product = self.second_order(&first, &second, 0.5);
        let sum = self.respond(f1 + f2, &product)?;
        let product = self.second_order(&first, &conjugate, 0.5);
        let difference = self.respond(f1 - f2, &product)?;

        let double = self.second_harmonic(f1, &first)?;
        let mut product = self.second_order(&first, &difference, 0.5);
        product.add(1.0, &self.second_order(&conjugate, &double, 0.5));
        product.add(0.125, &self.third_order(&first, &conjugate));
        let third = self.respond(2.0 * f1 - f2, &product)?;
        Ok(vec![sum, difference, third])
    }

    fn linear(&mut self, frequency: f64, tone: &[Complex64]) -> SimResult<Vec<Complex64>> {
        let mut response = tone.to_vec();
        self.linearised.factor(frequency)?.solve(&mut response[1..]);
        // Sources at ground excite its entry too, but ground does not move.
        response[0] = Complex64::ZERO;
        Ok(response)
    }

    /// The answer of the linear circuit to the currents of a product.
    fn respond(&mut self, frequency: f64, product: &Product) -> SimResult<Vec<Complex64>> {
        let rate = Complex64::new(0.0, std::f64::consts::TAU * frequency);
        let currents = product.currents.iter().zip(&product.charges);
        let excitation: Vec<Complex64> =
            currents.map(|(current, charge)| -(current + rate * charge)).collect();
        self.linear(frequency, &excitation)
    }

    /// `factor F2(u, v)`. The change of the matrix along `u` acts on `v`.
    fn second_order(&mut self, u: &[Complex64], v: &[Complex64], factor: f64) -> Product {
        let mut product = Product::new(u.len());
        let parts = [(part(u, |u| u.re), Complex64::ONE), (part(u, |u| u.im), Complex64::I)];
        for (direction, unit) in parts {
            if let Some(change) = self.derivative(&direction, 1) {
                self.apply(&change, v, unit * factor, &mut product);
            }
        }
        product
    }

    /// `F3(u, u, v)`.
    fn third_order(&mut self, u: &[Complex64], v: &[Complex64]) -> Product {
        let mut product = Product::new(u.len());
        let (re, im) = (part(u, |u| u.re), part(u, |u| u.im));
        let sum: Vec<f64> = re.iter().zip(&im).map(|(re, im)| re + im).collect();
        // (re + j im)^2 = re^2 - im^2 + j ((re + im)^2 - re^2 - im^2)
        let squares = [
            (re, Complex64::new(1.0, -1.0)),
            (im, Complex64::new(-1.0, -1.0)),
            (sum, Complex64::I),
        ];
        for (direction, unit) in squares {
            if let Some(change) = self.derivative(&direction, 2) {
                self.apply(&change, v, unit, &mut product);
            }
        }
        product
    }

    /// The first or second derivative of the matrix along a direction, or
    /// `None` if the direction is zero.
    fn derivative(&mut self, direction: &[f64], order: i32) -> Option<MatrixChange> {
        let Self { linearised, center, solution, conditions, around, curvature } = self;
        let circuit = linearised.circuit;
        let weights = if order == 1 { FIRST } else { SECOND };
        curvature.along(circuit, direction, STEP, |step, add| {
            let scale = step.powi(-order);
            for (weight, distance) in weights.into_iter().zip([-2.0, -1.0, 1.0, 2.0]) {
                let points = center.iter().zip(direction);
                for (x, (center, direction)) in solution.x.iter_mut().zip(points) {
                    *x = (distance * step).mul_add(*direction, *center);
                }
                around.run(&circuit.batches, &conditions.at(solution, false));
                add(weight * scale, around);
            }
        })
    }

    fn apply(
        &self,
        change: &MatrixChange,
        v: &[Complex64],
        factor: Complex64,
        product: &mut Product,
    ) {
        let entries = self.linearised.circuit.topology.entries.iter().enumerate();
        for (slot, (row, column)) in entries {
            let v = v[column.index()] * factor;
            product.currents[row.index()] += v * change.g[slot];
            product.charges[row.index()] += v * change.c[slot];
        }
    }
}

fn part(values: &[Complex64], take: fn(&Complex64) -> f64) -> Vec<f64> {
    values.iter().map(take).collect()
}
