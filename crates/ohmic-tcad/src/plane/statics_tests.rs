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
    let (state, end) = device.approach(&mut device.system(), start, wanted, free(f64::INFINITY));
    assert_eq!(end, End::Wanted, "stopped at {:?}", state.volts);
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

/// A transistor below an oxide, with everything that equations can have: two materials, a void,
/// charge and traps at an interface, and every effect.
fn mixed(models: &str) -> Statics {
    let models = format!("models {models}");
    let cards = [
        "x.mesh loc=0 n=1",
        "x.mesh loc=2 n=11",
        "y.mesh loc=-0.05 n=1",
        "y.mesh loc=0 n=3",
        "y.mesh loc=0.3 n=9",
        "y.mesh loc=1 n=13",
        "domain num=1 material=1 y.l=0",
        "domain num=2 material=2 y.h=0 x.l=0.6 x.h=1.4",
        "material num=1 silicon",
        "material num=2 oxide",
        "interface dom=1 nei=2 qf=2e-8 sn=1e3 sp=2e3 layer.width=0.1",
        "electrode num=1 x.h=0.4 y.l=0 y.h=0",
        "electrode num=2 x.l=0.6 x.h=1.4 y.h=-0.05",
        "electrode num=3 x.l=1.6 y.l=0 y.h=0",
        "electrode num=4 y.l=1",
        "contact num=2 workf=4.25",
        "doping unif p.type conc=5e16",
        "doping gauss n.type conc=1e19 x.h=0.5 y.l=0 y.h=0 char.l=0.08 ratio=0.8",
        "doping gauss n.type conc=1e19 x.l=1.5 y.l=0 y.h=0 char.l=0.08 ratio=0.8",
        &models,
    ];
    plane(4, &cards)
}

const EVERYTHING: &str = "bgn srh auger conctau concmob fieldmob aval surfmob transmob";

#[test]
fn derivatives_are_those_of_the_equations() {
    let device = mixed(EVERYTHING);
    let network = &device.network;
    let state = at(&device, &[1.0, 1.5, 0.0, -0.5]);
    let found = network.equations(&state.points);
    // Of every equation the largest derivative tells what an error means.
    let mut scale = vec![[0.0_f64; 3]; network.len()];
    let entries = network.entries();
    let step_of = |(node, unknown): (usize, usize)| match unknown {
        POTENTIAL => 1e-5,
        _ => 1e-4 * state.points[node][unknown],
    };
    for entry in &entries {
        let (row, equation) = entry.equation;
        let size = (found.slope(network, entry) * step_of(entry.unknown)).abs();
        scale[row][equation] = scale[row][equation].max(size);
    }
    // A potential may change a current by the step along an edge and by the field across it. The
    // slopes are sorted by the unknown, since each step needs all equations once more.
    let mut slopes = std::collections::BTreeMap::new();
    for entry in &entries {
        let rows: &mut std::collections::BTreeMap<_, _> = slopes.entry(entry.unknown).or_default();
        *rows.entry(entry.equation).or_insert(0.0) += found.slope(network, entry);
    }
    for (&(node, unknown), rows) in &slopes {
        // Where almost no current flows its direction changes fast, and with it the avalanche.
        // Only short steps show the derivative there, but elsewhere they have rounding errors.
        let steps = [1.0, 1e-1, 1e-2, 1e-3].map(|factor| {
            let step = factor * step_of((node, unknown));
            let sides = [1.0, -1.0].map(|way| {
                let mut points = state.points.clone();
                points[node][unknown] += way * step;
                network.equations(&points).values
            });
            (factor, step, sides)
        });
        for (&(row, equation), &slope) in rows {
            let here = found.values[row][equation];
            let error_of = |(factor, step, [more, less]): &(f64, f64, [Vec<Point>; 2])| {
                // The avalanche begins with a kink, where one side has to do.
                let sides = [more[row][equation] - here, here - less[row][equation]];
                [sides[0], sides[1], f64::midpoint(sides[0], sides[1])]
                    .map(|change| (change - slope * step).abs() / factor)
                    .into_iter()
                    .fold(f64::INFINITY, f64::min)
            };
            let error = steps.iter().map(error_of).fold(f64::INFINITY, f64::min);
            // Where holes come from the avalanche of electrons, they inherit the rounding errors.
            let rounding = 1e-10 * scale[row][ELECTRONS].max(scale[row][HOLES]);
            assert!(
                error <= 1e-4 * scale[row][equation] + rounding,
                "{row} {equation} by {node} {unknown} at {:?}: {slope:e} is wrong by {error:e} of {:e}",
                state.points[node],
                scale[row][equation]
            );
        }
    }
}

