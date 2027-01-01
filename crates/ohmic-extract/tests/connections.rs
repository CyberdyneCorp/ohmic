//! What joins nets and what does not: wells, silicide, slots, pads and the substrate.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{Cell, find};

type Layer = (u16, u16);

/// The layers that a strip of diffusion needs, and how wide its contacts are.
struct Process {
    name: &'static str,
    diffusion: Layer,
    nplus: Option<Layer>,
    pplus: Layer,
    nwell: Layer,
    contact: Layer,
    metal: Layer,
    text: Layer,
    /// Keeps silicide away.
    block: Option<Layer>,
}

const SKY: Process = Process {
    name: "sky130",
    diffusion: (65, 20),
    nplus: Some((93, 44)),
    pplus: (94, 20),
    nwell: (64, 20),
    contact: (66, 44),
    metal: (67, 20),
    text: (67, 5),
    block: None,
};
const GF: Process = Process {
    name: "gf180mcu",
    diffusion: (22, 0),
    nplus: Some((32, 0)),
    pplus: (31, 0),
    nwell: (21, 0),
    contact: (33, 0),
    metal: (34, 0),
    text: (34, 10),
    block: Some((49, 0)),
};
const IHP: Process = Process {
    name: "sg13g2",
    diffusion: (1, 0),
    nplus: None,
    pplus: (14, 0),
    nwell: (31, 0),
    contact: (6, 0),
    metal: (8, 0),
    text: (8, 25),
    block: Some((28, 0)),
};

/// A strip of diffusion from 0 to 4 um with a contact at each end, called `left` and `right`.
fn strip(process: &Process) -> Cell {
    [(500, "left"), (3500, "right")].iter().fold(
        Cell::new("strip").boxes(process.diffusion, &[[0, 0, 4000, 1000]]),
        |cell, &(x, name)| {
            cell.boxes(process.contact, &[[x - 100, 400, x + 100, 600]])
                .boxes(process.metal, &[[x - 200, 300, x + 200, 700]])
                .text(process.text, [x, 500], name)
        },
    )
}

fn implant(cell: Cell, layer: Option<Layer>, left: i32, right: i32) -> Cell {
    layer.into_iter().fold(cell, |cell, layer| cell.boxes(layer, &[[left, -200, right, 1200]]))
}

/// Whether the two ends of a strip are one net, and the other warnings.
fn is_joined(process: &Process, cell: Cell) -> (bool, Vec<String>) {
    let (_, mut warnings) = find(process.name, vec![cell]);
    let count = warnings.len();
    warnings.retain(|warning| !warning.contains("`left` and `right` are one net"));
    (warnings.len() < count, warnings)
}

#[test]
fn diffusion_conducts_over_the_edge_of_a_well() {
    for process in [&SKY, &GF, &IHP] {
        for kind in [process.nplus, Some(process.pplus)] {
            let over = implant(strip(process), kind, -200, 4200)
                .boxes(process.nwell, &[[2000, -2000, 6000, 3000]]);
            assert!(is_joined(process, over).0, "{} {kind:?}", process.name);
            // Two strips with a gap at the edge of the well are two nets.
            let apart = Cell::new("apart")
                .boxes(process.diffusion, &[[0, 0, 1800, 1000], [2200, 0, 4000, 1000]])
                .boxes(process.contact, &[[400, 400, 600, 600], [3400, 400, 3600, 600]])
                .boxes(process.metal, &[[300, 300, 700, 700], [3300, 300, 3700, 700]])
                .boxes(process.nwell, &[[2000, -2000, 6000, 3000]])
                .text(process.text, [500, 500], "left")
                .text(process.text, [3500, 500], "right");
            let (joined, warnings) = is_joined(process, implant(apart, kind, -200, 4200));
            assert!(!joined && warnings.is_empty(), "{} {kind:?} {warnings:?}", process.name);
        }
    }
}

/// A source on the left and a tap of the substrate on the right, in one piece of diffusion.
fn butted(process: &Process) -> Cell {
    let cell = implant(strip(process), process.nplus, -200, 2000);
    implant(cell, Some(process.pplus), 2000, 4200)
}

