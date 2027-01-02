//! Schematics in Verilog.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::Path;

use ohmic_base::SourceId;
use ohmic_circuit::{Changes, LoadContext, Parsed, SourceFile};
use ohmic_lvs::{
    Drawn, Netlist, Refusal, Report, Rules, Verdict, compare_cells, compare_flat, is_verilog,
    read_verilog,
};

/// Two cells, with supplies as pins.
const CELLS: &str = "* cells
.subckt inv A Y VDD VSS
M1 Y A VSS VSS nch w=1u l=0.15u
M2 Y A VDD VDD pch w=2u l=0.15u
.ends
.subckt nand A B Y VDD VSS
M1 Y A n VSS nch w=2u l=0.15u
M2 n B VSS VSS nch w=3u l=0.15u
M3 Y A VDD VDD pch w=2u l=0.15u
M4 Y B VDD VDD pch w=2u l=0.15u
.ends
.subckt fill VDD VSS
.ends
";
const SUPPLIES: &str = ".supply vdd vdd constant=1\n.supply vss vss constant=0\n";

fn file(name: &str, text: &str) -> SourceFile {
    SourceFile { path: name.into(), text: text.into() }
}

fn rules(text: &str) -> Rules {
    let mut rules = Rules::default();
    assert_eq!(rules.read(SourceId(0), text), []);
    rules
}

fn drawn(verilog: &str, libraries: &[(&str, &str)], given: &str) -> Result<Drawn, Vec<String>> {
    let libraries: Vec<_> = libraries.iter().map(|(name, text)| file(name, text)).collect();
    let context = LoadContext::default();
    read_verilog(file("top.v", verilog), &libraries, &rules(given), &context)
        .map_err(|wrong| wrong.found.iter().map(ToString::to_string).collect())
}

/// Compares a layout with a schematic that has the cells above. The layout has them, too.
fn compared(layout: &str, verilog: &str, given: &str) -> Report {
    with_library(layout, verilog, &[("cells.spice", CELLS)], given)
}

fn with_library(layout: &str, verilog: &str, libraries: &[(&str, &str)], given: &str) -> Report {
    let layout = format!("* layout\n{layout}\n{}", CELLS.trim_start_matches("* cells\n"));
    let layout =
        Parsed::read("top.spice".into(), layout, &Changes::default(), &LoadContext::default());
    let schematic = drawn(verilog, libraries, given).unwrap_or_else(|found| panic!("{found:#?}"));
    let netlists = [
        Netlist::new(&layout, Some("top")),
        Netlist::new(&schematic.parsed, Some("top")).with_origin(&schematic.origin),
    ];
    let flat = compare_flat(netlists, &rules(given)).unwrap_or_else(|found| panic!("{found:#?}"));
    let (report, _) = compare_cells(netlists, &rules(given)).unwrap();
    assert_eq!(report, flat);
    report
}

fn is_same(layout: &str, verilog: &str, given: &str) {
    let report = compared(layout, verilog, given);
    assert_eq!(report.verdict, Verdict::Match, "{report:#?}");
}

fn differs(layout: &str, verilog: &str, given: &str) -> Report {
    let report = compared(layout, verilog, given);
    assert_eq!(report.verdict, Verdict::Mismatch, "{verilog}");
    assert!(report.has_reason(), "{report:#?}");
    report
}

/// The first error.
fn refused(verilog: &str, given: &str) -> String {
    refused_with(verilog, &[("cells.spice", CELLS)], given)
}

fn refused_with(verilog: &str, libraries: &[(&str, &str)], given: &str) -> String {
    match drawn(verilog, libraries, given) {
        Ok(_) => panic!("accepted: {verilog}"),
        Err(found) => found[0].clone(),
    }
}

const CHAIN: &str = ".subckt top a y vdd vss
X1 a n vdd vss inv
X2 n y vdd vss inv
.ends";

