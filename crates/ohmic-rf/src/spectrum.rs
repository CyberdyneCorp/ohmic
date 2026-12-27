//! Harmonics, the products of two tones, and the way between times and them.

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{SimError, SimResult};
use ohmic_device::{Probe, Tone};

/// The time that each tone sees at one point. The sources of a tone read its
/// own entry, so two tones that never repeat together repeat on this grid. With
/// one tone both entries are the same.
pub type Instant = [f64; 2];

/// The product `[a, b]` lies at the frequency `a f1 + b f2`.
pub type Product = [i32; 2];

/// Highest harmonic of a tone.
const MOST_HARMONICS: u32 = 100_000;
/// Times per period for each harmonic, unless the user asks for more. Two are
/// the least; the others keep the harmonics beyond the last from folding back.
const OVERSAMPLING: usize = 4;
/// Fewest times per period, for circuits that bend sharply.
const FEWEST_TIMES: usize = 16;
/// Most times in all.
const MOST_TIMES: usize = 1 << 22;
/// Two frequencies closer than this, relative to the tones, are the same.
const SAME_FREQUENCY: f64 = 1e-9;

/// The products that an analysis keeps and the times at which it looks.
///
/// Signals are `x(t) = sum of Re(X e^(j 2 pi f t))` over the products, so `X`
/// is the peak amplitude, a cosine at time zero is real, and that of the
/// constant part is its value.
#[derive(Clone, Debug)]
pub struct Grid {
    frequencies: Vec<f64>,
    products: Vec<Product>,
    counts: [usize; 2],
    start: f64,
    /// `e^(-j 2 pi i / count)` for each tone.
    turns: [Vec<Complex64>; 2],
}

impl Grid {
    /// Lays out one tone or two, of which the products with orders that add up
    /// to `order` at most are kept. There are at least `points` times per
    /// period of each tone, from `start` on.
    pub fn new(tones: &[Tone], order: u32, points: Option<u32>, start: f64) -> SimResult<Self> {
        let reject = |message: String| Err(SimError::Request(message));
        if !(1..=2).contains(&tones.len()) {
            return reject(format!("`.hb` takes one tone or two, not {}", tones.len()));
        }
        for tone in tones {
            if !(tone.frequency.is_finite() && tone.frequency > 0.0) {
                return reject(format!("the frequency must be positive, not {}", tone.frequency));
            }
            if !(1..=MOST_HARMONICS).contains(&tone.harmonics) {
                let found = tone.harmonics;
                return reject(format!("a tone has 1 to {MOST_HARMONICS} harmonics, not {found}"));
            }
        }
        let count = |tone: &Tone| {
            let harmonics = tone.harmonics as usize;
            let asked = points.map(|points| (points as usize).max(2 * harmonics + 1));
            let usual = (OVERSAMPLING * harmonics).next_power_of_two().max(FEWEST_TIMES);
            asked.unwrap_or(usual)
        };
        let counts = [count(&tones[0]), tones.get(1).map_or(1, count)];
        if counts[0].saturating_mul(counts[1]) > MOST_TIMES {
            let [first, second] = counts;
            return reject(format!(
                "{first} by {second} times are too many; ask for fewer harmonics or points"
            ));
        }
        let mut grid = Self {
            frequencies: tones.iter().map(|tone| tone.frequency).collect(),
            products: Vec::new(),
            counts,
            start,
            turns: turns(counts),
        };
        grid.products = grid.list(tones, order);
        grid.check_distinct()?;
        Ok(grid)
    }

