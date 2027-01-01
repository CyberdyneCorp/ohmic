//! What a simulation says about a result that it gives all the same.

use std::fmt;

/// How many parts of a circuit one warning names.
const MOST_NAMED: usize = 5;

/// Something the user should know about a result. The result is still given;
/// what prevents one is a [`SimError`](crate::SimError). Unknowns are given by
/// name, ready to print.
///
/// Two warnings that are equal are the same news, and are shown once in a run.
/// So a new kind should hold what is wrong and where, but no number that
/// changes from one point of a sweep to the next.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SimWarning {
    /// Parts of the circuit without any path to ground.
    Floating {
        /// A node in each of these parts, but no more than a message can hold.
        nodes: Vec<String>,
        /// How many parts there are besides.
        others: usize,
    },
    /// Devices whose operating point is the one after thermal runaway.
    Runaway {
        /// The nodes that stand for their temperatures, but no more than a
        /// message can hold.
        nodes: Vec<String>,
        /// How many there are besides.
        others: usize,
    },
    /// Nothing moves in an analysis in time, because the circuit rests where every
    /// disturbance would grow.
    UnstableRest,
    /// A small disturbance of the operating point grows, whatever the margins of a loop are.
    UnstableLoop,
    /// No signal comes back to the source at which a loop gain is measured.
    NoLoop {
        /// The source.
        source: String,
    },
    /// Poles and zeros that may be off because a leakage is lost to rounding.
    ImprecisePoles,
    /// A source changes once more after the periods that an analysis of the
    /// periodic steady state looks at.
    SourceChanges {
        /// The unknown that it acts on.
        unknown: String,
    },
    /// At some offsets the noise of an oscillator is not that of its phase, which
    /// is all that the analysis gives.
    BesidePhase,
    /// Harmonic balance stands in for shooting, because of transmission lines or delays.
    NotShooting,
    /// The offsets of phase noise begin within the line that flicker noise makes,
    /// where its formula does not hold.
    WideLine,
    /// Noise around a periodic state does not count what noise does to the moment
    /// of a jump.
    Jump {
        /// The unknown that jumps.
        unknown: String,
    },
    /// The model of a device warns of something.
    Model {
        /// The element.
        instance: String,
        /// What the model says.
        message: String,
    },
    /// A module that tests something found a fault: an assertion does not hold, or it calls
    /// `$error` or `$fatal`. The results are there, but the run counts as failed.
    Failure {
        /// The element.
        instance: String,
        /// What the module says.
        message: String,
    },
    /// Sources with the frequencies of the source port of a load-pull, whose power does not count as
    /// available.
    BesidePort {
        /// The source port.
        port: String,
        /// The unknowns that they act on, but no more than a message can hold.
        unknowns: Vec<String>,
        /// How many there are besides.
        others: usize,
    },
    /// Points of a load-pull without a steady state.
    LeftOut {
        /// Their reflection coefficients, but no more than a message can hold.
        points: Vec<String>,
        /// How many there are besides.
        others: usize,
    },
    /// The signals of a digital part do not keep one of its limits.
    Violation {
        /// The device, the time and the limit.
        message: String,
    },
    /// The results of `.env` are too far apart for what an envelope does between them.
    CoarseEnvelope {
        /// The unknown that loses most.
        unknown: String,
    },
    /// Harmonic balance is not exact enough.
    Balance {
        /// The unknown with the largest error.
        unknown: String,
        /// Where the error comes from.
        lack: Lack,
    },
}

/// What a result of harmonic balance lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Lack {
    /// Harmonics that would change the amplitudes found.
    Harmonics,
    /// Points in time that would change them.
    Points,
    /// Harmonics that the waveform has beyond the last one.
    Waveform,
    /// Harmonics of a source, such as those of a short pulse.
    Source,
    /// An estimate of its error.
    Estimate,
    /// A comparison with the motion of the circuit over time.
    Check,
    /// Agreement with the oscillation that the circuit shows over time.
    Motion,
    /// Any check over time, as the circuit has transmission lines or delays.
    Lines,
}

