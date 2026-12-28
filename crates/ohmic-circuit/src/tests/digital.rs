//! `U` devices of `PSpice`.

use ohmic_device::ElementKind;
use ohmic_event::{DelayChoice, Level, Path, Primitive, Rule, Shape};

use super::*;

const MODELS: &str = ".model t ugate(tplhty=1n)\n.model f ueff()\n.model io uio()\n\
                      .model in dinput(s0name=0 s0rlo=1 s0rhi=1k s1name=1 s1rlo=1k s1rhi=1 \
                      s2name=X s2rlo=1 s2rhi=1 s3name=R s3rlo=1 s3rhi=1 s4name=F s4rlo=1 s4rhi=1 \
                      s5name=Z s5rlo=1meg s5rhi=1meg chi=2p)\n\
                      .model out doutput(s0name=0 s0vlo=0 s0vhi=1 rload=5k)\n";

fn compile_digital(body: &str) -> Compiled {
    let context = LoadContext { dialect: Some(Dialect::Pspice), ..LoadContext::default() };
    compile_in(&format!("{MODELS}{body}"), &[], &context)
}

fn clean_digital(body: &str) -> Compiled {
    let compiled = compile_digital(body);
    assert!(compiled.diagnostics.is_empty(), "{body}\n{:#?}", compiled.diagnostics);
    compiled
}

/// The code and the text of the only problem.
fn problem(body: &str) -> (&'static str, String) {
    let compiled = compile_digital(body);
    let [found] = &compiled.diagnostics[..] else {
        panic!("{body}\n{:#?}", compiled.diagnostics);
    };
    (found.code, found.message.clone())
}

impl Compiled {
    fn devices(&mut self) -> Vec<Primitive> {
        self.elaborator.primitives.take().devices
    }

    fn names(&self, device: &Primitive) -> Vec<&str> {
        device.nodes.iter().map(|node| self.node_name(*node)).collect()
    }
}

#[test]
fn a_device_has_a_type_nodes_and_models() {
    let mut compiled = clean_digital(
        "U1 NAND(3) $G_DPWR $G_DGND a b $D_HI y T IO\n\
         U2 INV $G_DPWR $G_DGND y z t io MNTYMXDLY=3 IO_LEVEL=2\n\
         U3 JKFF (1) vcc 0 $D_HI clr clk $D_HI j q $D_NC f io\n\
         U4 PULLUP(2) vcc 0 y z io",
    );
    let devices = compiled.devices();
    assert_eq!(devices[0].shape, Shape::new("nand", &[3.0]).unwrap());
    assert_eq!(compiled.names(&devices[0]), ["a", "b", "$d_hi", "y"]);
    assert_eq!(devices[0].timing.as_ref().unwrap().name, "t");
    assert_eq!(devices[0].choice, DelayChoice::Typical);
    assert_eq!(devices[1].choice, DelayChoice::Maximum);
    assert_eq!(devices[2].shape, Shape::new("jkff", &[1.0]).unwrap());
    assert!(devices[3].timing.is_none());
    // The supply is not a node of the circuit before something needs it.
    assert!(!compiled.elaborator.nodes.contains_key("$g_dpwr"));
}

#[test]
fn constants_are_the_same_everywhere() {
    let mut compiled = clean_digital(
        ".subckt part a y\nU1 AND(2) $G_DPWR $G_DGND a $D_HI y t io\n.ends\n\
         X1 $D_LO p part\nX2 $D_X q part\nX3 $D_NC r part",
    );
    let digital = compiled.elaborator.primitives.take();
    let level = |name: &str| {
        let node = compiled.node(name);
        digital.constants.iter().find(|(known, _)| *known == node).map(|(_, level)| *level)
    };
    assert_eq!(level("$d_hi"), Some(Level::One));
    assert_eq!(level("$d_lo"), Some(Level::Zero));
    assert_eq!(level("$d_x"), Some(Level::Unknown));
    assert_eq!(digital.open, [compiled.node("$d_nc")]);
}

