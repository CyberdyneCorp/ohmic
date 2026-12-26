//! What `cmeter` and `lmeter` measure: the capacitors and inductors at a node.

use std::collections::BTreeSet;

use ohmic_base::Unknown;
use ohmic_device::{ElementKind, ElementSpec};

/// What `lmeter` shows without any inductor.
const NO_INDUCTOR: f64 = 1e12;

/// `node` and all others that voltage sources of 0 V connect to it, which only
/// measure a current. Ground connects nothing.
fn joined(elements: &[ElementSpec], node: Unknown) -> BTreeSet<Unknown> {
    let mut nodes = BTreeSet::from([node]);
    if node.is_ground() {
        return BTreeSet::new();
    }
    let probes = || {
        elements.iter().filter_map(|element| match (&element.kind, &element.terminals[..]) {
            (ElementKind::VoltageSource(source), &[plus, minus])
                if source.dc.unwrap_or(0.0) == 0.0
                    && source.waveform.is_none()
                    && !plus.is_ground()
                    && !minus.is_ground() =>
            {
                Some((plus, minus))
            }
            _ => None,
        })
    };
    loop {
        let before = nodes.len();
        for (plus, minus) in probes() {
            if nodes.contains(&plus) || nodes.contains(&minus) {
                nodes.extend([plus, minus]);
            }
        }
        if nodes.len() == before {
            return nodes;
        }
    }
}

/// The elements with one end at the node, and how many of each are in parallel.
fn attached(elements: &[ElementSpec], node: Unknown) -> impl Iterator<Item = (&ElementSpec, f64)> {
    let nodes = joined(elements, node);
    elements
        .iter()
        .filter(move |element| {
            // An element between two of the nodes counts for neither.
            element.terminals.iter().filter(|end| nodes.contains(end)).count() == 1
        })
        .map(|element| (element, element.params.number("m").unwrap_or(1.0)))
}

/// The sum of all capacitances. The error is a reason ready to print.
pub(crate) fn capacitance(elements: &[ElementSpec], node: Unknown) -> Result<f64, String> {
    let mut sum = 0.0;
    for (element, copies) in attached(elements, node) {
        match element.kind {
            ElementKind::Capacitor { value: Some(value) } => sum += copies * value,
            ElementKind::Capacitor { value: None } => {
                return Err(format!(
                    "`cmeter` cannot measure `{}`, whose capacitance comes from a model",
                    element.name
                ));
            }
            _ => {}
        }
    }
    Ok(sum)
}

/// The inductance of all inductors in parallel.
#[allow(clippy::unnecessary_wraps, reason = "the counterpart of `capacitance`")]
pub(crate) fn inductance(elements: &[ElementSpec], node: Unknown) -> Result<f64, String> {
    let sum: f64 = attached(elements, node)
        .filter_map(|(element, copies)| match element.kind {
            ElementKind::Inductor { value } => Some(copies / value),
            _ => None,
        })
        .sum();
    Ok(if sum == 0.0 { NO_INDUCTOR } else { 1.0 / sum })
}
