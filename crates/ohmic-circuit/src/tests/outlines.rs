//! Netlists taken apart for a drawing.

use super::*;
use crate::outline::OutlineElement;

fn outline_of(netlist: &str, context: &LoadContext) -> Outline {
    let (path, text) = (PathBuf::from("main.cir"), netlist.to_owned());
    let loaded = load_in(path, text, &[], &Changes::default(), context);
    let deck = loaded.deck.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    outline(&deck, &loaded.sources)
}

/// The text with the nodes in angle brackets, each with its port.
fn show(element: &OutlineElement) -> String {
    let OutlineElement { pieces, nodes, .. } = element;
    assert_eq!(pieces.len(), nodes.len() + 1);
    let node = |index: usize| {
        let node = &nodes[index];
        let port = node.port.as_ref().map(|port| format!("={port}")).unwrap_or_default();
        format!("<{}{port}>", node.name)
    };
    let mut text = pieces[0].clone();
    for (index, piece) in pieces[1..].iter().enumerate() {
        text += &(node(index) + piece);
    }
    text
}

fn shown(netlist: &str) -> Vec<String> {
    outline_of(netlist, &LoadContext::default()).elements.iter().map(show).collect()
}

#[test]
fn nodes_are_those_that_the_compiler_connects() {
    let netlist = "title\n.param r=1k\n.model n npn\n.model sw sw\n.model c csw\n\
        V1 IN 0 dc 1 ac 1\nRload (in, Out) {r*2} tc1=1m\nq1 out in 0 sub n 2\n\
        E1 a 0 poly(2) in 0 out 0 0 1 1\nG1 a 0 value={v(in)*2}\nH1 b 0 V1 3\n\
        S1 a b in 0 sw\nW1 a b V1 c off\nB1 sub 0 v=v(a)\nT1 a 0 b 0 z0=50 td=1n\n\
        L1 a 0 1m\nL2 b 0 1m\nK1 L1 L2 0.9\nR9 sub 0 1k";
    assert_eq!(
        shown(netlist),
        [
            "V1 <in> <0> dc 1 ac 1",
            "Rload (<in>, <out>) {r*2} tc1=1m",
            "q1 <out> <in> <0> <sub> n 2",
            "E1 <a> <0> poly(2) <in> <0> <out> <0> 0 1 1",
            "G1 <a> <0> value={v(in)*2}",
            "H1 <b> <0> V1 3",
            "S1 <a> <b> <in> <0> sw",
            "W1 <a> <b> V1 c off",
            "B1 <sub> <0> v=v(a)",
            "T1 <a> <0> <b> <0> z0=50 td=1n",
            "L1 <a> <0> 1m",
            "L2 <b> <0> 1m",
            "K1 L1 L2 0.9",
            "R9 <sub> <0> 1k",
        ]
    );
}

#[test]
fn ports_have_the_names_of_the_subcircuit_or_code_model() {
    let netlist = "title\n.subckt half in out params: r=1k\nR1 in out {r}\nR2 out 0 {r}\n.ends\n\
        X1 a b half r=2k\nV1 a 0 1\nA1 [a b] c sum\nR1 c 0 1k\nA2 %vd(a b) d gain\nR2 d 0 1\n\
        .model sum summer\n.model gain gain(gain=2)";
    assert_eq!(
        shown(netlist),
        [
            "X1 <a=in> <b=out> half r=2k",
            "V1 <a> <0> 1",
            "A1 [<a=in> <b=in>] <c=out> sum",
            "R1 <c> <0> 1k",
            "A2 %vd(<a=in> <b=in>) <d=out> gain",
            "R2 <d> <0> 1",
        ]
    );
}

#[test]
fn digital_devices_of_pspice_have_pins() {
    let netlist = "title\n.options dialect=pspice\nU1 NAND(2) $G_DPWR low a b y T IO\n\
        U2 STIM(1,1) $G_DPWR $G_DGND a IO 0s 0\nN1 z 0 v5 din DGTLNET=y IO\nV1 v5 0 5\nV2 b 0 5\n\
        V3 low 0 0\nX1 $G_DPWR z part\n.subckt part p a\nR1 a 0 1k\n.ends\n.model T ugate\n\
        .model IO uio\n.model din dinput(s0name=0 s0tsw=1n s0rlo=1 s0rhi=1k \
        s1name=1 s1tsw=1n s1rlo=1k s1rhi=1 s2name=X s2tsw=1n s2rlo=1 s2rhi=1)";
    assert_eq!(
        shown(netlist)[..3],
        [
            "U1 NAND(2) $G_DPWR <low=gnd> <a=in> <b=in> <y=out> T IO",
            "U2 STIM(1,1) $G_DPWR $G_DGND <a=out> IO 0s 0",
            "N1 <z> <0> <v5> din DGTLNET=<y> IO",
        ]
    );
    assert_eq!(shown(netlist)[6], "X1 <$g_dpwr=p> <z=a> part");
}

#[test]
fn models_come_with_their_type() {
    let netlist = "title\nV1 a 0 1\nQ1 a a 0 QP\nR1 a 0 1\nA1 a b g\nR2 b 0 1\n\
        .model qp pnp\n.model g gain";
    let kinds: Vec<_> = outline_of(netlist, &LoadContext::default())
        .elements
        .into_iter()
        .filter_map(|element| Some((element.name, element.model?)))
        .collect();
    let expected = [("Q1", "qp", "pnp"), ("A1", "g", "gain")];
    let expected = expected
        .map(|(element, model, kind)| (element.to_owned(), (model.to_owned(), kind.to_owned())));
    assert_eq!(kinds, expected);
}

#[test]
fn everything_else_stays_as_written() {
    let netlist = "My title\n\n* What it does\nR1 a 0 ; load\n* inside\n+ 1k $ ohm\n\n\
        .param x=1 ; note\nV1 a 0 1\n\n.if (x>0)\nR2 a 0 1k\n.else\nC2 a 0 1n\n.endif\n\
        .subckt s a\nR1 a 0 1\n.ends\n.op\n.END\nR5 a 0 1\n* bye\n";
    let outline = outline_of(netlist, &LoadContext::default());
    assert_eq!(outline.title, "My title");
    let elements: Vec<_> = outline.elements.iter().map(|one| (show(one), one.line)).collect();
    assert_eq!(elements, [("R1 <a> <0> 1k".to_owned(), 4), ("V1 <a> <0> 1".to_owned(), 9)]);
    assert_eq!(outline.elements[0].comments, ["; load", "* inside", "$ ohm"]);
    let hidden: Vec<_> = outline.hidden.iter().map(|one| (one.name.as_str(), &one.file)).collect();
    assert_eq!(hidden, [("r2", &None)]);
    assert_eq!(
        outline.rest,
        [
            "* What it does",
            "",
            ".param x=1 ; note",
            "",
            ".if (x>0)",
            "R2 a 0 1k",
            ".else",
            "C2 a 0 1n",
            ".endif",
            ".subckt s a",
            "R1 a 0 1",
            ".ends",
            ".op",
            "* R5 a 0 1",
            "* bye",
        ]
    );
}
