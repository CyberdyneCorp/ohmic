//! Transistors against the theory of S. M. Sze and K. K. Ng, *Physics of Semiconductor
//! Devices* (2007), chapter 5, and against ngspice 47 built with CIDER.

use super::*;
use crate::card::Card;
use crate::description::{Description, Shape};

const CHARGE: f64 = 1.602_176_634e-19;
const VOLTS: f64 = 0.025_865;
const INTRINSIC: f64 = 1.1376e10;
const MICROMETRE: f64 = 1e-4;
/// Mobilities without any model.
const MOBILITY: [f64; 2] = [1340.0, 500.0];

struct Transistor {
    description: Description,
    device: Structure,
    equilibrium: Vec<Point>,
    edge: usize,
}

fn read(cards: &[&str]) -> Result<Description, crate::Problem> {
    for card in cards {
        Card::parse(card).unwrap();
    }
    let area = ["options defa=1e-4", "domain num=1 material=1"];
    let cards = area.into_iter().chain(cards.iter().copied());
    Description::read(Shape::Transistor, cards).map(|(description, _)| description)
}

impl Transistor {
    fn new(cards: &[&str]) -> Self {
        let description = read(cards).unwrap();
        let device = Structure::new(&description, 300.15, 300.15);
        let equilibrium = device.equilibrium().unwrap();
        let edge = device.emptiest_edge(&equilibrium);
        Self { description, device, equilibrium, edge }
    }

    fn at(&self, vce: f64, vbe: f64) -> Bias {
        let limits = Limits { iterations: 20, currents: [f64::INFINITY; 3], edge: self.edge };
        let bias = self.device.bias(&self.equilibrium, [0.0, vce, vbe], limits);
        assert_eq!(bias.volts, [0.0, vce, vbe]);
        bias
    }

    /// The currents into collector and base in A/cm2.
    fn currents(&self, vce: f64, vbe: f64) -> [f64; 2] {
        let flow = self.device.flow(&self.at(vce, vbe), self.edge);
        let [_, collector, base] = into_contacts(flow.total.current, flow.supply.current);
        [collector, base]
    }

    /// The charge of all electrons in C/cm2.
    fn electrons(&self, state: &Bias) -> f64 {
        let of = |(at, point): (usize, &Point)| self.device.unit_charge(at) * point[ELECTRONS];
        state.points.iter().enumerate().map(of).sum()
    }
}

#[track_caller]
fn close(value: f64, expected: f64, tolerance: f64) {
    let error = value / expected - 1.0;
    assert!(error.abs() < tolerance, "{value:e} is not {expected:e}: {error:.1e}");
}

/// A uniform emitter, base and collector: 1e19 over 0.5 um, 1e17 over 0.5 um, 1e16 over 2 um.
const UNIFORM: [&str; 9] = [
    "x.mesh loc=0 n=1",
    "x.mesh loc=0.5 n=101",
    "x.mesh loc=1 n=251",
    "x.mesh loc=3 n=451",
    "material num=1 silicon",
    "doping unif n.type conc=1e19 x.l=0 x.h=0.5",
    "doping unif p.type conc=1e17 x.l=0.501 x.h=1",
    "doping unif n.type conc=1e16 x.l=1.001 x.h=3",
    // So far away that the base is an ideal contact for its holes.
    "options base.depth=0.75 base.area=100 base.length=0.01",
];

/// Holes in the neutral base per cm2 (its Gummel number), and its width in cm.
fn gummel(transistor: &Transistor, state: &Bias) -> [f64; 2] {
    let nodes = &transistor.description.nodes;
    let of_base = nodes.iter().enumerate().filter(|(_, x)| (0.4..1.4).contains(*x));
    let holes =
        of_base.map(|(at, _)| transistor.device.unit_charge(at) * state.points[at][HOLES] / CHARGE);
    let number = holes.sum::<f64>();
    [number, number / 1e17]
}

#[test]
fn the_gain_follows_from_the_gummel_numbers() {
    let transistor = Transistor::new(&UNIFORM);
    let state = transistor.at(2.0, 0.6);
    let [collector, base] = transistor.currents(2.0, 0.6);
    let [holes, _] = gummel(&transistor, &state);
    let grown = (0.6 / VOLTS).exp();
    let saturation =
        |mobility: f64, number: f64| CHARGE * mobility * VOLTS * INTRINSIC.powi(2) / number;
    close(collector, saturation(MOBILITY[0], holes) * grown, 0.02);
    // The holes that enter the emitter all reach its contact, 0.5 um away.
    close(base, saturation(MOBILITY[1], 1e19 * 0.5 * MICROMETRE) * grown, 0.03);
}