#[test]
fn ports_and_connections_can_be_written_in_all_ways() {
    for verilog in [
        "module top(a,y,vdd,vss); input a; output y; inout vdd,vss; wire n;
         inv x1(.A(a),.Y(n),.VDD(vdd),.VSS(vss)); inv x2(.A(n),.Y(y),.VDD(vdd),.VSS(vss)); endmodule",
        // Pins of a library have no case, and `n` is an implicit net.
        "module top(input a, output wire y, inout vdd, vss);
         inv x1(.a(a),.y(n),.vdd(vdd),.vss(vss)), x2(.a(n),.y(y),.vdd(vdd),.vss(vss)); endmodule",
        // In the order that the library has.
        "(* top *) module top(a,y,vdd,vss); input a; output y; inout vdd; inout vss; wire n;
         inv x1(a,n,vdd,vss); /* one */ (* keep = 1 *) inv x2(n,y,vdd,vss); // two\nendmodule",
        // Capital letters are others, and escaped names end with a space.
        r"module top(a,y,vdd,vss); input a; output y; inout vdd,vss; wire A, \x1.n ;
         inv \u/1 (.A(a),.Y(\x1.n ),.VDD(vdd),.VSS(vss)); assign A = \x1.n ;
         inv x2(.A(A),.Y(y),.VDD(vdd),.VSS(vss)); endmodule",
        // Modules in modules, and a module that is only a wire.
        "module link(p,q); input p; output q; assign q = p; endmodule
         module two(i,o,vdd,vss); input i; output o; inout vdd,vss; wire k, m;
         inv x1(i,k,vdd,vss); link l(k,m); inv x2(m,o,vdd,vss); endmodule
         module top(a,y,vdd,vss); input a; output y; inout vdd,vss;
         two x(.i(a),.o(y),.vdd(vdd),.vss(vss)); endmodule",
    ] {
        is_same(CHAIN, verilog, "");
        // The same with both inverters in parallel is something else.
        differs(
            ".subckt top a y vdd vss\nX1 a y vdd vss inv\nX2 a y vdd vss inv\n.ends",
            verilog,
            "",
        );
    }
}

#[test]
fn buses_are_bits_in_their_order() {
    let layout = ".subckt top d[0] d[1] d<2> q[2] q[1] q[0] vdd vss
X0 d[0] q[0] vdd vss inv
X1 d[1] q[1] vdd vss inv
X2 d<2> q[2] vdd vss inv
.ends";
    let bits = "module top(d,q); input [2:0] d; output [2:0] q; wire [0:2] w;";
    let inverters =
        "inv x0(.A(d[0]),.Y(q[0])); inv x1(.A(d[1]),.Y(w[1])); inv x2(.A(d[2]),.Y(w[0]));";
    let with_supplies = format!("{SUPPLIES}.supply vdd vdd\n");
    is_same(
        layout,
        &format!("{bits} {inverters} assign q[2:1] = w[0:1]; endmodule"),
        &with_supplies,
    );
    differs(
        layout,
        &format!("{bits} {inverters} assign q[2:1] = {{w[1],w[0]}}; endmodule"),
        SUPPLIES,
    );

    let three = "module three(p,z); parameter N = 3; input [N-1:0] p; output [N-1:0] z;
        inv x0(.A(p[0]),.Y(z[0])); inv x1(.A(p[1]),.Y(z[1])); inv x2(.A(p[2]),.Y(z[2])); endmodule";
    for (pins, is_right) in [
        (".p(d),.z(q)", true),
        (".p({d[2:1],d[0]}),.z({q[2],q[1:0]})", true),
        (".p({d[1:0],d[2]}),.z({q[1:0],q[2]})", true),
        (".p({d[1:0],d[2]}),.z(q)", false),
        (".p({d[0],d[1],d[2]}),.z(q)", false),
    ] {
        let verilog = format!(
            "{three} module top(d,q); input [2:0] d; output [2:0] q; three x({pins}); endmodule"
        );
        let verdict = compared(layout, &verilog, SUPPLIES).verdict;
        assert_eq!(verdict == Verdict::Match, is_right, "{pins}");
    }
}

