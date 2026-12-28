//! `.tf`, `.sens`, `.pz` and `.sp` from the netlist to the table, against
//! formulas, finite differences and values of ngspice 46.
//!
//! The values of ngspice were made with `reltol=1e-10`. Its physical constants
//! differ from ours in the seventh digit, which limits comparisons of circuits
//! with junctions to about 1e-6.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;

use ohmic_base::CancelToken;
use ohmic_results::{MemorySink, Run, Silent, Table};
use ohmic_session::Session;

/// Tight enough that Newton iteration adds no error of its own.
const TIGHT: &str = ".options reltol=1e-10 abstol=1e-18 vntol=1e-13\n";

/// Runs the only analysis of a netlist.
fn run(netlist: &str, overrides: &[(&str, f64)]) -> Result<Table, String> {
    let overrides: Vec<_> =
        overrides.iter().map(|(name, value)| ((*name).to_owned(), *value)).collect();
    let text = format!("test\n{netlist}{TIGHT}.end\n");
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text, &overrides);
    let mut session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).map_err(|error| error.to_string())?;
    Ok(sink.into_tables().remove(0))
}

fn table(netlist: &str) -> Table {
    run(netlist, &[]).unwrap()
}

/// Real and imaginary part of the first row; zero for a real table.
#[track_caller]
fn value(table: &Table, name: &str) -> [f64; 2] {
    let index = table.info.variables.iter().position(|variable| variable.name == name);
    let index = index.unwrap_or_else(|| panic!("no `{name}` in {:?}", table.info.variables));
    let column = &table.columns[index];
    if table.info.complex { [column[0], column[1]] } else { [column[0], 0.0] }
}

#[track_caller]
fn close(found: [f64; 2], expected: [f64; 2], tolerance: f64) {
    let error = (found[0] - expected[0]).hypot(found[1] - expected[1]);
    let size = expected[0].hypot(expected[1]);
    assert!(error <= tolerance * size, "{found:?} is not {expected:?}");
}

fn names(table: &Table) -> Vec<&str> {
    table.info.variables.iter().map(|variable| variable.name.as_str()).collect()
}

#[test]
fn transfer_function_of_a_divider() {
    let divider = "V1 in 0 5\nR1 in a 1k\nR2 a 0 3k\nI1 0 a 1m m=2\n";
    let tf = table(&format!("{divider}.tf v(a) V1\n"));
    assert_eq!(names(&tf), ["transfer_function", "v1#input_impedance", "output_impedance_at_v(a)"]);
    close(value(&tf, "transfer_function"), [0.75, 0.0], 1e-14);
    close(value(&tf, "v1#input_impedance"), [4e3, 0.0], 1e-14);
    close(value(&tf, "output_impedance_at_v(a)"), [750.0, 0.0], 1e-14);

    // The multiplier counts for the gain and not for the resistance.
    let tf = table(&format!("{divider}.tf v(in,a) i1\n"));
    close(value(&tf, "transfer_function"), [-1500.0, 0.0], 1e-14);
    close(value(&tf, "i1#input_impedance"), [750.0, 0.0], 1e-14);
    close(value(&tf, "output_impedance_at_v(in,a)"), [750.0, 0.0], 1e-14);

    let tf = table(&format!("{divider}V2 b 0 0\n.tf i(v1) v2\n"));
    close(value(&tf, "v2#input_impedance"), [1e20, 0.0], 0.0);
    close(value(&tf, "v1#output_impedance"), [4e3, 0.0], 1e-14);
    assert_eq!(value(&tf, "transfer_function")[0], 0.0);
}

#[test]
fn a_multiplier_below_one_does_not_change_the_input_resistance() {
    let tf = table("I1 0 a 1m m=0.5\nR1 a 0 1k\n.tf v(a) i1\n");
    close(value(&tf, "transfer_function"), [500.0, 0.0], 1e-14);
    close(value(&tf, "i1#input_impedance"), [1e3, 0.0], 1e-14);
}

