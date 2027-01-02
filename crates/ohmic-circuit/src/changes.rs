//! Changes that a script or `.alter` makes to a netlist while it is compiled.

use crate::draws::Centred;
use crate::parts::PartChange;

/// One of many circuits whose random functions take other values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// The seed. Without one it is that of the netlist or the script.
    pub seed: Option<u64>,
    /// Which circuit it is.
    pub number: u64,
}

/// What to compile differently from the netlist as written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// How many `.alter` blocks of HSPICE to apply. Zero is the netlist above
    /// the first one.
    pub alteration: usize,
    /// Whether to leave out the analyses of the netlist.
    pub replace_analyses: bool,
    /// Values in place of those of top-level `.param` statements. An override
    /// or a `.step` of the same parameter goes first.
    pub parameters: Vec<(String, f64)>,
    /// Parameters of subcircuits: the subcircuit, the parameter, its value in
    /// every instance, those that an instance gives included.
    pub subcircuits: Vec<(String, String, f64)>,
    /// Which random values the noise sources `trnoise` and `trrandom` take.
    pub noise_run: u64,
    /// Whether the noise sources `trnoise` are silent: `set notrnoise`.
    pub no_noise_over_time: bool,
    /// Whether resistors whose value is an expression have noise, unless `noisy=0` says otherwise:
    /// `set enable_noisy_r`.
    pub noisy_expressions: bool,
    /// The seed of random functions such as `agauss`. An `.options seed` of the
    /// netlist goes first.
    pub seed: Option<u64>,
    /// Which values the random functions take. `.options seed` fixes them.
    pub random_run: u64,
    /// Takes the place of `random_run`, and of `noise_run`. The values differ from sample to
    /// sample even if the netlist has `.options seed`.
    pub sample: Option<Sample>,
    /// Sections of libraries to read in place of others: the name in the netlist, and the
    /// new one, both in lower case. Only `.lib` statements outside of libraries follow.
    pub sections: Vec<(String, String)>,
    /// Statements to add at the end, such as `.tran 1u 1m`.
    pub statements: Vec<String>,
    /// Model parameters: the full name of the model, the parameter, its value.
    pub models: Vec<(String, String, f64)>,
    /// Waveforms of sources: the full name of the source, the function, such
    /// as `pulse`, and its numbers.
    pub waveforms: Vec<(String, String, Vec<f64>)>,
    /// Inductances: the full name of the inductor and its value. Couplings
    /// follow, because their mutual inductance is worked out afterwards.
    pub inductances: Vec<(String, f64)>,
    /// Coupling coefficients: the full name of the `K` and its value.
    pub couplings: Vec<(String, f64)>,
    /// Parameters of transmission lines: the full name of the line, the
    /// parameter, its value. See [`Deck::lines`](crate::Deck::lines).
    pub lines: Vec<(String, String, f64)>,
    /// Whether devices get the parts that only noise needs even without an analysis of noise; see
    /// [`Options::with_noise`](ohmic_device::Options::with_noise).
    pub with_noise: bool,
    /// Faults and other changes of single elements.
    pub parts: Vec<PartChange>,
    /// Whether to fill [`Changeable::parts`](crate::Changeable::parts).
    pub lists_parts: bool,
    /// Multiplies the option `reltol`, to find out how much depends on it.
    pub tightened: Option<f64>,
    /// Lets random functions give the middle of what they can give, but for some. It takes the
    /// place of every seed.
    pub centred: Option<Centred>,
}