/// Optional ports have a node of the outside unless the instance gives one.
#[test]
fn optional_ports_have_defaults() {
    let body = "\
.subckt part a y optional: DPWR=$G_DPWR DGND=$G_DGND params: MNTYMXDLY=0 IO_LEVEL=0
U1 INV DPWR DGND a y t io MNTYMXDLY={MNTYMXDLY} IO_LEVEL={IO_LEVEL}
R1 DPWR DGND 1k
.ends
X1 a b part
X2 b c vcc part params: MNTYMXDLY=1
X3 c d vcc gnd part
V1 vcc 0 3
";
    let mut compiled = clean_digital(body);
    assert_eq!(compiled.terminals("x1.r1"), ["$g_dpwr", "$g_dgnd"]);
    assert_eq!(compiled.terminals("x2.r1"), ["vcc", "$g_dgnd"]);
    assert_eq!(compiled.terminals("x3.r1"), ["vcc", "0"]);
    let choices: Vec<_> = compiled.devices().iter().map(|device| device.choice).collect();
    assert_eq!(choices, [DelayChoice::Typical, DelayChoice::Minimum, DelayChoice::Typical]);
    let wrong = |nodes: &str| problem(&format!("{body}X4 {nodes} part"));
    assert_eq!(wrong("a"), ("E0609", "`part` has 2 to 4 ports, but 1 nodes are given".to_owned()));
    assert_eq!(wrong("a b c d e").0, "E0609");
}

/// The usual supply of digital parts exists where something is connected to
/// it only through ports, unless the netlist drives it.
#[test]
fn the_usual_supply_has_its_voltage() {
    let part = ".subckt part a y optional: P=$G_DPWR G=$G_DGND\nU1 INV P G a y t io\n.ends\n";
    let volts = |compiled: &Compiled, name: &str| match &compiled.spec(name).kind {
        ElementKind::VoltageSource(source) => source.dc,
        other => panic!("{other:?}"),
    };
    let compiled = clean_digital(&format!("{part}X1 $D_HI b part\nR1 b 0 1k"));
    assert_eq!(volts(&compiled, "v$g_dpwr"), Some(5.0));
    assert_eq!(volts(&compiled, "v$g_dgnd"), Some(0.0));
    let compiled = clean_digital(&format!("{part}X1 $D_HI b part\nR1 b 0 1k\nV1 $G_DPWR 0 3.3"));
    assert!(!compiled.elaborator.elements.contains_key("v$g_dpwr"));
    let compiled = clean_digital(&format!("{part}X1 $D_HI b part"));
    assert!(!compiled.elaborator.nodes.contains_key("$g_dpwr"));
}

#[test]
fn options_choose_the_delays() {
    let mut compiled = clean_digital(
        ".options DIGMNTYMX=1 DIGMNTYSCALE=0.5 DIGTYMXSCALE=2 DIGINITSTATE=0\n\
         .options DIGDRVF=1 DIGDRVZ=1e6 DIGOVRDRV=5 DIGIOLVL=2\n\
         U1 INV p g $D_HI z t io\nU2 INV p g $D_HI y t io MNTYMXDLY=2",
    );
    let digital = compiled.elaborator.primitives.take();
    assert_eq!(digital.devices[0].choice, DelayChoice::Minimum);
    assert_eq!(digital.devices[1].choice, DelayChoice::Typical);
    let options = digital.options;
    assert_eq!((options.minimum_scale, options.maximum_scale), (0.5, 2.0));
    assert_eq!((options.strongest, options.weakest, options.overdrive), (1.0, 1e6, 5));
    assert_eq!(options.initial, Level::Zero);
}