#[test]
fn transfer_function_uses_dc_resistances() {
    let tf = table("V1 in 0 1\nR1 in a 1k ac=5k\nR2 a 0 1k\n.tf v(a) v1\n");
    close(value(&tf, "transfer_function"), [0.5, 0.0], 1e-14);
}

/// Puts a `.param` for each value in front of a netlist.
fn with_parameters(template: &str, parameters: &[(&str, f64)]) -> String {
    let definitions: String =
        parameters.iter().map(|(name, value)| format!(".param {name}={value:e}\n")).collect();
    format!("{definitions}{template}")
}

/// Checks columns of `.sens` against central differences of the analysis
/// itself. Each parameter is given with the column that belongs to it.
fn check_against_differences(
    netlist: &str,
    parameters: &[(&str, f64, &str)],
    [sensitivity, plain]: [&str; 2],
    output: &str,
    tolerance: f64,
) {
    let values: Vec<_> = parameters.iter().map(|&(name, value, _)| (name, value)).collect();
    let netlist = with_parameters(netlist, &values);
    let sens = table(&format!("{netlist}{sensitivity}\n"));
    for &(name, center, column) in parameters {
        let at = |factor: f64| {
            let table = run(&format!("{netlist}{plain}\n"), &[(name, center * factor)]).unwrap();
            value(&table, output)
        };
        // Two steps, combined so that the error falls with the fourth power.
        let slope = |step: f64| {
            let (high, low) = (at(1.0 + step), at(1.0 - step));
            [0, 1].map(|part| (high[part] - low[part]) / (2.0 * step * center))
        };
        let (wide, narrow) = (slope(2e-3), slope(1e-3));
        let expected = [0, 1].map(|part| (4.0 * narrow[part] - wide[part]) / 3.0);
        let found = value(&sens, column);
        let error = (found[0] - expected[0]).hypot(found[1] - expected[1]);
        let size = expected[0].hypot(expected[1]);
        assert!(error <= tolerance * size, "{column}: {found:?} is not {expected:?}");
    }
}

const AMPLIFIER: &str = "Vcc vcc 0 {pv}\nVin in 0 0 ac 1\nCin in b 100n\nR1 vcc b {pr}\n\
    R2 b 0 10k\nRc vcc c 2.2k\nRe e 0 470\nCe e 0 10n\nQ1 c b e qm\n\
    .model qm npn(is={pis} bf={pbf} vaf=80 rb={prb} cje={pcje} cjc=2p tf=0.4n ikf=0.1)\n";
/// The amplifier without its capacitances.
const AMPLIFIER_DC: &str = "Vcc vcc 0 {pv}\nR1 vcc b {pr}\nR2 b 0 10k\nRc vcc c 2.2k\n\
    Re e 0 470\nQ1 c b e qm\n\
    .model qm npn(is={pis} bf={pbf} vaf=80 rb={prb} ikf=0.1)\n";
const AMPLIFIER_PARAMETERS: [(&str, f64, &str); 5] = [
    ("pv", 12.0, "vcc"),
    ("pr", 47e3, "r1"),
    ("pis", 1e-15, "q1:is"),
    ("pbf", 150.0, "q1:bf"),
    ("prb", 100.0, "q1:rb"),
];

#[test]
fn dc_sensitivities_agree_with_differences() {
    let analyses = [".sens v(c)", ".op"];
    check_against_differences(AMPLIFIER_DC, &AMPLIFIER_PARAMETERS, analyses, "v(c)", 1e-7);
}

#[test]
fn ac_sensitivities_include_the_shift_of_the_operating_point() {
    let mut parameters = AMPLIFIER_PARAMETERS.to_vec();
    parameters.push(("pcje", 5e-12, "q1:cje"));
    let analyses = [".sens v(c) ac lin 1 1meg 1meg", ".ac lin 1 1meg 1meg"];
    check_against_differences(AMPLIFIER, &parameters, analyses, "v(c)", 1e-6);
}

