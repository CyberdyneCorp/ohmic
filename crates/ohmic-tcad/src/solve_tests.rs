use super::*;
use crate::card::Card;
use crate::description::Description;

/// A device from its cards. The area is 1 cm2.
fn device(cards: &[&str]) -> Structure {
    let cards: Vec<&str> = ["options defa=1e-4", "domain num=1 material=1"]
        .into_iter()
        .chain(cards.iter().copied())
        .collect();
    for card in &cards {
        Card::parse(card).unwrap();
    }
    let (description, remarks) = Description::read(cards.into_iter()).unwrap();
    assert_eq!(remarks, []);
    Structure::new(&description, 300.15, 300.15)
}

const DIODE: [&str; 6] = [
    "x.mesh loc=0 n=1",
    "x.mesh loc=1.3 n=201",
    "material num=1 silicon",
    "doping gauss p.type conc=1e20 x.l=0 x.h=0 char.l=0.1",
    "doping unif n.type conc=1e16 x.l=0 x.h=1.3",
    "doping gauss n.type conc=5e19 x.l=1.3 x.h=1.3 char.l=0.1",
];

#[test]
fn explore() {
    for models in [
        "bgn concmob",
        "bgn fieldmob",
        "concmob fieldmob",
        "bgn concmob fieldmob",
        "bgn srh aval",
        "bgn aval srh auger conctau concmob fieldmob",
    ] {
        let mut cards = DIODE.to_vec();
        let m = format!("models {models}");
        cards.push(&m);
        let device = device(&cards);
        let zero = device.equilibrium().unwrap();
        let edge = device.emptiest_edge(&zero);
        print!("[{models}]");
        for v in [-30.0, -20.0, 0.6, 0.8, 1.0, 1.5] {
            let bias = device.bias(&zero, v, 20);
            if bias.voltage == v {
                print!(" {:.6e}", 1e-6 * device.total(edge, &bias.points).current);
            } else {
                print!(" reached {}", bias.voltage);
            }
        }
        println!();
    }
}
