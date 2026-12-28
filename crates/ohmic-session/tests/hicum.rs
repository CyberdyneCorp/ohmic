//! HICUM Level 2 in circuits: against the results that its authors published for version 2.4.0,
//! and what a netlist can write.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::{Path, PathBuf};

use ohmic_base::CancelToken;
use ohmic_results::Table;
use ohmic_session::{AnalysisOutcome, BatchSettings, Session};

/// The transistor with all effects, `npn_full_sh` in the reference results.
const FULL: &str = "
+ c10=9.074e-30 qp0=1.008e-13 ich=0 hfe=10.01 hfc=20.04 hjei=3.382 hjci=0.2 ibeis=1.328e-19
+ mbei=1.027 ireis=1.5e-14 mrei=2 ibeps=1.26e-19 mbep=1.042 ireps=1.8e-14 mrep=1.8 mcf=1
+ tbhrec=1e-10 ibcis=4.603e-17 mbci=1.15 ibcxs=0 mbcx=1 ibets=0.02035 abet=24 tunode=1 favl=18.96
+ qavl=5.092e-14 alfav=-0.0024 alqav=-0.0006284 rbi0=4.444 rbx=2.568 fgeo=0.7409 fdqr0=0 fcrbi=0
+ fqi=1 re=1.511 rcx=2.483 itss=0 msf=1 iscs=0 msc=1 tsf=0 rsu=0 csu=0 cjei0=8.869e-15 vdei=0.714
+ zei=0.2489 ajei=1.65 cjep0=2.178e-15 vdep=0.8501 zep=0.2632 ajep=1.6 cjci0=3.58e-15 vdci=0.8201
+ zci=0.2857 vptci=1.79 cjcx0=6.299e-15 vdcx=0.8201 zcx=0.2863 vptcx=1.977 fbcpar=0.3 fbepar=1
+ cjs0=2.6e-14 vds=0.9997 zs=0.4295 vpts=100 t0=2.089e-13 dt0h=8e-14 tbvl=8.25e-14 tef0=3.271e-13
+ gtfe=3.548 thcs=5.001e-12 ahc=0.05 fthc=0.7 rci0=9.523 vlim=0.6999 vces=0.01 vpt=2 tr=0
+ cbepar=2.609e-14 cbcpar=1.64512e-14 alqf=0.166667 alit=0.333333 flnqs=0 kf=0 af=2 cfbe=-1 latb=0
+ latl=0 vgb=0.91 alt0=0.004 kt0=6.588e-5 zetaci=0.58 alvs=0.001 alces=-0.2286 zetarbi=0.3002
+ zetarbx=0.06011 zetarcx=-0.02768 zetare=-0.9605 zetacx=0 vge=1.17 vgc=1.17 vgs=1.17
+ f1vg=-0.000102377 f2vg=0.00043215 zetact=5 zetabet=4.892 alb=0 flsh=1 rth=1113.4 cth=6.841e-12
+ zetarth=0 alrth=0.002 flcomp=2.3 tnom=26.85 acbar=1.5 flcono=0 icbar=0.01 vcbar=0.04
+ zetavgbe=0.7 hf0=40 ahjei=3 rhjei=2 delck=2 zetahjei=-0.5";

/// The one with strong avalanche and without outer parts, `npn_1D_breakdown`.
const BREAKDOWN: &str = "
+ c10=9.074e-30 qp0=1.008e-13 ich=0 hfe=10.01 hfc=20.04 hjei=3.382 hjci=0.2 ibeis=1.328e-19
+ mbei=1.027 ireis=1.5e-14 mrei=2 ibeps=0 mbep=1 ireps=0 mrep=2 mcf=1 tbhrec=1e-10 ibcis=4.603e-17
+ mbci=1.15 ibcxs=0 mbcx=1 ibets=0 abet=40 tunode=1 favl=18.96 qavl=5.092e-14 kavl=0.8
+ alfav=-0.0024 alqav=-0.0006284 alkav=0.001 rbi0=0 rbx=0 fgeo=0.6557 fdqr0=0 fcrbi=0 fqi=1 re=0
+ rcx=0 itss=0 msf=1 iscs=0 msc=1 tsf=0 rsu=0 csu=0 cjei0=8.869e-15 vdei=0.714 zei=0.2489
+ ajei=1.65 cjep0=1e-20 vdep=0.9 zep=0.5 ajep=2.5 cjci0=3.58e-15 vdci=0.8201 zci=0.2857 vptci=1.79
+ cjcx0=1e-20 vdcx=0.7 zcx=0.4 vptcx=100 fbcpar=0 fbepar=1 cjs0=0 vds=0.6 zs=0.5 vpts=100
+ t0=2.089e-13 dt0h=8e-14 tbvl=8.25e-14 tef0=3.271e-13 gtfe=3.548 thcs=5.001e-12 ahc=0.05 fthc=0.7
+ rci0=9.523 vlim=0.6999 vces=0.01 vpt=2 tr=0 cbepar=0 cbcpar=0 alqf=0.166667 alit=0.333333
+ flnqs=0 kf=0 af=2 cfbe=-1 latb=0 latl=0 vgb=0.91 alt0=0.004 kt0=6.588e-5 zetaci=0.58 alvs=0.001
+ alces=-0.2286 zetarbi=0 zetarbx=0 zetarcx=0 zetare=0 zetacx=1 vge=1.17 vgc=1.17 vgs=1.17
+ f1vg=-0.000102377 f2vg=0.00043215 zetact=5 zetabet=4.892 alb=0 flsh=0 rth=0 cth=0 zetarth=0
+ alrth=0 flcomp=2.3 tnom=26.85 acbar=1.5 flcono=0 icbar=0.01 vcbar=0.04 zetavgbe=0.7 hf0=40
+ ahjei=3 rhjei=2 delck=2 zetahjei=-0.5";