#[test]
fn sensitivities_of_a_field_effect_transistor() {
    let netlist = "Vdd vdd 0 5\nVin g 0 {pin} ac 1\nRg g gg 10k\nRd vdd d 10k\nRs s 0 500\n\
        M1 d gg s 0 nm w={pw} l=2u ad=100p\n\
        .model nm nmos(vto={pvto} kp=1e-4 lambda=0.02 gamma={pg} tox=20n cj=3e-4 cgdo=0.3n)\n";
    let parameters = [
        ("pin", 1.5, "vin"),
        ("pw", 2e-5, "m1_w"),
        ("pvto", 0.7, "m1:vto"),
        ("pg", 0.5, "m1:gamma"),
    ];
    let dc = [".sens v(d)", ".op"];
    check_against_differences(netlist, &parameters, dc, "v(d)", 1e-7);
    let ac = [".sens v(d) ac lin 1 1meg 1meg", ".ac lin 1 1meg 1meg"];
    check_against_differences(netlist, &parameters, ac, "v(d)", 1e-6);
}

#[test]
fn sensitivities_of_a_divider_and_a_filter() {
    // v = 5 R2 / (R1 + R2) and i = -5 / (R1 + R2).
    let divider = "V1 in 0 5\nR1 in a 1k\nR2 a 0 3k tc1=1m\n";
    let sens = table(&format!("{divider}.sens v(a) dc\n"));
    assert_eq!(names(&sens), ["r1", "r2", "r2_temp", "r2_tc1", "v1"]);
    close(value(&sens, "r1"), [-5.0 * 3e3 / 16e6, 0.0], 1e-9);
    close(value(&sens, "r2"), [5.0 * 1e3 / 16e6, 0.0], 1e-9);
    close(value(&sens, "r2_temp"), [3.0 * 5.0 * 1e3 / 16e6, 0.0], 1e-8);
    close(value(&sens, "v1"), [0.75, 0.0], 1e-9);
    // What holds a node that only a port names is not an element of the netlist.
    let port = table(&format!("{divider}X1 a open s\n.subckt s p q\n.ends\n.sens v(a)\n"));
    assert_eq!(names(&port), names(&sens));
    let sens = table(&format!("{divider}.sens i(v1)\n"));
    close(value(&sens, "r1"), [5.0 / 16e6, 0.0], 1e-9);

    // H = 1 / (1 + j) at the corner of an RC filter.
    let corner = 1.0 / std::f64::consts::TAU;
    let filter = "V1 in 0 0 ac 2 0\nR1 in a 1k\nC1 a 0 1m\n";
    let sens = table(&format!("{filter}.sens v(a) ac lin 1 {corner:e} {corner:e}\n"));
    // dH/dR = -j C / (1 + j)^2 = -C / 2, and the same for C.
    close(value(&sens, "r1"), [-1e-3, 0.0], 1e-9);
    close(value(&sens, "c1"), [-1e3, 0.0], 1e-9);
    close(value(&sens, "v1_acmag"), [0.5, -0.5], 1e-9);
    let degree = 1f64.to_radians();
    close(value(&sens, "v1_acphase"), [degree, degree], 1e-9);
    assert_eq!(value(&sens, "v1"), [0.0; 2]);
}

#[test]
fn sensitivity_to_coupling() {
    let netlist = "V1 in 0 0 ac 1\nR1 in a 50\nL1 a 0 1u\nL2 b 0 4u\nK1 L1 L2 {pk}\nR2 b 0 100\n";
    let analyses = [".sens v(b) ac lin 1 10meg 10meg", ".ac lin 1 10meg 10meg"];
    check_against_differences(netlist, &[("pk", 0.6, "k1")], analyses, "v(b)", 1e-8);
}