#[test]
fn silicide_joins_a_tap_to_the_diffusion_beside_it() {
    assert_eq!(is_joined(&GF, butted(&GF)), (true, Vec::new()));
    assert_eq!(is_joined(&IHP, butted(&IHP)), (true, Vec::new()));
    // SKY130 has no silicide on diffusion.
    assert_eq!(is_joined(&SKY, butted(&SKY)), (false, Vec::new()));
}

#[test]
fn a_block_over_the_border_keeps_a_tap_apart() {
    for process in [&GF, &IHP] {
        let blocked = |left, right| {
            butted(process).boxes(process.block.unwrap(), &[[left, -200, right, 1200]])
        };
        for [left, right] in [[1500, 2500], [-200, 2500], [1500, 4200]] {
            let (joined, warnings) = is_joined(process, blocked(left, right));
            assert!(!joined, "{} {left} {right}", process.name);
            assert!(warnings[0].contains("without silicide"), "{warnings:?}");
        }
        // Beside the border it changes nothing but the resistance.
        assert!(is_joined(process, blocked(2500, 3000)).0, "{}", process.name);
        // Silicide that ends just at the border may reach the tap or not.
        let (joined, warnings) = is_joined(process, blocked(2000, 4200));
        assert!(!joined, "{}", process.name);
        assert!(warnings.iter().any(|text| text.contains("touch without lying over")));
    }
}

/// Silicide also lies over a gap between the implants, and where both are.
#[test]
fn silicide_does_not_ask_for_the_implants() {
    for middle in [[1800, 2200], [2200, 1800]] {
        let cell = implant(strip(&GF), GF.nplus, -200, middle[0]);
        let cell = implant(cell, Some(GF.pplus), middle[1], 4200);
        assert_eq!(is_joined(&GF, cell), (true, Vec::new()), "{middle:?}");
    }
}

/// The implants reach no contact, or both of them do, and silicide alone joins the ends.
#[test]
fn a_contact_reaches_silicide_without_an_implant() {
    for process in [&GF, &IHP] {
        let both = implant(
            implant(strip(process), process.nplus, -200, 4200),
            Some(process.pplus),
            -200,
            4200,
        );
        for cell in [strip(process), both] {
            assert_eq!(is_joined(process, cell), (true, Vec::new()), "{}", process.name);
        }
    }
    // Without silicide nothing says what such diffusion is.
    let blocked = strip(&GF).boxes((49, 0), &[[-200, -200, 4200, 1200]]);
    for (process, cell) in [(&SKY, strip(&SKY)), (&GF, blocked)] {
        let (joined, warnings) = is_joined(process, cell);
        assert!(!joined && warnings[0].contains("is read as no conductor"), "{warnings:?}");
    }
}

/// The metals that have slots or slits: number, and datatypes of the text and of the holes.
const HOLES: [(&str, &[u16], u16, u16); 2] = [
    ("gf180mcu", &[34, 36, 42, 46, 81, 53], 10, 3),
    ("sg13g2", &[8, 10, 30, 50, 67, 126, 134], 25, 24),
];

#[test]
fn slots_in_metal_are_holes() {
    for (process, metals, text, hole) in HOLES {
        for &metal in metals {
            let wire = |holes: &[[i32; 4]]| {
                let cell = Cell::new("wire")
                    .boxes((metal, 0), &[[0, 0, 20_000, 10_000]])
                    .text((metal, text), [500, 5000], "wire")
                    .text((metal, text), [19_500, 5000], "wire");
                find(process, vec![cell.boxes((metal, hole), holes)]).1
            };
            let across = wire(&[[8000, -500, 11_000, 10_500]]);
            assert!(across[0].contains("the pieces of `wire`"), "{process} {metal} {across:?}");
            let inside = wire(&[[8000, 3000, 11_000, 6000], [3000, 2000, 5000, 9000]]);
            assert!(inside.is_empty(), "{process} {metal} {inside:?}");
        }
    }
}