#[test]
fn mistakes_are_reported() {
    for (body, code, text) in [
        ("U1", "E0602", "it needs a type"),
        ("U1 NAND(2) p g a b t io", "E0609", "so 7 names, but there are 6"),
        ("U1 INV p g a b c t io", "E0609", "so 6 names"),
        ("U1 GATE p g a b t io", "E0601", "there is no digital device `gate`"),
        ("U1 RAM(8,8) p g a b t io", "E0609", "18 inputs, 8 outputs"),
        ("U1 INV(2) p g a b t io", "E0601", "no parameters"),
        ("U1 INV p g a b f io", "E0607", "needs `ugate`"),
        ("U1 INV p g a b none io", "E0606", "not defined"),
        ("U1 INV p g a b t t", "E0607", "needs `uio`"),
        ("U1 INV p g a b t io MNTYMXDLY=4", "E0605", "worst case"),
        ("U1 INV p g a b t io MNTYMXDLY=7", "E0605", "choose 1"),
        ("U1 INV p g a b t io IO_LEVEL=5", "E0605", "0 to 4"),
        ("U1 INV p g a b t io LEVEL=5", "E0603", "`level`"),
        ("U1 INV $G_DPWR $G_DGND a b t io\nR1 a 0 1\nR2 $D_HI 0 1", "E0609", "`$d_hi` is digital"),
        ("U1 INV p 0 a b t io\nR1 a 0 1", "E0609", "the supply node `p`"),
        ("U1 STIM p g a io 0 0", "E0602", "write `stim(width, format)`"),
        ("U1 STIM(3, 11) p g a b c io 0 0", "E0605", "their sum is the width"),
        ("U1 STIM(2, 2) p g a b io 0 0", "E0605", "a digit 1, 3 or 4"),
        ("U1 STIM(300, 1) p g a b io 0 0", "E0605", "no more than 256"),
        ("U1 STIM(1, 1) p g a io", "E0605", "no commands"),
        ("U1 STIM(1, 1) p g a t 0 0", "E0607", "needs `uio`"),
        ("U1 STIM(1, 1) p g a io 0", "E0602", "expected a value"),
        ("U1 STIM(1, 1) p g a io 0 2", "E0605", "does not fit the format"),
        ("U1 STIM(1, 1) p g a io 0 00", "E0605", "needs 1 digits"),
        ("U1 STIM(1, 1) p g a io 5n 0 3n 1", "E0605", "earlier than the time before"),
        ("U1 STIM(1, 1) p g a io 0 0 1n INCR 1", "E0602", "expected `BY`"),
        ("U1 STIM(1, 1) p g a io 0 0 1n INCR BY X", "E0605", "not a number"),
        ("U1 STIM(1, 1) p g a io LABEL=L 1n 0 LABEL=L 2n 1", "E0605", "another `LABEL=l`"),
        ("U1 STIM(1, 1) p g a io 0 0 1n GOTO L 1 TIMES", "E0605", "no `LABEL=l`"),
        (
            "U1 STIM(1, 1) p g a io LABEL=L 1n 0 REPEAT 2 TIMES 5n GOTO L 1 TIMES ENDREPEAT",
            "E0605",
            "enter or leave",
        ),
        ("U1 STIM(1, 1) p g a io LABEL=L 1n 0 5n GOTO L UNTIL EQ 1", "E0605", "`GE`"),
        ("U1 STIM(1, 1) p g a io REPEAT 2 TIMES 5n 0", "E0605", "no `ENDREPEAT`"),
        ("U1 STIM(1, 1) p g a io 0 0 ENDREPEAT", "E0605", "no `REPEAT`"),
        ("U1 STIM(1, 1) p g a io REPEAT 1.5 TIMES 5n 0 ENDREPEAT", "E0605", "number of rounds"),
        ("U1 STIM(1, 1) p g a io REPEAT FOREVER 0 0 ENDREPEAT", "E0605", "takes no time"),
        ("U1 STIM(1, 1) p g a io REPEAT FOREVER +1e-30 0 ENDREPEAT", "E0605", "less than 1 ps"),
        ("U1 STIM(1, 1) p g a io REPEAT 9 TIMES 5n 0 ENDREPEAT 40n 1", "E0605", "earlier than"),
        ("U1 STIM(1, 1) p g a io LABEL=L 1n 0 5n GOTO L 9 TIMES 40n 1", "E0605", "time has passed"),
        ("U1 STIM(1, 1) p g a io FILE=x.stm", "E0605", "from a file"),
        ("U1 STIM(1, 1) p g a io STIMULUS=x", "E0605", "`.stimulus` is not supported"),
        ("U1 STIM(1, 1) p g a io WIDTH=1 0 0", "E0603", "`width`"),
        ("N1 a 0 v in d io", "E0602", "`dgtlnet=`"),
        ("N1 a 0 v in dgtlnet=d", "E0602", "an I/O model"),
        ("N1 a 0 v in dgtlnet=d io signame=x", "E0603", "`signame`"),
        ("N1 a 0 v in dgtlnet=d io 5", "E0604", "not expected"),
        ("N1 a 0 v in dgtlnet=0 io", "E0609", "ground"),
        ("N1 a 0 v out dgtlnet=d io", "E0607", "needs `dinput`"),
        ("O1 a 0 out signame=x", "E0602", "files are not supported"),
        ("O1 a 0 in dgtlnet=d io", "E0607", "needs `doutput`"),
        ("O1 a 0 out dgtlnet=d io\nR1 d 0 1", "E0609", "`d` is digital"),
        (".options DIGMNTYMX=4", "E0605", "worst case"),
        (".options DIGTYMXSCALE=0.5", "E0605", "1 or more"),
        (".options DIGIOLVL=0", "E0605", "1 to 4"),
        (".options DIGERRLIMIT=1", "W0703", "no effect"),
        (".options DIGERRDEFAULT=-1", "E0605", "whole number"),
        (".options DIGERRDEFAULT=0.5", "E0605", "whole number"),
        (".options DIGFREQ=1", "W0703", "no effect"),
        (".options DIGNOTHING=1", "W0702", "no option"),
    ] {
        let (found, message) = problem(body);
        assert_eq!(found, code, "{body}: {message}");
        assert!(message.contains(text), "{body}: {message}");
    }
}

