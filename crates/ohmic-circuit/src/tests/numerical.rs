//! `.model` statements that describe a device physically.

use super::{Compiled, clean, compile, problems};

/// A diode whose model has some more cards.
fn diode(cards: &str) -> String {
    format!(
        "V1 a 0 1
.param size=2 kind=3
D1 a 0 m area={{size}}
.model m numd level=1
+ options defa=1p
+ x.mesh loc=0 n=1
+ x.mesh loc={{size}} n=11
+ material num=1 silicon
+ domain num=1 material=1
+ doping unif n.type conc=1e16
{cards}"
    )
}

impl Compiled {
    /// The cards of a model as the device reads them.
    fn cards(&self, element: &str) -> Vec<String> {
        let card = self.spec(element).model.clone().unwrap();
        card.params
            .iter()
            .filter_map(|(_, value)| match value {
                ohmic_device::ParamValue::Text(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn cards_reach_the_device_in_order_with_plain_numbers() {
    let compiled = clean(&diode("+ models srh\n+ mobility mat=1 mumax=1.5k\n+ + vsat={size*1e7}"));
    let cards = compiled.cards("d1");
    assert_eq!(
        cards,
        [
            "options defa 1e-12",
            "x.mesh loc 0e0 n 1e0",
            "x.mesh loc 2e0 n 1.1e1",
            "material num 1e0 silicon",
            "domain num 1e0 material 1e0",
            "doping unif n.type conc 1e16",
            "models srh",
            "mobility mat 1e0 mumax 1.5e3 vsat 2e7",
        ]
    );
    assert_eq!(compiled.spec("d1").params.number("area"), Some(2.0));
}

#[test]
fn mistakes_are_shown_at_their_card() {
    for (cards, code, marked) in [
        ("+ x.mash loc=3", "E0614", "x.mash loc=3"),
        ("+ models srh strange", "E0614", "models srh strange"),
        ("+ models surfmob", "E0614", "models surfmob"),
        ("+ electrode num=1", "E0614", "electrode num=1"),
        ("+ models srh={strange}", "E0203", "strange"),
        ("+ output stat", "W0601", "output stat"),
    ] {
        let found = problems(&diode(cards));
        assert_eq!(found[0], (code, marked.to_owned()), "{cards}: {found:?}");
        assert_eq!(found.len(), 1, "{cards}: {found:?}");
    }
}

#[test]
fn other_kinds_and_levels_are_not_there_yet() {
    let two = diode("").replace("level=1", "level=2");
    let found = compile(&two);
    assert_eq!(found.problems()[0].0, "E0614");
    assert!(found.diagnostics[0].message.contains("level"), "{:?}", found.diagnostics);
    let found = compile(&diode("").replace("numd", "numos"));
    let message = &found.diagnostics[0].message;
    assert!(message.contains("numos") && message.contains("not"), "{message}");
    // A transistor cannot be a diode, and this one has no junctions.
    let found = compile(&diode("").replace("numd", "nbjt"));
    assert!(found.diagnostics[0].message.contains("two junctions"), "{:?}", found.diagnostics);
    assert_eq!(problems(&diode("").replace("level=1", "is=1f"))[0].0, "E0604");
}

/// A transistor whose model has some more cards.
fn transistor(element: &str, cards: &str) -> String {
    format!(
        "V1 c 0 2
V2 b 0 0.7
{element}
.model m nbjt level=1
+ options defa=1p base.depth=1.25
+ x.mesh loc=0 n=1
+ x.mesh loc=3 n=31
+ material num=1 silicon
+ domain num=1 material=1
+ doping unif n.type conc=1e17 x.l=0 x.h=1
+ doping unif p.type conc=1e16 x.l=0 x.h=1.5
+ doping unif n.type conc=1e15 x.l=0 x.h=3
{cards}"
    )
}

#[test]
fn a_transistor_has_three_nodes_and_its_own_parameters() {
    let compiled = clean(&transistor("Q1 c b 0 m area=4 temp=50 ic=0.6,2", "+ models srh"));
    assert_eq!(compiled.spec("q1").params.number("area"), Some(4.0));
    assert_eq!(compiled.spec("q1").model.as_ref().unwrap().kind, "nbjt");
    for (element, cards, code) in [
        ("Q1 c b 0 0 m", "+ models srh", "E0602"),
        ("Q1 c b 0 m areab=2", "+ models srh", "E0603"),
        ("Q1 c b 0 m SAVE", "+ models srh", "W0601"),
        ("Q1 c b 0 m IC.FILE=\"State\"", "+ models srh", "W0601"),
        ("D1 c 0 m", "+ models srh", "E0607"),
        ("Q1 c b 0 m", "+ options base.depth=0.5", "E0614"),
    ] {
        let found = problems(&transistor(element, cards));
        assert_eq!(found[0].0, code, "{element}: {found:?}");
    }
}