#[test]
fn small_currents_grow_by_a_decade_for_60_mv() {
    let transistor = Transistor::new(&UNIFORM);
    let [low, high] = [0.4, 0.5].map(|vbe| transistor.currents(1.0, vbe));
    let per_decade = std::f64::consts::LN_10 * VOLTS;
    for (low, high) in low.into_iter().zip(high) {
        close(0.1 / (high / low).log10(), per_decade, 0.01);
    }
}

#[test]
fn many_electrons_in_the_base_halve_the_slope() {
    // A thick collector would widen the base before; here the base itself is full first.
    let mut cards = UNIFORM;
    cards[7] = "doping unif n.type conc=1e19 x.l=1.001 x.h=3";
    let transistor = Transistor::new(&cards);
    let slope = |vbe: f64| {
        let [low, high] = [vbe, vbe + 0.02].map(|vbe| transistor.currents(1.0, vbe)[0]);
        VOLTS * (high / low).ln() / 0.02
    };
    close(slope(0.55), 1.0, 0.02);
    let high = slope(0.96);
    assert!((0.4..0.65).contains(&high), "{high}");
}

#[test]
fn the_transit_time_of_the_base_is_that_of_diffusion() {
    let transistor = Transistor::new(&UNIFORM);
    let states = [0.6, 0.602].map(|vbe| transistor.at(2.0, vbe));
    let currents = [0.6, 0.602].map(|vbe| transistor.currents(2.0, vbe)[0]);
    // The electrons that the junctions need for their depletion layers are not in transit.
    let in_base = |state: &Bias| {
        let nodes = transistor.description.nodes.iter().enumerate();
        nodes
            .filter(|(_, x)| (0.56..0.95).contains(*x))
            .map(|(at, _)| transistor.device.unit_charge(at) * state.points[at][ELECTRONS])
            .sum::<f64>()
    };
    let time = (in_base(&states[1]) - in_base(&states[0])) / (currents[1] - currents[0]);
    let [_, width] = gummel(&transistor, &states[0]);
    close(time, width * width / (2.0 * MOBILITY[0] * VOLTS), 0.08);
    assert!(transistor.electrons(&states[1]) > transistor.electrons(&states[0]));
}

#[test]
fn the_collector_voltage_shortens_the_base() {
    let transistor = Transistor::new(&UNIFORM);
    let [low, high] = [2.0, 4.0].map(|vce| {
        let [number, _] = gummel(&transistor, &transistor.at(vce, 0.6));
        [transistor.currents(vce, 0.6)[0], number]
    });
    // The current is inverse to the holes that are left.
    assert!(high[0] > 1.02 * low[0]);
    close(high[0] / low[0], low[1] / high[1], 2e-3);
}

/// C. T. Kirk, IRE Trans. Electron Devices 9, 164 (1962): from `q v N` on, the electrons on
/// their way outnumber the donors of the collector, and holes follow into it.
#[test]
fn large_currents_push_the_base_into_the_collector() {
    let mut cards = UNIFORM.to_vec();
    cards.push("models fieldmob");
    let transistor = Transistor::new(&cards);
    let critical = CHARGE * 1.38e7 * 1e16;
    let far = transistor.description.nodes.iter().position(|x| *x >= 1.5).unwrap();
    let at = |vbe: f64| {
        let holes = transistor.at(3.0, vbe).points[far][HOLES];
        let [collector, base] = transistor.currents(3.0, vbe);
        (collector / critical, collector / base, holes)
    };
    let (low, gain, few) = at(0.75);
    let (high, less_gain, many) = at(0.95);
    assert!(low < 0.2 && few < 1e-3, "{low} {few:e}");
    assert!(high > 1.0 && many > 1.0, "{high} {many:e}");
    assert!(less_gain < 0.7 * gain, "{less_gain} {gain}");
}

