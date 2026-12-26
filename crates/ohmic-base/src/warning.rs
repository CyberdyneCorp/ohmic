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
    /// A source changes once more after the periods that an analysis of the
    /// periodic steady state looks at.
    SourceChanges {
        /// The unknown that it acts on.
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
    /// The warning about parts of the circuit that float, given a node of each.
    #[must_use]
    pub fn floating(mut nodes: Vec<String>) -> Self {
        let others = nodes.len().saturating_sub(MOST_NAMED);
        nodes.truncate(MOST_NAMED);
        Self::Floating { nodes, others }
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
                let names: Vec<String> = nodes.iter().map(|node| format!("`{node}`")).collect();
                write!(f, "nothing connects {}", names.join(", "))?;
                if *others > 0 {
                    write!(f, " and {others} more parts of the circuit")?;
                }
                write!(
                    f,
                    " to ground, so the voltages around each of them are arbitrary; {advice} in \
                     each part"
                )
            }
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
    }
}
