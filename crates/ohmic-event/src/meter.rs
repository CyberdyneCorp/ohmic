//! What `cmeter` and `lmeter` measure: the capacitors and inductors at a node.

use std::collections::BTreeSet;

use ohmic_base::{SimResult, Unknown};
use ohmic_device::{ElementKind, ElementSpec};

use crate::build::SizeOf;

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

/// The elements with one end at the node.
fn attached(elements: &[ElementSpec], node: Unknown) -> impl Iterator<Item = &ElementSpec> {
    let nodes = joined(elements, node);
    elements.iter().filter(move |element| {
        // An element between two of the nodes counts for neither.
        element.terminals.iter().filter(|end| nodes.contains(end)).count() == 1
    })
}

/// The sum of all capacitances.
pub(crate) fn capacitance(
    elements: &[ElementSpec],
    size_of: SizeOf<'_>,
    node: Unknown,
) -> SimResult<f64> {
    attached(elements, node)
        .filter(|element| matches!(element.kind, ElementKind::Capacitor { .. }))
        .try_fold(0.0, |sum, element| Ok(sum + size_of(element)?.unwrap_or(0.0)))
}

/// The inductance of all inductors in parallel.
pub(crate) fn inductance(
    elements: &[ElementSpec],
    size_of: SizeOf<'_>,
    node: Unknown,
) -> SimResult<f64> {
    let sum = attached(elements, node)
        .filter(|element| matches!(element.kind, ElementKind::Inductor { .. }))
        .try_fold(0.0, |sum, element| {
            SimResult::Ok(sum + size_of(element)?.map_or(0.0, f64::recip))
        })?;
    Ok(if sum == 0.0 { NO_INDUCTOR } else { 1.0 / sum })
}