#[test]
fn mistakes_in_sections_are_reported() {
    let logic = "U1 LOGICEXP(2,1) p g a b y t io";
    let delay = "U1 PINDLY(1,1,1) p g a en ref y io";
    let limit = "U1 CONSTRAINT(2) p g a b io";
    let good = "PINDLY: y = {DELAY(1n,2n,3n)}";
    for (device, sections, code, text) in [
        (logic, "", "E0602", "needs a section `LOGIC:`"),
        (delay, "", "E0602", "`PINDLY:` or `TRISTATE:`"),
        (limit, "", "E0602", "`SETUP_HOLD:`"),
        (limit, "BOOLEAN: c = {TRUE}", "E0602", "`SETUP_HOLD:`"),
        (logic, "PINDLY: y = {DELAY(1n,2n,3n)}", "E0603", "no section `pindly:`"),
        (delay, "LOGIC: y = {a}", "E0603", "no section `logic:`"),
        (limit, good, "E0603", "no section `pindly:`"),
        (delay, &format!("MYSEC: b = 3 {good}"), "E0201", "no section `mysec:`"),
        (delay, "WAIT : y = {DELAY(1n,2n,3n)}", "E0201", "no section `wait:`"),
        (logic, "LOGIC: c = {a}", "E0602", "nothing is assigned to the output `y`"),
        (logic, "LOGIC: y = {c} c = {a}", "E0610", "`c` is no input"),
        (logic, "LOGIC: y = {a} y = {b}", "E0605", "already has an expression"),
        (logic, "LOGIC: a = {b} y = {a}", "E0605", "`a` is an input"),
        (logic, "LOGIC: y = {a == '1}", "E0605", "only the operators"),
        (logic, "LOGIC: y = {changed(a, 0)}", "E0605", "only the operators"),
        (delay, "PINDLY: a = {DELAY(1n,2n,3n)}", "E0609", "`a` is no output"),
        (delay, "PINDLY: y, y = {DELAY(1n,2n,3n)}", "E0609", "already has a delay"),
        (delay, "PINDLY: y = {DELAY(-2,2n,3n)}", "E0605", "must not be negative"),
        (delay, "BOOLEAN: c = {TRUE}", "E0602", "nothing is assigned"),
        (delay, "BOOLEAN: a = {TRUE}", "E0605", "`a` is a node"),
        (delay, "BOOLEAN: c = {a}", "E0605", "not a condition"),
        (delay, "BOOLEAN: c = {a == TRUE}", "E0605", "another level"),
        (delay, "BOOLEAN: c = {CHANGES(a,0)}", "E0610", "no function `changes`"),
        (delay, "BOOLEAN: c = {CHANGED(y,0)}", "E0609", "`y` is no input"),
        (delay, "BOOLEAN: c = {CHANGED(a,-1n)}", "E0605", "must not be negative"),
        (delay, "PINDLY: y = {CASE(TRN_LL, DELAY(1,1,1), DELAY(1,1,1))}", "E0610", "`trn_ll`"),
        (delay, "TRISTATE: ENABLE HI ref y = {DELAY(1,1,1)}", "E0609", "not one of the enable"),
        (delay, "TRISTATE: ENABLE HI y y = {DELAY(1,1,1)}", "E0609", "`y` is no input"),
        (limit, "WIDTH: NODE = a", "E0602", "at least one of `min_lo`"),
        (limit, "WIDTH: MIN_HI = 1n", "E0602", "needs `NODE = node`"),
        (limit, "WIDTH: DATA(1) = a MIN_HI = 1n", "E0602", "needs `NODE = node`"),
        (limit, "WIDTH: NODE = c MIN_HI = 1n", "E0609", "`c` is no input"),
        (limit, "WIDTH: NODE = a MAX_HI = 1n", "E0603", "no value `max_hi`"),
        (limit, "WIDTH: NODE = a MIN_HI = -1n", "E0605", "must not be negative"),
        (limit, "WIDTH: NODE = a MIN_HI = 1n CLOCK LH = b", "E0603", "has no clock"),
        (limit, "WIDTH: NODE = a MIN_HI = 1n ERRORLIMIT = 0.5", "E0605", "whole number"),
        (limit, "WIDTH: NODE = a MIN_HI = 1n AFFECTS_ALL", "E0603", "only a `pindly`"),
        (limit, "WIDTH: NODE = a MIN_HI = 1n WHEN {TRN_LH}", "E0605", "means nothing here"),
        (limit, "SETUP_HOLD: DATA(1) = a SETUPTIME = 1n", "E0602", "needs `CLOCK LH"),
        (limit, "SETUP_HOLD: CLOCK LH = a SETUPTIME = 1n", "E0602", "needs `DATA(n)"),
        (limit, "GENERAL: WHEN {TRUE}", "E0602", "`MESSAGE = "),
        (limit, "GENERAL: MESSAGE = \"x\"", "E0602", "needs `WHEN"),
        (limit, "GENERAL: NODE = a WHEN {TRUE} MESSAGE = \"x\"", "E0603", "has no `node`"),
    ] {
        let (found, message) = problem(&format!("{device}\n+ {sections}"));
        assert_eq!(found, code, "{sections}: {message}");
        assert!(message.contains(text), "{sections}: {message}");
    }
    let affected = format!("{delay} {good} WIDTH: NODE = a MIN_HI = 1n AFFECTS(1) = a");
    assert_eq!(problem(&affected).0, "E0609");
}

