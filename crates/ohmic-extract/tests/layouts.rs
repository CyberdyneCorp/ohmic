//! Devices drawn by hand in SKY130, and what is found in them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{Cell, EIGHTH, HALF, NO_TURN, QUARTER, errors, file, find, lines, try_find};
use ohmic_extract::Options;

const NWELL: (u16, u16) = (64, 20);
const DNWELL: (u16, u16) = (64, 18);
const DIFF: (u16, u16) = (65, 20);
const TAP: (u16, u16) = (65, 44);
const POLY: (u16, u16) = (66, 20);
const LICON: (u16, u16) = (66, 44);
const NPC: (u16, u16) = (95, 20);
const LI: (u16, u16) = (67, 20);
const MCON: (u16, u16) = (67, 44);
const MET1: (u16, u16) = (68, 20);
const MET1_TEXT: (u16, u16) = (68, 5);
const VIA3: (u16, u16) = (70, 44);
const MET3: (u16, u16) = (70, 20);
const MET4: (u16, u16) = (71, 20);
const CAPM: (u16, u16) = (89, 44);
const NSDM: (u16, u16) = (93, 44);
const PSDM: (u16, u16) = (94, 20);
const HVTP: (u16, u16) = (78, 44);
const LI_TEXT: (u16, u16) = (67, 5);

/// The inverter of `examples/lvs/inverter.spice`: its wide transistor has two fingers.
fn inverter() -> Cell {
    Cell::new("inverter")
        .boxes(NWELL, &[[-200, 1250, 1600, 3400]])
        .boxes(DIFF, &[[100, 200, 850, 850], [100, 1500, 1270, 2500]])
        .boxes(TAP, &[[500, -190, 900, -20], [500, 3015, 900, 3185]])
        .boxes(NSDM, &[[0, 100, 950, 950], [400, 2900, 1000, 3300]])
        .boxes(PSDM, &[[0, 1400, 1400, 2600], [400, -300, 1000, 80]])
        .boxes(HVTP, &[[0, 1400, 1500, 2600]])
        .boxes(POLY, &[[400, 50, 550, 2700], [820, 1370, 970, 2700], [400, 2650, 970, 2800]])
        .boxes(POLY, &[[150, 1050, 550, 1300]])
        .boxes(NPC, &[[100, 990, 470, 1360]])
        .boxes(LICON, &[[200, 1090, 370, 1260], [185, 400, 355, 570], [650, 400, 820, 570]])
        .boxes(LICON, &[[185, 1900, 355, 2070], [600, 1900, 770, 2070], [1030, 1900, 1200, 2070]])
        .boxes(LICON, &[[600, -190, 770, -20], [600, 3015, 770, 3185]])
        .boxes(LI, &[[120, 1010, 420, 1340], [600, 350, 870, 2120]])
        .boxes(LI, &[[150, -200, 390, 620], [-200, -200, 1600, 0]])
        .boxes(LI, &[[150, 1850, 390, 3200], [1000, 1850, 1250, 3200], [-200, 3000, 1600, 3200]])
        .text(LI_TEXT, [270, 1170], "A")
        .text(LI_TEXT, [700, 1200], "Y")
        .text(LI_TEXT, [0, -100], "VSS")
        .text(LI_TEXT, [0, 3100], "VDD")
}

/// A transistor with its gate on `poly` and both ends on `li`, 0.5 by 0.15.
fn transistor() -> Cell {
    Cell::new("fet")
        .boxes(DIFF, &[[0, 0, 850, 500]])
        .boxes(NSDM, &[[-100, -100, 950, 600]])
        .boxes(POLY, &[[350, -150, 500, 650]])
        .boxes(LICON, &[[100, 160, 270, 330], [600, 160, 770, 330]])
        .boxes(LI, &[[80, 100, 290, 400], [580, 100, 790, 400]])
}

#[test]
fn an_inverter_has_its_transistors_nets_and_pins() {
    let found = try_find("sky130", vec![inverter()], &Options::default()).unwrap();
    assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    assert_eq!(
        lines(&found),
        [
            "nfet_01v8: VSS A Y VSS w=0.65 l=0.15",
            "pfet_01v8_hvt: VDD A Y VDD w=1 l=0.15",
            "pfet_01v8_hvt: Y A VDD VDD w=1 l=0.15",
        ]
    );
    let netlist = found.netlist("a note");
    assert!(netlist.starts_with("* a note\n.subckt inverter A VDD VSS Y\nX1_400_200 VSS A Y VSS "));
    assert!(netlist.ends_with(".ends\n"));
}

