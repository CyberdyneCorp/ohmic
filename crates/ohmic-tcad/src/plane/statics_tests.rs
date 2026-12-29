use super::*;
use crate::description::{Description, Shape};
use crate::plane::Section;
use crate::solve;
use crate::structure::Structure;

const KELVIN: f64 = 300.15;

/// A device in two dimensions, 1 cm wide.
fn plane(contacts: usize, cards: &[&str]) -> Statics {
    let cards = ["options defw=0.01"].into_iter().chain(cards.iter().copied());
    let (section, remarks) = Section::read(contacts, cards).unwrap();
    assert_eq!(remarks, []);
    Statics::new(Network::new(&section, KELVIN, KELVIN)).unwrap()
}

fn free(currents: f64) -> Limits {
    Limits { iterations: 20, currents: [currents; MOST_CONTACTS] }
}

fn at(device: &Statics, volts: &[f64]) -> Bias {
    let mut wanted = [0.0; MOST_CONTACTS];
    wanted[..volts.len()].copy_from_slice(volts);
    let start = device.equilibrium.clone();
    let (state, is_wanted) =
        device.approach(&mut device.system(), start, wanted, free(f64::INFINITY));
    assert!(is_wanted, "stopped at {:?}", state.volts);
    state
}

#[track_caller]
fn close(value: f64, expected: f64, tolerance: f64) {
    let error = value / expected - 1.0;
    assert!(error.abs() < tolerance, "{value:e} is not {expected:e}: {error:.1e}");
}

/// The diode of the example `diode.cir`, along x or along y.
fn diode_cards(axis: char, models: &str) -> Vec<String> {
    let mut cards = vec![
        format!("{axis}.mesh loc=0 n=1"),
        format!("{axis}.mesh loc=1.3 n=66"),
        "domain num=1 material=1".to_owned(),
        "material num=1 silicon".to_owned(),
        format!("doping gauss p.type conc=1e20 {axis}.l=0 {axis}.h=0 char.l=0.1"),
        format!("doping unif n.type conc=1e16 {axis}.l=0 {axis}.h=1.3"),
        format!("doping gauss n.type conc=5e19 {axis}.l=1.3 {axis}.h=1.3 char.l=0.1"),
    ];
    if !models.is_empty() {
        cards.push(format!("models {models}"));
    }
    cards
}

#[test]
fn what_is_the_same_along_one_axis_has_one_dimension() {
    for models in ["", "bgn srh auger conctau concmob fieldmob aval"] {
        let line = diode_cards('x', models);
        let one = ["options defa=1e-4"].into_iter().chain(line.iter().map(String::as_str));
        let (description, _) = Description::read(Shape::Diode, one).unwrap();
        let one = Structure::new(&description, KELVIN, KELVIN);
        let zero = one.equilibrium().unwrap();
        let edge = one.emptiest_edge(&zero);
        for (axis, other) in [('x', 'y'), ('y', 'x')] {
            let mut cards = diode_cards(axis, models);
            cards.push(format!("{other}.mesh loc=0 n=1"));
            cards.push(format!("{other}.mesh loc=0.7 n=3"));
            cards.push(format!("{other}.mesh loc=2 n=4"));
            cards.push(format!("electrode num=1 {axis}.h=0"));
            cards.push(format!("electrode num=2 {axis}.l=1.3"));
            // One of the two profiles lies along the other axis.
            let cards: Vec<String> = cards
                .into_iter()
                .map(|card| {
                    let is_beside = card.starts_with("doping gauss");
                    if is_beside { format!("{card} lat.unif {axis}.axis") } else { card }
                })
                .collect();
            let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
            let two = plane(2, &cards);
            for voltage in [-5.0, 0.4, 0.7, 1.0] {
                let limits = solve::Limits { iterations: 20, currents: [f64::INFINITY; 3], edge };
                let line = one.bias(&zero, [voltage, 0.0, 0.0], limits);
                let expected = one.flow(&line, edge).total.current * 2e-4;
                let state = at(&two, &[voltage]);
                let current = two.currents(&state.points)[0];
                close(current, expected, 1e-7);
            }
        }
    }
}

/// Times of the solver. Run it with `--release --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_step_costs() {
    for [columns, rows] in [[25, 20], [40, 25], [60, 50], [100, 60]] {
        let cards = [
            "x.mesh loc=0 n=1".to_owned(),
            format!("x.mesh loc=3 n={columns}"),
            "y.mesh loc=0 n=1".to_owned(),
            format!("y.mesh loc=2 n={rows}"),
            "domain num=1 material=1".to_owned(),
            "material num=1 silicon".to_owned(),
            "electrode num=1 x.l=0 x.h=1 y.l=0 y.h=0".to_owned(),
            "electrode num=2 y.l=2 y.h=2".to_owned(),
            "doping unif n.type conc=1e16".to_owned(),
            "doping gauss p.type conc=1e19 y.l=0 y.h=0 x.l=0 x.h=1 char.l=0.2 ratio=0.7".to_owned(),
            "models bgn srh auger conctau concmob fieldmob".to_owned(),
        ];
        let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
        let start = std::time::Instant::now();
        let device = plane(2, &cards);
        let prepared = start.elapsed();
        let state = at(&device, &[0.7]);
        let solved = start.elapsed() - prepared;
        let mut system = device.system();
        let start = std::time::Instant::now();
        let count = 10;
        for _ in 0..count {
            let mut right = system.factor(&device.network, &state.points).unwrap();
            assert!(system.solve_missing(&mut right));
        }
        let step = start.elapsed() / count;
        println!(
            "{} nodes: equilibrium {prepared:?}, to 0.7 V {solved:?}, step {step:?}, {} of {} \
             entries",
            columns * rows,
            system.factor_entries(),
            system.entries.len(),
        );
    }
}