/// Sections see the names of a subcircuit, and its parameters give their
/// numbers.
#[test]
fn a_behavior_belongs_to_its_subcircuit() {
    let mut compiled = clean_digital(
        ".subckt part in oe out params: t=3n\n\
         U1 PINDLY(1,1,0) $G_DPWR $G_DGND in oe out io MNTYMXDLY=3\n\
         + TRISTATE: ENABLE LO = oe\n\
         + out = { DELAY(-1, {t}, 2*t) }\n.ends\nX1 a b c part params: t=5n",
    );
    let device = compiled.devices().remove(0);
    assert_eq!(compiled.names(&device), ["a", "b", "c"]);
    let behavior = device.behavior.unwrap();
    assert_eq!(behavior.paths, [Path { enable: Some((1, false)), rule: 0 }]);
    assert_eq!(behavior.rules[0], Rule::Delay([None, Some(5e-9), Some(1e-8)]));
}

/// The conditions of a rule run for each output, so they count, too.
#[test]
fn many_conditions_count_as_elements() {
    let part = |conditions: usize| {
        let term = " | a == '1".repeat(conditions);
        let body = format!(
            "{MODELS}U1 PINDLY(1,0,0) p g a b io BOOLEAN: c = {{TRUE{term}}}\n\
             + PINDLY: b = {{CASE(c, DELAY(1n,1n,1n), DELAY(2n,2n,2n))}}\nR1 x 0 1"
        );
        let limits = LoadLimits { elements: 100, ..LoadLimits::default() };
        let dialect = Some(Dialect::Pspice);
        let context = LoadContext { dialect, limits, ..LoadContext::default() };
        compile_in(&body, &[], &context).diagnostics.len()
    };
    assert_eq!((part(6000), part(7000)), (0, 1));
}

