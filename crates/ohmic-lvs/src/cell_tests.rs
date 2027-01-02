//! Cells compared once: cases in which this could give another answer than the flat circuits.

use ohmic_base::SourceId;
use ohmic_circuit::{Changes, LoadContext, Parsed};

use crate::{Netlist, Refusal, Report, Rules, Verdict, compare_cells, compare_flat, hierarchy};

/// An inverter with a net inside, so that there is something to compare once.
const BUFFER: &str = ".subckt buf a y vdd vss\nM1 n a vss vss nch w=1u l=1u\nM2 n a vdd vdd pch w=2u l=1u\n\
                      M3 y n vss vss nch w=1u l=1u\nM4 y n vdd vdd pch w=2u l=1u\n.ends\n";
/// The same by another hand.
const DRAWN: &str = ".subckt buf vss y a vdd\nM9 vdd k#1 y vdd pch w=2u l=1u\nM8 vss k#1 y vss nch w=1u l=1u\n\
                     M7 vdd a k#1 vdd pch w=1u l=1u m=2\nM5 k#1 a vss vss nch w=1u l=1u\n.ends\n";

fn parsed(text: &str) -> Parsed {
    let text = format!("* title\n{text}\n");
    Parsed::read("a.spice".into(), text, &Changes::default(), &LoadContext::default())
}

/// The names of the cells that were compared once, if they alone gave the answer. In any case
/// the report of the flat circuits must be the same.
fn run(
    layout: &str,
    schematic: &str,
    rules: &str,
) -> (Result<Report, Refusal>, Option<Vec<String>>) {
    let mut read = Rules::default();
    assert_eq!(read.read(SourceId(0), rules), []);
    let parsed = [parsed(layout), parsed(schematic)];
    let named = |text: &str| text.contains(".subckt top ").then_some("top");
    let cells = [named(layout), named(schematic)];
    let netlists = [0, 1].map(|side: usize| Netlist { parsed: &parsed[side], cell: cells[side] });
    let flat = compare_flat(netlists, &read);
    assert_eq!(compare_cells(netlists, &read).map(|(report, _)| report), flat);
    let found = hierarchy::compare(netlists, &read, usize::MAX);
    let names = found.map(|(report, cells)| {
        assert_eq!(Ok(&report), flat.as_ref(), "{layout}\n{schematic}");
        cells.into_iter().map(|cell| cell.name).collect()
    });
    (flat, names)
}

fn verdict(layout: &str, schematic: &str, rules: &str) -> Verdict {
    run(layout, schematic, rules).0.unwrap().verdict
}

/// They match, and the cells with these names were compared once.
fn by_cells(layout: &str, schematic: &str, rules: &str, names: &[&str]) {
    let (report, cells) = run(layout, schematic, rules);
    assert_eq!(report.unwrap().verdict, Verdict::Match, "{layout}\n{schematic}");
    assert_eq!(cells.expect("flat"), names, "{layout}\n{schematic}");
}

/// They match, but only the flat circuits show it.
fn only_flat(layout: &str, schematic: &str, rules: &str) {
    let (report, cells) = run(layout, schematic, rules);
    assert_eq!(report.unwrap().verdict, Verdict::Match, "{layout}\n{schematic}");
    assert!(cells.is_none_or(|cells| cells.is_empty()), "{layout}\n{schematic}");
}

fn differ(layout: &str, schematic: &str, rules: &str) {
    assert_eq!(verdict(layout, schematic, rules), Verdict::Mismatch, "{layout}\n{schematic}");
}

fn top(pins: &str, body: &str) -> String {
    format!(".subckt top {pins}\n{body}\n.ends")
}

