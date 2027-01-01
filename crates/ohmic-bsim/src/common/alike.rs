//! What equal transistors of a circuit have in common.
//!
//! The laws of a transistor take kilobytes, but follow from its card and from what its element
//! gives. In a circuit of thousands of transistors most are equal to others in both.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::SimResult;

use super::Notes;

/// With more kinds of one size, such as by the areas of wires that a layout gives, a new
/// transistor is only compared with the latest. A search through all would take longer than the
/// laws.
const COMPARED: usize = 32;

/// The parameters of an element, its laws, and what a user is told about them.
struct Kind<I, L> {
    instance: Arc<I>,
    laws: Arc<L>,
    notes: Notes,
}

/// The address of a card, and length and width.
type Key = (usize, [u64; 2]);

/// The kinds of transistors so far, with the parameters `I` and the laws `L`.
pub(crate) struct Alike<I, L>(HashMap<Key, Vec<Kind<I, L>>>);

impl<I, L> Default for Alike<I, L> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<I: PartialEq, L> Alike<I, L> {
    /// The parameters and the laws of a transistor, which `make` finds for the first of its kind.
    /// `card` has to live as long as this. What there is to tell about the laws adds to `notes`.
    pub(crate) fn get<C>(
        &mut self,
        card: &C,
        size: [f64; 2],
        instance: I,
        notes: &mut Notes,
        make: impl FnOnce(&I, &mut Notes) -> SimResult<L>,
    ) -> SimResult<(Arc<I>, Arc<L>)> {
        let key: Key = (std::ptr::from_ref(card).addr(), size.map(f64::to_bits));
        let kinds = self.0.entry(key).or_default();
        let known = kinds.iter().rev().take(COMPARED).find(|kind| *kind.instance == instance);
        if let Some(kind) = known {
            notes.extend(&kind.notes);
            return Ok((Arc::clone(&kind.instance), Arc::clone(&kind.laws)));
        }
        let mut own = Notes::default();
        let laws = Arc::new(make(&instance, &mut own)?);
        let instance = Arc::new(instance);
        notes.extend(&own);
        kinds.push(Kind { instance: Arc::clone(&instance), laws: Arc::clone(&laws), notes: own });
        Ok((instance, laws))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use ohmic_device::{CircuitLayout, ElementKind, ElementSpec, ModelCard, ParamSet, ParamValue};

    use super::*;

    /// Transistors with a card of this `level`: two that are equal and one that is wider.
    pub(crate) fn transistors(level: f64) -> (CircuitLayout, Vec<ElementSpec>) {
        let set = |given: &[(&str, f64)]| {
            let mut params = ParamSet::default();
            for (name, value) in given {
                params.set(*name, ParamValue::Number(*value));
            }
            params
        };
        let params = set(&[("level", level)]);
        let card = ModelCard { name: "n".into(), kind: "nmos".into(), params, bin: None };
        let card = Arc::new(card);
        let mut layout = CircuitLayout::new();
        let specs = [1e-6, 1e-6, 2e-6].into_iter().enumerate().map(|(index, width)| ElementSpec {
            name: format!("m{index}"),
            kind: ElementKind::Mosfet,
            terminals: ["d", "g", "s", "b"].map(|end| layout.node(&format!("{end}{index}"))).into(),
            model: Some(Arc::clone(&card)),
            params: set(&[("w", width), ("l", 1e-6)]),
        });
        let specs = specs.collect();
        (layout, specs)
    }

    #[test]
    fn laws_are_made_once_for_each_kind() {
        let mut alike = Alike::default();
        let (mut made, mut notes) = (0, Notes::default());
        for (card, instance) in [(&1, 5), (&1, 5), (&1, 6), (&2, 5), (&1, 5)] {
            let (_, laws) = alike
                .get(card, [1.0, 1.0], instance, &mut notes, |instance, _| {
                    made += 1;
                    Ok(10 * card + instance)
                })
                .unwrap();
            assert_eq!(*laws, 10 * card + instance);
        }
        assert_eq!(made, 3);
    }
}