#[test]
fn currents_follow_the_voltages_as_the_answer_says() {
    let device = mixed(EVERYTHING);
    let volts = [1.0, 1.5, 0.0, -0.5];
    let state = at(&device, &volts);
    let answer = device.answer(&mut device.system(), &state).unwrap();
    for contact in 0..4 {
        let moved = |way: f64| {
            let mut volts = volts;
            volts[contact] += way * 1e-4;
            device.currents(&at(&device, &volts).points)
        };
        let (more, less) = (moved(1.0), moved(-1.0));
        for row in 0..4 {
            let slope = (more[row] - less[row]) / 2e-4;
            let found = answer.conductances[row][contact];
            let largest = largest(&answer.conductances[0]);
            assert!((slope - found).abs() < 1e-5 * largest, "{row} {contact}: {slope:e} {found:e}");
        }
    }
}

/// The field of the gate is above 1e5 V/cm in the channel, but across the current. Carriers that
/// fall through 10 mV make no pairs, and those that fall through 6 V do.
#[test]
fn a_field_across_a_current_makes_no_pairs() {
    let device = mosfet_with(3.0, &["models srh avalanche"]);
    let currents = |drain: f64| device.currents(&at(&device, &[drain, 5.0, 0.0, 0.0]).points);
    let [drain, _, _, bulk] = currents(0.01);
    assert!(drain > 1e-2 && bulk.abs() < 1e-9 * drain, "{drain:e} {bulk:e}");
    let [drain, _, _, bulk] = currents(6.0);
    assert!(bulk < -1e-6 * drain, "{drain:e} {bulk:e}");
}

#[test]
fn every_line_around_a_contact_has_its_current() {
    let device = mixed(EVERYTHING);
    let state = at(&device, &[1.0, 1.5, 0.0, -0.5]);
    let currents = device.currents(&state.points);
    let mut direct = [0.0; 4];
    for (index, edge) in device.network.edges.iter().enumerate() {
        let current = device.network.total(index, &state.points).current;
        for (end, sign) in edge.ends.into_iter().zip([1.0, -1.0]) {
            if let Some(contact) = device.network.contact_of[end] {
                direct[contact] += sign * current;
            }
        }
    }
    for (current, direct) in currents.iter().zip(direct) {
        assert!((current - direct).abs() < 1e-9 * currents[0].abs(), "{currents:?} {direct:?}");
    }
    assert_eq!(currents[1], 0.0, "an insulator carries no current");
}

#[test]
fn the_capacitance_of_an_oxide_is_that_of_a_plate() {
    let cards = [
        "x.mesh loc=0 n=1",
        "x.mesh loc=2 n=4",
        "y.mesh loc=0 n=1",
        "y.mesh loc=0.1 n=5",
        "domain num=1 material=1",
        "material num=1 oxide",
        "electrode num=1 y.h=0",
        "electrode num=2 y.l=0.1",
    ];
    let device = plane(2, &cards);
    let state = at(&device, &[1.0]);
    let mut system = device.system();
    let answer = device.answer(&mut system, &state).unwrap();
    let found = device.capacitances(&mut system, &state, &answer).unwrap();
    close(found[0][0], 3.9 * 8.854e-14 * 2.0 / 0.1, 2e-3);
    close(found[1][0], -found[0][0], 1e-12);
}