#[test]
fn supplies_come_from_rules() {
    let inner = "module top(a,y); input a; output y; wire n;
        inv x1(.A(a),.Y(n)); inv x2(.A(n),.Y(y)); endmodule";
    is_same(CHAIN, inner, SUPPLIES);
    // The supplies of the layout are exchanged.
    differs(
        ".subckt top a y vss vdd\nX1 a n vdd vss inv\nX2 n y vss vdd inv\n.ends",
        inner,
        SUPPLIES,
    );
    differs(
        &CHAIN.replace("y vdd vss\n", "y vss vdd\n").replace("X1 a n vdd vss", "X1 a n vss vdd"),
        inner,
        SUPPLIES,
    );
    let found = refused(inner, "");
    assert!(found.starts_with("error[E1611]") && found.contains("`vdd` of `inv`"), "{found}");
    // One of two is not enough.
    assert!(refused(inner, ".supply vdd vdd").contains("`vss` of `inv`"));
    // An empty pair of parentheses is no way around that.
    let open = "module top(a,y); input a; output y; inv x1(.A(a),.Y(y),.VDD()); endmodule";
    assert!(refused(open, SUPPLIES).starts_with("error[E1611]"));
    // A wire of this name inside could be something else.
    let wire = "module top(a,y); input a; output y; wire vdd; inv x1(.A(a),.Y(y)); endmodule";
    assert!(refused(wire, SUPPLIES).contains("is a wire of this module"));
}

#[test]
fn supplies_reach_modules_inside() {
    let inside = "module one(i,o); input i; output o; inv x(.A(i),.Y(o)); endmodule
        module top(a,y,vdd,vss); input a; output y; inout vdd,vss; wire n;
        one x1(a,n); one x2(.i(n),.o(y)); endmodule";
    is_same(CHAIN, inside, SUPPLIES);
    // A port for it is not mentioned either.
    let port = "module one(i,o,vdd); input i; output o; inout vdd; inv x(.A(i),.Y(o)); endmodule
        module top(a,y,vss,vdd); input a; output y; inout vdd,vss; wire n;
        one x1(.i(a),.o(n)); one x2(.i(n),.o(y),.vdd(vdd)); endmodule";
    is_same(CHAIN, port, SUPPLIES);
    // The port of the second one is at another net.
    let wrong = port.replace(".vdd(vdd)", ".vdd(a)");
    differs(CHAIN, &wrong, SUPPLIES);
}

