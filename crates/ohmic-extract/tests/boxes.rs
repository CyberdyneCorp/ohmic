//! Cells whose inside is not read: what their pins are connected to, and what would go wrong
//! without a word.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{Cell, HALF, NO_TURN, Point, QUARTER, lines, try_find};
use ohmic_base::Severity;
use ohmic_extract::{BlackBox, Extraction, Options, Problem};

const RULES: &str = "
unit 1u
layer active 1/0
layer poly_d 2/0
layer nwell 3/0
layer cont 4/0
layer metal_d 5/0
layer cut_d 5/9
layer tap_d 7/0
layer via_d 8/0
layer top_d 9/0
wire bulk = !nwell
wire well = nwell
wire sd = active & !poly_d & !tap_d
wire tap = active & !poly_d & tap_d
wire poly = poly_d
wire ct = cont
wire met = metal_d & !cut_d
wire via = via_d
wire top = top_d
ground bulk SUB = !nwell
label met 5/1
label top 9/1
label bulk 1/1
label well 3/1
join tap bulk well
join ct sd tap poly met
join via met top
weak bulk well
forbid nwell & cut_d : a cut in a well
device nch transistor = active & poly_d & !nwell pins edge:sd poly edge:sd bulk
device pch transistor = active & poly_d & nwell pins edge:sd poly edge:sd well
";

const ACTIVE: (u16, u16) = (1, 0);
const POLY: (u16, u16) = (2, 0);
const WELL: (u16, u16) = (3, 0);
const CONTACT: (u16, u16) = (4, 0);
const METAL: (u16, u16) = (5, 0);
const CUT: (u16, u16) = (5, 9);
const TAP: (u16, u16) = (7, 0);
const VIA: (u16, u16) = (8, 0);
const TOP: (u16, u16) = (9, 0);
const ON_METAL: (u16, u16) = (5, 1);
const ON_TOP: (u16, u16) = (9, 1);
const ON_BULK: (u16, u16) = (1, 1);
const ON_WELL: (u16, u16) = (3, 1);

/// A transistor with its source, gate and drain on wires of metal to the left, top and right, and
/// the substrate. It is 10 um wide and high.
fn pad(name: &str) -> Cell {
    inside(name)
        .text(ON_METAL, [500, 2500], "a")
        .text(ON_METAL, [5000, 9500], "g")
        .text(ON_METAL, [9500, 2500], "b")
        .text(ON_BULK, [1000, 1800], "sub")
}

/// The same without texts.
fn inside(name: &str) -> Cell {
    Cell::new(name)
        .boxes(ACTIVE, &[[2000, 2000, 8000, 3000]])
        .boxes(POLY, &[[4500, 1500, 5500, 8000]])
        .boxes(CONTACT, &[[2500, 2200, 3000, 2800], [7000, 2200, 7500, 2800]])
        .boxes(CONTACT, &[[4800, 7200, 5200, 7600]])
        .boxes(METAL, &[[0, 2000, 3500, 3000], [6500, 2000, 10000, 3000]])
        .boxes(METAL, &[[4500, 7000, 5500, 10000]])
}

/// Extracts with the cells of these names as black boxes.
fn boxed(cells: Vec<Cell>, names: &[&str]) -> Result<Extraction, Vec<Problem>> {
    let black_boxes = names.iter().map(|&name| name.to_owned()).collect();
    try_find(RULES, cells, &Options { cell: Some("top".into()), black_boxes, ..Options::default() })
}

fn found(cells: Vec<Cell>) -> (Vec<String>, Vec<String>) {
    let found = boxed(cells, &["pad*"]).unwrap();
    let warnings = found.warnings.iter().map(ToString::to_string).collect();
    (lines(&found), warnings)
}

/// The errors of a layout with the cell `top` and the black box `pad`.
fn refused(cells: Vec<Cell>) -> String {
    let problems = boxed(cells, &["pad*"]).unwrap_err();
    let errors = problems.iter().filter(|problem| problem.severity == Severity::Error);
    errors.map(ToString::to_string).collect::<Vec<_>>().join("\n")
}