#[test]
fn a_chain_of_buffers_is_compared_once() {
    let chain = |order: [usize; 3], start: &str, drawn: bool| {
        let nets = ["in".to_owned(), format!("{start}1"), format!("{start}2"), "out".to_owned()];
        let line = |at: usize| match drawn {
            true => format!("X{at} vss {} {} vdd buf", nets[at + 1], nets[at]),
            false => format!("X{at} {} {} vdd vss buf", nets[at], nets[at + 1]),
        };
        top("in out vdd vss", &order.map(line).join("\n"))
    };
    let layout = DRAWN.to_owned() + &chain([2, 0, 1], "w#", true);
    let schematic = BUFFER.to_owned() + &chain([0, 1, 2], "n", false);
    by_cells(&layout, &schematic, "", &["buf"]);
    let report = run(&layout, &schematic, "").0.unwrap();
    assert_eq!((report.nets, report.named), ([9, 9], 4));
    let pch = report.classes.iter().find(|class| class.name == "pch").unwrap();
    assert_eq!((pch.drawn, pch.devices), ([9, 6], [6, 6]));
    // A mistake in the cell has its place in the whole circuit.
    let wrong = layout.replace("M5 k#1 a vss", "M5 k#1 vdd vss");
    let report = run(&wrong, &schematic, "").0.unwrap();
    assert_eq!(report.verdict, Verdict::Mismatch);
    let names: Vec<_> = report.wrong_pins.iter().map(|pin| &pin.devices[0].name[..]).collect();
    assert!(names.contains(&"x0.m5"), "{names:?}");
    differ(&layout.replace("vss w#1 in vdd buf", "vss in w#1 vdd buf"), &schematic, "");
}

#[test]
fn cells_inside_of_cells_count_every_time() {
    let pair = ".subckt pair a y vdd vss\nX1 a m vdd vss buf\nX2 m y vdd vss buf\n.ends\n";
    let body = "X1 a b vdd vss pair\nX2 b y vdd vss pair m=2\nX3 y c vdd vss buf";
    let own = format!("{BUFFER}{pair}{}", top("a y vdd vss c", body));
    by_cells(&own, &own, "", &["buf", "pair"]);
    let two = format!("{BUFFER}{pair}{}", top("a y vdd vss c", &body.replace(" m=2", "")));
    differ(&own, &two, "");
    // One level less, in the layout only.
    let flat = body.replace("X1 a b vdd vss pair", "X1 a z vdd vss buf\nX4 z b vdd vss buf");
    let flat = format!("{BUFFER}{}{}", pair.replace("pair", "twin"), top("a y vdd vss c", &flat));
    let flat = flat.replace("vss pair m=2", "vss twin m=2");
    by_cells(&flat, &own, "", &["buf"]);
}

#[test]
fn parameters_of_all_circuits_around_make_other_cells() {
    // `res` uses `p` of whoever calls it.
    let cells = |second: &str| {
        format!(
            ".param p=5\n.subckt res a y v\nM1 a n y v nch w='p*1u' l=1u\nM2 n a v v nch w=1u l=1u\n.ends\n\
             .subckt one a y v p=1\nX1 a y v res\nX2 y n v res\nX3 n n v res\n.ends\n\
             .subckt two a y v p={second}\nX1 a y v res\nX2 y n v res\nX3 n n v res\n.ends\n{}",
            top("a b c v", "X1 a b v one\nX2 b c v two\nX3 a c v res\nX4 c a v one p=7")
        )
    };
    by_cells(&cells("2"), &cells("2"), "", &["one", "res", "two"]);
    differ(&cells("2"), &cells("3"), "");
    differ(&cells("3"), &cells("2"), "");
    let given = |value: &str| cells("2").replace("one p=7", &format!("one p={value}"));
    differ(&given("8"), &given("7"), "");
    by_cells(&given("{p+2}"), &given("7"), "", &["one", "res", "two"]);
    let around = |value: &str| cells("2").replace(".param p=5", &format!(".param p={value}"));
    differ(&around("5"), &around("6"), "");
}

