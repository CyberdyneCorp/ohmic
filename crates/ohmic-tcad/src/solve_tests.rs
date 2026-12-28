use super::*;
use crate::card::Card;
use crate::description::{Description, Shape};

/// A device from its cards. The area is 1 cm2.
fn device(cards: &[&str]) -> Structure {
    let cards: Vec<&str> = ["options defa=1e-4", "domain num=1 material=1"]
        .into_iter()
        .chain(cards.iter().copied())
        .collect();
    for card in &cards {
        Card::parse(card).unwrap();
    }
    let (description, remarks) = Description::read(Shape::Diode, cards.into_iter()).unwrap();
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

/// The diode of the example `diode.cir` with some models.
fn diode(models: &str) -> Structure {
    let models = format!("models {models}");
    let mut cards = DIODE.to_vec();
    if models != "models " {
        cards.push(&models);
    }
    device(&cards)
}

/// A step junction with the p side to the left, in 1/cm3 and micrometres.
fn step_junction(doping: [f64; 2], places: [f64; 2], more: &[&str]) -> Structure {
    step_junction_of("silicon", doping, places, more)
}

fn step_junction_of(
    material: &str,
    [left, right]: [f64; 2],
    [middle, end]: [f64; 2],
    more: &[&str],
) -> Structure {
    let mesh = [
        "x.mesh loc=0 n=1".to_owned(),
        format!("x.mesh loc={middle} n=401"),
        format!("x.mesh loc={end} n=1201"),
        format!("doping unif p.type conc={left:e} x.l=0 x.h={middle}"),
        format!("doping unif n.type conc={right:e} x.l={middle} x.h={end}"),
        format!("material num=1 {material}"),
    ];
    let cards: Vec<&str> = mesh.iter().map(String::as_str).chain(more.iter().copied()).collect();
    device(&cards)
}

fn at(device: &Structure, voltage: f64) -> Vec<Point> {
    let zero = device.equilibrium().unwrap();
    let limits =
        Limits { iterations: 20, currents: [f64::INFINITY; 3], edge: device.emptiest_edge(&zero) };
    let bias = device.bias(&zero, [voltage, 0.0, 0.0], limits);
    assert_eq!(bias.volts[FIRST], voltage);
    bias.points
}

/// Current in A/cm2 and small-signal conductance and capacitance, per cm2.
fn answer(device: &Structure, points: &[Point]) -> [f64; 3] {
    let edge = device.emptiest_edge(&device.equilibrium().unwrap());
    let state = Bias { points: points.to_vec(), volts: [0.0; 3] };
    let flow = device.flow(&state, edge);
    let [still, moving] = device.response(&state, [1.0, 0.0, 0.0]).unwrap();
    [flow.total.current, flow.changes(&still), flow.changes(&moving) + flow.displaces(&still)]
}

#[track_caller]
fn close(value: f64, expected: f64, tolerance: f64) {
    let error = value / expected - 1.0;
    assert!(error.abs() < tolerance, "{value:e} is not {expected:e}: {error:.1e}");
}

const CHARGE: f64 = 1.602_176_634e-19;
const PERMITTIVITY: f64 = 1.035_9e-12;
/// Of silicon at 27 degrees, in 1/cm3.
const INTRINSIC: f64 = 1.1376e10;
const VOLTS: f64 = 0.025_865;
const ALL: &str = "bgn aval srh auger conctau concmob fieldmob";

#[test]
fn a_step_junction_has_its_built_in_voltage_and_depletion_layer() {
    let doping: [f64; 2] = [1e17, 1e16];
    let device = step_junction(doping, [0.5, 2.0], &[]);
    let built_in = VOLTS * (doping[0] * doping[1] / INTRINSIC.powi(2)).ln();
    let zero = device.equilibrium().unwrap();
    close(zero[zero.len() - 1][POTENTIAL] - zero[0][POTENTIAL], built_in, 1e-4);
    // The depletion approximation, with the correction of 2 kT/q for the tails.
    let widths = 1.0 / doping[0] + 1.0 / doping[1];
    for voltage in [-1.0, -5.0] {
        let barrier = built_in - voltage - 2.0 * VOLTS;
        let width = (2.0 * PERMITTIVITY / CHARGE * widths * barrier).sqrt();
        let points = at(&device, voltage);
        let [_, _, capacitance] = answer(&device, &points);
        close(capacitance, PERMITTIVITY / width, 5e-3);
        let field = (0..device.len() - 1)
            .map(|edge| -device.total(edge, &points).charge / PERMITTIVITY)
            .fold(0.0, f64::max);
        close(field, 2.0 * barrier / width, 5e-3);
    }
}

#[test]
fn a_short_diode_has_the_ideal_current() {
    // The mobilities without any model, and all carriers recombine at the contacts.
    let diffusion = [1340.0 * VOLTS, 500.0 * VOLTS];
    let doping = [1e17, 1e16];
    let device = step_junction(doping, [2.0, 6.0], &[]);
    let voltage = 0.4;
    let points = at(&device, voltage);
    let built_in = VOLTS * (doping[0] * doping[1] / INTRINSIC.powi(2)).ln();
    let widths = 1.0 / doping[0] + 1.0 / doping[1];
    let depleted =
        (2.0 * PERMITTIVITY / CHARGE * (built_in - voltage - 2.0 * VOLTS) / widths).sqrt();
    let electrons = diffusion[0] / (doping[0] * (2e-4 - depleted / doping[0]));
    let holes = diffusion[1] / (doping[1] * (4e-4 - depleted / doping[1]));
    let saturation = CHARGE * INTRINSIC.powi(2) * (electrons + holes);
    let [current, conductance, _] = answer(&device, &points);
    close(current, saturation * ((voltage / VOLTS).exp() - 1.0), 2e-2);
    close(conductance, current / VOLTS, 1e-2);
}

#[test]
fn holes_decay_with_their_diffusion_length_in_a_long_diode() {
    let time = 1e-8;
    let material = "silicon tn=1e-8 tp=1e-8";
    let device = step_junction_of(material, [1e18, 1e16], [1.0, 60.0], &["models srh"]);
    let points = at(&device, 0.4);
    let zero = device.equilibrium().unwrap();
    let length = (500.0 * VOLTS * time).sqrt() * 1e4;
    let excess = |place: f64| {
        let node = device.closest(place * 1e-4);
        (points[node][HOLES] - zero[node][HOLES]).ln() + device.place(node) * 1e4 / length
    };
    // A straight line in the logarithm, far from the junction and from the contact.
    let error = excess(5.0) - excess(20.0);
    assert!(error.abs() < 0.01, "{error}");
}

#[test]
fn a_resistor_follows_from_doping_and_mobility() {
    let device = device(&[
        "x.mesh loc=0 n=1",
        "x.mesh loc=10 n=101",
        "material num=1 silicon",
        "doping unif n.type conc=1e16",
    ]);
    for voltage in [-0.5, 0.01, 1.0] {
        let [current, conductance, _] = answer(&device, &at(&device, voltage));
        let expected = CHARGE * 1e16 * 1340.0 / 10e-4;
        close(conductance, expected, 1e-4);
        close(current, expected * voltage, 1e-4);
    }
}

#[test]
fn the_error_falls_with_the_square_of_the_mesh() {
    let current = |nodes: u32| {
        let mesh = format!("x.mesh loc=1.3 n={nodes}");
        let mut cards = DIODE.to_vec();
        cards[1] = &mesh;
        let device = device(&cards);
        answer(&device, &at(&device, 0.6))[0]
    };
    let found = [101, 201, 401, 801].map(current);
    let changes = [0, 1, 2].map(|at| found[at + 1] - found[at]);
    for (coarse, fine) in [(changes[0], changes[1]), (changes[1], changes[2])] {
        close(coarse / fine, 4.0, 0.1);
    }
}

#[test]
fn the_same_current_flows_through_every_edge() {
    let device = diode(ALL);
    for voltage in [-5.0, 0.6, 1.0] {
        let points = at(&device, voltage);
        let currents: Vec<f64> =
            (0..device.len() - 1).map(|edge| device.total(edge, &points).current).collect();
        let expected = answer(&device, &points)[0];
        // Drift and diffusion of the many carriers near the contacts cancel up to rounding.
        for current in currents {
            assert!((current - expected).abs() < 1e-6 * expected.abs() + 1e-5, "{current:e}");
        }
    }
}

#[test]
fn slopes_match_differences() {
    for (models, field) in [("", ""), (ALL, "ct"), (ALL, "sg"), (ALL, "ga")] {
        let models = format!("models srh {models}");
        let mobility = format!("mobility material=1 fieldmodel={field}");
        let mut cards = DIODE.to_vec();
        cards.push(&models);
        if !field.is_empty() {
            cards.push(&mobility);
        }
        let device = device(&cards);
        for voltage in [-8.0, 0.7] {
            // At rest some currents are zero but for rounding, and the size of a current or a
            // field has no derivative there. So everything is moved.
            let mut points = at(&device, voltage);
            for (at, point) in (0..).map(f64::from).zip(&mut points) {
                point[POTENTIAL] += 0.01 * (1.3 * at).sin();
                point[ELECTRONS] *= 1.0 + 0.3 * (1.7 * at).sin();
                point[HOLES] *= 1.0 + 0.3 * (2.1 * at).sin();
            }
            check_slopes(&device, &points);
        }
    }
}

/// Moves each unknown a little. Rounding is judged by the largest term of an equation.
fn check_slopes(device: &Structure, points: &[Point]) {
    let rows = device.rows(points, 0.0);
    for node in (1..points.len() - 1).step_by(7) {
        for unknown in 0..3 {
            let step = if unknown == POTENTIAL { 1e-7 } else { 1e-5 * points[node][unknown] };
            let moved = |step: f64| {
                let mut points = points.to_vec();
                points[node][unknown] += step;
                device.rows(&points, 0.0)
            };
            let (above, below) = (moved(step), moved(-step));
            // The equations of the node and of its neighbours. The first row is for node 1.
            for at in (node.saturating_sub(2)..=node).filter(|at| *at < rows.len()) {
                let (row, block) = (&rows[at], node - at);
                for equation in 0..3 {
                    let difference =
                        (above[at].value[equation] - below[at].value[equation]) / (2.0 * step);
                    let slope = row.slopes[block][equation][unknown];
                    let terms = (0..3)
                        .flat_map(|block| (0..3).map(move |unknown| (block, unknown)))
                        .map(|(block, unknown)| {
                            let size = if unknown == POTENTIAL {
                                1.0
                            } else {
                                points[at + block][unknown]
                            };
                            (row.slopes[block][equation][unknown] * size).abs()
                        })
                        .fold(0.0, f64::max);
                    let allowed = 1e-4 * slope.abs() + 1e-14 * terms / step;
                    assert!(
                        (difference - slope).abs() <= allowed,
                        "node {node}, equation {equation}, unknown {unknown}: {slope:e} is not \
                         {difference:e}"
                    );
                }
            }
        }
    }
}

/// At breakdown the current grows by many decades over a fraction of a millivolt, and no
/// voltage is much higher. ngspice finds nothing there.
#[test]
fn the_avalanche_breaks_down() {
    let device = diode("srh aval");
    let zero = device.equilibrium().unwrap();
    let edge = device.emptiest_edge(&zero);
    let volts = [-40.0, 0.0, 0.0];
    let reach = |current| {
        device.bias(&zero, volts, Limits { iterations: 20, currents: [current; 3], edge })
    };
    let (low, high) = (reach(1e-2), reach(1e2));
    close(high.volts[FIRST], low.volts[FIRST], 1e-4);
    close(high.volts[FIRST], -29.01, 1e-3);
    let [low, high] = [&low, &high].map(|state| device.total(edge, &state.points).current);
    assert!((-1e-2..-1e-3).contains(&low) && (-1e2..-1e1).contains(&high), "{low:e} {high:e}");
}

/// Currents in A of an area of 100 um2, from ngspice 47.
#[test]
#[rustfmt::skip]
fn currents_are_those_of_ngspice() {
    let voltages = [-20.0, -5.0, -1.0, 0.6, 0.8, 1.0, 1.5];
    let table = [
        ("", [-1.420539e-18, -1.417834e-18, -1.416939e-18, 1.682342e-8, 3.811905e-5, 6.136384e-2, 5.125891e1]),
        ("fieldmob", [-1.289767e-18, -1.288100e-18, -1.287547e-18, 1.528977e-8, 3.467586e-5, 5.767495e-2, 5.003994e1]),
        ("concmob", [-2.219717e-19, -2.218029e-19, -2.217579e-19, 2.633970e-9, 5.997289e-6, 1.187080e-2, 2.278097e1]),
        ("bgn", [-9.550962e-17, -9.234127e-17, -9.071008e-17, 1.051285e-6, 1.708839e-3, 1.703687e-1, 5.070819]),
        ("srh auger", [-3.668332e-15, -2.774229e-15, -1.012703e-15, 1.702138e-8, 3.816834e-5, 6.143080e-2, 4.651064e1]),
        ("srh aval", [-4.564678e-15, -2.774350e-15, -1.012703e-15, 1.700879e-8, 3.813939e-5, 6.136449e-2, 5.125877e1]),
        (ALL, [-5.670451e-15, -3.131897e-15, -1.139049e-15, 1.135884e-7, 2.469146e-4, 1.153385e-1, 4.731980]),
    ];
    for (models, expected) in table {
        let device = diode(models);
        for (voltage, expected) in voltages.into_iter().zip(expected) {
            let [current, ..] = answer(&device, &at(&device, voltage));
            close(current * 1e-6, expected, 3e-3);
        }
    }
}

/// A metal on 0.5 um of an insulator on silicon. Potentials of ngspice 47 where the silicon and
/// the insulator end and between them, with the voltage of the silicon against the metal.
#[test]
fn an_insulator_takes_its_part_of_the_voltage() {
    for (insulator, voltage, expected) in [
        ("oxide", 0.0, [-0.335_076, -0.165_471, 0.512_949]),
        ("oxide", -1.0, [-0.294_526, 0.066_968_7, 1.512_95]),
        ("nitride", 1.0, [-0.358_018, -0.383_825, -0.487_051]),
    ] {
        let insulator = format!("material num=2 {insulator}");
        let cards = [
            "options defa=1e-4",
            "x.mesh loc=0 n=1",
            "x.mesh loc=1 n=11",
            "domain num=1 material=1 x.l=0 x.h=0.5",
            "domain num=2 material=2 x.l=0.5 x.h=1",
            "material num=1 silicon",
            &insulator,
            "doping unif p.type conc=1e16 x.l=0 x.h=1",
        ];
        let (description, _) = Description::read(Shape::Diode, cards.into_iter()).unwrap();
        let points = at(&Structure::new(&description, 300.15, 300.15), voltage);
        for (node, expected) in [5, 6, 10].into_iter().zip(expected) {
            // There the silicon is grounded.
            let found = points[node][POTENTIAL] - voltage;
            assert!((found - expected).abs() < 2e-4, "{voltage} {node}: {found} {expected}");
        }
    }
}

/// Unlike in ngspice, whose fluxes leave out that the bands differ.
#[test]
fn different_semiconductors_carry_no_current_at_rest() {
    let cards = [
        "options defa=1e-4",
        "x.mesh loc=0 n=1",
        "x.mesh loc=1 n=101",
        "domain num=1 material=1 x.l=0 x.h=0.5",
        "domain num=2 material=2 x.l=0.5 x.h=1",
        "material num=1 silicon",
        "material num=2 gaas",
        "doping unif n.type conc=1e16 x.l=0 x.h=1",
    ];
    let (description, _) = Description::read(Shape::Diode, cards.into_iter()).unwrap();
    let device = Structure::new(&description, 300.15, 300.15);
    let current = |voltage| answer(&device, &at(&device, voltage))[0];
    assert!(current(0.0).abs() < 1e-8 * current(0.1).abs(), "{} {}", current(0.0), current(0.1));
    assert!(current(0.1) > 0.0 && current(-0.1) < 0.0);
}