/// Set `OHMIC_WRITE_EXAMPLES` to write the file again.
#[test]
fn the_example_is_this_inverter() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = path.join("../../examples/lvs/inverter.gds");
    let drawn = file(vec![inverter()]);
    if std::env::var_os("OHMIC_WRITE_EXAMPLES").is_some() {
        std::fs::write(&path, &drawn).unwrap();
    }
    assert!(std::fs::read(&path).unwrap() == drawn, "{} is out of date", path.display());
}

#[test]
fn copies_of_a_cell_are_as_many_devices() {
    let top = Cell::new("top")
        .copy("fet", false, NO_TURN, [0, 0])
        .copy("fet", true, QUARTER, [5000, 0])
        .copy("fet", false, HALF, [10_000, 0])
        .array("fet", [3, 2], [0, 5000], [2000, 3000]);
    let (devices, warnings) = find("sky130", vec![top, transistor()]);
    assert_eq!(devices.len(), 9);
    assert!(devices.iter().all(|line| line.ends_with("VSUBS w=0.5 l=0.15")), "{devices:?}");
    assert!(warnings.is_empty());
}

#[test]
fn wires_of_all_shapes_connect() {
    // From one end over a slanted path on the first metal to the other end, and to the gate.
    let straight = Cell::new("top")
        .copy("fet", false, NO_TURN, [0, 0])
        .boxes(MCON, &[[100, 200, 270, 370], [600, 200, 770, 370]])
        .path(MET1, 200, &[[185, 285], [185, 1000], [400, 1215], [685, 1215], [685, 285]]);
    let (devices, _) = find("sky130", vec![straight, transistor()]);
    let [device] = &devices[..] else { panic!("{devices:?}") };
    let words: Vec<_> = device.split(' ').collect();
    assert!(words[1] == words[3] && words[1].starts_with("met1_"), "{device}");
    // A via that only touches the edge of a wire does not connect it.
    let beside = Cell::new("top")
        .copy("fet", false, NO_TURN, [0, 0])
        .boxes(MCON, &[[790, 200, 960, 370]])
        .boxes(MET1, &[[780, 200, 960, 370]])
        .text(MET1_TEXT, [900, 300], "out");
    let (devices, _) = find("sky130", vec![beside, transistor()]);
    assert!(!devices[0].contains("out"), "{devices:?}");
}

#[test]
fn labels_tell_opens_and_shorts() {
    let two = |second: &str| {
        Cell::new("top").copy("fet", false, NO_TURN, [0, 0]).text(LI_TEXT, [185, 200], "vdd").text(
            LI_TEXT,
            [685, 200],
            second,
        )
    };
    let (devices, warnings) = find("sky130", vec![two("VDD"), transistor()]);
    assert_eq!(devices, ["nfet_01v8: vdd poly_350_n150 VDD__2 VSUBS w=0.5 l=0.15"]);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("the pieces of `VDD` are not connected"), "{warnings:?}");
    let joined = Options { joined: vec!["Vdd".into()], ..Options::default() };
    let found = try_find("sky130", vec![two("VDD"), transistor()], &joined).unwrap();
    assert!(found.warnings.is_empty() && found.ports.len() == 1);
    assert_eq!(found.devices[0].nets[0], found.devices[0].nets[2]);
    let shorted = || vec![two("out").boxes(LI, &[[185, 150, 685, 250]]), transistor()];
    let found = try_find("sky130", shorted(), &Options::default()).unwrap();
    let further: Vec<_> =
        found.further.iter().map(|(net, more)| (&*found.nets[*net], more)).collect();
    assert_eq!(further, [("out", &vec!["vdd".to_owned()])]);
    let (_, warnings) = find("sky130", shorted());
    assert!(warnings[0].contains("`out` and `vdd` are one net, a short"), "{warnings:?}");
    let lost = two("out").text(MET1_TEXT, [0, 0], "in");
    let (_, warnings) = find("sky130", vec![lost, transistor()]);
    assert!(warnings[0].contains("the label `in` is not on `met1`"), "{warnings:?}");
}

/// Two nets with one name would be a short that nobody drew.
#[test]
fn no_two_nets_have_one_name() {
    let top = Cell::new("top")
        .copy("fet", false, NO_TURN, [0, 0])
        .text(LI_TEXT, [185, 200], "vsubs")
        .text(LI_TEXT, [685, 200], "poly_350_N150");
    let (devices, _) = find("sky130", vec![top, transistor()]);
    let nets = "vsubs poly_350_n150__2 poly_350_N150 VSUBS__2";
    assert_eq!(devices, [format!("nfet_01v8: {nets} w=0.5 l=0.15")]);
}