/// The electrons that enter the base diffuse against the strong field of the emitter junction,
/// so they gain no energy there. Only the collector junction makes pairs, from some volts on.
#[test]
fn the_avalanche_is_in_the_collector_junction() {
    let mut cards = UNIFORM.to_vec();
    let plain = Transistor::new(&cards);
    cards.push("models aval");
    let ionising = Transistor::new(&cards);
    let base = |vce: f64| [&plain, &ionising].map(|device| device.currents(vce, 0.6)[1]);
    let [without, with] = base(1.0);
    close(with, without, 1e-5);
    let [without, with] = base(8.0);
    assert!(with < without * (1.0 - 1e-4), "{with:e} {without:e}");
}

/// A pnp has the currents of an npn with the opposite signs, if the carriers are alike.
#[test]
fn a_pnp_mirrors_an_npn() {
    let alike = ["mobility mat=1 elec major mumax=700", "mobility mat=1 hole minor mumax=700"];
    let of = |cards: Vec<String>, sign: f64| {
        let cards: Vec<&str> = cards.iter().map(String::as_str).chain(alike).collect();
        let transistor = Transistor::new(&cards);
        transistor.currents(sign * 2.0, sign * 0.7).map(|current| sign * current)
    };
    let npn = of(UNIFORM.map(str::to_owned).to_vec(), 1.0);
    let swap = |card: &str| {
        card.replace("n.type", "x").replace("p.type", "n.type").replace(" x ", " p.type ")
    };
    let pnp = of(UNIFORM.map(swap).to_vec(), -1.0);
    for (npn, pnp) in npn.into_iter().zip(pnp) {
        assert!(npn > 0.0);
        close(pnp, npn, 1e-6);
    }
}

/// The transistor of the examples of CIDER.
const SMALL: [&str; 6] = [
    "x.mesh loc=0 n=1",
    "x.mesh loc=3 n=61",
    "material num=1 silicon",
    "doping unif n.type conc=1e17 x.l=0 x.h=1",
    "doping unif p.type conc=1e16 x.l=0 x.h=1.5",
    "doping unif n.type conc=1e15 x.l=0 x.h=3",
];

#[test]
fn the_base_is_where_ngspice_puts_it() {
    let node = |more: &[&str]| {
        let cards: Vec<&str> = SMALL.iter().chain(more).copied().collect();
        read(&cards).map(|description| description.base.unwrap())
    };
    for (depth, expected) in [("1.2", 24), ("1.22", 24), ("1.23", 25), ("1.45", 29)] {
        let base = node(&[&format!("options base.depth={depth}")]).unwrap();
        assert_eq!(base.node, expected, "{depth}");
        // The usual distance is that to the node before.
        close(base.reach, 1.0 / (0.05 * MICROMETRE), 1e-9);
    }
    let base = node(&["options base.area=0.1 base.length=2 base.depth=1.25"]).unwrap();
    close(base.reach, 0.1 / 2e-4, 1e-12);
    assert!(node(&["options base.depth=0.5"]).unwrap_err().message.contains("`base.depth`"));
    assert!(node(&["options base.depth=1.8"]).unwrap_err().message.contains("`base.depth`"));
    let two = node(&["doping unif p.type conc=1e18 x.l=2.5 x.h=3"]).unwrap_err();
    assert!(two.message.contains("two junctions"), "{}", two.message);
}

#[test]
fn slopes_of_the_base_match_differences() {
    for sign in [1.0, -1.0] {
        let cards = SMALL.map(|card| {
            if sign > 0.0 {
                return card.to_owned();
            }
            card.replace("n.type", "x").replace("p.type", "n.type").replace(" x ", " p.type ")
        });
        let cards: Vec<&str> = cards.iter().map(String::as_str).chain(["models srh"]).collect();
        let transistor = Transistor::new(&cards);
        let state = transistor.at(sign * 2.0, sign * 0.7);
        let supply = |change: usize, step: f64| {
            let mut state = state.clone();
            let node = transistor.description.base.unwrap().node;
            let carrier = if sign > 0.0 { HOLES } else { ELECTRONS };
            match change {
                0 => state.volts[BASE] += step,
                1 => state.points[node][POTENTIAL] += step,
                _ => state.points[node][carrier] += step,
            }
            transistor.device.supply(&state.points, state.volts[BASE])
        };
        let found = supply(0, 0.0);
        for (change, slope) in
            [found.by_voltage, found.by_potential, found.by_carrier].into_iter().enumerate()
        {
            let step = 1e-6;
            let difference = supply(change, step).current - supply(change, -step).current;
            close(slope, difference / (2.0 * step), 1e-5);
        }
    }
}