#[test]
fn sizes_within_the_tolerance_do_not_lead_from_one_cell_to_another() {
    let circuit = |sizes: [f64; 2]| {
        let [a, b] = sizes;
        let cell = ".subckt c a y v w=1\nM1 n a v v nch w={w} l=1\nM2 y n v v nch w=1 l=1\n.ends\n";
        format!("{cell}{}", top("a b c v", &format!("X1 a b v c w={a}\nX2 b c v c w={b}")))
    };
    by_cells(&circuit([1.0, 1.009]), &circuit([1.005, 1.003]), "", &["c"]);
    // The first fits both, and the second only its neighbour.
    differ(&circuit([1.0, 1.009]), &circuit([1.009, 0.992]), "");
    only_flat(&circuit([1.0, 1.009]), &circuit([0.992, 1.009]), "");
}

#[test]
fn a_size_at_the_edge_of_its_tolerance_is_left_to_the_flat_circuits() {
    let circuit = |width: &str| {
        let cell = format!(
            ".subckt c a y v\nM1 n a v v nch w={width} l=1\nM2 y n v v nch w=1 l=1\n.ends\n"
        );
        cell + &top("a b c v", "X1 a b v c\nX2 b c v c")
    };
    // The tolerance is 1 %. Sums in another order could be rounded to the other side of it.
    by_cells(&circuit("1"), &circuit("0.9901"), "", &["c"]);
    only_flat(&circuit("1"), &circuit("0.99000000001"), "");
    differ(&circuit("1"), &circuit("0.98999999999"), "");
}

#[test]
fn pins_that_are_one_net_outside_change_what_is_inside() {
    // Joined outside, the two transistors inside are in parallel.
    let cell = |body: &str| format!(".subckt c a b g v\n{body}\nM3 n g v v nch w=1u l=1u\n.ends\n");
    let two = cell("M1 a n v v nch w=1u l=1u\nM2 b n v v nch w=3u l=1u");
    let other = cell("M1 a n v v nch w=2u l=1u\nM2 b n v v nch w=2u l=1u");
    let calls = |second: &str| top("x y g v", &format!("X1 x x g v c\nX2 {second} g v c"));
    by_cells(&(two.clone() + &calls("y y")), &(other.clone() + &calls("y y")), "", &["c"]);
    differ(&(two.clone() + &calls("x y")), &(other + &calls("x y")), "");
    differ(&(two.clone() + &calls("x y")), &(two.clone() + &calls("y y")), "");
    // At nothing outside, or at the net of another pin.
    by_cells(&(two.clone() + &calls("y z")), &(two.clone() + &calls("y k")), "", &["c"]);
    differ(&(two.clone() + &calls("y z")), &(two.clone() + &calls("y g")), "");
    differ(&(two.clone() + &calls("y z")), &(two + &calls("y v")), "");
}

#[test]
fn global_nets_reach_into_cells() {
    let cell = |net: &str| {
        format!(
            ".subckt c a y s\nM1 n a {net} {net} nch w=1u l=1u\nM2 y n s s nch w=1u l=1u\n.ends\n{}",
            top("a y s", "X1 a k s c\nX2 k y s c\nX3 y a vss c")
        )
    };
    let with = |names: &str, net: &str| format!(".global {names}\n{}", cell(net));
    by_cells(&with("vss vdd", "vss"), &with("vss vdd", "vss"), "", &["c"]);
    differ(&with("vss vdd", "vss"), &with("vss vdd", "vdd"), "");
    differ(&with("vss vdd", "vss"), &with("vss vdd", "s"), "");
    // Without `.global` each call has a net of this name.
    differ(&with("vss", "vss"), &with("vdd", "vss"), "");
    by_cells(&cell("gnd"), &cell("0"), "", &["c"]);
    // A port hides the global net of its name.
    let hidden = |ports: &str, call: &str| {
        let cell = format!(
            ".subckt c a y {ports}\nM1 n a vss vss nch w=1u l=1u\n\
                            M2 y n vss vss nch w=1u l=1u\n.ends\n"
        );
        format!(
            ".global vss\n{cell}{}",
            top("a y s", &format!("X1 a y {call} c\nX2 y a {call} c\nM1 a y vss vss nch w=1 l=1"))
        )
    };
    by_cells(&hidden("vss", "s"), &hidden("vss", "s"), "", &["c"]);
    differ(&hidden("vss", "s"), &hidden("s", "s"), "");
    by_cells(&hidden("vss", "vss"), &hidden("vss", "vss"), "", &["c"]);
    // Both names mean the global net here.
    by_cells(&hidden("vss", "vss"), &hidden("s", "vss"), "", &["c"]);
}