const TIGHT: &str = ".options reltol=1e-9 abstol=1e-18 vntol=1e-12";

/// The outcome of the only analysis, and the codes of the messages.
fn run(deck: String) -> (AnalysisOutcome, Vec<&'static str>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/deck.cir");
    let (session, loaded) = Session::parse(path, deck, &[]);
    let session = session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics));
    let cancel = CancelToken::default();
    let mut points = session.run_all(&BatchSettings::new(&cancel)).unwrap();
    let outcome = points.remove(0).analyses.remove(0);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    (outcome, loaded.diagnostics.iter().map(|message| message.code).collect())
}

/// Real and imaginary part in the first row.
fn value(table: &Table, name: &str) -> [f64; 2] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    let column = &table.columns[found.unwrap_or_else(|| panic!("no `{name}`"))];
    [column[0], if table.info.complex { column[1] } else { 0.0 }]
}

fn operating_point<const N: usize>(deck: String, names: [&str; N]) -> [f64; N] {
    let (outcome, _) = run(deck);
    names.map(|name| value(&outcome.tables[0], name)[0])
}

#[track_caller]
fn close(found: f64, expected: f64, tolerance: f64) {
    let error = (found - expected).abs() / expected.abs();
    assert!(error < tolerance, "{found:e} instead of {expected:e}");
}

/// The transistor with the physical constants of the authors, which need a macro.
fn reference(card: &str, [collector, base]: [f64; 2], rest: &str) -> String {
    let file = PathBuf::from("../../ohmic-hicum/model/hicum_l2.va");
    format!(
        "reference\n.hdl \"{}\" define=HICUM_REFERENCE\nn1 c b 0 0 m\n\
         .model m hicum2__built_in{card}\nvc c 0 {collector} ac 0\nvb b 0 {base} ac 1\n\
         {TIGHT}\n{rest}\n.end\n",
        file.display()
    )
}

/// The values are from `npn/reference` of the tests that the authors published with
/// version 2.4.0, in the copy of ngspice 47.
#[test]
fn currents_are_those_of_the_authors() {
    for (card, volts, temperature, collector, base) in [
        (FULL, [1.0, 1.0], 27.0, 0.0543537608809763, 0.00252819042413927),
        (FULL, [0.5, 1.0], -50.0, 0.0268219609534767, 0.000289588737782711),
        (FULL, [1.5, 1.0], 150.0, 0.0281490142257762, 0.0289908299296425),
        // Far in the breakdown, where `kavl` limits the current.
        (BREAKDOWN, [6.0, 0.9], 27.0, 106.622274358302, -106.596281687349),
        (BREAKDOWN, [1.0, 1.05], 27.0, 0.214918499876352, 0.0318551121264826),
    ] {
        let deck = reference(card, volts, &format!(".temp {temperature}\n.op"));
        let [found_collector, found_base] = operating_point(deck, ["i(vc)", "i(vb)"]);
        close(-found_collector, collector, 2e-7);
        close(-found_base, base, 2e-7);
    }
}

#[test]
fn small_signals_and_noise_are_those_of_the_authors() {
    let frequency = 1584893192.47244;
    let (outcome, _) =
        run(reference(FULL, [1.0, 0.9], &format!(".ac lin 1 {frequency} {frequency}")));
    let omega = std::f64::consts::TAU * frequency;
    let [real, imaginary] = value(&outcome.tables[0], "i(vb)");
    close(-real, 0.0026486561407175, 1e-7);
    close(-imaginary / omega, 1.38296951128812e-13, 1e-7);
    let [real, imaginary] = value(&outcome.tables[0], "i(vc)");
    close(-real, 0.264628676188368, 1e-7);
    close(imaginary / omega, 2.90309077232751e-13, 1e-7);

    let noise = "h1 out 0 vc 1\n.temp 16.85\n.noise v(out) vb lin 1 1e9 1e9";
    let (outcome, _) = run(reference(FULL, [1.0, 0.9], noise));
    let density = value(&outcome.tables[0], "onoise_spectrum")[0];
    close(density * density, 1.09180119455098e-20, 1e-7);
}

/// A transistor of level 8 between sources, with the card after its name.
fn transistor(element: &str, kind: &str, [collector, base]: [f64; 2]) -> String {
    format!(
        "level 8\nq1 c b 0 0 {element}\n.model m {kind} level=8 version=2.40{FULL}\n\
         vc c 0 {collector}\nvb b 0 {base}\n{TIGHT}\n.op\n.save all @q1[tk] @q1[gmi] @q1[p]\n.end\n"
    )
}

