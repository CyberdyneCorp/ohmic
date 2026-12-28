//! Input that a model does not support must be refused by name.

use ohmic_device::{ElementKind, ParamValue, Waveform};

use crate::circuit::Circuit;
use crate::deck::Deck;

fn refusal(deck: Deck) -> String {
    match Circuit::from_deck(deck, Default::default()) {
        Ok(_) => panic!("the circuit was accepted"),
        Err(error) => error.to_string(),
    }
}

/// Element, deck, and what the message must mention.
const REFUSED: &[(&str, &str, &str)] = &[
    ("r1", "r1 a 0", "missing"),
    ("r1", "r1 a 0 1k foo=1", "foo"),
    ("r1", "r1 a 0 1k ac=0", "ac"),
    ("r1", "r1 a 0 1k m=0", "m"),
    ("r1", "r1 a 0 1k temp=10 dtemp=5", "dtemp"),
    ("r1", "r1 a 0 rm\n.model rm r tc1=1m", "resistance"),
    ("r1", "r1 a 0 rm l=1u\n.model rm r rsh=10 short=1u", "length"),
    ("r1", "r1 a 0 1k rm\n.model rm r bar=1", "bar"),
    ("r1", "r1 a 0 1k rm\n.model rm c", "`r`"),
    ("c1", "c1 a 0 cm\n.model cm c cj=1", "`l`"),
    ("c1", "c1 a 0 1n foo=1", "foo"),
    ("l1", "l1 a 0 1n foo=1", "foo"),
    ("e1", "e1 a 0 b 0 2 m=2", "m"),
    ("s1", "s1 a 0 b 0", "model"),
    ("s1", "s1 a 0 b 0 sm\n.model sm csw", "csw"),
    ("s1", "s1 a 0 b 0 sm on off\n.model sm sw", "off"),
    ("s1", "s1 a 0 b 0 sm\n.model sm sw ron=0", "ron"),
    ("d1", "d1 a 0", "model"),
    ("d1", "d1 a 0 dm\n.model dm d level=2", "level"),
    ("d1", "d1 a 0 dm\n.model dm d foo=3", "foo"),
    ("d1", "d1 a 0 dm thermal=1\n.model dm d rth0=3", "thermal"),
    ("d1", "d1 a 0 dm\n.model dm d m=1", "m"),
    ("d1", "d1 a 0 dm\n.model dm d is=0", "is"),
    ("d1", "d1 a 0 dm\n.model dm d level=3 lm=1u wm=1u", "lm"),
    ("d1", "d1 a 0 dm foo=3\n.model dm d", "foo"),
    ("d1", "d1 a 0 dm temp=2000\n.model dm d", "potential"),
    ("q1", "q1 a b 0 qm\n.model qm d", "npn"),
    ("q1", "q1 a b 0 qm\n.model qm npn level=2", "use 1, 4 or 9 for VBIC, or 8 for HICUM"),
    ("q1", "q1 a b 0 qm\n.model qm npn level=4 bf=100", "bf"),
    ("q1", "q1 a b 0 qm\n.model qm npn level=4 vrt=2", "vrt"),
    ("q1", "q1 a b 0 qm\n.model qm npn level=4 wbe=2", "wbe"),
    ("q1", "q1 a b 0 qm areab=2\n.model qm npn level=4", "areab"),
    ("q1", "q1 a b 0 qm temp=-280\n.model qm npn level=4", "temperature"),
    ("q1", "q1 a b 0 s t qm\n.model qm npn", "terminals"),
    ("q1", "q1 a b 0 qm\n.model qm npn quasimod=2", "quasimod"),
    ("q1", "q1 a b 0 qm\n.model qm npn rco=1 vo=0", "vo"),
    ("d1", "d1 a 0 dm temp=127\n.model dm d ikf=1 tikf=-1", "tikf"),
    ("q1", "q1 a b 0 qm\n.model qm npn ibe=1e-15", "ibc"),
    ("q1", "q1 a b 0 qm\n.model qm npn subs=2", "subs"),
    ("q1", "q1 a b 0 qm\n.model qm npn xcjc=2", "xcjc"),
    ("q1", "q1 a b 0 qm foo=1\n.model qm npn", "foo"),
    ("j1", "j1 a b 0 jm\n.model jm njf level=3", "1, 2"),
    ("j1", "j1 a b 0 jm\n.model jm njf level=2 b=0.5", "b"),
    ("j1", "j1 a b 0 jm\n.model jm njf level=2 q=0.5", "`q` must be at least 1"),
    ("j1", "j1 a b 0 jm\n.model jm njf level=2 vto=1.5", "vbi - vto"),
    ("j1", "j1 a b 0 jm\n.model jm njf foo=2", "foo"),
    ("j1", "j1 a b 0 jm foo=1\n.model jm njf", "foo"),
    ("z1", "z1 a b 0 zm\n.model zm nmf level=7", "level"),
    ("z1", "z1 a b 0 zm\n.model zm nhfet level=2", "level"),
    ("z1", "z1 a b 0 zm area=2\n.model zm nmf level=2", "area"),
    ("z1", "z1 a b 0 zm l=0\n.model zm nmf level=2", "l"),
    ("z1", "z1 a b 0 zm\n.model zm nmf level=2 foo=1", "foo"),
    ("z1", "z1 a b 0 zm\n.model zm nmf level=2 d=0", "d"),
    ("z1", "z1 a b 0 zm\n.model zm nmf level=3 m=0.5", "m"),
    ("z1", "z1 a b 0 zm ts=127\n.model zm nmf level=2 rtc1=-0.1", "resistances"),
    ("z1", "z1 a b 0 zm\n.model zm nhfet foo=1", "foo"),
    ("z1", "z1 a b 0 zm\n.model zm nhfet gatemod=2", "gatemod"),
    ("z1", "z1 a b 0 zm\n.model zm nhfet eta2=0 d2=1u", "eta2"),
    ("z1", "z1 a b 0 zm temp=127\n.model zm nhfet level=6 kmu=0.1", "mobility"),
    ("z1", "z1 a b 0 zm\n.model zm nmf pb=0.4", "pb"),
    ("z1", "z1 a b 0 zm\n.model zm nmf alpha=0", "alpha"),
    ("z1", "z1 a b 0 zm\n.model zm njf", "nmf"),
    ("z1", "z1 a b 0 zm temp=50\n.model zm nmf", "temp"),
    ("b1", "b1 a b 0 bm\n.model bm nmf", "gasfet"),
    ("b1", "b1 a b 0 bm\n.model bm gasfet level=6", "1, 2, 3, 4, 5"),
    ("b1", "b1 a b 0 bm\n.model bm gasfet foo=1", "foo"),
    ("b1", "b1 a b 0 bm foo=1\n.model bm gasfet", "foo"),
    ("b1", "b1 a b 0 bm\n.model bm gasfet alpha=0", "alpha"),
    ("b1", "b1 a b 0 bm\n.model bm gasfet level=2 vmax=1", "vmax"),
    ("b1", "b1 a b 0 bm\n.model bm gasfet level=3 q=0.5", "`q` must be at least 1"),
    ("b1", "b1 a b 0 bm\n.model bm gasfet level=5 btrk=-1 dvt=0.2", "btrk"),
    ("b1", "b1 a b 0 bm temp=127\n.model bm gasfet rd=1 trd1=-0.1", "resistance"),
    ("b1", "b1 a b 0 bm temp=127\n.model bm gasfet level=5 cgs=1p cgstce=-0.1", "capacitance"),
    ("z1", "z1 a b 0 zm\n.model zm nigbt agd=2e-5", "agd"),
    ("z1", "z1 a b 0 zm area=0\n.model zm nigbt", "area"),
    ("z1", "z1 a b 0 zm\n.model zm nigbt nb=1e10", "nb"),
    ("z1", "z1 a b 0 zm\n.model zm nigbt tau=1p", "tau"),
    ("z1", "z1 a b 0 zm\n.model zm nigbt kf=0", "kf"),
    ("z1", "z1 a b 0 zm\n.model zm nigbt foo=1", "foo"),
    ("z1", "z1 a b 0 zm foo=1\n.model zm nigbt", "foo"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=7", "4 for BSIM1, 5 for BSIM2, 8 or 49 for BSIM3"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=60", "SOI3"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=68", "HiSIM2"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=73", "HiSIM_HV"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos vth0=0.5", "without `level` is level 1"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos theta=1", "theta"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=2 tox=0", "tox"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=2 neff=0", "neff"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=2 delvto=1", "delvto"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=3 foo=1", "foo"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=6 kp=1", "kp"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=6 kv=0", "kv"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos level=6 nlev=3", "nlev"),
    ("m1", "m1 a b 0 0 mm w=1u\n.model mm nmos level=3 wd=0.5u", "width"),
    ("m1", "m1 a b 0 0 mm\n.model mm nmos tox=10n nsub=1e9", "nsub"),
    ("m1", "m1 a b 0 0 mm l=1u\n.model mm nmos ld=0.5u", "length"),
    ("m1", "m1 a b 0 0 mm foo=1\n.model mm nmos", "foo"),
    ("m1", "m1 a b 0 mm\n.model mm vdmosn foo=1", "foo"),
    ("m1", "m1 a b 0 mm w=1u\n.model mm vdmosn", "w"),
    ("m1", "m1 a b 0 mm thermal\n.model mm vdmosn", "thermal"),
    ("m1", "m1 a b 0 j c mm\n.model mm vdmosn", "thermal"),
    ("m1", "m1 a b 0 0 mm\n.model mm vdmosn", "three nodes"),
    ("m1", "m1 a b 0 mm\n.model mm vdmosn rq=1 vq=2", "rd"),
    ("m1", "m1 a b 0 mm\n.model mm vdmosn rthjc=0", "rthjc"),
    ("m1", "m1 a b 0 mm temp=2000\n.model mm vdmosn", "potential"),
];

#[test]
fn unsupported_input_is_refused_by_name() {
    for (element, deck, mention) in REFUSED {
        let message = refusal(Deck::parse(deck));
        assert!(message.contains(element) && message.contains(mention), "{deck}\n{message}");
    }
}

#[test]
fn wrong_number_of_terminals() {
    for deck in [
        "r1 a 0 1",
        "d1 a 0 dm\n.model dm d",
        "q1 a b 0 qm\n.model qm npn",
        "m1 a b 0 0 mm\n.model mm nmos",
    ] {
        let mut deck = Deck::parse(deck);
        deck.elements[0].terminals.pop();
        assert!(refusal(deck).contains("terminals"));
    }
}

#[test]
fn sources_refuse_bad_waveforms_multipliers_and_models() {
    let mut deck = Deck::parse("v1 a 0 1");
    if let ElementKind::VoltageSource(source) = &mut deck.elements[0].kind {
        source.waveform = Some(Waveform::Pwl { points: vec![], repeat: None, delay: 0.0 });
    }
    assert!(refusal(deck).contains("v1"));
    let mut deck = Deck::parse("i1 a 0 1");
    deck.elements[0].params.set("m", ParamValue::Number(-1.0));
    assert!(refusal(deck).contains("`m`"));
    let mut deck = Deck::parse("d1 a 0 dm\nv1 a 0 1\n.model dm d");
    deck.elements[1].model = deck.elements[0].model.clone();
    assert!(refusal(deck).contains("dm"));
}

#[test]
fn text_where_a_number_belongs() {
    let mut deck = Deck::parse("r1 a 0 1k");
    deck.elements[0].params.set("m", ParamValue::Text("many".into()));
    assert!(refusal(deck).contains("`m`"));
}

#[test]
fn an_inductor_cannot_couple_to_itself() {
    let mut deck = Deck::parse("l1 a 0 1u\nl2 b 0 1u\nk1 l1 l2 0.5");
    if let ElementKind::Coupling { branches, .. } = &mut deck.elements[2].kind {
        branches[1] = branches[0];
    }
    assert!(refusal(deck).contains("k1"));
}

#[test]
fn parameters_without_an_effect_are_warnings_once_for_each_model() {
    let mut deck = Deck::parse(
        "d1 a 0 dm\nd2 a 0 dm\nc1 a 0 1n bv_max=50\nm1 a a 0 0 mm\n\
         .model dm d is=1e-14 rth0=3 bv_max=60\n.model mm nmos vds_max=20 vto=1",
    );
    let mut warnings = Vec::new();
    ohmic_models::build(&deck.elements, &Default::default(), &mut deck.layout, &mut warnings)
        .unwrap();
    let found: Vec<_> = warnings
        .iter()
        .map(|w| (w.instance.as_str(), w.model.as_deref(), w.parameter.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("d1", Some("dm"), "rth0"),
            ("d1", Some("dm"), "bv_max"),
            ("c1", None, "bv_max"),
            ("m1", Some("mm"), "vds_max"),
        ]
    );
    assert!(warnings[1].message.contains("ratings"), "{}", warnings[1].message);
}

/// A card without `level` is one of level 5.
#[test]
fn parameters_of_another_hfet_are_warnings() {
    for (card, expected) in [
        ("a1=0.1 js1d=1 m2s=6", &["a1"][..]),
        ("level=5 gatemod=1 a1=0.1 js1d=1 cf=1f", &["js1d", "cf"]),
        ("knmax=1 rg=1", &["knmax"]),
        ("level=6 cf=1f kappa=1 gatemod=1 rg=1", &["kappa", "gatemod", "rg"]),
    ] {
        let mut deck = Deck::parse(&format!("z1 a a 0 zm\n.model zm nhfet {card}"));
        let mut warnings = Vec::new();
        ohmic_models::build(&deck.elements, &Default::default(), &mut deck.layout, &mut warnings)
            .unwrap();
        let found: Vec<_> = warnings.iter().map(|warning| &*warning.parameter).collect();
        assert_eq!(found, expected, "{card}");
    }
}

/// ngspice does not say that these sizes do nothing.
#[test]
fn sizes_of_a_diode_that_do_not_count_are_warnings() {
    for (level, size, expected) in [
        (1, "w=1u l=1u", &["w", "l"][..]),
        (3, "w=1u", &["w"]),
        (3, "l=1u", &["l"]),
        (3, "w=1u l=1u", &[]),
        (1, "area=2 pj=1", &[]),
    ] {
        let mut deck = Deck::parse(&format!("d1 a 0 dm {size}\n.model dm d level={level}"));
        let mut warnings = Vec::new();
        ohmic_models::build(&deck.elements, &Default::default(), &mut deck.layout, &mut warnings)
            .unwrap();
        let mut found: Vec<_> = warnings.iter().map(|warning| &*warning.parameter).collect();
        found.sort_unstable_by_key(|name| expected.iter().position(|known| known == name));
        assert_eq!(found, expected, "level {level}: {size}");
    }
}
