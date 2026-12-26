//! Checks of whole lines without a circuit.

use ohmic_device::CircuitLayout;

use super::*;
use crate::params::test_card;

fn lossy(values: &[(&str, f64)], start: Option<[f64; 4]>) -> SimResult<Built> {
    let mut layout = CircuitLayout::new();
    let instance = LineInstance {
        name: "o1".to_owned(),
        nodes: vec![layout.node("a"), Unknown::GROUND, layout.node("b"), Unknown::GROUND],
        law: LineLaw::Lossy(Arc::new(test_card("ltra", values))),
        length: None,
        start,
        copies: 1.0,
    };
    build(&instance, &mut layout, (&Options::default(), &CancelToken::default()), |layout| {
        layout.drive()
    })
}

#[test]
fn cards_are_checked() {
    for (values, start, expected) in [
        (&[("r", 1.0), ("c", 1.0)][..], None, "`len` is missing"),
        (&[("r", 1.0), ("c", 1.0), ("len", 0.0)], None, "`len` is 0"),
        (&[("r", -1.0), ("c", 1.0), ("len", 1.0)], None, "`r` is -1"),
        (&[("r", 1.0), ("l", 1.0), ("len", 1.0)], None, "a line needs `c`"),
        (&[("l", 1.0), ("g", 1.0), ("len", 1.0)], None, "a line needs `c`"),
        (&[("c", 1.0), ("g", 1.0), ("len", 1.0)], None, "a line needs `c`"),
        (&[("c", 1.0), ("r", 1.0), ("len", 1.0), ("z0", 1.0)], None, "no parameter `z0`"),
        (&[("c", 1.0), ("r", 1.0), ("len", 1.0)], Some([1.0, 1.0, 0.0, 0.0]), "opposite"),
    ] {
        let message = lossy(values, start).err().map(|error| error.to_string());
        assert!(message.as_ref().is_some_and(|text| text.contains(expected)), "{message:?}");
    }
    let (_, memories, notes) = lossy(&[("r", 1.0), ("g", 1.0), ("len", 1.0)], None).unwrap();
    assert!(memories.is_empty() && notes.is_empty());
    let values = [("r", 1.0), ("c", 1.0), ("len", 1.0), ("rel", 2.0)];
    let (_, memories, notes) = lossy(&values, Some([1.0, 1.0, 0.0, -1.0])).unwrap();
    assert_eq!(memories.len(), 1);
    assert_eq!(notes, ["`rel` of the model `m` has no effect"]);
}