/// A cell with the pad at its origin.
fn top() -> Cell {
    Cell::new("top").copy("pad", false, NO_TURN, [0, 0])
}

#[test]
fn a_box_is_a_device_with_its_texts_as_pins() {
    let wires = top()
        .boxes(METAL, &[[-3000, 2000, 0, 3000], [10000, 2000, 12000, 3000]])
        .text(ON_METAL, [-2000, 2500], "in")
        .text(ON_METAL, [11000, 2500], "out")
        .text(ON_BULK, [5000, -500], "gnd");
    let wires = wires.boxes(ACTIVE, &[[-3000, -1000, -2900, -900]]);
    let found = boxed(vec![wires, pad("pad")], &["PAD"]).unwrap();
    assert_eq!(lines(&found), ["pad: in out met_4500_7000 gnd "]);
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    let pins = ["a", "b", "g", "sub"].map(str::to_owned).to_vec();
    assert_eq!(found.black_boxes, [BlackBox { name: "pad".into(), pins, count: 1 }]);
    assert_eq!(found.not_checked(), ["the inside of `pad`"]);
    let text = found.netlist("x.gds");
    assert!(text.contains("X1_0_1500 in out met_4500_7000 gnd pad\n"), "{text}");
    assert!(text.contains(".subckt pad a b g sub\n.ends\n"), "{text}");
    assert!(text.contains("* A black box, there once. Its inside was not read.\n"), "{text}");
}

#[test]
fn a_name_has_to_fit_a_cell() {
    let cells = || vec![top(), pad("pad"), inside("other")];
    let message = |names: &[&str]| boxed(cells(), names).unwrap_err()[0].to_string();
    assert!(message(&["pad", "x*"]).contains("`top` has no cell that fits the black box `x*`"));
    // Neither the cell that is read nor one that is not in it.
    assert!(message(&["pad", "top"]).contains("fits the black box `top`"));
    assert!(message(&["pad", "other"]).contains("fits the black box `other`"));
}