#[test]
fn a_deep_well_separates_the_substrate_inside() {
    let ring = [[-2000, -2000, 3000, -1000], [-2000, 2000, 3000, 3000]];
    let sides = [[-2000, -2000, -1000, 3000], [2000, -2000, 3000, 3000]];
    let top = |sides: &[[i32; 4]]| {
        Cell::new("top")
            .copy("fet", false, NO_TURN, [0, 0])
            .boxes(DNWELL, &[[-1500, -1500, 2500, 2500]])
            .boxes(NWELL, &ring)
            .boxes(NWELL, sides)
    };
    let bulk =
        |cell| find("sky130", vec![cell, transistor()]).0[0].split(' ').nth(4).map(String::from);
    assert_eq!(bulk(top(&sides)).as_deref(), Some("pwell_n1000_n1000"));
    // With a gap in the ring it is connected to the substrate around it.
    assert_eq!(bulk(top(&sides[..1])).as_deref(), Some("VSUBS"));
}

#[test]
fn passive_devices_have_their_sizes() {
    // A plate with a via, above a wire that has a via of its own.
    let capacitor = Cell::new("cap")
        .boxes(MET3, &[[0, 0, 7000, 4000]])
        .boxes(CAPM, &[[500, 500, 5500, 3500]])
        .boxes(VIA3, &[[2000, 2000, 2200, 2200], [6000, 2000, 6200, 2200]])
        .boxes(MET4, &[[1500, 1500, 3000, 3000], [5800, 1500, 6500, 3000]])
        .text((71, 5), [1600, 1600], "top")
        .text((71, 5), [6000, 1600], "bottom");
    assert_eq!(find("sky130", vec![capacitor]).0, ["cap_mim_m3_1: top bottom w=3 l=5"]);

    // A strip of 0.35 um, which is a model of its own, and one between two sizes.
    let resistor = |width: i32| {
        Cell::new("res")
            .boxes(POLY, &[[0, 0, 6000, width]])
            .boxes((86, 20), &[[-200, -200, 6200, 2000]])
            .boxes(PSDM, &[[-200, -200, 6200, 2000]])
            .boxes((66, 13), &[[1000, -100, 4500, 1900]])
    };
    let ends = "poly_0_0 poly_4500_0 VSUBS";
    let found = |width| find("sky130", vec![resistor(width)]).0;
    assert_eq!(found(350), [format!("res_high_po_0p35: {ends} l=3.5")]);
    assert_eq!(found(500), [format!("res_high_po: {ends} w=0.5 l=3.5")]);

    let diode = Cell::new("diode")
        .boxes(DIFF, &[[0, 0, 1000, 600]])
        .boxes(NSDM, &[[-100, -100, 1100, 700]])
        .boxes((81, 23), &[[-100, -100, 1100, 700]]);
    assert_eq!(find("sky130", vec![diode]).0, ["diode_pw2nd_05v5: VSUBS nsd_0_0 area=0.6 pj=3.2"]);

    // Polysilicon over a well with contacts to it.
    let varactor = Cell::new("var")
        .boxes(NWELL, &[[-500, -500, 2500, 2000]])
        .boxes(TAP, &[[0, 0, 1500, 1000]])
        .boxes(NSDM, &[[-100, -100, 1600, 1100]])
        .boxes(POLY, &[[500, -200, 1000, 1200]]);
    let nets = "poly_500_n200 ntap_0_0 VSUBS";
    assert_eq!(find("sky130", vec![varactor]).0, [format!("cap_var_lvt: {nets} w=1 l=0.5")]);
}

#[test]
fn a_bent_gate_has_the_width_of_its_middle() {
    let bent = Cell::new("bent")
        .boxes(DIFF, &[[0, 0, 3000, 3000]])
        .boxes(NSDM, &[[-100, -100, 3100, 3100]])
        .boxes(POLY, &[[1000, -200, 1200, 1500], [1000, 1300, 3200, 1500]]);
    // Inside it is 1.8 + 1.3 long, outside 2 + 1.5, and its area is 0.66.
    assert_eq!(
        find("sky130", vec![bent]).0,
        ["nfet_01v8: nsd_0_0 poly_1000_n200 nsd_1200_0 VSUBS w=3.3 l=0.2"]
    );
}

