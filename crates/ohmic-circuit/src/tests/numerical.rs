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
fn a_level_has_its_dimensions() {
    let message = |deck: &str| compile(deck).diagnostics[0].message.clone();
    let three = message(&diode("").replace("level=1", "level=3"));
    assert!(three.contains("1 for one dimension or 2 for two"), "{three}");
    // Such cards have no meaning along a line, and a plane cannot do without them.
    let line = message(&diode("+ y.mesh loc=0 n=1"));
    assert!(line.contains("`y.mesh` needs two dimensions"), "{line}");
    for deck in [diode("").replace("level=1", "level=2"), diode("").replace("numd", "numos")] {
        let plane = message(&deck);
        assert!(plane.contains("y.mesh"), "{plane}");
    }
    // A transistor cannot be a diode, and this one has no junctions.
    let junctions = message(&diode("").replace("numd", "nbjt"));
    assert!(junctions.contains("two junctions"), "{junctions}");
    assert_eq!(problems(&diode("").replace("level=1", "is=1f"))[0].0, "E0604");
}

/// A square of silicon with contacts at its sides.
fn square(element: &str, model: &str, contacts: usize) -> String {
    let electrodes: String = (1..=contacts)
        .map(|number| format!("+ electrode num={number} ix.l={number} ix.h={number} iy.h=1\n"))
        .collect();
    format!(
        "V1 a 0 1\n{element}\n.model m {model}
+ x.mesh loc=0 n=1\n+ x.mesh loc=1 n=5\n+ y.mesh loc=0 n=1\n+ y.mesh loc=1 n=3
+ material num=1 silicon\n+ domain num=1 material=1\n+ doping unif n.type conc=1e16
{electrodes}"
    )
}

#[test]
fn devices_in_two_dimensions_have_their_own_parameters() {
    clean(&square("D1 a 0 m w=2 area=3 m=4 ic=0.1 temp=50", "numd level=2", 2));
    clean(&square("Q1 a a 0 m w=2 ic=0.1,0.2", "nbjt level=2", 3));
    clean(&square("M1 a a 0 0 m l=1u w=2 m=3 ic=1,2,0", "numos", 4));
    // As in ngspice, a level of this type means nothing.
    clean(&square("M1 a a 0 0 m", "numos level=2", 4));
    for (element, model, contacts, code) in [
        ("M1 a a 0 m", "numos", 4, "E0602"),
        ("M1 a a 0 0 m ad=1p", "numos", 4, "E0603"),
        ("D1 a 0 m l=1u", "numd level=2", 2, "E0603"),
        ("Q1 a 0 m", "nbjt level=2", 3, "E0602"),
        ("M1 a a 0 0 m", "numd level=2", 2, "E0607"),
        ("D1 a 0 m", "numd level=2", 1, "E0614"),
        ("D1 a 0 m", "numd level=2", 3, "E0614"),
    ] {
        let found = problems(&square(element, model, contacts));
        assert_eq!(found[0].0, code, "{element} {model}: {found:?}");
    }
}

/// A card about something that is not there changes nothing, which would look like a result.
#[test]
fn cards_without_a_place_in_the_plane_are_remarks() {
    let deck = square("D1 a 0 m", "numd level=2", 2);
    for (card, part) in [
        ("interface dom=7 nei=1 qf=1e-7", "the domains 7 and 1 has no effect"),
        ("interface dom=1 nei=1 qf=1e-7", "the domains 1 and 1 has no effect"),
        ("interface dom=1 nei=2 sn=10", "`sn` of the card"),
        ("method onecarrier", "`onecarrier` of the card"),
        ("contact num=1 workf=5", "`workfunction` of the contact 1 has no effect"),
        ("models surfmob", "`surfmob` has no effect without"),
        ("domain num=2 material=1 x.l=3 x.h=4", "the domain 2 covers no part"),
        ("options defl=1u", "`defl` has no effect without `defa`"),
        ("options defa=1p defw=1u", "no effect beside `defw`"),
    ] {
        let found = compile(&format!("{deck}+ {card}\n")).diagnostics;
        assert_eq!(found.len(), 1, "{card}: {found:?}");
        assert!(found[0].message.contains(part), "{card}: {}", found[0].message);
    }
    clean(&format!("{deck}+ method ^onecarrier\n"));
    let deck = format!("{deck}+ models srh surfmob\n+ interface dom=1 layer.width=0\n");
    let found = compile(&deck).diagnostics;
    assert!(found[0].message.contains("`layer.width` of an interface"), "{found:?}");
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
