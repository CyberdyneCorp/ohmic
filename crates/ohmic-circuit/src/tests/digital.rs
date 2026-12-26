//! `U` devices of `PSpice`.

use ohmic_device::ElementKind;
use ohmic_event::{DelayChoice, Level, Primitive, Shape};

use super::*;

const MODELS: &str = ".model t ugate(tplhty=1n)\n.model f ueff()\n.model io uio()\n";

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
    let compiled = clean_digital(&format!("{part}X1 $D_HI b part"));
    assert_eq!(volts(&compiled, "v$g_dpwr"), Some(5.0));
    assert_eq!(volts(&compiled, "v$g_dgnd"), Some(0.0));
    let compiled = clean_digital(&format!("{part}X1 $D_HI b part\nV1 $G_DPWR 0 3.3"));
    assert_eq!(compiled.elaborator.drafts.len(), 2);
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
        ("U1 LOGICEXP(1,1) p g a b t io", "E0601", "not supported"),
        ("U1 INV(2) p g a b t io", "E0601", "no parameters"),
        ("U1 INV p g a b f io", "E0607", "needs `ugate`"),
        ("U1 INV p g a b none io", "E0606", "not defined"),
        ("U1 INV p g a b t t", "E0607", "needs `uio`"),
        ("U1 INV p g a 0 t io", "E0609", "ground"),
        ("U1 INV p g a b t io MNTYMXDLY=4", "E0605", "worst case"),
        ("U1 INV p g a b t io MNTYMXDLY=7", "E0605", "choose 1"),
        ("U1 INV p g a b t io IO_LEVEL=5", "E0605", "0 to 4"),
        ("U1 INV p g a b t io LEVEL=5", "E0603", "`level`"),
        (".options DIGMNTYMX=4", "E0605", "worst case"),
        (".options DIGTYMXSCALE=0.5", "E0605", "1 or more"),
        (".options DIGIOLVL=0", "E0605", "1 to 4"),
        (".options DIGFREQ=1", "W0703", "no effect"),
        (".options DIGNOTHING=1", "W0702", "no option"),
    ] {
        let (found, message) = problem(body);
        assert_eq!(found, code, "{body}: {message}");
        assert!(message.contains(text), "{body}: {message}");
    }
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