/// A capacitor of metal, 20 nm of oxide and p-silicon.
fn capacitor(more: &str) -> Statics {
    let cards = [
        "x.mesh loc=0 n=1",
        "x.mesh loc=1 n=2",
        "y.mesh loc=-0.02 n=1",
        "y.mesh loc=0 n=3",
        "y.mesh w=0.3 h.s=0.00005 r=1.1",
        "y.mesh w=1.7 n=30",
        "domain num=1 material=1 y.h=0",
        "domain num=2 material=2 y.l=0",
        "material num=1 oxide",
        "material num=2 silicon",
        "electrode num=1 y.h=-0.02",
        "electrode num=2 y.l=2",
        "doping unif p.type conc=1e16",
        "models srh",
        more,
    ];
    plane(2, &cards)
}

/// R. H. Kingston and S. F. Neustadter, J. Appl. Phys. 26, 718 (1955).
#[test]
fn a_capacitor_on_silicon_has_the_charge_of_the_exact_solution() {
    let device = capacitor("title");
    let network = &device.network;
    let volts = network.thermal_voltage;
    let row = |at: usize| 2 * at;
    let (surface, bulk) = (row(2), network.len() - 1);
    let known = device.equilibrium.points[bulk];
    let permittivity = 11.7 * 8.854e-14;
    for gate in [-3.0, -0.5, 0.5, 1.5, 4.0] {
        let state = at(&device, &[gate]);
        let bend = (state.points[surface][POTENTIAL] - known[POTENTIAL]) / volts;
        let [holes, electrons] = [HOLES, ELECTRONS].map(|carrier| known[carrier] * 1e16);
        let sum = holes * ((-bend).exp() + bend - 1.0) + electrons * (bend.exp() - bend - 1.0);
        let field = bend.signum() * (2.0 * 1.602_18e-19 * volts / permittivity * sum).sqrt();
        // The charge of a plate 1 um wide.
        let edge = |(at, edge): (usize, &crate::plane::network::Edge)| {
            (edge.ends == [0, row(1)] || edge.ends == [1, row(1) + 1])
                .then(|| network.total(at, &state.points).charge)
        };
        let charge: f64 = network.edges.iter().enumerate().filter_map(edge).sum();
        close(charge, permittivity * field * 1e-4, 3e-3);
    }
}

#[test]
fn a_charge_at_an_interface_and_a_work_function_move_the_voltage_of_a_gate() {
    let plain = capacitor("title");
    let oxide = 3.9 * 8.854e-14 / 2e-6;
    let surface = |device: &Statics, volts: f64| at(device, &[volts]).points[4][POTENTIAL];
    for (card, shift) in
        [("interface dom=2 nei=1 qf=5e-8", -5e-8 / oxide), ("contact num=1 workf=4.5", 0.4)]
    {
        let device = capacitor(card);
        for volts in [-1.0, 1.0, 3.0] {
            let error = surface(&device, volts + shift) - surface(&plain, volts);
            assert!(error.abs() < 3e-4, "{card}: {error:e}");
        }
    }
}

#[test]
fn a_finer_mesh_brings_the_result_closer_with_order_two() {
    let current = |steps: usize| {
        let cards = [
            "x.mesh loc=0 n=0".to_owned(),
            format!("x.mesh loc=1 n={}", 4 * steps),
            "y.mesh loc=0 n=0".to_owned(),
            format!("y.mesh loc=1 n={}", 5 * steps),
            "domain num=1 material=1".to_owned(),
            "material num=1 silicon".to_owned(),
            "electrode num=1 y.h=0".to_owned(),
            "electrode num=2 y.l=1".to_owned(),
            "doping gauss n.type conc=2e17 x.l=0.3 x.h=0.3 y.l=0.4 y.h=0.4 char.l=0.4".to_owned(),
            "doping unif n.type conc=1e16".to_owned(),
            "models concmob fieldmob".to_owned(),
        ];
        let cards: Vec<&str> = cards.iter().map(String::as_str).collect();
        let device = plane(2, &cards);
        device.currents(&at(&device, &[0.3]).points)[0]
    };
    let [coarse, middle, fine] = [1, 2, 4].map(current);
    let gain = (coarse - middle) / (middle - fine);
    assert!((3.0..5.5).contains(&gain), "{coarse:e} {middle:e} {fine:e}: {gain}");
}