#[test]
fn sensitivity_agrees_with_ngspice() {
    // Central differences of `op` and `ac` in ngspice, which its own `.sens`
    // does not reproduce for AC because it keeps the operating point fixed.
    let circuit = "V1 in 0 5 ac 1\nR1 in a 1k\nR2 a 0 2k\nD1 a 0 dm\nC1 a 0 1n\nL1 a b 1m\n\
        R3 b 0 1k\nI1 0 b 1m\nG1 0 b a 0 1e-4\n.model dm d(is=1e-14 n=1.05 cjo=10p tt=1n)\n";
    let dc = table(&format!("{circuit}.sens v(a)\n"));
    close(value(&dc, "r1"), [-2.686_206e-5, 0.0], 1e-6);
    close(value(&dc, "d1:is"), [-2.674_839e12, 0.0], 1e-6);
    close(value(&dc, "d1:n"), [6.821_214e-1, 0.0], 1e-6);
    let ac = table(&format!("{circuit}.sens v(a) ac lin 1 1meg 1meg\n"));
    close(value(&ac, "r1"), [-1.113_717e-7, -2.405_177e-7], 3e-6);
    close(value(&ac, "c1"), [-2.287_892e4, -2.495_250e5], 3e-6);
    close(value(&ac, "l1"), [1.238_784e-3, -5.431_758e-3], 3e-6);
    close(value(&ac, "d1:is"), [-9.391_885e9, 8.111_811e8], 3e-6);
    close(value(&ac, "d1:tt"), [-3.584_313e3, -3.909_170e4], 3e-6);
}

#[test]
fn parameters_at_the_end_of_their_range_are_varied_to_one_side() {
    let netlist = "V1 in 0 0 ac 1\nR1 in a 50\nL1 a 0 1u\nL2 b 0 4u\nK1 L1 L2 1\nR2 b 0 100\n\
        .sens v(b) ac lin 1 10meg 10meg\n";
    let found = value(&table(netlist), "k1");
    assert!(found.iter().all(|part| part.is_finite()) && found != [0.0; 2], "{found:?}");
    let error = run("E1 a 0 a2 0 1\nB1 a2 0 v=1\n.sens v(a)\n", &[]).unwrap();
    assert_eq!(names(&error), ["e1_gain"]);
    let error = run("B1 a 0 v=1\n.sens v(a)\n", &[]).unwrap_err();
    assert!(error.contains("no element"), "{error}");
}

/// Poles or zeros with their names.
#[track_caller]
fn roots(netlist: &str, expected: &[(&str, f64, f64)], tolerance: f64) {
    let table = table(netlist);
    let wanted: Vec<&str> = expected.iter().map(|(name, _, _)| *name).collect();
    assert_eq!(names(&table), wanted);
    for &(name, re, im) in expected {
        close(value(&table, name), [re, im], tolerance);
    }
}

#[test]
fn poles_and_zeros_of_filters() {
    let low_pass = "V1 in 0 0 ac 1\nR1 in a 1k\nC1 a 0 1n\n";
    roots(&format!("{low_pass}.pz in 0 a 0 vol pz\n"), &[("pole(1)", -1e6, 0.0)], 1e-14);
    // The size of the signal does not matter, as in ngspice.
    let zero = low_pass.replace("ac 1", "ac 0");
    roots(&format!("{zero}.pz in 0 a 0 vol pz\n"), &[("pole(1)", -1e6, 0.0)], 1e-14);
    // Driven by a current the input is open, and only the capacitor is left.
    let open = "R1 in a 1k\nC1 a 0 1n\nR2 a 0 1k\n.pz in 0 in 0 cur pz\n";
    roots(open, &[("pole(1)", -1e6, 0.0), ("zero(1)", -2e6, 0.0)], 1e-14);
    // An LC ladder has its zeros where L2 and C3 resonate: 1 / sqrt(3u 100p).
    let notch = "R1 in a 50\nL1 a b 1u\nC1 b 0 2n\nL2 b c 3u\nC2 c 0 2n\nC3 b c 100p\n\
        L3 c d 1u\nR2 d 0 50\n.pz in 0 d 0 vol zer\n";
    let resonance = 1.0 / (3e-6 * 100e-12_f64).sqrt();
    roots(notch, &[("zero(1)", 0.0, resonance), ("zero(2)", 0.0, -resonance)], 1e-13);
    // A twin T with unloaded output, whose zeros lie on the imaginary axis.
    let twin = "R1 in a 10k\nR2 a out 10k\nC3 a 0 20n\nC1 in b 10n\nC2 b out 10n\nR3 b 0 5k\n\
        .pz in 0 out 0 vol zer\n";
    let twin = table(twin);
    let mut found = ["zero(1)", "zero(2)", "zero(3)"].map(|name| value(&twin, name));
    found.sort_by(|a, b| a[1].total_cmp(&b[1]));
    for (found, exact) in found.iter().zip([[0.0, -1e4], [-1e4, 0.0], [0.0, 1e4]]) {
        close(*found, exact, 1e-12);
    }
}