impl Lack {
    /// The message about the unknown with the largest error.
    fn describe(self, unknown: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Harmonics => write!(
                f,
                "harmonics that were left out would change `{unknown}` by more than 1 %; ask for \
                 more harmonics"
            ),
            Self::Points => write!(
                f,
                "more points in time would change `{unknown}` by more than 1 %; ask for more points"
            ),
            Self::Waveform => write!(
                f,
                "the waveform of `{unknown}` lacks a harmonic of more than 10 % of its amplitude; \
                 ask for more harmonics"
            ),
            Self::Source => write!(
                f,
                "the harmonics asked for hold less than 90 % of the alternating power of the \
                 source that acts on `{unknown}`, which may be too little to switch a device; ask \
                 for more harmonics, or use `.pss`"
            ),
            Self::Estimate => write!(
                f,
                "the error of the result is not known, because an estimate would take too much \
                 memory"
            ),
            Self::Check => write!(
                f,
                "the oscillation of `{unknown}` could not be checked, because a transient analysis \
                 from this result on fails"
            ),
            Self::Lines => write!(
                f,
                "the oscillation of `{unknown}` was not checked over time, as the circuit has \
                 transmission lines or delays, and others may exist; a transient analysis shows \
                 whether the circuit takes this one"
            ),
            Self::Motion => write!(
                f,
                "`{unknown}` oscillates with another frequency or amplitude in a transient \
                 analysis from this result on, by more than 1 %; ask for more harmonics, or use \
                 `.pss`"
            ),
        }
    }
}

impl SimWarning {
    /// Whether it says that a test in the circuit has failed. Programs should then count the run
    /// as failed, as `ohmic run` does with its exit code.
    #[must_use]
    pub const fn is_failure(&self) -> bool {
        matches!(self, Self::Failure { .. })
    }

    /// The warning about parts of the circuit that float, given a node of each.
    #[must_use]
    pub fn floating(nodes: Vec<String>) -> Self {
        let (nodes, others) = shorten(nodes);
        Self::Floating { nodes, others }
    }

    /// The warning about sources beside the source port of a load-pull.
    #[must_use]
    pub fn beside_port(port: String, unknowns: Vec<String>) -> Self {
        let (unknowns, others) = shorten(unknowns);
        Self::BesidePort { port, unknowns, others }
    }

    /// The warning about points of a load-pull that were not solved.
    #[must_use]
    pub fn left_out(points: Vec<String>) -> Self {
        let (points, others) = shorten(points);
        Self::LeftOut { points, others }
    }

    /// The warning about thermal runaway, given the node of each junction.
    #[must_use]
    pub fn runaway(nodes: Vec<String>) -> Self {
        let (nodes, others) = shorten(nodes);
        Self::Runaway { nodes, others }
    }
}

/// As many names as a message can hold, and the number of the others.
fn shorten(mut names: Vec<String>) -> (Vec<String>, usize) {
    let others = names.len().saturating_sub(MOST_NAMED);
    names.truncate(MOST_NAMED);
    (names, others)
}

fn quoted(names: &[String]) -> String {
    names.iter().map(|name| format!("`{name}`")).collect::<Vec<_>>().join(", ")
}

fn no_loop(source: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
        f,
        "no signal comes back to `{source}`, so there is no loop gain; put the source into the wire \
         that carries the signal of the loop"
    )
}

impl SimWarning {
    /// The message of a warning that names nothing. The others have none here.
    const fn fixed(&self) -> &'static str {
        match self {
            Self::NotShooting => {
                "transmission lines and delays need harmonic balance, which is used here: the time \
                 to settle, initial values and the tolerance do not count, and nothing is known \
                 about the stability of the state"
            }
            Self::WideLine => {
                "flicker noise makes the spectral line of the oscillator wider than the smallest \
                 offsets; the phase noise there is wrong, and holds only well beyond the line"
            }
            Self::BesidePhase => {
                "at the larger offsets the phase does not explain the noise of this oscillator: \
                 noise of the amplitude and of what follows the oscillator is left out. The value \
                 `limit` of `pnoiseinfo` is the last offset without this"
            }
            Self::UnstableRest => {
                "nothing moves, but the operating point is not stable: a real circuit would leave \
                 it at the smallest disturbance. Start an oscillator or a latch with `.ic`"
            }
            Self::UnstableLoop => {
                "the circuit is not stable: a small disturbance of its operating point grows, \
                 whatever the margins say"
            }
            Self::ImprecisePoles => {
                "poles and zeros at low frequencies may be wrong: a leakage or a small \
                 capacitance that holds a node is lost to rounding beside a small resistance; \
                 leave that resistance out, or use `.ac`"
            }
            _ => "",
        }
    }
}