/// In the other dialects the letter means a line, and the names are ordinary.
#[test]
fn only_pspice_has_digital_devices() {
    assert_eq!(problems("U1 INV p g a b t io")[0].0, "E0606");
    assert_eq!(problems(".options digmntymx=1\nR1 a 0 1")[0].0, "W0702");
    let context = LoadContext { dialect: Some(Dialect::Ltspice), ..LoadContext::default() };
    let body = ".subckt s a\nR1 a $d_hi 1\nR2 $d_hi 0 1\n.ends\nX1 a s";
    let compiled = compile_in(body, &[], &context);
    assert_eq!(compiled.terminals("x1.r1"), ["a", "x1.$d_hi"]);
}

/// A pin on an analog node moves to a node of its own.
#[test]
fn interfaces_have_names() {
    let mut compiled = clean_digital(
        ".model load uio(inld=2p outld=3p)\n\
         U1 AND(2) $G_DPWR $G_DGND a a y t load\nU2 INV vcc 0 y z t io\nU3 INV vcc 0 0 w t io\n\
         R1 a y 1\nV1 vcc 0 3",
    );
    assert_eq!(compiled.terminals("c$a$atod2"), ["a", "$g_dgnd"]);
    assert_eq!(compiled.terminals("c$y$dtoa"), ["y", "$g_dgnd"]);
    let digital = compiled.elaborator.primitives.take();
    let names = |index: usize| compiled.names(&digital.devices[index]);
    assert_eq!(names(0), ["a$atod", "a$atod2", "y$dtoa"]);
    assert_eq!(names(1), ["y$atod", "z"]);
    assert_eq!(names(2), ["0$atod", "w"]);
    assert_eq!((digital.inputs.len(), digital.outputs.len()), (1, 4));
    let nodes = digital.inputs[0].nodes.map(|node| compiled.node_name(node));
    assert_eq!(nodes, ["y", "$g_dgnd", "$g_dpwr"]);
    assert!(digital.devices[0].leads[0].is_some() && digital.devices[1].leads[0].is_none());
}