#[test]
fn devices_are_joined_across_the_border_of_cells() {
    let inverter = ".subckt inv a y v\nM1 y a v v nch w=1u l=1u\n.ends\n";
    let wide = top("a y v", "M1 y a v v nch w=3u l=1u");
    only_flat(
        &(inverter.to_owned() + &top("a y v", "X1 a y v inv\nX2 a y v inv\nX3 a y v inv")),
        &wide,
        "",
    );
    // The output of the buffer has a finger beside the cell in the layout, and two in the cell.
    let cell = |fingers: &str| {
        format!(
            ".subckt c a y v\nM1 n a v v nch w=1u l=1u\nM2 a n v v nch w=1u l=1u\n{fingers}\n.ends\n"
        )
    };
    let layout = cell("M3 y a v v nch w=1u l=1u")
        + &top("a y v", "X1 a y v c\nM1 v a y v nch w=2u l=1u\nX2 y a v c");
    let schematic = cell("M3 y a v v nch w=1u l=1u")
        + &top("a y v", "X1 a y v c\nM1 y a v v nch w=2u l=1u\nX2 y a v c");
    by_cells(&layout, &schematic, "", &["c"]);
    let one = cell("M3 y a v v nch w=3u l=1u") + &top("a y v", "X1 a y v c\nX2 y a v c");
    differ(&layout, &one, "");
    let half = ".subckt half a y v\nR1 a m 1k\nR2 m y 1k\nM1 k v v v nch w=1u l=1u\nM2 k k v v nch w=1u l=1u\n.ends\n";
    let chain = half.to_owned() + &top("a b v", "X1 a m v half\nX2 m b v half");
    let bare = half.replace("R1 a m 1k\nR2 m y 1k", "R1 a y 2k")
        + &top("a b v", "X1 a m v half\nX2 m b v half");
    only_flat(&chain, &bare, "");
    differ(&chain, &chain.replace("X2 m b", "X2 m a"), "");
}

#[test]
fn a_name_is_no_proof_that_cells_are_equal() {
    let calls = top("a y vdd vss", "X1 a k vdd vss buf\nX2 k y vdd vss buf");
    let schematic = BUFFER.to_owned() + &calls;
    let other = BUFFER.replace("M4 y n vdd", "M4 y a vdd");
    differ(&(other.clone() + &calls), &schematic, "");
    by_cells(&(other.clone() + &calls), &(other + &calls), "", &["buf"]);
    // Cells of other names are compared flat, unless a rule says that they are the same.
    let renamed = schematic.replace("buf", "my_buf");
    only_flat(&renamed, &schematic, "");
    by_cells(&renamed, &schematic, ".equal my_buf buf", &["buf"]);
    // Two names that are exchanged.
    let small = BUFFER.replace("buf", "low").replace("w=1u", "w=5u");
    let both = |a: &str, b: &str| {
        let calls = format!("X1 a k vdd vss {a}\nX2 k y vdd vss {b}");
        format!("{BUFFER}{small}{}", top("a y vdd vss", &calls))
    };
    by_cells(&both("buf", "low"), &both("buf", "low"), "", &["buf", "low"]);
    differ(&both("buf", "low"), &both("low", "buf"), "");
    let crossed =
        both("buf", "low").replace("buf", "tmp").replace("low", "buf").replace("tmp", "low");
    only_flat(&crossed, &both("buf", "low"), "");
}