impl fmt::Display for SimWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceChanges { unknown } => write!(
                f,
                "the source that acts on `{unknown}` changes again after the period analysed; the \
                 result holds until then"
            ),
            Self::CoarseEnvelope { unknown } => write!(
                f,
                "the envelope of `{unknown}` changes faster than its results show, which are \
                 `env_step` apart: its spectrum and the powers are wrong; take a shorter `env_step`"
            ),
            Self::NoLoop { source } => no_loop(source, f),
            Self::Violation { message } => f.write_str(message),
            Self::Balance { unknown, lack } => lack.describe(unknown, f),
            Self::Floating { nodes, others } => {
                let advice = "add a large resistor to ground";
                if let ([node], 0) = (&nodes[..], others) {
                    return write!(
                        f,
                        "nothing connects `{node}` to ground, so the voltages of the part of the \
                         circuit around it are arbitrary; {advice}"
                    );
                }
                write!(f, "nothing connects {}", quoted(nodes))?;
                if *others > 0 {
                    write!(f, " and {others} more parts of the circuit")?;
                }
                write!(
                    f,
                    " to ground, so the voltages around each of them are arbitrary; {advice} in \
                     each part"
                )
            }
            Self::Runaway { nodes, others } => {
                write!(f, "the result is the state after thermal runaway at {}", quoted(nodes))?;
                if *others > 0 {
                    write!(f, " and {others} more junctions")?;
                }
                write!(
                    f,
                    ": the heat grows faster with the temperature than the cooling carries it \
                     away; cool better, or reduce the power"
                )
            }
            Self::BesidePort { port, unknowns, others } => {
                write!(f, "a source that acts on {} ", quoted(unknowns))?;
                if *others > 0 {
                    write!(f, "and {others} more ")?;
                }
                write!(
                    f,
                    "has a frequency of the port `{port}` or a multiple of it. Its power is not part \
                     of `pavs`, so the gains and `pae` are wrong; leave it out. With `f2` the port \
                     sends both tones"
                )
            }
            Self::LeftOut { points, others } => {
                write!(f, "no steady state was found at the reflection coefficients ")?;
                f.write_str(&quoted(points))?;
                if *others > 0 {
                    write!(f, " and {others} more")?;
                }
                write!(f, "; the results leave them out, and their numbers are missing in `point`")
            }
            Self::Jump { unknown } => write!(
                f,
                "`{unknown}` jumps within the period. If a voltage or current decides when, the \
                 result lacks the noise that shifts this moment; a steep but smooth slope, such as \
                 that of `tanh`, has it"
            ),
            Self::Model { instance, message } | Self::Failure { instance, message } => {
                write!(f, "`{instance}`: {message}")
            }
            Self::NotShooting
            | Self::WideLine
            | Self::BesidePhase
            | Self::UnstableRest
            | Self::UnstableLoop
            | Self::ImprecisePoles => f.write_str(self.fixed()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_names_a_few_parts_and_counts_the_rest() {
        let text = |count: usize| {
            SimWarning::floating((0..count).map(|k| format!("n{k}")).collect()).to_string()
        };
        assert!(text(1).starts_with("nothing connects `n0` to ground"), "{}", text(1));
        assert!(text(2).starts_with("nothing connects `n0`, `n1` to ground"), "{}", text(2));
        let many = text(8);
        assert!(many.contains("`n4` and 3 more parts of the circuit to ground"), "{many}");
        assert!(!many.contains("n5"), "{many}");
        let hot = SimWarning::runaway((0..6).map(|k| format!("t{k}")).collect()).to_string();
        assert!(
            hot.contains("runaway at `t0`, `t1`, `t2`, `t3`, `t4` and 1 more junctions"),
            "{hot}"
        );
        let points = (0..7).map(|k| format!("0.9 at {k} deg")).collect();
        let left_out = SimWarning::left_out(points).to_string();
        assert!(left_out.contains("`0.9 at 4 deg` and 2 more; the results"), "{left_out}");
    }
}