#[test]
fn edges_at_any_angle_are_stairs_with_a_warning() {
    // A gate that goes 1 to the right for 3 up. Its real width is 1.054 and its length 0.19.
    let gate = [[1000, -300], [1200, -300], [1600, 900], [1400, 900]];
    let slanted = Cell::new("any")
        .boxes(DIFF, &[[0, 0, 3000, 600]])
        .boxes(NSDM, &[[-100, -100, 3100, 700]])
        .polygon(POLY, &gate);
    let found = try_find("sky130", vec![slanted], &Options::default()).unwrap();
    let [width, length] = [0, 1].map(|at: usize| found.devices[0].sizes[at].1);
    let real = (0.6 * 10f64.sqrt() / 3.0, 0.6 / 10f64.sqrt());
    assert!((width / real.0 - 1.0).abs() < 0.09, "{width}");
    assert!((width * length / 0.12 - 1.0).abs() < 0.01, "{length}");
    assert!(found.warnings[0].to_string().contains("angles other than 45"), "{:?}", found.warnings);
}

/// Each long edge at an odd angle has tens of thousands of steps. Comparing all of them with each
/// other took minutes.
#[test]
fn large_shapes_at_odd_angles_take_no_time() {
    let outer = [[0, 0], [90_000, 40_000], [130_000, 130_000], [40_000, 90_000]];
    let shapes = (0..4).fold(Cell::new("ring"), |cell, at| {
        cell.polygon(MET1, &outer.map(|[x, y]| [x + 700 * at, y - 300 * at]))
    });
    let shapes = shapes.text(MET1_TEXT, [65_000, 65_000], "ring");
    let found = try_find("sky130", vec![shapes], &Options::default()).unwrap();
    assert_eq!((found.nets.len(), found.devices.len()), (1, 0));
}

#[test]
fn what_would_make_a_wrong_netlist_is_an_error() {
    let top = |cell: &str, turn| Cell::new("top").copy(cell, false, turn, [0, 0]);
    let plain = |layer, shape: [i32; 4]| {
        Cell::new("top").copy("fet", false, NO_TURN, [0, 0]).boxes(layer, &[shape])
    };
    for (cells, part) in [
        (vec![top("other", NO_TURN)], "`top` uses the cell `other`, which is not in the file"),
        (vec![top("fet", EIGHTH), transistor()], "turned by 45 degrees"),
        (
            vec![plain((81, 57), [0, 0, 850, 500]), transistor()],
            "at (0.350, 0.000) um: transistors with an extended drain are not supported",
        ),
        (vec![plain(PSDM, [0, 0, 850, 500]), transistor()], "polysilicon crosses diffusion"),
        // Diffusion without an end beside the gate.
        (vec![plain(POLY, [-50, -50, 900, 550]), transistor()], "has no `nsd` to connect it to"),
        // A gate like a cross has four corners of diffusion around it.
        (vec![plain(POLY, [-50, 200, 900, 300]), transistor()], "touches 4 pieces of `nsd`"),
        (vec![Cell::new("one"), Cell::new("two")], "several cells to choose from: `one`, `two`"),
        (vec![Cell::new("empty")], "`empty` has no shape on a layer that the rules name"),
        (
            vec![Cell::new("bow").polygon(LI, &[[0, 0], [400, 400], [400, 0], [0, 300]])],
            "crosses itself",
        ),
        (vec![Cell::new("x").copy("x", false, NO_TURN, [0, 0])], "the layout has no cell"),
    ] {
        let found = errors("sky130", cells);
        assert!(found.contains(part), "{part}: {found}");
    }
    let named = Options { cell: Some("X".into()), ..Options::default() };
    let own = Cell::new("x").copy("x", false, NO_TURN, [0, 0]);
    let found = try_find("sky130", vec![own], &named).unwrap_err();
    assert!(found[0].to_string().contains("`x` contains itself"), "{found:?}");
}

#[test]
fn unknown_layers_are_a_warning() {
    let (devices, warnings) = find("sky130", vec![transistor().boxes((200, 7), &[[0, 0, 10, 10]])]);
    assert_eq!(devices.len(), 1);
    assert_eq!(warnings, ["the rules do not name these layers: 200/7"]);
}

/// A test cell often has the name of its device, and no subcircuit can contain itself.
#[test]
fn a_cell_with_the_name_of_its_device_gets_another_one() {
    let cell =
        Cell::new("nch").boxes((1, 0), &[[0, 0, 900, 500]]).boxes((2, 0), &[[300, -50, 400, 600]]);
    let rules = "unit 1u\nlayer active 1/0\nlayer gate 2/0\nwire sd = active & !gate\n\
                 wire poly = gate\nwire bulk = !gate | gate\nground bulk sub = bulk\n\
                 device nch transistor = active & gate pins edge:sd poly edge:sd bulk\n";
    let found = try_find(rules, vec![cell], &Options::default()).unwrap();
    let netlist = found.netlist("x");
    assert!(
        netlist.contains(".subckt nch_cell\n") && netlist.contains(" nch w=0.5 l=0.1"),
        "{netlist}"
    );
}