#[test]
fn the_redistribution_layer_connects_through_pads() {
    let (pad, met5, rdl) = ((76, 20), (72, 20), (74, 20));
    let cell = |pads: &[[i32; 4]]| {
        Cell::new("strip")
            .boxes(met5, &[[0, 0, 50_000, 50_000], [100_000, 0, 150_000, 50_000]])
            .boxes(rdl, &[[5000, 5000, 145_000, 45_000]])
            .text((72, 5), [1000, 1000], "left")
            .text((72, 5), [149_000, 1000], "right")
            .boxes(pad, pads)
    };
    let pads = [[10_000, 10_000, 40_000, 40_000], [110_000, 10_000, 140_000, 40_000]];
    assert_eq!(is_joined(&SKY, cell(&pads)), (true, Vec::new()));
    assert_eq!(is_joined(&SKY, cell(&pads[..1])), (false, Vec::new()));
}

#[test]
fn a_contact_to_polysilicon_needs_an_opening_in_the_nitride() {
    let cell = || {
        Cell::new("strip")
            .boxes((66, 20), &[[0, 0, 4000, 1000]])
            .boxes(SKY.contact, &[[400, 400, 570, 570], [3400, 400, 3570, 570]])
            .boxes(SKY.metal, &[[300, 300, 700, 700], [3300, 300, 3700, 700]])
            .text(SKY.text, [500, 500], "left")
            .text(SKY.text, [3500, 500], "right")
    };
    let npc = [[300, 300, 670, 670], [3300, 300, 3670, 670]];
    assert_eq!(is_joined(&SKY, cell().boxes((95, 20), &npc)), (true, Vec::new()));
    let (joined, warnings) = is_joined(&SKY, cell().boxes((95, 20), &npc[..1]));
    assert!(!joined && warnings[0].contains("opening in the nitride"), "{warnings:?}");
}

/// Two taps of the substrate, each with a wire. `wire` joins those.
fn taps(process: &Process, names: [&str; 2], wire: bool) -> Vec<String> {
    let mut cell = Cell::new("taps");
    for (x, name) in [(0, names[0]), (10_000, names[1])] {
        cell = cell
            .boxes(process.diffusion, &[[x, 0, x + 1000, 1000]])
            .boxes(process.pplus, &[[x - 200, -200, x + 1200, 1200]])
            .boxes(process.contact, &[[x + 400, 400, x + 600, 600]])
            .boxes(process.metal, &[[x + 300, 300, x + 700, 700]]);
        if !name.is_empty() {
            cell = cell.text(process.text, [x + 500, 500], name);
        }
    }
    if wire {
        cell = cell.boxes(process.metal, &[[500, 300, 10_500, 700]]);
    }
    find(process.name, vec![cell]).1
}

#[test]
fn a_net_that_only_the_substrate_holds_together_is_a_warning() {
    for process in [&SKY, &GF, &IHP] {
        let soft = taps(process, ["vss", "vss"], false);
        assert_eq!(soft.len(), 1, "{soft:?}");
        assert!(soft[0].contains("only through `pwell`"), "{soft:?}");
        assert!(taps(process, ["vss", "vss"], true).is_empty(), "a ring of metal is enough");
        assert!(taps(process, ["vss", ""], false).is_empty(), "nothing uses the other tap");
    }
}

#[test]
fn what_changes_a_device_and_is_not_read_is_a_warning() {
    let transistor = |process: &Process, poly, more: Layer| {
        let cell = implant(Cell::new("fet"), process.nplus, -200, 4200)
            .boxes(process.diffusion, &[[0, 0, 4000, 1000]])
            .boxes(poly, &[[1500, -500, 2500, 1500]]);
        find(process.name, vec![cell.boxes(more, &[[2700, -300, 4300, 1300]])]).1
    };
    let gf = [(49, 0), (24, 0), (178, 0), (227, 0), (210, 0), (11, 39)];
    for layer in gf {
        assert_eq!(transistor(&GF, (30, 0), layer).len(), 1, "{layer:?}");
    }
    assert_eq!(transistor(&IHP, (5, 0), (28, 0)).len(), 1);
    assert_eq!(transistor(&SKY, (66, 20), (23, 28)).len(), 1);
    assert_eq!(transistor(&SKY, (66, 20), (82, 64)).len(), 1);
    // Implants of every transistor for high voltages.
    assert!(transistor(&SKY, (66, 20), (125, 20)).is_empty());
}