/// All poles of a Butterworth filter have the same size.
#[test]
fn every_pole_of_a_butterworth_filter_is_found() {
    use std::f64::consts::PI;
    for order in 2..=12_usize {
        let angle = |k: usize| (2 * k - 1) as f64 * PI / (2 * order) as f64;
        let mut node = 1;
        let mut netlist = "V1 in 0 0 ac 1\nRs in n1 1\n".to_owned();
        for k in 1..=order {
            let size = 2.0 * angle(k).sin();
            if k % 2 == 1 {
                netlist += &format!("C{k} n{node} 0 {size:e}\n");
            } else {
                netlist += &format!("L{k} n{node} n{} {size:e}\n", node + 1);
                node += 1;
            }
        }
        let table = table(&format!("{netlist}Rl n{node} 0 1\n.pz in 0 n{node} 0 vol pol\n"));
        let found: Vec<_> = names(&table).iter().map(|name| value(&table, name)).collect();
        assert_eq!(found.len(), order);
        for k in 1..=order {
            let (re, im) = (-angle(k).sin(), angle(k).cos());
            let nearest = found.iter().map(|root| (root[0] - re).hypot(root[1] - im));
            assert!(nearest.fold(f64::INFINITY, f64::min) < 1e-11, "{order} {k}: {found:?}");
        }
    }
}

/// The output of an amplifier moves far, but the diode before it does not.
#[test]
fn an_amplifier_does_not_disturb_sensitivities() {
    let diode = "V1 in 0 0.7 ac 1\nR1 in a 1k\nD1 a 0 dm\n.model dm d(is=1e-14)\n";
    let sens = ".sens v(a) ac lin 1 1k 1k\n";
    let alone = table(&format!("{diode}{sens}"));
    for gain in ["1e6", "1e10"] {
        let amplified = table(&format!("{diode}E1 out 0 a 0 {gain}\n{sens}"));
        for name in ["r1", "d1:is"] {
            close(value(&amplified, name), value(&alone, name), 1e-6);
        }
    }
}

#[test]
fn poles_of_a_ladder_have_a_closed_form() {
    let sections = 40;
    let ladder: String =
        (1..=sections).map(|k| format!("R{k} n{} n{k} 1k\nC{k} n{k} 0 1n\n", k - 1)).collect();
    let table = table(&format!("{ladder}.pz n0 0 n{sections} 0 vol pz\n"));
    assert_eq!(table.info.variables.len(), sections);
    for k in 1..=sections {
        let angle = (2 * k - 1) as f64 * std::f64::consts::PI / (2 * sections + 1) as f64;
        let exact = -1e6 * (2.0 - 2.0 * angle.cos());
        close(value(&table, &format!("pole({k})")), [exact, 0.0], 1e-11);
    }
}

#[test]
fn poles_of_an_amplifier_agree_with_ngspice() {
    let netlist = "Vdd vdd 0 10\nVin in 0 0 ac 1\nRg in g 100k\nRd vdd d 1k\nRs s 0 200\n\
        J1 d g s jm\n.model jm njf(vto=-2 beta=1m lambda=10m cgs=5p cgd=2p)\n";
    let table = table(&format!("{netlist}.pz in 0 d 0 vol pz\n"));
    close(value(&table, "pole(1)"), [-2.209_27e6, 0.0], 3e-6);
    close(value(&table, "pole(2)"), [-2.250_6e9, 0.0], 3e-6);
    close(value(&table, "zero(1)"), [1.587_79e9, 0.0], 3e-6);
    close(value(&table, "zero(2)"), [-3.636_63e9, 0.0], 3e-6);
}