#[test]
fn turned_and_mirrored_boxes_and_arrays_have_their_pins_in_place() {
    for (mirrored, turn, wire) in [
        (false, HALF, [-13000, -3000, -10000, -2000]),
        (false, QUARTER, [-3000, 10000, -2000, 13000]),
        (true, NO_TURN, [10000, -3000, 13000, -2000]),
    ] {
        let middle = [wire[0] + 500, wire[1] + 500];
        let cell = Cell::new("top")
            .copy("pad", mirrored, turn, [0, 0])
            .boxes(METAL, &[wire])
            .text(ON_METAL, middle, "out");
        let (devices, warnings) = found(vec![cell, pad("pad")]);
        assert!(devices[0].split(' ').nth(2) == Some("out"), "{devices:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
    }
    // Copies side by side are connected where their wires touch.
    let row = Cell::new("top")
        .array("pad", [3, 2], [0, 0], [10000, 20000])
        .text(ON_METAL, [500, 2500], "in")
        .text(ON_METAL, [29500, 2500], "out");
    let found = boxed(vec![row, pad("pad")], &["pad"]).unwrap();
    let devices = lines(&found);
    assert_eq!(found.black_boxes[0].count, 6);
    assert!(devices[0].starts_with("pad: in met_"), "{devices:?}");
    let shared = devices[0].split(' ').nth(2).unwrap();
    assert!(devices[1].starts_with(&format!("pad: {shared} met_")), "{devices:?}");
    assert!(devices[2].split(' ').nth(2) == Some("out"), "{devices:?}");
}

#[test]
fn wires_over_a_box_are_apart_from_it_unless_they_touch_a_wire() {
    let over = |cell: Cell| cell.boxes(TOP, &[[-3000, 2000, 13000, 3000]]);
    let named = |cell: Cell| cell.text(ON_TOP, [-2000, 2500], "over");
    let (devices, warnings) = found(vec![named(over(top())), pad("pad")]);
    assert!(!devices[0].contains("over") && warnings.is_empty(), "{devices:?} {warnings:?}");
    // A via of the outside that lands on a pin inside is a connection.
    let via = named(over(top())).boxes(VIA, &[[1000, 2200, 1500, 2800]]);
    let (devices, _) = found(vec![via, pad("pad")]);
    assert!(devices[0].starts_with("pad: over "), "{devices:?}");
    // One wire over two pins is a short, which the nets show.
    let short = top().boxes(METAL, &[[0, 2000, 10000, 3000]]).text(ON_METAL, [500, 2500], "x");
    assert!(found(vec![short, pad("pad")]).0[0].starts_with("pad: x x "));
}

#[test]
fn a_wire_that_reaches_a_piece_without_a_text_is_an_error() {
    let pad = || inside("pad").text(ON_METAL, [500, 2500], "a").text(ON_BULK, [1000, 1800], "sub");
    assert!(found(vec![top(), pad()]).0[0].starts_with("pad: "));
    let wire = |cell: Cell| cell.boxes(METAL, &[[10000, 2000, 12000, 3000]]);
    // A wire that goes nowhere has nothing to tell.
    let (_, warnings) = found(vec![wire(top()), pad()]);
    assert!(warnings.is_empty(), "{warnings:?}");
    let named = wire(top()).text(ON_METAL, [11000, 2500], "out");
    let message = refused(vec![named, pad()]);
    assert!(message.contains("something outside reaches `sd` of the black box `pad`"), "{message}");
    assert!(message.starts_with("at (6.000, 2.500) um: "), "{message}");
}

#[test]
fn boxes_that_touch_where_they_have_no_text_are_a_warning() {
    let pad = || inside("pad").text(ON_METAL, [500, 2500], "a").text(ON_BULK, [1000, 1800], "sub");
    // Two pieces without a text, and one at the pin of the next box.
    let pair = || top().copy("pad", true, HALF, [20000, 0]);
    let row = || top().copy("pad", false, NO_TURN, [10000, 0]);
    for cell in [pair(), row()] {
        let found = boxed(vec![cell, pad()], &["pad"]).unwrap();
        let warning = found.warnings[0].to_string();
        assert!(warning.contains("another black box touches it"), "{warning}");
        assert_eq!(found.unchecked, ["what touches `sd` of `pad` where it has no text"]);
    }
    // A wire that lands on the joint of the first two reaches no pin.
    let wire = |cell: Cell| {
        let cell = cell.boxes(METAL, &[[9800, 2000, 10200, 6000]]);
        cell.text(ON_METAL, [10000, 5500], "out")
    };
    assert!(refused(vec![wire(pair()), pad()]).contains("something outside reaches"));
    assert!(boxed(vec![wire(row()), pad()], &["pad"]).is_ok());
}

#[test]
fn what_makes_or_changes_a_device_over_the_border_is_an_error() {
    let refused = |layer, shape: [i32; 4]| refused(vec![top().boxes(layer, &[shape]), pad("pad")]);
    // Polysilicon from outside over the diffusion of the box.
    let message = refused(POLY, [7600, 1000, 7900, 4000]);
    assert!(
        message.contains("`pad` and shapes outside of it make or change a device"),
        "{message}"
    );
    // A longer gate for the transistor of the box.
    assert!(refused(POLY, [5500, 1500, 5800, 3500]).contains("a device"));
    // More of its diffusion, which makes the transistor wider.
    assert!(refused(ACTIVE, [2000, 3000, 8000, 3500]).contains("device"));
    // A gap in a wire of the box.
    let message = refused(CUT, [1000, 1000, 1500, 4000]);
    assert!(message.contains("cut or change a wire together"), "{message}");
    // A well of the outside under the transistor of the box.
    let message = refused(WELL, [-1000, -1000, 11000, 11000]);
    assert!(message.contains("make or change a device together"), "{message}");
    // The gate of the box goes on to a diffusion outside. Together they are another transistor.
    let message = refused(ACTIVE, [4000, 4000, 6000, 5000]);
    assert!(message.contains("device"), "{message}");
}

#[test]
fn a_well_from_outside_under_a_tap_of_the_box_is_an_error() {
    let tap = Cell::new("pad")
        .boxes(ACTIVE, &[[0, 0, 1000, 1000]])
        .boxes(TAP, &[[0, 0, 1000, 1000]])
        .boxes(CONTACT, &[[400, 400, 600, 600]])
        .boxes(METAL, &[[0, 0, 1000, 1000]])
        .text(ON_METAL, [500, 500], "vss");
    // Its contact tells what the substrate is connected to.
    assert_eq!(found(vec![top(), tap]), (vec!["pad: SUB ".to_owned()], Vec::new()));
    let tap = Cell::new("pad")
        .boxes(ACTIVE, &[[0, 0, 1000, 1000]])
        .boxes(TAP, &[[0, 0, 1000, 1000]])
        .text(ON_BULK, [500, 500], "vss");
    let message = refused(vec![top().boxes(WELL, &[[-500, -500, 1500, 1500]]), tap]);
    assert!(message.contains("do not agree on the well or substrate"), "{message}");
}

#[test]
fn a_pin_in_several_pieces_needs_one_net() {
    let split = || {
        Cell::new("pad")
            .boxes(METAL, &[[0, 0, 1000, 1000], [3000, 0, 4000, 1000]])
            .text(ON_METAL, [500, 500], "vdd")
            .text(ON_METAL, [3500, 500], "VDD")
    };
    let wire = |cell: Cell, left: i32, name: &str| {
        let cell = cell.boxes(METAL, &[[left, 1000, left + 1000, 3000]]);
        cell.text(ON_METAL, [left + 500, 2500], name)
    };
    // Nobody uses them.
    assert_eq!(found(vec![top(), split()]).1, [""; 0]);
    // One of them is connected. That the other one is open is good to know.
    let (devices, warnings) = found(vec![wire(top(), 3000, "supply"), split()]);
    assert_eq!(devices, ["pad: supply "]);
    assert!(
        warnings[0].contains("the pin `vdd` of the black box `pad` has 2 pieces"),
        "{warnings:?}"
    );
    let split_only = boxed(vec![wire(top(), 3000, "supply"), split()], &["pad"]).unwrap();
    assert_eq!(split_only.unchecked, ["whether `pad` connects the pieces of its pin `vdd`"]);
    // Both are one net outside.
    let both = top().boxes(METAL, &[[0, 1000, 4000, 2000]]).text(ON_METAL, [500, 1500], "supply");
    assert_eq!(found(vec![both, split()]), (vec!["pad: supply ".to_owned()], Vec::new()));
    // Two nets at one pin.
    let message = refused(vec![wire(wire(top(), 0, "x"), 3000, "y"), split()]);
    assert!(message.contains("the pieces of the pin `vdd` of the black box `pad`"), "{message}");
}

#[test]
fn texts_of_cells_in_a_box_are_no_pins() {
    let outer = Cell::new("pad").copy("core", false, NO_TURN, [0, 0]);
    let message = refused(vec![top(), outer, pad("core")]);
    assert!(message.contains("the black box `pad` has no text on a wire"), "{message}");
    let outer = Cell::new("pad")
        .copy("core", false, NO_TURN, [0, 0])
        .text(ON_METAL, [500, 2500], "left")
        .text(ON_BULK, [1000, 1800], "sub")
        .text(ON_TOP, [500, 2500], "lost");
    let (devices, warnings) = found(vec![top(), outer, pad("core")]);
    assert_eq!(devices, ["pad: met_0_2000 SUB "]);
    assert!(warnings[0].contains("the text `lost` of the black box `pad` is on no wire"));
}

#[test]
fn a_box_in_a_box_is_a_part_of_it() {
    let outer = || pad("pad_outer").copy("pad_inner", false, NO_TURN, [20000, 0]);
    let top = || Cell::new("top").copy("pad_outer", false, NO_TURN, [0, 0]);
    let cells = || vec![top(), outer(), pad("pad_inner")];
    let found = boxed(cells(), &["pad*"]).unwrap();
    assert_eq!((found.black_boxes.len(), found.devices.len()), (1, 1));
    // Such a name alone fits nothing that is there.
    let message = boxed(cells(), &["pad_outer", "pad_inner"]).unwrap_err()[0].to_string();
    assert!(
        message.contains("black box `pad_inner`; cells inside of other black boxes"),
        "{message}"
    );
}

#[test]
fn what_is_wrong_inside_of_a_box_is_its_own_matter() {
    let bad =
        pad("pad").boxes(WELL, &[[0, 20000, 1000, 21000]]).boxes(CUT, &[[0, 20000, 500, 20500]]);
    assert_eq!(found(vec![top(), bad]).1, [""; 0]);
    let own = top().boxes(WELL, &[[0, 20000, 1000, 21000]]).boxes(CUT, &[[0, 20000, 500, 20500]]);
    assert!(refused(vec![own, pad("pad")]).contains("a cut in a well"));
}

/// A strip of metal at a tap, with its left end at a place.
fn strap(cell: Cell, [x, y]: Point, text: &str) -> Cell {
    cell.boxes(ACTIVE, &[[x, y, x + 1000, y + 1000]])
        .boxes(TAP, &[[x, y, x + 1000, y + 1000]])
        .boxes(CONTACT, &[[x + 400, y + 400, x + 600, y + 600]])
        .boxes(METAL, &[[x, y, x + 1000, y + 1000]])
        .text(ON_METAL, [x + 500, y + 500], text)
}

#[test]
fn the_substrate_does_not_join_the_grounds_of_boxes() {
    let grounds = strap(strap(Cell::new("pad"), [0, 0], "vss"), [3000, 0], "iovss");
    let found = boxed(vec![top(), grounds], &["pad"]).unwrap();
    assert_eq!(lines(&found), ["pad: met_3000_0 met_0_0 "]);
    assert!(found.unchecked.iter().any(|gap| gap.contains("`iovss`")), "{:?}", found.unchecked);
    assert!(found.unchecked.iter().any(|gap| gap.contains("`vss`")), "{:?}", found.unchecked);
    // A box with the only contact to the substrate counts, as the cells with taps in a block.
    let tap = || strap(Cell::new("pad"), [0, 0], "vss").text(ON_BULK, [2000, 500], "vnb");
    let tap = tap().boxes(ACTIVE, &[[3000, 0, 3100, 100]]);
    let found = boxed(vec![top(), tap], &["pad"]).unwrap();
    assert_eq!(lines(&found), ["pad: SUB SUB "]);
    assert!(found.unchecked.is_empty());
}

#[test]
fn a_well_without_a_text_is_named_as_not_checked() {
    let cell = pad("pad").boxes(WELL, &[[20000, 0, 24000, 4000]]);
    let cell = cell.boxes(ACTIVE, &[[21000, 1000, 22000, 2000]]);
    let cell = cell.boxes(TAP, &[[21000, 1000, 22000, 2000]]);
    let wells = top().boxes(WELL, &[[23000, 0, 28000, 4000]]).text(ON_WELL, [27000, 500], "vdd");
    let found = boxed(vec![wells, cell], &["pad"]).unwrap();
    assert_eq!(found.unchecked, ["what the `well` of `pad` is connected to"]);
    assert!(found.warnings[0].to_string().contains("no text for its `well`"));
}

#[test]
fn a_name_that_a_netlist_cannot_tell_apart_is_an_error() {
    let cells = vec![Cell::new("top").copy("nch", false, NO_TURN, [0, 0]), pad("nch")];
    let message = boxed(cells, &["nch"]).unwrap_err()[0].to_string();
    assert!(message.contains("the name of a device of this process"), "{message}");
}

#[test]
fn pieces_that_are_too_small_are_named_as_not_checked() {
    let cell = pad("pad").polygon(METAL, &[[0, 9000], [1, 9000], [0, 9001]]);
    let found = boxed(vec![top(), cell], &["pad"]).unwrap();
    assert!(found.warnings[0].to_string().contains("smaller than a unit"), "{:?}", found.warnings);
    assert_eq!(found.unchecked, ["what reaches tiny pieces of `pad`"]);
}