#[test]
fn pins_of_a_symmetric_cell_can_be_exchanged() {
    let cell = ".subckt latch q p v\nM1 q p v v nch w=1u l=1u\nM2 p q v v nch w=1u l=1u\n\
                M3 n q v v nch w=1u l=1u\nM4 n p v v nch w=1u l=1u\n.ends\n";
    let calls = |second: &str| top("a b c v", &format!("X1 a b v latch\nX2 {second} v latch"));
    by_cells(
        &(cell.to_owned() + &calls("b c")),
        &(cell.to_owned() + &calls("b c")),
        "",
        &["latch"],
    );
    only_flat(&(cell.to_owned() + &calls("c b")), &(cell.to_owned() + &calls("b c")), "");
}

#[test]
fn boxes_left_out_devices_and_warnings_are_counted() {
    let cells = |ports: &str, nets: &str| {
        format!(
            ".subckt ram {ports}\n.ends\n.subckt c a y v\nX1 {nets} ram\nX2 y n v fill\nX3 a y v fill\n\
             M1 n y v v nch w=1u l=1u nf=2\n.ends\n{}",
            top(
                "a y v",
                "X1 a k v c wrong=1\nX2 k y v c wrong=1\nX3 a y v fill\nX4 y a v c wrong=2"
            )
        )
    };
    let (layout, schematic) = (cells("o i", "n a"), cells("i o", "a n"));
    by_cells(&layout, &schematic, ".leave_out fill", &["c"]);
    let report = run(&layout, &schematic, ".leave_out fill").0.unwrap();
    let of = |name: &str| report.classes.iter().find(|class| class.name == name).unwrap();
    assert_eq!((of("fill").left_out, of("ram").devices), ([7, 7], [3, 3]));
    assert!(of("ram").is_only_pins && of("nch").ignored == ["nf"]);
    assert_eq!(report.warnings[0].len(), 3);
    differ(&cells("i o", "n a"), &schematic, ".leave_out fill");
    // A rule makes a defined cell a box, here with pins that can be exchanged.
    let calls = |nets: &str| BUFFER.to_owned() + &top("a b c", &format!("X1 {nets} c c buf"));
    only_flat(&calls("b a"), &calls("a b"), ".device buf kind=cell\n.permute buf a y");
    differ(&calls("b a"), &calls("a b"), ".device buf kind=cell");
    by_cells(
        &cells("o i", "a n").replace("i2", ""),
        &schematic,
        ".leave_out fill\n.permute ram i o",
        &["c"],
    );
}

#[test]
fn definitions_in_cells_conditions_and_optional_ports_are_read_right() {
    let cell = |big: &str| {
        format!(
            ".subckt c a y v big=0\n.subckt in a y v\nM1 n a v v nch w=1u l=1u\nM2 y n v v nch w=1u l=1u\n.ends\n\
             X1 a m v in\n.if (big==1)\nX2 m y v in\n.else\nM3 y m v v nch w=1u l=1u\n.endif\n.ends\n{}",
            top("a b d v", &format!("X1 a b v c\nX2 b d v c big={big}\nX3 a d v c big=1"))
        )
    };
    by_cells(&cell("1"), &cell("1"), "", &["c"]);
    by_cells(&cell("0"), &cell("0"), "", &["c"]);
    differ(&cell("0"), &cell("1"), "");
}