/// The charge of the collector layer falls to about 1e-80 F where its junction is
/// in reverse. The emitter resistor and capacitor make a zero at -1/RC.
#[test]
fn a_vanishing_charge_does_not_change_the_poles() {
    let roots = |charge: &str| {
        table(&format!(
            "Vcc p 0 5\nRl p c 1k\nCl c 0 1p\nVin in 0 0.72 ac 1\nRin in b 100\nRe e 0 20\n\
             Ce e 0 1n\nQ1 c b e q\n.model q npn(is=1e-15 bf=100 vaf=60 rb=20 rc=1 rco=60 vo=5\n\
             + gamma=1n {charge} cje=1p cjc=.5p tf=50p)\n.pz in 0 c 0 vol pz\n"
        ))
    };
    let (with, without) = (roots("qco=0.1p"), roots(""));
    assert_eq!(names(&with), names(&without));
    for name in names(&without) {
        close(value(&with, name), value(&without, name), 1e-9);
    }
    close(value(&with, "zero(1)"), [-5e7, 0.0], 1e-3);
}

/// An absurd resistance overflows. No pole at infinity may appear as a result.
#[test]
fn infinite_poles_are_an_error() {
    let circuit = "Vc c 0 3\nVin b1 0 0.8 ac 1\nRb b1 b 100\nQ1 c b 0 q\n\
                   .model q npn(re=1e-300 cje=1p cjc=1p rb=10)\n.pz b1 0 b 0 vol pz\n";
    let message = run(circuit, &[]).unwrap_err();
    assert!(message.contains("not finite"), "{message}");
}

#[test]
fn impossible_pole_requests_say_why() {
    let circuit = "V1 in 0 1\nR1 in a 1k\nC1 a 0 1n\nR2 b 0 1k\n";
    for (request, reason) in [
        // The source without an `ac` value shorts the input already.
        ("in 0 a 0 vol pol", "without an `ac` value"),
        ("a 0 b 0 cur zer", "does not depend on the input"),
    ] {
        let error = run(&format!("{circuit}.pz {request}\n"), &[]).unwrap_err();
        assert!(error.contains(reason), "{request}: {error}");
    }
    let error = run("R1 a 0 1k\n.pz a 0 a 0 cur pz\n", &[]).unwrap_err();
    assert!(error.contains("no poles or zeros"), "{error}");
}

#[test]
fn scattering_parameters_agree_with_ngspice() {
    let netlist = "V1 in 0 1 ac 1 portnum 1 z0 50\nV2 out 0 0 portnum 2 z0 75\nR1 in out 100\n\
        C1 out 0 1p\n";
    // The port impedance is in series in every analysis.
    let op = table(&format!("{netlist}.op\n"));
    close(value(&op, "v(in)"), [7.0 / 9.0, 0.0], 1e-14);
    close(value(&op, "v(out)"), [1.0 / 3.0, 0.0], 1e-14);

    let sp = table(&format!("{netlist}.sp lin 1 1g 1g 1\n"));
    close(value(&sp, "s_1_1"), [0.535_593_3, -0.063_541_8], 3e-7);
    close(value(&sp, "s_2_1"), [0.495_433_7, -0.155_645], 3e-7);
    close(value(&sp, "s_2_2"), [0.213_559_8, -0.381_251], 3e-7);
    close(value(&sp, "y_2_2"), [0.01, std::f64::consts::TAU * 1e-3], 1e-13);
    close(value(&sp, "z_1_1"), [100.0, -159.154_943_091_895], 1e-13);
    close(value(&sp, "rbase"), [50.0, 0.0], 0.0);
    close(value(&sp, "z0_2"), [75.0, 0.0], 0.0);
    // A series resistor of twice the source resistance has F = 1 + 2.
    close(value(&sp, "nf"), [10.0 * 3f64.log10(), 0.0], 1e-13);
    close(value(&sp, "rn"), [100.0, 0.0], 1e-13);
    close(value(&sp, "sopt"), [1.0, 0.0], 1e-7);
    assert!(value(&sp, "nfmin")[0].abs() < 1e-7);
}