#[test]
fn constants_are_supplies() {
    let layout = ".subckt top a y vdd vss\nX1 a vdd y vdd vss nand\nX2 vss n vdd vss inv\n.ends";
    let verilog = "module top(a,y); input a; output y; wire one; assign one = 1'b1;
        nand2 x1(.A(a),.B(one),.Y(y)); inv x2(.A(1'b0),.Y()); endmodule";
    let verilog = verilog.replace("nand2", r"\nand ");
    is_same(layout, &verilog, SUPPLIES);
    differs(layout, &verilog.replace("1'b1", "1'b0"), SUPPLIES);
    is_same(layout, &verilog.replace("wire one; assign one = 1'b1;", "supply1 one;"), SUPPLIES);
    // A wire with the name of the supply is that one if Verilog gives it the level.
    for wires in ["supply1 vdd; supply0 vss;", "wire vdd, vss; assign vdd = 1'b1, vss = 1'b0;"] {
        let chain = format!(
            "module top(a,y); input a; output y; wire n; {wires}
            inv x1(a,n,vdd,vss); inv x2(.A(n),.Y(y)); endmodule"
        );
        is_same(CHAIN, &chain, SUPPLIES);
        differs(CHAIN, &chain.replace("a,n,vdd,vss", "a,n,vss,vdd"), SUPPLIES);
    }
    let other = "module top(a,y); input a; output y; supply0 vdd; inv x(.A(a),.Y(y)); endmodule";
    assert!(refused(other, SUPPLIES).contains("is a wire of this module"));
    let only_pins = ".supply vdd vdd\n.supply vss vss";
    assert!(refused(&verilog, only_pins).starts_with("error[E1612]"));
    assert!(refused(&verilog.replace("1'b0", "1'bx"), SUPPLIES).contains("level `x`"));
    // Both levels at one net are a short of the supplies.
    let short = "module top(a,y); input a; output y; wire n; assign n = 1'b0; assign n = 1'b1;
        inv x(.A(n),.Y(y)); endmodule";
    assert!(refused(short, SUPPLIES).contains("are one net"));
}

#[test]
fn a_constant_at_a_port_reaches_the_module_around() {
    let verilog = "module tie(o); output o; assign o = 1'b1; endmodule
        module top(a,y); input a; output y; wire w; tie t(w);
        \\nand  x(.A(a),.B(w),.Y(y)); endmodule";
    is_same(".subckt top a y vdd vss\nX1 a vdd y vdd vss nand\n.ends", verilog, SUPPLIES);
    differs(".subckt top a y vdd vss\nX1 a w y vdd vss nand\n.ends", verilog, SUPPLIES);
    differs(".subckt top a y vdd vss\nX1 a vss y vdd vss nand\n.ends", verilog, SUPPLIES);
    // The same at the top, whose port is then a supply.
    let top =
        "module top(a,y,z); input a; output y,z; assign z = 1'b0; inv x(.A(a),.Y(y)); endmodule";
    let found = differs(".subckt top a y z vdd vss\nX1 a y vdd vss inv\n.ends", top, SUPPLIES);
    assert_eq!(found.opens.len(), 1);
}

/// Without a device at the ports, only their names tell that they belong together.
#[test]
fn two_ports_at_one_net_are_never_lost() {
    let verilog = "module top(a,y,b,z,vdd,vss); input a,b; output y,z; inout vdd,vss;
        assign z = b; inv x(a,y,vdd,vss); endmodule";
    let open = ".subckt top a y b z vdd vss\nX1 a y vdd vss inv\n.ends";
    let report = differs(open, verilog, "");
    assert_eq!(report.opens[0].parts, ["b", "z"]);
    // With both names missing nothing says so, but then the pins are missing.
    assert_eq!(
        differs(".subckt top a y vdd vss\nX1 a y vdd vss inv\n.ends", verilog, "").pins.len(),
        2
    );
    // A device at both.
    let used = verilog.replace("inv x(a", "inv x2(z,a,vdd,vss); inv x(a");
    let two = ".subckt top a y b z vdd vss\nX2 b a vdd vss inv\nX1 a y vdd vss inv\n.ends";
    differs(two, &used, "");
}

/// Inside, a net at two ports has the name of one of them, which an instance can leave open.
#[test]
fn a_net_at_two_ports_reaches_out_through_each() {
    let verilog = |pins: &str| {
        format!(
            "module twin(i,p,q); input i; output p,q; assign q = p; inv x(.A(i),.Y(p)); endmodule
            module top(a,y); input a; output y; wire n;
            twin x1(.i(a),{pins}); inv x2(.A(n),.Y(y)); endmodule"
        )
    };
    let open = ".subckt top a y vdd vss\nX1 a m vdd vss inv\nX2 n y vdd vss inv\n.ends";
    for pins in [".p(),.q(n)", ".q(n)", ".p(n),.q()", ".p(n),.q(n)"] {
        is_same(CHAIN, &verilog(pins), SUPPLIES);
        differs(open, &verilog(pins), SUPPLIES);
    }
}

#[test]
fn labels_of_a_layout_say_that_ports_are_one_net() {
    let verilog = "module top(a,y,b,z,vdd,vss); input a,b; output y,z; inout vdd,vss;
        assign z = b; inv x(a,y,vdd,vss); endmodule";
    let layout = format!("* layout\n.subckt top a y b vdd vss\nX1 a y vdd vss inv\n.ends\n{CELLS}");
    let layout =
        Parsed::read("top.spice".into(), layout, &Changes::default(), &LoadContext::default());
    let compare = |verilog: &str, labels: &[&str]| {
        let schematic = drawn(verilog, &[("cells.spice", CELLS)], "").unwrap();
        let labels = labels.iter().map(|&label| label.to_owned()).collect();
        let origin = ohmic_lvs::Origin::of_labels("TOP", [("B".to_owned(), labels)]);
        let netlists = [
            Netlist::new(&layout, Some("top")).with_origin(&origin),
            Netlist::new(&schematic.parsed, None).with_origin(&schematic.origin),
        ];
        let report = compare_flat(netlists, &Rules::default()).unwrap();
        assert_eq!(compare_cells(netlists, &Rules::default()).unwrap().0, report);
        report
    };
    let layout_top = |labels: &[&str]| compare(verilog, labels).verdict;
    assert_eq!(layout_top(&["Z"]), Verdict::Match);
    assert_eq!(layout_top(&["Z", "other"]), Verdict::Match);
    assert_eq!(layout_top(&[]), Verdict::Mismatch);
    // The layout has a short that the schematic has not.
    let report = compare(&verilog.replace("assign z = b;", ""), &["Z"]);
    assert_eq!((report.verdict, report.shorts.len()), (Verdict::Mismatch, 1));
}

#[test]
fn pins_without_a_connection_are_warnings() {
    let verilog = "module top(a,y,vdd,vss); input a; output y; inout vdd,vss;
        \\nand  x(.A(a),.Y(y),.VDD(vdd),.VSS(vss)); \\nand  z(.A(a),.Y(),.VDD(vdd),.VSS(vss),.B()); endmodule";
    let layout = ".subckt top a y vdd vss\nX1 a p y vdd vss nand\nX2 a q r vdd vss nand\n.ends";
    let report = compared(layout, verilog, "");
    assert_eq!(report.verdict, Verdict::Match);
    // Only the first is not meant.
    let [warning] = &report.warnings[1][..] else { panic!("{:?}", report.warnings) };
    assert_eq!(warning.code, "W1601");
    assert!(warning.message.contains("`b` of `nand`"), "{warning}");
    differs(&layout.replace("X1 a p y", "X1 a a y"), verilog, "");
}

#[test]
fn what_is_no_connection_is_an_error_at_its_line() {
    for (text, part) in [
        ("always @(a) y = a;", "`always`"),
        ("initial y = 0;", "`initial`"),
        ("assign y = ~a;", "an operator"),
        ("assign y = a & b;", "an operator"),
        ("assign y = a ? b : a;", "an operator"),
        ("assign #1 y = a;", "a delay"),
        ("wire #2 w;", "a delay"),
        ("assign (weak0, weak1) y = a;", "a strength"),
        ("reg r;", "`r`"),
        ("wand w;", "`w`"),
        ("tri1 w;", "`w`"),
        ("integer i;", "`i`"),
        ("wire w [3:0];", "`w`"),
        ("and g(y, a, b);", "a gate of Verilog"),
        ("nmos g(y, a, b);", "a gate of Verilog"),
        ("defparam x.W = 1;", "`defparam`"),
        ("function f; input i; f = i; endfunction", "a function"),
        ("task t; begin end endtask", "a task"),
        (
            "genvar g; generate for (g=0;g<2;g=g+1) begin:l inv x(.A(a)); end endgenerate",
            "`genvar`",
        ),
        ("generate if (1) begin inv x(.A(a)); end endgenerate", "`if`"),
        ("specify (a => y) = 1; endspecify", "delay"),
        ("inv x[1:0](.A(a));", "an array of instances"),
        ("inv (.A(a));", "needs a name"),
        ("inv x(.A(a[0]));", "single wire"),
        ("inv x(.A(a),.A(b));", "twice"),
        ("inv x(.Q(a));", "no pin `Q`"),
        ("inv x(.A(b)); inv x(.A(a));", "two instances"),
        ("wire [3:0] w; inv x(.A(w));", "has 1 bits, but 4"),
        ("wire [3:0] w; assign w = a;", "4 bits"),
        ("wire [3:0] w; assign a = w[4];", "has the bits [3:0]"),
        ("assign y = c;", "no net `c`"),
        ("assign y = top.a;", "another module"),
        ("inv x(a,y,,,b);", "has 4 ports"),
        ("buffer x(.A(a));", "nothing defines the cell `buffer`"),
        ("inv #(.W(a)) x(.A(a));", "plain number"),
    ] {
        let verilog = format!("module top(a,b,y);\ninput a,b; output y;\n{text}\nendmodule");
        let libraries = [file("cells.spice", CELLS)];
        let (rules, context) = (rules(SUPPLIES), LoadContext::default());
        let found = read_verilog(file("top.v", &verilog), &libraries, &rules, &context);
        let found = found.err().unwrap_or_else(|| panic!("accepted: {text}"));
        let first = &found.found[0];
        assert!(first.message.contains(part), "{text}: {first}");
        let source = &found.files[first.span.source.0 as usize];
        assert_eq!(source.path, Path::new("top.v"), "{text}");
        assert_eq!(first.span.line_column(&source.text).0, 3, "{text}: {first}");
    }
}

#[test]
fn modules_that_cannot_be_used_are_errors() {
    for (text, part) in [
        ("module top(a); inv x(.A(a)); endmodule", "has no direction"),
        (
            "module top(a); input a; a x(a); endmodule module a(b); input b; top t(b); endmodule",
            "contains itself",
        ),
        ("module top(a,A); input a,A; endmodule", "capital letters"),
        ("module top(a); input a; endmodule module TOP(a); input a; endmodule", "capital letters"),
        ("module inv(a); input a; \\nand  x(.A(a)); endmodule", "a subcircuit in a library"),
        (
            "module m(a); input a; inv x(.A(a)); endmodule module top(a); input a; M x(a); endmodule",
            "no module `M`",
        ),
        (
            "module m(a); input a; inv x(.A(a)); endmodule module top(a); input a; m x(.A(a)); endmodule",
            "no pin `A`",
        ),
        (
            "module m(a); input a; inv x(.A(a)); endmodule module top(a); input a; m #(.N(1)) x(a); endmodule",
            "other parameters",
        ),
        (
            "module ram(a); input a; endmodule module top(a); input a; ram x(a); endmodule",
            "is empty",
        ),
        ("`include \"x.v\"\nmodule top; endmodule", "x.v"),
        ("module top(a); input a; inv x(.A(a)) endmodule", "expected"),
        (
            "`default_nettype none\nmodule top(a); input a; inv x(.A(a),.Y(n)); endmodule",
            "no net `n`",
        ),
        ("`unconnected_drive pull1\nmodule top(a); input a; inv x(.Y(a)); endmodule", "open pins"),
    ] {
        let found = refused(text, SUPPLIES);
        assert!(found.contains(part), "{text}: {found}");
    }
}

/// A cell of which only the pins are known, with the bits of a bus in two notations.
#[test]
fn boxes_have_pins_by_name() {
    let layout = ".subckt top a b y vdd vss\nX1 a b y ram\nX2 y vdd vss z inv_\n.ends
.subckt ram d<0> d<1> q\n.ends"
        .replace("X2 y vdd vss z inv_", "X2 y z vdd vss inv");
    let top = |pins: &str| {
        format!(
            "module top(a,b,y); input a,b; output y; ram r({pins}); inv x(.A(y),.Y()); endmodule"
        )
    };
    let stub = "module ram(d,q); input [1:0] d; output q; endmodule ";
    let given = format!("{SUPPLIES}.device ram kind=cell");
    for (verilog, is_right) in [
        (format!("{stub}{}", top(".d({b,a}),.q(y)")), true),
        (format!("{stub}{}", top(".d({a,b}),.q(y)")), false),
        (format!("{stub}{}", top("{b,a},y")), true),
        (top(r".\d[1] (b),.\d[0] (a),.q(y)"), true),
        (top(r".\d[1] (a),.\d[0] (b),.q(y)"), false),
        (top(r".\d<1> (b),.\d[0] (a),.q(y)"), true),
    ] {
        let report = with_library(&layout, &verilog, &[("cells.spice", CELLS)], &given);
        assert_eq!(report.verdict == Verdict::Match, is_right, "{verilog}");
        assert_eq!(report.not_checked, ["the inside of `ram`"]);
    }
    // Without a definition nothing tells an order.
    assert!(refused(&top("{b,a},y"), &given).contains("the order of the pins"));
    assert!(refused(&top(".d({b,a}),.q(y)"), &given).contains("several bits"));
    assert!(refused(&format!("{stub}{}", top("{b,a},y")), SUPPLIES).contains("is empty"));
}

#[test]
fn a_box_without_names_in_the_layout_is_refused() {
    let layout = format!(
        "* layout\n.subckt top a y vdd vss\nX1 y a ram\nX2 a y vdd vss inv\n.ends\n{CELLS}"
    );
    let layout =
        Parsed::read("top.spice".into(), layout, &Changes::default(), &LoadContext::default());
    let verilog =
        "module top(a,y); input a; output y; ram r(.q(y),.d(a)); inv x(.A(a),.Y(y)); endmodule";
    let given = format!("{SUPPLIES}.device ram kind=cell");
    let schematic = drawn(verilog, &[("cells.spice", CELLS)], &given).unwrap();
    let netlists = [
        Netlist::new(&layout, Some("top")),
        Netlist::new(&schematic.parsed, None).with_origin(&schematic.origin),
    ];
    let Err(Refusal::Devices(message)) = compare_flat(netlists, &rules(&given)) else {
        panic!("compared")
    };
    assert!(message.contains("nothing tells their order"), "{message}");
}

/// The bits of a bus of a cell in SPICE have no order of their own.
#[test]
fn a_guessed_order_is_named() {
    let cells = format!(
        "{CELLS}.subckt two d<0> d<1> y<0> y<1> vdd vss
X0 d<0> y<0> vdd vss inv\nX1 d<1> y<1> vdd vss inv\n.ends\n"
    );
    let layout = ".subckt top p[1] p[0] q[1] q[0] vdd vss
X1 p[0] q[0] vdd vss inv\nX2 p[1] q[1] vdd vss inv\n.ends";
    let verilog = "module top(p,q); input [1:0] p; output [1:0] q; two x(.d(p),.Y(q)); endmodule";
    let spice = ("cells.cdl", &cells[..]);
    let report = with_library(layout, verilog, &[spice], SUPPLIES);
    assert_eq!(report.verdict, Verdict::Match);
    assert_eq!(report.warnings[1].len(), 2);
    assert!(report.warnings[1].iter().all(|warning| warning.code == "W1602"));
    assert_eq!(report.not_checked[0], "the order of the bits of `d` of `two`");
    // An empty module with this name tells it, rising or falling.
    let stub = ("pins.v", "module two(y,d); input [1:0] d; output [0:1] y; endmodule");
    let report = with_library(layout, verilog, &[spice, stub], SUPPLIES);
    assert!(report.warnings[1].is_empty() && report.not_checked.is_empty());
    assert_eq!(report.verdict, Verdict::Mismatch);
    let turned = verilog.replace(".Y(q)", ".Y({q[0],q[1]})");
    assert_eq!(with_library(layout, &turned, &[spice, stub], SUPPLIES).verdict, Verdict::Match);
    let wrong = ("pins.v", "module two(y,d); input [2:0] d; output [0:1] y; endmodule");
    assert!(refused_with(verilog, &[spice, wrong], SUPPLIES).contains("no pin `d[2]` at `two`"));
}

#[test]
fn cells_that_rules_leave_out_need_no_definition() {
    let verilog = "module top(a,y); input a; output y; inv x(.A(a),.Y(y)); fill f1(); tap t(.X(a)); endmodule";
    let given = format!("{SUPPLIES}.leave_out fill tap");
    let report = compared(".subckt top a y vdd vss\nX1 a y vdd vss inv\n.ends", verilog, &given);
    assert_eq!(report.verdict, Verdict::Match);
    assert_eq!(report.not_checked, ["`fill`, left out by a rule", "`tap`, left out by a rule"]);
    assert!(report.warnings[1].is_empty(), "{:?}", report.warnings);
}

#[test]
fn a_library_cannot_lose_a_net_to_a_supply() {
    // The inner net `vdd` of this cell is no supply.
    let library = "* odd\n.subckt odd a y vss\nM1 y a vdd vss nch w=1u l=1u\nM2 vdd a vss vss nch w=1u l=1u\n.ends";
    let verilog =
        "module top(a,y); input a; output y; odd o(.a(a),.y(y)); inv x(.A(a),.Y(y)); endmodule";
    let libraries = [("cells.spice", CELLS), ("odd.spice", library)];
    let found = refused_with(verilog, &libraries, SUPPLIES);
    assert!(found.contains("inner net `vdd`"), "{found}");
    let with_global = library.replace("* odd\n", "* odd\n.global vdd\n");
    let libraries = [("cells.spice", CELLS), ("odd.spice", &with_global)];
    assert!(drawn(verilog, &libraries, SUPPLIES).is_ok());
}

/// A label `gnd` in the layout is the ground that a rule names.
#[test]
fn the_ground_can_be_a_supply() {
    let verilog = "module top(a,y); input a; output y; inv x(.A(a),.Y(y)); endmodule";
    let layout = ".subckt top a y vdd gnd\nX1 a y vdd gnd inv\n.ends";
    is_same(layout, verilog, ".supply vdd vdd\n.supply gnd vss\n");
    differs(
        &layout.replace("vdd gnd inv", "gnd vdd inv"),
        verilog,
        ".supply vdd vdd\n.supply gnd vss\n",
    );
}

#[test]
fn verilog_is_known_by_its_name_or_its_text() {
    assert!(is_verilog(Path::new("a.V"), ""));
    assert!(is_verilog(Path::new("a.txt"), "// x\nmodule a(b);\ninput b;\nendmodule // a\n"));
    assert!(!is_verilog(Path::new("a.spice"), "* module\n.subckt a b\n.ends\n"));
}

/// As in `sky130_fd_sc_hd__blackbox.v`, where the supplies are wires and no ports.
#[test]
fn a_module_with_supplies_alone_is_empty() {
    let stub = "(* blackbox *) module inv(Y,A); output wire Y; input wire A; supply1 VDD; supply0 VSS; endmodule";
    let verilog = "module top(a,y); input a; output y; wire n;
        inv x1(.A(a),.Y(n)); inv x2(.A(n),.Y(y)); endmodule";
    let libraries = [("cells.spice", CELLS), ("boxes.v", stub)];
    let report = with_library(CHAIN, verilog, &libraries, SUPPLIES);
    assert_eq!(report.verdict, Verdict::Match);
    // It gives the order of the pins, too.
    let ordered = verilog.replace("inv x1(.A(a),.Y(n))", "inv x1(n,a)");
    let report = with_library(CHAIN, &ordered, &libraries, SUPPLIES);
    assert_eq!((report.verdict, report.not_checked.len()), (Verdict::Match, 0));
    // Without a library the cells must not vanish.
    let found = refused_with(verilog, &[("boxes.v", stub)], SUPPLIES);
    assert!(found.contains("the module `inv` is empty"), "{found}");
    // A wire at one port alone is nothing either.
    let stub = "module inv(Y,A); output Y; input A; wire w; assign w = A; endmodule";
    let found = refused_with(verilog, &[("boxes.v", stub)], SUPPLIES);
    assert!(found.contains("the module `inv` has only wires"), "{found}");
}

#[test]
fn a_cell_that_is_left_out_can_have_other_pins_in_its_module() {
    let stub = "module fill(VDD,VSS,VPB); inout VDD,VSS,VPB; endmodule";
    let verilog = "module top(a,y); input a; output y; inv x(.A(a),.Y(y)); fill f(); endmodule";
    let given = format!("{SUPPLIES}.leave_out fill");
    let layout = ".subckt top a y vdd vss\nX1 a y vdd vss inv\n.ends";
    let libraries = [("cells.spice", CELLS), ("boxes.v", stub)];
    assert_eq!(with_library(layout, verilog, &libraries, &given).verdict, Verdict::Match);
    assert!(refused_with(verilog, &libraries, SUPPLIES).contains("no pin `VPB` at `fill`"));
}