#[test]
fn a_main_circuit_keeps_its_names() {
    let body = "X1 a k vdd vss buf\nX2 k y vdd vss buf";
    let main = format!("{BUFFER}{body}");
    by_cells(&main, &(BUFFER.to_owned() + &top("a y vdd vss", body)), "", &["buf"]);
    // The pin is a net inside of a cell of the main circuit.
    let pins = |name: &str| BUFFER.to_owned() + &top(&format!("a y vdd vss {name}"), body);
    let inner = pins("x1.n");
    let (report, cells) = run(&main, &inner, "");
    assert_eq!((report.unwrap().verdict, cells), (Verdict::Mismatch, None));
}

#[test]
fn errors_are_those_of_the_flat_circuits() {
    let deep = |levels: usize| {
        let mut text = ".subckt c0 a b\nR1 a n 1k\nM1 n b b b nch w=1u l=1u\n.ends\n".to_owned();
        for level in 1..=levels {
            text += &format!(
                ".subckt c{level} a b\nX1 a b c{}\nX2 b a c{}\n.ends\n",
                level - 1,
                (level - 1) / 2
            );
        }
        text + &top("a b", &format!("X1 a b c{}", levels))
    };
    for (own, is_fine) in [
        (deep(3), true),
        (".subckt c a b\nX1 a b c\nX2 b a c\n.ends\n".to_owned() + &top("a b", "X1 a b c"), false),
        (
            ".subckt c a b\nR1 a b {x}\n.ends\n".to_owned() + &top("a b", "X1 a b c\nX2 a b c"),
            false,
        ),
        (".subckt c a b\nR1 a b 1\n.ends\n".to_owned() + &top("a b", "X1 a b c m=9000000"), false),
        (".subckt c a b\nX1 a b d\n.ends\n".to_owned() + &top("a b", "X1 a b c\nX2 a b c"), false),
        (".subckt c a b\n.ends\n".to_owned() + &top("a b", ""), false),
    ] {
        let (report, cells) = run(&own, &own, "");
        assert_eq!(report.is_ok(), is_fine, "{own}");
        assert!(is_fine || cells.is_none());
    }
}

#[test]
fn a_ring_has_one_value_in_whatever_order_it_is_joined() {
    // Flat, the net `m` of the schematic comes before `y`, and by cells behind it.
    let cells = ".subckt r a b\nR1 a m 1k\nR2 m b 2k\n.ends\n\
                 .subckt c x v\nM1 k x v v nch w=1u l=1u\nX1 k z r\nR3 z y 4k\nR4 y k 8k\n.ends\n";
    let drawn = ".subckt c x v\nM1 k x v v nch w=1u l=1u\nR3 z y 4k\nR2 m z 2k\nR4 y k 8k\nR1 k m 1k\n.ends\n";
    let calls = top("a b v", "X1 a v c\nX2 b v c");
    by_cells(&(drawn.to_owned() + &calls), &(cells.to_owned() + &calls), "", &["c"]);
    let other = drawn.replace("8k", "9k");
    differ(&(other + &calls), &(cells.to_owned() + &calls), "");
}

#[test]
fn many_cells_with_other_parameters_are_told_apart_by_their_sizes() {
    // 200 cells on each side. With a comparison of each pair this would take 200 * 200 * 8 devices.
    let link = |at: usize| format!("M{at} k{} k{at} v v nch w={{w*{at}}} l=1\n", at + 1);
    let chain: String = (1..9).map(link).collect();
    let cell = format!(".subckt c k1 k9 v w=1\n{chain}.ends\n");
    let call =
        |at: usize| format!("X{at} n{at} n{} v c w={}\n", at + 1, 1.05_f64.powi(at as i32 % 200));
    let circuit = cell + &top("n0 v", &(0..2000).map(call).collect::<String>());
    let parsed = [parsed(&circuit), parsed(&circuit)];
    let netlists = [0, 1].map(|side: usize| Netlist { parsed: &parsed[side], cell: Some("top") });
    let (report, cells) = compare_cells(netlists, &Rules::default()).unwrap();
    assert_eq!((report.verdict, cells[0].calls), (Verdict::Match, [2000, 2000]));
}
