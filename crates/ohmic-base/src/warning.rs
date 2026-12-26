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
    /// Poles and zeros that may be off because a leakage is lost to rounding.
    ImprecisePoles,
}

impl SimWarning {
    /// The warning about parts of the circuit that float, given a node of each.
    #[must_use]
    pub fn floating(nodes: Vec<String>) -> Self {
        let (nodes, others) = shorten(nodes);
        Self::Floating { nodes, others }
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

impl fmt::Display for SimWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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
            Self::ImprecisePoles => f.write_str(
                "poles and zeros at low frequencies may be wrong: a leakage or a small \
                 capacitance that holds a node is lost to rounding beside a small resistance; \
                 leave that resistance out, or use `.ac`",
            ),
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
    }
}