#[test]
fn a_via_that_only_touches_a_wire_is_a_warning() {
    // The contact ends where the metal begins.
    let beside = |right: i32| {
        Cell::new("top")
            .boxes(LI, &[[0, 0, 1000, 300]])
            .boxes(MCON, &[[500, 50, 670, 220]])
            .boxes(MET1, &[[670, 0, 1500, 300], [0, 0, right, 300]])
            .copy("fet", false, NO_TURN, [0, 1000])
    };
    let (_, warnings) = find("sky130", vec![beside(400), transistor()]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("`mc` and `met1` touch without lying over each other"));
    assert!(warnings[0].starts_with("at (0.670, 0.050) um"), "{}", warnings[0]);
    let (_, warnings) = find("sky130", vec![beside(700), transistor()]);
    assert!(warnings.is_empty(), "the other metal joins both: {warnings:?}");
}

#[test]
fn pieces_with_only_a_corner_in_common_are_a_warning() {
    let wires = |left: i32| {
        Cell::new("top").boxes(MET1, &[[0, 0, 500, 500], [left, 500, 1000, 1000]]).copy(
            "fet",
            false,
            NO_TURN,
            [0, 2000],
        )
    };
    let (_, warnings) = find("sky130", vec![wires(500), transistor()]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("two pieces of `met1` have only a corner in common"));
    for left in [499, 501] {
        let (_, warnings) = find("sky130", vec![wires(left), transistor()]);
        assert!(warnings.is_empty(), "{left}: {warnings:?}");
    }
}

#[test]
fn a_marked_substrate_is_not_the_one_around_it() {
    const SUBCUT: (u16, u16) = (81, 53);
    // Two transistors, each with a contact to the substrate under it.
    let top = || {
        Cell::new("top")
            .copy("fet", false, NO_TURN, [0, 0])
            .copy("fet", false, NO_TURN, [5000, 0])
            .text(LI_TEXT, [200, -500], "GND")
            .text(LI_TEXT, [5200, -500], "AGND")
    };
    let part = || {
        transistor()
            .boxes(TAP, &[[100, -700, 400, -400]])
            .boxes(PSDM, &[[0, -800, 500, -300]])
            .boxes(LICON, &[[160, -640, 330, -470]])
            .boxes(LI, &[[100, -700, 400, -400]])
    };
    let grounds = |lines: &[String]| {
        lines.iter().map(|line| line.split(' ').nth(4).unwrap().to_owned()).collect::<Vec<_>>()
    };
    let (shorted, warnings) = find("sky130", vec![top(), part()]);
    assert_eq!(grounds(&shorted), ["AGND", "AGND"]);
    assert!(warnings.iter().any(|text| text.contains("one net, a short")), "{warnings:?}");
    let cut = top().boxes(SUBCUT, &[[4000, -1500, 7000, 1500]]);
    let (found, warnings) = find("sky130", vec![cut, part()]);
    assert_eq!(grounds(&found), ["GND", "AGND"]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A cell in a cell, `levels` in all with the transistor in the middle.
fn nested(levels: usize, counts: [u16; 2]) -> Vec<Cell> {
    let name = |level: usize| if level == 1 { "fet".into() } else { format!("c{level}") };
    let around = (2..=levels)
        .map(|level| Cell::new(&name(level)).array(&name(level - 1), counts, [0, 0], [3000, 3000]));
    std::iter::once(transistor()).chain(around).collect()
}

#[test]
fn cells_can_lie_inside_each_other_to_a_limit() {
    assert_eq!(find("sky130", nested(500, [1, 1])).0.len(), 1);
    let message = errors("sky130", nested(501, [1, 1]));
    assert!(message.contains("more than 500 cells lie inside each other"), "{message}");
}

/// The file is small, and the plane would have 10^16 transistors.
#[test]
fn a_layout_has_a_limit_of_size() {
    let message = errors("sky130", nested(9, [100, 100]));
    assert!(message.contains("corners in") && message.contains("at most"), "{message}");
    // Even more than any number has.
    assert!(errors("sky130", nested(40, [30_000, 1])).contains("at most"));
    assert_eq!(find("sky130", nested(2, [20, 30])).0.len(), 600);
    // Empty cells have no corners, but each of them takes time.
    let mut empty = nested(4, [30_000, 30_000]);
    empty[0] = Cell::new("fet");
    assert!(errors("sky130", empty).contains("at most"));
}
