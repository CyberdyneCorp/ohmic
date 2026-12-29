//! `.option warn=1`: devices that leave their ratings.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::{CancelToken, SimWarning};
use ohmic_results::{MemorySink, Observer, Run};
use ohmic_session::Session;

#[derive(Default)]
struct Heard(Vec<String>);

impl Observer for Heard {
    fn warning(&mut self, warning: &SimWarning) {
        self.0.push(warning.to_string());
    }
}

/// What the first analysis says.
fn heard(circuit: &str) -> Vec<String> {
    let text = format!("ratings\n{circuit}\n.end\n");
    let (session, loaded) = Session::parse("test.cir".into(), text, &[]);
    assert_eq!(loaded.diagnostics, []);
    let mut session = session.unwrap();
    let (mut sink, mut heard) = (MemorySink::default(), Heard::default());
    let cancel = CancelToken::default();
    let analysis = session.analyses()[0].clone();
    let mut run = Run { sink: &mut sink, observer: &mut heard, cancel: &cancel };
    session.run(&analysis, &mut run).unwrap();
    heard.0
}

/// Whether there is one warning for each of these, and no other.
fn check(circuit: &str, expected: &[&str]) {
    let found = heard(&format!("{circuit}\n.option warn=1\n.op"));
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for part in expected {
        let count = found.iter().filter(|text| text.contains(part)).count();
        assert_eq!(count, 1, "{part}: {found:?}");
    }
}

/// The same devices exceed the same ratings in ngspice 47.
#[test]
fn voltages_currents_and_powers_are_compared() {
    let circuit = "v1 a 0 5\nr1 a b rm 1k\n.model rm r(bv_max=2)\nd1 b 0 dm
.model dm d(is=1e-14 id_max=1m fv_max=0.6 pd_max=1m bv_max=3)\nc1 a 0 cm 1n\n.model cm c(bv_max=1)
r2 a 0 1k bv_max=6\nq1 c b2 0 qm\nrc a c 100\nrb a b2 10k
.model qm npn(vce_max=1 ic_max=1m ib_max=1u pd_max=1m vbe_max=0.5 vbc_max=1 vcs_max=0.1)";
    let expected = [
        "4.3071e0 V exceed the rating `bv_max` of `rm`, 2.0000e0 V",
        "6.9289e-1 V exceed the rating `fv_max`",
        "A exceed the rating `id_max`",
        "2.9844e-3 W exceed the rating `pd_max` of `dm`, 1.0000e-3 W",
        "5.0000e0 V exceed the rating `bv_max` of `cm`",
        "exceed the rating `vbe_max`",
        "A exceed the rating `ic_max`",
        "A exceed the rating `ib_max`",
        "W exceed the rating `pd_max` of `qm`",
        "exceed the rating `vcs_max`",
    ];
    check(circuit, &expected);
}

#[test]
fn transistors_with_a_gate_have_voltages_between_all_terminals() {
    let mos = "vd d 0 5\nvg g 0 4\nm1 d g 0 0 mb l=1u w=1u
.model mb nmos(level=8 version=3.3.0 vgs_max=1 vds_max=2 vgb_max=3 vbs_max=1 vbd_max=1 vgd_max=0.3)";
    check(mos, &["`vgs_max`", "`vds_max`", "`vgb_max`", "`vbd_max`", "`vgd_max`"]);
    let power = |kind: &str, gate: f64| {
        let sign = if kind == "pchan" { -1.0 } else { 1.0 };
        format!(
            "vd d 0 {}\nvg g 0 {}\nm1 d g 0 mv\n.model mv vdmos({kind} vto={} kp=0.01 vgs_max=3 \
             vgsr_max=2 vds_max=2 id_max=1u pd_max=1u)",
            5.0 * sign,
            gate * sign,
            2.0 * sign
        )
    };
    for kind in ["nchan", "pchan"] {
        check(&power(kind, 4.0), &["`vgs_max`", "`vds_max`", "`id_max`", "`pd_max`"]);
        check(&power(kind, -2.5), &["`vgsr_max`", "`vds_max`"]);
    }
}

/// ngspice compares the current of all parallel diodes with the rating of one.
#[test]
fn each_of_parallel_devices_has_its_share() {
    let circuit = |count: u32| {
        format!(
            "v1 a 0 5\nr1 a b 1k\nd1 b 0 dm m={count}\n.model dm d(is=1e-14 id_max=2m pd_max=1m)"
        )
    };
    check(&circuit(1), &["`id_max`", "`pd_max`"]);
    check(&circuit(4), &[]);
}

/// 0.1 mW are lost for each kelvin above 25 °C.
#[test]
fn hot_devices_stand_less_power() {
    let circuit = |temp: &str| {
        format!(
            "v1 a 0 1\nr1 a b 1k\nd1 b 0 dm {temp}
.model dm d(is=1e-14 rs=1 pd_max=1m rth0=10k tnom=25)\n.temp 20"
        )
    };
    check(&circuit(""), &[]);
    check(&circuit("temp=31"), &[]);
    check(&circuit("temp=34"), &["pd_max` of `dm`, 1.0000e-4 W"]);
    check(&circuit("dtemp=14"), &["pd_max` of `dm`, 1.0000e-4 W"]);
}

/// The diode of 30 mW is 30 K warmer than the circuit of 20 °C.
#[test]
fn a_diode_that_heats_itself_has_a_highest_temperature() {
    let circuit = |limits: &str| {
        format!(
            "v1 a 0 5\nr1 a b 100\nd1 b 0 t dm thermal\nrt t 0 1g\n.temp 20
.model dm d(is=1e-14 rth0=1k cth0=1u tnom=20 {limits})"
        )
    };
    check(&circuit("te_max=55 pd_max=70m"), &[]);
    check(&circuit("te_max=45 pd_max=55m"), &["°C exceed the rating `te_max`", "`pd_max`"]);
}

#[test]
fn a_rating_is_reported_a_few_times_with_the_time() {
    let circuit = "v1 a 0 pulse(0 5 1u 1n 1n 1)\nr1 a 0 rm 1k\n.model rm r(bv_max=2)\n.tran 10n 3u";
    assert_eq!(heard(circuit.replace("(bv_max=2)", "").as_str()), [""; 0]);
    let usual = heard(&format!("{circuit}\n.option warn"));
    assert_eq!(usual.len(), 5);
    assert!(usual[0].contains(" at 1.00") && usual[4].ends_with("no more follow in this analysis"));
    assert_eq!(heard(&format!("{circuit}\n.option warn=1 maxwarns=2")).len(), 2);
    assert_eq!(heard(&format!("{circuit}\n.option warn=1 maxwarns=0")).len(), 0);
}

/// Without the option, a model that comes with ratings still says that they do nothing.
#[test]
fn ratings_without_the_option_are_named() {
    let text = "ratings\nv1 a 0 5\nr1 a 0 rm 1k\n.model rm r(bv_max=2)\n.op\n.end\n";
    let (_, loaded) = Session::parse("test.cir".into(), text.to_owned(), &[]);
    assert!(loaded.diagnostics[0].message.contains("`.option warn=1`"), "{:?}", loaded.diagnostics);
}
