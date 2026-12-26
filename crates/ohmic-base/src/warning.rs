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