/// The values are those of ngspice 47, whose physical constants differ in the seventh digit.
#[test]
fn a_transistor_of_level_8_is_this_model() {
    let deck = transistor("m", "npn", [1.0, 0.9]);
    let [collector, base, kelvin, power] =
        operating_point(deck, ["i(vc)", "i(vb)", "@q1[tk]", "@q1[p]"]);
    close(-collector, 1.74765624e-2, 2e-5);
    close(-base, 1.24721644e-4, 2e-5);
    close(power, -collector - 0.9 * base, 1e-9);
    // Only the inner transistor heats with `flsh=1`.
    assert!(kelvin > 315.0 && kelvin - 300.15 < power * 1113.4);
}

#[test]
fn a_pnp_transistor_is_a_mirrored_one() {
    let names = ["i(vc)", "i(vb)", "@q1[tk]"];
    let npn = operating_point(transistor("m", "npn", [1.0, 0.9]), names);
    let pnp = operating_point(transistor("m", "pnp", [-1.0, -0.9]), names);
    close(pnp[0], -npn[0], 1e-8);
    close(pnp[1], -npn[1], 1e-8);
    close(pnp[2], npn[2], 1e-8);
}

#[test]
fn parallel_transistors_share_the_current() {
    let one = operating_point(transistor("m", "npn", [1.0, 0.9]), ["i(vc)"])[0];
    let (outcome, codes) = run(transistor("m area=1.5 m=2", "npn", [1.0, 0.9]));
    close(value(&outcome.tables[0], "i(vc)")[0], 3.0 * one, 1e-8);
    assert_eq!(codes, ["W0601"]);
}

/// Without self-heating the fifth node only stays at 0, for several transistors, too.
#[test]
fn the_fifth_node_is_the_rise_of_the_temperature() {
    let deck = |card: &str| {
        format!(
            "node\nq1 c b 0 0 t m\nq2 c b 0 m\nq3 c b 0 0 t m\n.model m npn level=8{FULL}{card}\n\
             vc c 0 1\nvb b 0 0.8\n{TIGHT}\n.op\n.save all @q1[dtsh]\n.end\n"
        )
    };
    let [node, rise] = operating_point(deck(""), ["v(t)", "@q1[dtsh]"]);
    assert!(rise > 1.0);
    close(node, rise, 1e-9);
    assert_eq!(operating_point(deck("\n+ flsh=0"), ["v(t)"]), [0.0]);
}

/// The original divides zero by zero there, and ngspice finds no operating point.
#[test]
fn an_avalanche_needs_no_charge() {
    let current = |card: &str| {
        let deck = format!(
            "avalanche\nq1 c b 0 m\n.model m npn level=8 cjci0=3f favl=2 {card}\nvc c 0 2\nvb b 0 0.8\n\
             {TIGHT}\n.op\n.end\n"
        );
        operating_point(deck, ["i(vc)"])[0]
    };
    close(current("qavl=0"), current("qavl=1e-24"), 1e-6);
    // The equations that follow the temperature are others for the compiler.
    close(current("flsh=1 rth=1e-3"), current("qavl=0"), 1e-4);
}

/// The transit time of the emitter alone gives a delay, too.
#[test]
fn a_delay_needs_no_transit_time_of_the_base() {
    let current = |card: &str| {
        let deck = format!(
            "delay\nq1 c b 0 m\n.model m npn level=8 tef0=1p {card}\nvc c 0 2\nvb b 0 0.8\n\
             {TIGHT}\n.op\n.end\n"
        );
        operating_point(deck, ["i(vc)"])[0]
    };
    close(current("t0=0"), current("t0=1e-20"), 1e-6);
}

/// The charge of a node is not a voltage of that size, whose rounding would count
/// for more than the current of the base.
#[test]
fn a_steady_state_has_enough_digits() {
    let deck = "steady state\nvd d 0 2\nvg b 0 dc 0.8 sin(0.8 0.001 1e8)\nrd d c 1k\nq1 c b 0 m\n\
                .model m npn level=8 cjei0=9f cjci0=3f t0=0.2p qp0=0.1p rbx=5\n\
                .pss 1e8 20n c 256 5\n.end\n";
    let (outcome, _) = run(deck.to_owned());
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
}

#[test]
fn parameters_without_an_effect_give_warnings() {
    let deck = "warnings\nq1 c 0 0 m off\n.model m npn level=8 vbe_max=2 xyz=1 version=2.3 type=-1\n\
                vc c 0 1\n.op\n.end\n";
    let (_, codes) = run(deck.to_owned());
    assert_eq!(codes, ["W0601"; 5]);
    let (_, loaded) = Session::parse(PathBuf::from("deck.cir"), deck.to_owned(), &[]);
    let messages: Vec<_> = loaded.diagnostics.iter().map(|one| one.message.as_str()).collect();
    for name in ["off", "vbe_max", "xyz", "version", "type"] {
        assert!(messages.iter().any(|text| text.starts_with(&format!("`{name}` has no effect: "))));
    }
}