/// Only a source of voltage keeps the usual one away from a supply node.
#[test]
fn loads_and_ammeters_do_not_replace_the_supply() {
    let gate = "U1 INV $G_DPWR $G_DGND $D_LO y t io";
    let sources = |body: &str| {
        let compiled = compile_digital(&format!("{gate}\n{body}"));
        let has_source = compiled.elaborator.elements.contains_key("v$g_dpwr");
        (has_source, compiled.diagnostics.iter().map(|found| found.code).collect::<Vec<_>>())
    };
    assert_eq!(sources("R1 y $G_DPWR 1k"), (true, vec![]));
    assert_eq!(sources("V1 $G_DPWR a 0\nR1 y a 1k"), (true, vec![]));
    assert_eq!(sources("V1 $G_DPWR a 0\nV2 a 0 3\nR1 y a 1k"), (false, vec![]));
    assert_eq!(sources("V1 a 0 3\nR1 $G_DPWR a 1\nR2 y 0 1k"), (true, vec!["W0603"]));
}

/// The netlist may use the name that a new node would get.
#[test]
fn a_new_node_shares_no_name() {
    let mut compiled = clean_digital(
        "U1 INV p g $D_LO y$dtoa t io\nU2 INV vcc 0 $D_LO y t io\nR1 y 0 1\nV1 vcc 0 3",
    );
    let digital = compiled.elaborator.primitives.take();
    let names = |index: usize| compiled.names(&digital.devices[index]);
    assert_eq!((names(0)[1], names(1)[1]), ("y$dtoa", "y$dtoa2"));
}

/// A node is analog when it controls a source, but an expression cannot make it so.
#[test]
fn controlling_nodes_are_analog() {
    let gate = "U1 INV $G_DPWR $G_DGND $D_LO y t io";
    let compiled = clean_digital(&format!("{gate}\nE1 a 0 y 0 2\nR1 a 0 1"));
    assert!(compiled.elaborator.nodes.contains_key("y$dtoa"));
    let compiled = compile_digital(&format!("{gate}\nE1 a 0 VALUE={{2*V(y)}}\nR1 a 0 1"));
    let [found] = &compiled.diagnostics[..] else { panic!("{:#?}", compiled.diagnostics) };
    assert_eq!(found.message, "a digital node has no voltage");
    assert!(found.help.as_ref().unwrap().contains("R1 node 0 1G"), "{found:?}");
}

/// One line can stand for thousands of gates, so it uses up more of the limit.
#[test]
fn a_large_array_counts_as_many_elements() {
    let array = |gates: usize| {
        let nodes = |node: &str| format!(" {node}").repeat(gates);
        let body = format!(
            "{MODELS}U1 INVA({gates}) p g{}{} t io\nR1 a 0 1",
            nodes("$D_LO"),
            nodes("$D_NC")
        );
        let limits = LoadLimits { elements: 100, ..LoadLimits::default() };
        let dialect = Some(Dialect::Pspice);
        let context = LoadContext { dialect, limits, ..LoadContext::default() };
        compile_in(&body, &[], &context).diagnostics.len()
    };
    assert_eq!((array(300), array(500)), (0, 1));
}