/// Times of the solver. Run it with `--release --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
#[allow(clippy::print_stdout, reason = "printing is the purpose of this measurement")]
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

const ACCEPTORS: f64 = 1e16;
/// Of a gate, in F/cm2.
const PLATE: f64 = 3.9 * 8.854e-14 / 20e-7;

/// A MOSFET with a channel of so many um and constant mobilities.
fn mosfet(length: f64) -> Statics {
    mosfet_with(length, &[])
}

/// The same with more cards.
fn mosfet_with(length: f64, more: &[&str]) -> Statics {
    let end = 1.0 + length;
    let cards = [
        "x.mesh loc=0 n=0".to_owned(),
        "x.mesh loc=0.8 n=1".to_owned(),
        "x.mesh loc=1.2 n=5".to_owned(),
        format!("x.mesh loc={} n=12", end - 2.0),
        format!("x.mesh loc={} n=18", end - 0.2),
        format!("x.mesh loc={} n=22", end + 0.2),
        format!("x.mesh loc={} n=23", end + 1.0),
        "y.mesh loc=-0.02 n=0".to_owned(),
        "y.mesh loc=0 n=1".to_owned(),
        "y.mesh loc=0.004 n=6".to_owned(),
        "y.mesh loc=0.02 n=11".to_owned(),
        "y.mesh loc=0.4 n=23".to_owned(),
        "y.mesh loc=2 n=26".to_owned(),
        "domain num=1 material=1 y.h=0".to_owned(),
        "domain num=2 material=2 y.l=0".to_owned(),
        "material num=1 oxide".to_owned(),
        "material num=2 silicon".to_owned(),
        format!("electrode num=1 x.l={} y.l=0 y.h=0", end + 0.5),
        format!("electrode num=2 x.l=0.8 x.h={} y.h=-0.02", end + 0.2),
        "electrode num=3 x.h=0.5 y.l=0 y.h=0".to_owned(),
        "electrode num=4 y.l=2".to_owned(),
        "doping unif p.type conc=1e16".to_owned(),
        "doping unif n.type conc=1e19 x.h=1 y.h=0.2".to_owned(),
        format!("doping unif n.type conc=1e19 x.l={end} y.h=0.2"),
    ];
    plane(4, &cards.iter().map(String::as_str).chain(more.iter().copied()).collect::<Vec<_>>())
}

/// The current of a MOSFET for steps through voltages of drain, gate and bulk. That of the gate
/// counts from the one at which it has the potential of the bulk.
fn drain_currents(device: &Statics, voltages: &[[f64; 3]]) -> Vec<f64> {
    let potential = |contact: usize| {
        let node = device.network.contact_of.iter().position(|own| *own == Some(contact)).unwrap();
        device.equilibrium.points[node][POTENTIAL]
    };
    let flat = potential(3) - potential(1);
    let mut state = device.unbiased();
    let current = |&[drain, gate, bulk]: &[f64; 3]| {
        let wanted = [drain, gate + flat, 0.0, bulk];
        let start = state.clone();
        let (next, end) = device.approach(&mut device.system(), start, wanted, free(f64::INFINITY));
        assert_eq!(end, End::Wanted);
        state = next;
        let currents = device.currents(&state.points);
        assert!(currents.iter().sum::<f64>().abs() < 1e-9 * currents[0], "{currents:?}");
        currents[0]
    };
    voltages.iter().map(current).collect()
}