    /// Every product once, with a frequency that is not negative, in ascending
    /// order. The constant part is the first.
    fn list(&self, tones: &[Tone], order: u32) -> Vec<Product> {
        let highest = |tone: Option<&Tone>| tone.map_or(0, |tone| tone.harmonics as i32);
        let (first, second) = (highest(tones.first()), highest(tones.get(1)));
        let order = if tones.len() == 1 { first as u32 } else { order };
        let mut products: Vec<Product> = (0..=first)
            .flat_map(|a| (-second..=second).map(move |b| [a, b]))
            .filter(|[a, b]| a.unsigned_abs() + b.unsigned_abs() <= order)
            // Without the first tone, `b` and `-b` are the same product.
            .filter(|&[a, b]| a > 0 || b >= 0)
            .map(|[a, b]| if self.frequency([a, b]) < 0.0 { [-a, -b] } else { [a, b] })
            .collect();
        products.sort_by(|&a, &b| self.frequency(a).total_cmp(&self.frequency(b)));
        // A product at zero frequency must not come before the constant part.
        if let Some(at) = products.iter().position(|&product| product == [0, 0]) {
            products[..=at].rotate_right(1);
        }
        products
    }

    fn check_distinct(&self) -> SimResult<()> {
        let smallest = self.frequencies.iter().copied().fold(f64::INFINITY, f64::min);
        let same = self.products.windows(2).find(|pair| {
            self.frequency(pair[1]) - self.frequency(pair[0]) <= SAME_FREQUENCY * smallest
        });
        let Some([a, b]) = same.map(|pair| [pair[0], pair[1]]) else { return Ok(()) };
        Err(SimError::Request(format!(
            "the products {} f1 + {} f2 and {} f1 + {} f2 have the same frequency; use one tone at \
             the common divisor of the frequencies, or fewer harmonics",
            a[0], a[1], b[0], b[1]
        )))
    }

    /// The products, in ascending order of frequency, the constant part first.
    #[must_use]
    pub fn products(&self) -> &[Product] {
        &self.products
    }

    /// The frequency of a product in hertz.
    #[must_use]
    pub fn frequency(&self, product: Product) -> f64 {
        self.frequencies.iter().zip(product).map(|(f, factor)| f * f64::from(factor)).sum()
    }

    /// How many times each tone has. A single tone has one of the second.
    #[must_use]
    pub const fn counts(&self) -> [usize; 2] {
        self.counts
    }

    /// The grid with twice the times of each tone and twice the harmonics, given
    /// by the `tones` and the `order` that this one was made from. It shows what
    /// is missing here. Products may share a frequency.
    pub(crate) fn doubled(&self, tones: &[Tone], order: u32) -> Self {
        let twice = |tone: &Tone| Tone { harmonics: 2 * tone.harmonics, ..*tone };
        let tones: Vec<Tone> = tones.iter().map(twice).collect();
        let [first, second] = self.counts;
        let counts = [2 * first, if second == 1 { 1 } else { 2 * second }];
        let mut grid = Self { counts, turns: turns(counts), products: Vec::new(), ..self.clone() };
        grid.products = grid.list(&tones, 2 * order);
        grid
    }

    /// The grid with the same times and the products of other `tones`, which have
    /// the same frequencies.
    pub(crate) fn with_products(&self, tones: &[Tone], order: u32) -> Self {
        Self { products: self.list(tones, order), ..self.clone() }
    }

    /// Every product that the times can tell apart, of both signs.
    pub(crate) fn all_products(&self) -> impl Iterator<Item = Product> {
        let [first, second] = self.counts.map(|count| {
            let below = ((count - 1) / 2) as i32;
            -below..count as i32 - below
        });
        second.flat_map(move |b| first.clone().map(move |a| [a, b]))
    }