#[test]
fn a_matched_three_port_divider() {
    // Three resistors of 50/3 ohm split the power evenly without reflection.
    let sp = table(
        "V1 a 0 portnum=1\nV2 b 0 portnum=2\nV3 c 0 portnum=3 z0=50\n\
         R1 a n {50/3}\nR2 b n {50/3}\nR3 c n {50/3}\n.sp dec 1 1k 1meg\n",
    );
    assert_eq!((sp.rows(), sp.info.variables.len()), (4, 1 + 27 + 1));
    for (row, column) in (1..=3).flat_map(|row| (1..=3).map(move |column| (row, column))) {
        let [re, im] = value(&sp, &format!("s_{row}_{column}"));
        let exact = if row == column { 0.0 } else { 0.5 };
        assert!((re - exact).abs() < 1e-14 && im.abs() < 1e-14, "{row} {column} {re}");
    }
}

#[test]
fn a_matrix_that_does_not_exist_is_not_a_number() {
    // Nothing between the ports and ground: there is no Z matrix.
    let sp = table("V1 a 0 portnum 1\nV2 b 0 portnum 2\nR1 a b 100\n.sp lin 1 1k 1k\n");
    assert!(value(&sp, "z_1_1")[0].is_nan());
    close(value(&sp, "y_1_2"), [-0.01, 0.0], 1e-14);
}

#[test]
fn noise_figure_agrees_with_the_noise_analysis() {
    let stage = "Vcc vcc 0 12\nC1 in b 1u\nR1 vcc b 47k\nR2 b 0 10k\nRc vcc c 1k\nRe e 0 470\n\
        Ce e 0 1u\nQ1 c b e qm\nC2 c out 1u\n\
        .model qm npn(bf=150 vaf=80 rb=100 re=1 rc=5 cje=5p cjc=2p tf=0.4n kf=1e-15)\n";
    for frequency in ["10k", "100meg"] {
        let ports = "V1 in 0 portnum 1\nV2 out 0 portnum 2 z0 75\n";
        let sp = table(&format!("{stage}{ports}.sp lin 1 {frequency} {frequency} 1\n"));
        let resistors = "V1 s 0 0 ac 1\nRs s in 50\nRl out 0 75 noisy=0\n";
        let noise =
            table(&format!("{stage}{resistors}.noise v(out) v1 lin 1 {frequency} {frequency}\n"));
        let referred = value(&noise, "inoise_spectrum")[0].powi(2);
        let of_source = 4.0 * 1.380_649e-23 * 300.15 * 50.0;
        close(value(&sp, "nf"), [10.0 * (referred / of_source).log10(), 0.0], 1e-12);
    }
}

