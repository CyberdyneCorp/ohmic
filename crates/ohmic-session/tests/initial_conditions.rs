//! Transients with `uic` of transistors with nodes of their own inside. The
//! expected voltages are those of ngspice 47.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::CancelToken;
use ohmic_session::{BatchSettings, Session};

/// The last voltage of each of `nodes` in a transient of 1 ns.
fn ends<const N: usize>(elements: &str, nodes: [&str; N]) -> [f64; N] {
    let text = format!("title\n{elements}\n.options reltol=1e-6\n.tran 1p 1n 0 1p uic\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    let session = session.unwrap_or_else(|| panic!("{elements}: {:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.pop().unwrap();
    assert!(outcome.error.is_none(), "{elements}: {:?}", outcome.error);
    let table = &outcome.tables[0];
    nodes.map(|node| {
        let name = format!("v({node})");
        let at = table.info.variables.iter().position(|variable| variable.name == name).unwrap();
        *table.columns[at].last().unwrap()
    })
}

fn assert_ends<const N: usize>(elements: &str, nodes: [&str; N], expected: [f64; N]) {
    let found = ends(elements, nodes);
    let agree = found.iter().zip(expected).all(|(found, expected)| (found - expected).abs() < 2e-4);
    assert!(agree, "{elements}\n{found:?} instead of {expected:?}");
}

#[test]
fn a_given_voltage_also_holds_behind_the_resistances_of_a_transistor() {
    for card in ["rgatemod=1", "rgatemod=2", "rgatemod=3"] {
        let gate = format!(
            "M1 0 g 0 0 n w=1u l=0.1u\nC1 g 0 1f\n.ic v(g)=0.8\n.model n nmos level=54 {card}"
        );
        assert_ends(&gate, ["g"], [0.8]);
    }
    for card in [
        "level=54 rsh=10",
        "level=54 rdsmod=1",
        "level=54 tnoimod=1",
        "level=54 rbodymod=1 rgatemod=3 tnoimod=1 trnqsmod=1",
        "level=8 rsh=10",
        "level=8 rsh=10 nqsmod=1",
    ] {
        let drain = format!(
            "M1 d 0 0 b n w=1u l=0.5u ad=1p as=1p pd=4u ps=4u nrd=1 nrs=1\nC1 b 0 1f\nC2 d 0 1f\n\
             .ic v(d)=0.5 v(b)=-0.8\n.model n nmos {card}"
        );
        assert_ends(&drain, ["d", "b"], [0.5, -0.8]);
        // With the nodes that `tnoimod=1` has for its noise.
        let noisy = format!("{drain}\nV1 i 0 1\n.noise v(d) V1 dec 1 1 1");
        assert_ends(&noisy, ["d", "b"], [0.5, -0.8]);
    }
}

/// ngspice agrees, but for the substrate junction (`cjs`) and the body diode of
/// the power MOSFET, which start without charge there.
#[test]
fn a_given_voltage_also_holds_behind_the_resistances_of_other_devices() {
    let capacitors = "C1 a 0 1f\nC2 b 0 1f\nC3 c 0 1f\n.ic v(a)=2 v(b)=-0.8 v(c)=0.5";
    for device in [
        "D1 b a m\n.model m d rs=100 cjo=1p",
        "Q1 a b c m\n.model m npn rb=100 re=10 rc=50 cje=1p cjc=1p",
        "Q1 a b c m\n.model m npn rb=100 cje=1p cjc=1p cjs=1p",
        "Q1 b a c m\n.model m pnp rb=100 re=10 rc=50 cje=1p cjc=1p",
        "J1 a b c m\n.model m njf vto=-1 rd=100 rs=100 cgs=1p cgd=1p",
        "M1 a b c b m w=1u l=1u\n.model m nmos rd=100 rs=100 cbd=1p cbs=1p cgso=1n cgdo=1n",
        "M1 a b c m\n.model m vdmos rd=1 rs=1 rg=5 rb=1 cgs=1p cgdmin=1p cgdmax=2p cjo=1p",
    ] {
        assert_ends(&format!("{device}\n{capacitors}"), ["a", "b", "c"], [2.0, -0.8, 0.5]);
    }
}

#[test]
fn voltages_of_the_element_charge_everything_inside_it() {
    // The charge of the given voltages divides between the transistor and C1.
    let gate = "M1 0 g 0 0 n w=1u l=0.1u ic=0,0.8,0\nC1 g 0 1f\n\
        .model n nmos level=54 rgatemod=3 cgso=1n cgdo=1n";
    assert_ends(gate, ["g"], [0.60978]);
    let bulk = "M1 d 0 0 b n w=1u l=0.1u ad=1p as=1p pd=4u ps=4u ic=0,0,-0.8\nC1 b 0 1f\n\
        C2 d 0 1f\n.model n nmos level=54 rbodymod=1";
    assert_ends(bulk, ["d", "b"], [0.092013, -0.6113]);
}