    /// How many times there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.counts[0] * self.counts[1]
    }

    /// Never, as there is at least one time.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The times, those of the first tone fastest.
    #[must_use]
    pub fn instants(&self) -> Vec<Instant> {
        let time = |tone: usize, at: usize| {
            self.start + at as f64 / self.counts[tone] as f64 / self.frequencies[tone]
        };
        let instant = |k: usize| {
            let first = time(0, k % self.counts[0]);
            [first, if self.frequencies.len() == 2 { time(1, k / self.counts[0]) } else { first }]
        };
        (0..self.len()).map(instant).collect()
    }

    /// Changes the frequency of the only tone, for oscillators. The times move
    /// with it, so the samples of a waveform keep their harmonics.
    pub fn retune(&mut self, frequency: f64) {
        self.frequencies[0] = frequency;
    }

    /// `e^(-j 2 pi f t)` of a product at the start.
    pub(crate) fn first_turn(&self, product: Product) -> Complex64 {
        // Whole turns are taken off first, tone by tone, to keep the digits.
        let turns = self.frequencies.iter().zip(product);
        let turns: f64 = turns.map(|(f, k)| f64::from(k) * (f * self.start).fract()).sum();
        Complex64::cis(-TAU * turns.fract())
    }

    /// `e^(-j 2 pi f t)` of a product at time `at` as counted from the start.
    pub(crate) fn turn(&self, product: Product, at: usize) -> Complex64 {
        let steps = [at % self.counts[0], at / self.counts[0]];
        let [first, second] = [0, 1].map(|tone| {
            let count = self.counts[tone] as i64;
            // Both factors are far below 2^31.
            let step = i64::from(product[tone]) * steps[tone] as i64;
            self.turns[tone][step.rem_euclid(count) as usize]
        });
        first * second
    }

    /// The mean of `value(at) e^(-j 2 pi f t)` over the times, for any product,
    /// kept or not. This is the coefficient of the two-sided series, which
    /// matrices of harmonic balance are made of.
    #[must_use]
    pub fn coefficient(&self, product: Product, value: impl Fn(usize) -> f64) -> Complex64 {
        let sum: Complex64 = (0..self.len()).map(|at| self.turn(product, at) * value(at)).sum();
        sum * self.first_turn(product) / self.len() as f64
    }

    /// The amplitude of every product of a signal, given by its values.
    #[must_use]
    pub fn analyse(&self, value: impl Fn(usize) -> f64) -> Vec<Complex64> {
        let sides = |product: Product| if product == [0, 0] { 1.0 } else { 2.0 };
        let amplitude = |&product: &Product| sides(product) * self.coefficient(product, &value);
        self.products.iter().map(amplitude).collect()
    }

    /// The values of a signal at every time, given by its amplitudes.
    #[must_use]
    pub fn synthesise(&self, amplitudes: &[Complex64]) -> Vec<f64> {
        let mut values = vec![0.0; self.len()];
        for (&product, amplitude) in self.products.iter().zip(amplitudes) {
            let turned = amplitude * self.first_turn(product).conj();
            for (at, value) in values.iter_mut().enumerate() {
                *value += (turned * self.turn(product, at).conj()).re;
            }
        }
        values
    }
}

/// `e^(-j 2 pi k / count)` for every `k`, for each tone.
fn turns(counts: [usize; 2]) -> [Vec<Complex64>; 2] {
    counts.map(|count| (0..count).map(|k| Complex64::cis(-TAU * k as f64 / count as f64)).collect())
}

/// The steady state of every unknown by frequency.
#[derive(Clone, Debug, PartialEq)]
pub struct Spectrum {
    /// The products, in ascending order of frequency, the constant part first.
    pub products: Vec<Product>,
    /// Their frequencies in hertz.
    pub frequencies: Vec<f64>,
    /// For each product, the amplitude of every unknown, ground included, as
    /// [`Grid`] defines it.
    pub amplitudes: Vec<Vec<Complex64>>,
}

impl Spectrum {
    /// Shifts time so that the fundamental of the observed quantity is a cosine.
    /// The phase of an oscillator is arbitrary; this makes results comparable.
    pub fn align(&mut self, observed: Probe) {
        let Some(at) = self.products.iter().position(|&product| product == [1, 0]) else { return };
        let row = &self.amplitudes[at];
        let phasor = match observed {
            Probe::Voltage([plus, minus]) => row[plus.index()] - row[minus.index()],
            Probe::Current(branch) => row[branch.index()],
        };
        if phasor == Complex64::ZERO {
            return;
        }
        let back = -phasor.arg();
        for (product, row) in self.products.iter().zip(&mut self.amplitudes) {
            let turn = Complex64::cis(back * f64::from(product[0]));
            row.iter_mut().for_each(|value| *value *= turn);
        }
    }
}

#[cfg(test)]
#[path = "spectrum_tests.rs"]
mod tests;