#[test]
fn ports_must_be_numbered_without_gaps() {
    for (ports, reason) in [
        ("V1 a 0 1\n", "needs ports"),
        ("V1 a 0 portnum 2\n", "there is no port 1"),
        ("V1 a 0 portnum 1\nV2 b 0 portnum 1\n", "port 1 occurs twice"),
        ("V1 a 0 portnum 1\nV2 b 0 portnum 3\n", "there is no port 2"),
    ] {
        let error = run(&format!("{ports}R1 a b 1\nR2 b 0 1\n.sp lin 1 1 1\n"), &[]).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn measurements_know_the_new_names() {
    let text = "test\nV1 a 0 portnum 1\nV2 b 0 portnum 2\nR1 a b 100\nC1 b 0 1n\n\
        .sp dec 10 1k 1meg\n.meas sp loss max db(s_2_1)\n.meas sp back find im(s_1_1) at=1k\n.end\n";
    let (session, loaded) = Session::parse(PathBuf::from("m.cir"), text.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut session = session.unwrap();
    assert!(session.check_measures().is_empty());
    let analysis = session.analyses()[0].clone();
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    let (results, _) = session.measure(&sink.into_tables()[..1]);
    // 2 z / (2 z + R) = 0.5 while the capacitor plays no part.
    let loss = results[0].value.as_ref().unwrap();
    assert!((loss - 20.0 * 0.5f64.log10()).abs() < 1e-3, "{loss}");
    assert!(results[1].value.as_ref().unwrap().abs() > 0.0);
}

/// The current is the value times the slope of the voltage, as in ngspice.
#[test]
fn a_capacitance_can_depend_on_a_voltage() {
    let source = "V1 a 0 dc 1 ac 1 sin(1 0.5 1meg)\n";
    let expression = "1n*(1+v(a)*v(a))";
    for (element, farads) in [
        (format!("C1 a 0 c='{expression}'"), 2e-9),
        (format!("C1 a 0 {{{expression}}} m=2"), 4e-9),
        (format!("X1 a s m=3\n.subckt s a\nC1 a 0 c='{expression}' m=2\n.ends"), 12e-9),
        ("V2 x 0 2\nC1 a 0 c={1n*(1+v(x))}".to_owned(), 3e-9),
    ] {
        let radian = 0.5 / std::f64::consts::PI;
        let ac = table(&format!("{source}{element}\n.ac lin 1 {radian} {radian}\n"));
        close(value(&ac, "i(v1)"), [0.0, -farads], 1e-9);
    }
    for element in
        ["C1 a 0 q='1n*pow(v(a),3)'", "X1 a s\n.subckt s a\nC1 a 0 q={0.5n*pow(v(a),3)} m=2\n.ends"]
    {
        let radian = 0.5 / std::f64::consts::PI;
        let ac = table(&format!("{source}{element}\n.ac lin 1 {radian} {radian}\n"));
        close(value(&ac, "i(v1)"), [0.0, -3e-9], 1e-9);
    }
    let wave = table(&format!("{source}C1 a 0 c='{expression}'\n.tran 1n 1u 0 1n\n"));
    let column = |name: &str| {
        let index = wave.info.variables.iter().position(|variable| variable.name == name).unwrap();
        &wave.columns[index]
    };
    for (&time, &current) in column("time").iter().zip(column("i(v1)")).skip(20) {
        let phase = 2e6 * std::f64::consts::PI * time;
        let volts = 1.0 + 0.5 * phase.sin();
        let expected = -1e-9 * (1.0 + volts * volts) * 1e6 * std::f64::consts::PI * phase.cos();
        assert!((current - expected).abs() < 2e-5, "{time}: {current} is not {expected}");
    }
}

/// ngspice starts its copy of the voltage at zero, which pulls the node there.
#[test]
fn a_varying_capacitor_starts_from_the_given_voltage() {
    // The time that a capacitor of 1 nF (1 + v) needs from 2 V down to `v` over
    // 1 kohm is 1 us (ln(2/v) + 2 - v).
    for value in ["c={1n*(1+v(b))}", "q={1n*(v(b)+v(b)*v(b)/2)}", "q={1n*(3+v(b)+v(b)*v(b)/2)}"] {
        for place in ["C1 b 0", "X1 b s\n.subckt s b\nC1 b 0"] {
            let end = if place.starts_with('X') { "\n.ends" } else { "" };
            let netlist = format!("R1 b 0 1k\n{place} {value}{end}\n.ic v(b)=2\n");
            let wave = table(&format!("{netlist}.options reltol=1e-5\n.tran 1n 2u uic\n"));
            let volts = wave.info.variables.iter().position(|v| v.name == "v(b)").unwrap();
            for (&time, &volts) in wave.columns[0].iter().zip(&wave.columns[volts]).skip(20) {
                let expected = 1e-6 * ((2.0 / volts).ln() + 2.0 - volts);
                assert!((time - expected).abs() < 2e-9, "{value}: {volts} V at {time}");
            }
        }
    }
}
