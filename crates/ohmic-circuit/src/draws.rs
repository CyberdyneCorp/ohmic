//! Random numbers in expressions, as `agauss` asks for them.
//!
//! The numbers of an expression depend on the seed, on the place of its text
//! and on the subcircuit instance, but not on what else was evaluated. So
//! compiling a netlist again gives the same circuit.

use ohmic_base::{Diagnostic, Random, Span};
pub use ohmic_syntax::Distribution;
use ohmic_syntax::Expr;
use ohmic_syntax::code as syntax;

use crate::changes::Changes;

/// How deeply parameters that are drawn again may use each other.
const MAX_DEPTH: usize = 32;

/// How many of them one expression may use, those within others included.
const MAX_USES: usize = 100_000;

/// The seed when neither the netlist nor a script gives one.
const DEFAULT_SEED: u64 = 1;

/// A place in the netlist where a random function stands.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DrawPlace {
    /// The subcircuit instance, with a dot at the end, or nothing.
    pub path: String,
    /// The expression.
    pub span: Span,
    /// Which one it is of those that the expression uses, from 0.
    pub index: usize,
}

/// Random functions that give the middle of their distribution, but for some.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Centred {
    /// Those that give something else.
    pub moved: Vec<Moved>,
}

/// A random function that is off its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// The function.
    pub place: DrawPlace,
    /// How far, in units of [`Distribution::reach`].
    pub by: f64,
}

/// A random function of the netlist.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Where it stands.
    pub place: DrawPlace,
    /// The element, the parameter or the model that uses it, such as `r1`, `x1[vref]` or `spread`.
    pub owner: String,
    /// What it can give.
    pub distribution: Distribution,
}

/// What all random numbers of a netlist start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seed {
    seed: u64,
    run: u64,
}

impl Seed {
    /// The seed of a script, which changes from run to run, or that of a sample.
    pub(crate) fn of_script(changes: &Changes) -> Self {
        if let Some(sample) = changes.sample {
            let seed = sample.seed.or(changes.seed).unwrap_or(DEFAULT_SEED);
            return Self { seed, run: sample.number };
        }
        Self { seed: changes.seed.unwrap_or(DEFAULT_SEED), run: changes.random_run }
    }

    /// The seed that `.options seed` fixes for every run, but not for every sample.
    pub(crate) fn of_option(seed: u64, changes: &Changes) -> Self {
        changes.sample.map_or(Self::fixed(seed), |sample| Self {
            seed: sample.seed.unwrap_or(seed),
            run: sample.number,
        })
    }

    /// The seed itself.
    pub(crate) const fn number(self) -> u64 {
        self.seed
    }

    /// A seed for every run.
    pub(crate) const fn fixed(seed: u64) -> Self {
        Self { seed, run: 0 }
    }

    /// The stream for the expression at `span` in the instance `path`.
    pub(crate) fn draws(self, path: &str, span: Span, centred: Option<&Centred>) -> Draws {
        let place = format!("{path} {} {} {}", span.source.0, span.start, span.end);
        let start = Random::for_run(self.seed, self.run).next_u64();
        Draws {
            random: Random::for_run(start, hash(&place)),
            depth: 0,
            uses: 0,
            errors: Vec::new(),
            centred: centred.map(|centred| (path.to_owned(), span, centred.clone())),
            found: Vec::new(),
        }
    }

    /// A number for the source `name`, whose noise has runs of its own.
    pub(crate) fn of_source(self, name: &str) -> u64 {
        let shift = self.seed.wrapping_sub(DEFAULT_SEED);
        hash(name) ^ shift.wrapping_mul(0x9E37_79B9_7F4A_7C15)
    }
}

impl Default for Seed {
    fn default() -> Self {
        Self::fixed(DEFAULT_SEED)
    }
}

/// The random numbers of one expression.
pub(crate) struct Draws {
    pub(crate) random: Random,
    depth: usize,
    uses: usize,
    /// What went wrong in the parameters that were drawn again.
    pub(crate) errors: Vec<Diagnostic>,
    /// The place of the expression, if random functions are centred.
    centred: Option<(String, Span, Centred)>,
    /// The random functions so far, if they are centred.
    pub(crate) found: Vec<(DrawPlace, Distribution)>,
}

impl Draws {
    /// The value of the next random function, if it is none by chance.
    pub(crate) fn chosen(&mut self, distribution: &Distribution) -> Option<f64> {
        let (path, span, centred) = self.centred.as_ref()?;
        let place = DrawPlace { path: path.clone(), span: *span, index: self.found.len() };
        let moved = centred.moved.iter().find(|moved| moved.place == place);
        self.found.push((place, *distribution));
        Some(distribution.nominal + moved.map_or(0.0, |moved| moved.by * distribution.reach))
    }

    /// Runs `work` for the definition `expr` of a parameter, unless that would
    /// take too long.
    pub(crate) fn again(
        &mut self,
        expr: &Expr,
        work: impl FnOnce(&mut Self) -> Option<f64>,
    ) -> Option<f64> {
        self.uses += 1;
        if self.depth == MAX_DEPTH || self.uses > MAX_USES {
            let message = "too many random parameters use each other here";
            if self.errors.is_empty() {
                self.errors.push(Diagnostic::error(syntax::TOO_COMPLEX, message, expr.span()));
            }
            return None;
        }
        self.depth += 1;
        let value = work(self);
        self.depth -= 1;
        value
    }
}

/// FNV-1a.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