/// The level selects the subcircuit, which gets those parameters that it has.
#[test]
fn the_model_names_the_interface() {
    let body = "\
.model named uio(atod1=in1 atod2=in2 dtoa2=\"OUT2\" digpower=feed drvh=70 inld=4p)
.subckt in1 a d p g params: capacitance=1p
O1 a g out dgtlnet=d io
Cin a g {capacitance}
.ends
.subckt in2 a d p g optional: extra=other
O1 a g out dgtlnet=d io
R2 extra 0 1
.ends
.subckt out2 d a p g params: drvh=1 drvl=2
N1 a g p in dgtlnet=d io
Rh p g {drvh}
Rl p g {drvl}
.ends
.subckt feed g
Vp $G_DPWR g 4
Vg $G_DGND g 1
.ends
U1 INV $G_DPWR $G_DGND a mid t named
U2 INV $G_DPWR $G_DGND a b t named IO_LEVEL=2
R1 a b 1
";
    let resistance = |compiled: &Compiled, name: &str| match compiled.spec(name).kind {
        ElementKind::Resistor { value } => value,
        ref other => panic!("{other:?}"),
    };
    let compiled = clean_digital(body);
    assert_eq!(compiled.terminals("x$a$atod.cin"), ["a", "$g_dgnd"]);
    let capacitor = &compiled.spec("x$a$atod.cin").kind;
    assert!(matches!(capacitor, ElementKind::Capacitor { value: Some(4e-12) }), "{capacitor:?}");
    assert_eq!(compiled.terminals("x$a$atod2.r2"), ["other", "0"]);
    assert_eq!(resistance(&compiled, "x$b$dtoa.rh"), Some(70.0));
    assert_eq!(resistance(&compiled, "x$b$dtoa.rl"), Some(50.0));
    assert_eq!(resistance(&compiled, "x$a$atod.o1#rload"), Some(5e3));
    assert_eq!(compiled.terminals("x$b$dtoa.n1#chi"), ["b", "$g_dpwr"]);
    assert_eq!(compiled.terminals("x$feed.vg"), ["$g_dgnd", "0"]);
    // The options select the level of all other devices.
    let body = format!(".options digiolvl=2\n{body}");
    assert_eq!(clean_digital(&body).terminals("x$a$atod.r2"), ["other", "0"]);
    // A supply that the netlist drives stays as it is.
    let compiled = clean_digital(&format!("{body}V1 $G_DPWR 0 3\nV2 $G_DGND 0 0"));
    assert!(!compiled.elaborator.elements.contains_key("x$feed.vg"));
}

#[test]
fn an_interface_must_fit() {
    let deck = |ports: &str, inside: &str| {
        problem(&format!(
            ".model named uio(atod1=part)\n.subckt part {ports}\n{inside}\nR9 a 0 1\n.ends\n\
             U1 INV $G_DPWR $G_DGND a b t named\nR1 a 0 1"
        ))
    };
    assert_eq!(
        deck("a d", "").1,
        "`part` has 2 ports, but the interface of a digital device needs 4"
    );
    let (code, message) = deck("a d p g", "R2 d 0 1");
    assert!(code == "E0609" && message.contains("even behind its interface"), "{message}");
}

#[test]
fn labels_of_a_stimulus_are_no_repeated_parameter() {
    let text = |commands| {
        problems(&format!(
            ".options dialect=pspice\nV1 p 0 5\nU1 STIM(1,1) p 0 a io {commands}\n\
             .model io uio\nR1 p 0 1"
        ))
    };
    assert_eq!(text("LABEL=x 0n 0 LABEL=y 2n 1"), []);
    let found = text("TIMESTEP=1n TIMESTEP=2n 0n 0");
    assert_eq!(found, [("W0604", "TIMESTEP".to_owned())]);
}

#[test]
fn models_that_come_with_pspice_have_defaults() {
    let mut compiled = compile_digital(
        "U1 INV p g a b D0_GATE IO_STD\nU2 INV p g b c D0_GATE IO_STD\nU3 DFF(1) p g a a a a b c D0_EFF IO_LV-A",
    );
    let found: Vec<_> = compiled.diagnostics.iter().map(|found| found.code).collect();
    assert_eq!(found, ["W0603"; 4], "{:#?}", compiled.diagnostics);
    let devices = compiled.devices();
    assert_eq!(devices[1].io.kind, "uio");
    assert_eq!(devices[1].timing.as_ref().unwrap().kind, "ugate");
    // Other names, and other kinds of models, are still mistakes.
    assert_eq!(problem("U1 INV p g a b slow io").0, "E0606");
    assert_eq!(problem("U1 INV p g a b t mine").0, "E0606");
    assert_eq!(problem("U1 INV p g a b io_std io").0, "E0606");
}