/// The charge of the electrons of a channel in C/cm2, where it has a voltage from the bulk.
fn channel_charge(gate: f64, channel: f64, volts: f64) -> f64 {
    let permittivity = 1.0359e-12;
    let few = (1.1376e10_f64.powi(2) / ACCEPTORS) * (-channel / volts).exp();
    let field = |potential: f64| {
        let bend = potential / volts;
        let sum = ACCEPTORS * ((-bend).exp() + bend - 1.0) + few * (bend.exp() - 1.0);
        (2.0 * 1.602_18e-19 * volts / permittivity * sum).sqrt()
    };
    let (mut low, mut high) = (0.0, gate);
    for _ in 0..80 {
        let middle = f64::midpoint(low, high);
        let needed = middle + permittivity * field(middle) / PLATE;
        *(if needed > gate { &mut high } else { &mut low }) = middle;
    }
    let step = low / 2000.0;
    let places = (0..2000).map(|place| (f64::from(place) + 0.5) * step);
    let electrons = places.map(|potential| few * (potential / volts).exp() / field(potential));
    1.602_18e-19 * step * electrons.sum::<f64>()
}

/// The current of a long channel of 20 um: H. C. Pao and C. T. Sah, Solid-State Electronics 9,
/// 927 (1966).
fn long_channel([drain, gate, bulk]: [f64; 3], volts: f64) -> f64 {
    let step = drain / 200.0;
    let places = (0..200).map(|place| (f64::from(place) + 0.5) * step - bulk);
    let charge: f64 = places.map(|channel| channel_charge(gate - bulk, channel, volts)).sum();
    1340.0 * charge * step / 20e-4
}

/// Below the threshold, above it, close to saturation, and with a voltage at the bulk.
#[test]
fn a_long_channel_has_the_current_of_the_theory() {
    let voltages =
        [[0.1, 0.7, 0.0], [0.1, 0.8, 0.0], [0.05, 2.0, 0.0], [1.0, 3.0, 0.0], [1.0, 3.0, -2.0]];
    // On a mesh of four times as many nodes the errors are 1.4 %, 1.4 %, 0.05 %, 0.6 % and 0.8 %.
    let tolerances = [0.09, 0.09, 5e-3, 0.05, 0.03];
    let [short, long] = [20.0, 40.0].map(|length| drain_currents(&mosfet(length), &voltages));
    let volts = ohmic_models::kit::thermal_voltage(KELVIN);
    // The junctions make both channels shorter by the same length.
    let found = short.iter().zip(&long).map(|(short, long)| 1.0 / (1.0 / long - 1.0 / short));
    let found: Vec<f64> = found.collect();
    let expected = voltages.map(|state| long_channel(state, volts));
    for ((found, expected), tolerance) in found.iter().zip(expected).zip(tolerances) {
        close(*found, expected, tolerance);
    }
    // Volts of the gate per decade of current.
    let slope = |currents: &[f64]| 0.1 / (currents[1] / currents[0]).log10();
    close(slope(&found), slope(&expected), 5e-3);
}

/// Traps at the surface of a depleted layer give half of the intrinsic carriers times their
/// velocity: A. S. Grove and D. J. Fitzgerald, Solid-State Electronics 9, 783 (1966).
#[test]
fn a_depleted_surface_gives_the_current_of_its_traps() {
    let current = |more: &str| {
        let cards = [
            "x.mesh loc=0 n=1",
            "x.mesh loc=2 n=41",
            "y.mesh loc=0 n=1",
            "y.mesh loc=1 n=6",
            "domain num=1 material=1",
            "domain num=2 material=2 y.h=0.2",
            "material num=1 silicon tn=1e-3 tp=1e-3",
            "material num=2 oxide",
            "electrode num=1 x.h=0 y.l=0.2",
            "electrode num=2 x.l=2 y.l=0.2",
            "doping unif p.type conc=1e18 x.h=0.3",
            "doping unif n.type conc=1e18 x.l=1.7",
            "doping unif n.type conc=1e13",
            "models srh",
            more,
        ];
        let device = plane(2, &cards);
        device.currents(&at(&device, &[-20.0]).points)[0]
    };
    let [bare, trapping] = ["title", "interface dom=1 nei=2 sn=1e4 sp=3e4"].map(current);
    // Between the two sides lie 1.4 um. Velocities of 1e4 and 3e4 cm/s act as 0.75e4.
    let expected = -1.602_18e-19 * 1.1376e10 * 0.75e4 * 1.4e-4;
    close(trapping - bare, expected, 0.05);
}
