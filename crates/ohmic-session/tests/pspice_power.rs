//! Circuits with the IGBT `Z` and the GaAs transistor `B` of `PSpice`. No `PSpice`
//! was at hand: the numbers come from papers, closed forms, or from two
//! analyses that must agree.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::TAU;

use ohmic_base::CancelToken;
use ohmic_results::{Table, interpolate};
use ohmic_session::{BatchSettings, Session};

/// Runs every analysis of a netlist in the dialect.
#[track_caller]
fn run(dialect: &str, text: &str) -> Vec<Table> {
    let text = format!("power\n.options dialect={dialect}\n{text}\n.end\n");
    let (session, loaded) = Session::parse("deck.cir".into(), text, &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let cancel = CancelToken::default();
    let mut points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    let mut tables = Vec::new();
    for analysis in points.remove(0).analyses {
        assert!(analysis.error.is_none(), "{:?}", analysis.error);
        tables.extend(analysis.tables);
    }
    tables
}

fn table<'a>(tables: &'a [Table], analysis: &str) -> &'a Table {
    let found = tables.iter().find(|table| table.info.analysis == analysis);
    found.unwrap_or_else(|| panic!("no table of `{analysis}`"))
}

fn column<'a>(table: &'a Table, name: &str) -> &'a [f64] {
    let found = table.info.variables.iter().position(|variable| variable.name == name);
    &table.columns[found.unwrap_or_else(|| panic!("no `{name}`"))]
}

fn value(table: &Table, name: &str, place: f64) -> f64 {
    interpolate(&table.columns[0], column(table, name), place).unwrap()
}

/// The largest value from `start` to `end`.
fn peak(table: &Table, name: &str, [start, end]: [f64; 2]) -> f64 {
    let places = table.columns[0].iter().zip(column(table, name));
    places
        .filter(|(place, _)| (start..=end).contains(*place))
        .fold(f64::NEG_INFINITY, |most, (_, value)| most.max(*value))
}

#[track_caller]
fn assert_close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance * expected.abs(),
        "{found:e} instead of {expected:e}"
    );
}

/// The circuit of figure 10 of Hefner and Diebolt, *An Experimentally Verified IGBT
/// Model Implemented in the Saber Circuit Simulator*, 1994.
fn published_circuit(gate: f64, model: &str) -> Table {
    let deck = format!(
        "VAA aa 0 300\nLL aa rl 80u\nRL rl a 30\nVGG gg 0 PULSE(0 20 1u 20n 20n 29u 100u)\n\
         RG gg g {gate}\nZ1 a g 0 m\n.model m NIGBT({model})\n.tran 50n 60u 0 50n"
    );
    run("pspice", &deck).remove(0)
}

/// The peaks of the anode voltage, read from the print to about 5 V.
#[test]
fn turn_off_is_near_the_published_curves() {
    for (gate, volts) in [(100.0, 402.0), (1e3, 392.0), (2e3, 372.0), (3e3, 352.0)] {
        let table = published_circuit(gate, "");
        assert_close(peak(&table, "v(a)", [31e-6, 60e-6]), volts, 0.03);
        // Before, the inductor has settled at (300 V - Von)/30 Ω.
        assert_close(value(&table, "i(ll)", 30e-6), 9.9, 0.01);
    }
}

/// Turns a transistor off at a constant voltage, and returns the time constant of
/// the current that is left.
fn tail(lifetime: f64, celsius: f64) -> f64 {
    let deck = format!(
        "VC c 0 200\nVG g 0 PULSE(0 7 1u 20n 20n 40u 1)\nZ1 c g 0 m\n\
         .model m NIGBT(tau={lifetime} jsne=0 bvf=9)\n.temp {celsius}\n.tran 20n 200u 0 20n"
    );
    let table = run("pspice", &deck).remove(0);
    let leak = value(&table, "i(vc)", 200e-6);
    let current = |time: f64| leak - value(&table, "i(vc)", time);
    let [first, second] = [42e-6 + lifetime, 42e-6 + 3.0 * lifetime];
    (second - first) / (current(first) / current(second)).ln()
}

/// Without injection into the emitter and without multiplication, which would feed
/// the base, the stored charge decays by recombination.
#[test]
fn the_tail_decays_with_the_lifetime() {
    for lifetime in [0.3e-6, 2e-6, 7.1e-6] {
        assert_close(tail(lifetime, 27.0), lifetime, 1e-2);
    }
    // By the published law it is 1.54 times as long at 127 °C.
    assert_close(tail(2e-6, 127.0), 2e-6 * (400.15_f64 / 300.15).powf(1.5), 5e-3);
}

const HARD: &str = "VCC p 0 400
L1 p c 200u IC=20
D1 c p FWD
VG g 0 PULSE(0 15 1u 50n 50n 5u 10u)
RG g gg 10
Z1 c gg 0 GT
.model GT NIGBT(TAU=0.3u KP=5 VT=4.5 AREA=3e-5 AGD=1.5e-5)
.model FWD D(IS=1E-9 N=1.5 RS=10m CJO=200p TT=30n)
.tran 20n 30u 0 50n";

#[test]
fn a_clamped_inductive_load() {
    let table = run("pspice", HARD).remove(0);
    // The diode holds the collector a little above the supply.
    let highest = peak(&table, "v(c)", [0.0, 30e-6]);
    assert!((400.0..403.0).contains(&highest), "{highest}");
    // Three pulses of 5 us raise the current by 400 V / 200 uH each.
    let rise = value(&table, "i(l1)", 6e-6) - value(&table, "i(l1)", 1.2e-6);
    assert_close(rise, 400.0 / 200e-6 * 4.8e-6, 0.03);
    assert!(value(&table, "v(c)", 5.9e-6) < 5.0);
}

/// `LTspice` documents the same parameters and defaults.
#[test]
fn both_dialects_have_the_same_igbt() {
    let [first, second] = ["pspice", "ltspice"].map(|dialect| run(dialect, HARD).remove(0));
    assert_eq!(first.columns, second.columns);
}

/// A module as vendors write them: a subcircuit with the die, leads, a diode, and
/// parameters. The numbers of the die are those published for an IXGH40N60.
const MODULE: &str = ".subckt GT60 C G E PARAMS: SIZE=1
LC C 1 5n
LE 3 E 7n
RG G 4 3
LG 4 2 5n
Z1 1 2 3 GTDIE AREA={SIZE*37.5E-6} AGD={SIZE*18.75E-6}
D1 3 1 GTFWD
.model GTDIE NIGBT(TAU=287.56E-9 KP=50.034 AREA=37.500E-6 AGD=18.750E-6
+ VT=4.1822 KF=.36047 CGS=31.942E-9 COXD=53.188E-9 VTD=2.6570)
.model GTFWD D(IS=1E-9 N=1.5 RS=8m CJO=300p VJ=.7 M=.45 TT=30n BV=700)
.ends
";

#[test]
fn a_chopper_with_a_module() {
    let deck = format!(
        "{MODULE}VCC p 0 300\nVG g s PULSE(-5 15 0 100n 100n 9.9u 20u)\nRG g gg 15\n\
         X1 p gg s GT60\nD1 0 s FWD\nL1 s o 300u IC=6\nC1 o 0 10u IC=150\nR1 o 0 25\n\
         .model FWD D(IS=1E-9 N=1.5 RS=10m CJO=200p TT=30n)\n.tran 50n 1m 0.8m UIC"
    );
    let table = run("pspice", &deck).remove(0);
    let mean = table.columns[0]
        .windows(2)
        .zip(column(&table, "v(o)").windows(2))
        .map(|(time, volts)| (time[1] - time[0]) * (volts[0] + volts[1]) / 2.0)
        .sum::<f64>()
        / 0.2e-3;
    // Half the supply, with the drops and the delay of the turn-off.
    assert_close(mean, 150.0, 0.05);
}

/// Both switches carry the current in turn, and both freewheel.
#[test]
fn a_half_bridge_with_modules() {
    let deck = format!(
        "{MODULE}VP p 0 150\nVN n 0 -150\nVGH gh m PULSE(-8 15 2u 100n 100n 22u 50u)\n\
         VGL gl n PULSE(-8 15 27u 100n 100n 22u 50u)\nRGH gh h 10\nRGL gl l 10\n\
         XH p h m GT60\nXL m l n GT60\nL1 m o 150u\nR1 o 0 8\n.tran 50n 400u"
    );
    let table = run("pspice", &deck).remove(0);
    let last = [350e-6, 400e-6];
    let highest = peak(&table, "i(l1)", last);
    let at = |time| value(&table, "i(l1)", time);
    // Half a period later the current is the opposite.
    for time in [355e-6, 362e-6, 370e-6] {
        assert!((at(time) + at(time + 25e-6)).abs() < 0.02 * highest, "at {time}");
    }
    // 150 V on 150 uH and 8 ohm for half a period of 25 us.
    let expected = 150.0 / 8.0 * (25e-6 * 8.0 / 150e-6 / 2.0_f64).tanh();
    assert_close(highest, expected, 0.07);
    // Between supplies of 300 V no node sees much more, however stiff the diodes are.
    let inside = peak(&table, "v(xl.d1#internal)", [0.0, 400e-6]);
    assert!(inside < 400.0, "{inside} V");
}

/// What flows into the gate over whole periods comes back: the charge is a
/// function of the voltages.
#[test]
fn the_gate_charge_returns() {
    let deck = "VAA aa 0 100\nRL aa a 100\nVGG gg 0 PULSE(0 12 1u 1u 1u 20u 50u)\nRG gg g 100\n\
                Z1 a g 0 m\n.model m NIGBT(tau=1u)\n.tran 20n 251u 0 50n";
    let table = run("pspice", deck).remove(0);
    let (times, current) = (&table.columns[0], column(&table, "i(vgg)"));
    let charge = |from: f64, to: f64| -> f64 {
        let pairs = times.windows(2).zip(current.windows(2));
        pairs
            .filter(|(time, _)| time[0] >= from && time[1] <= to)
            .map(|(time, value)| (time[1] - time[0]) * (value[0] + value[1]) / 2.0)
            .sum()
    };
    let (once, whole) = (charge(200e-6, 220e-6).abs(), charge(151e-6, 251e-6).abs());
    assert!(once > 1e-8 && whole < 2e-3 * once, "{whole:e} is left of {once:e}");
}

/// A stage around `device`, seen by every analysis with one frequency.
fn all_analyses(device: &str, size: f64, frequency: f64) {
    let deck = format!(
        "{device}\n.ac lin 1 {frequency} {frequency}\n.noise v(d) VG lin 1 {frequency} {frequency}\n\
         .tran {step} {end} {start} {step}\n.pss {frequency} 0 d 200 5\n.hb {frequency} 16\n\
         .four {frequency} v(d)",
        step = 0.002 / frequency,
        end = 60.0 / frequency,
        start = 50.0 / frequency,
    );
    let tables = run("pspice", &deck);
    let gain = table(&tables, "ac");
    let place = gain.columns[0][0];
    // Complex columns hold pairs.
    let magnitude = |table: &Table| {
        let places = table.columns[0].as_chunks::<2>().0;
        let row = places.iter().position(|[f, _]| (f - frequency).abs() < 1e-6 * frequency);
        let [re, im] = column(table, "v(d)").as_chunks::<2>().0[row.unwrap()];
        re.hypot(im)
    };
    assert_close(place, frequency, 1e-9);
    // In the transient analysis, by the integral over ten periods.
    let time = table(&tables, "tran");
    let (mut cosine, mut sine) = (0.0, 0.0);
    for (times, volts) in time.columns[0].windows(2).zip(column(time, "v(d)").windows(2)) {
        let middle = TAU * frequency * (times[0] + times[1]) / 2.0;
        let area = (times[1] - times[0]) * (volts[0] + volts[1]) / 2.0;
        cosine += area * middle.cos();
        sine += area * middle.sin();
    }
    let transient = 2.0 * cosine.hypot(sine) * frequency / 10.0;
    let [shooting, balance] = ["pssfreq", "hb"].map(|name| magnitude(table(&tables, name)));
    assert_close(shooting, balance, 1e-4);
    assert_close(balance, transient, 1e-2);
    assert_close(magnitude(gain) * size, balance, 1e-4);
    let noise = column(table(&tables, "noise"), "onoise_spectrum")[0];
    assert!(noise > 1e-11 && noise < 1e-5, "{noise}");
}

#[test]
fn every_analysis_of_a_gaas_amplifier() {
    for card in [
        "LEVEL=1 TAU=3p",
        "LEVEL=2 TAU=3p",
        "LEVEL=3 GAMMA=0.02 DELTA=0.1",
        "LEVEL=4 LFGAM=0.02 HFGAM=0.03 TAUG=1n",
        "LEVEL=5 NG=1 TAU=3p",
    ] {
        let deck = format!(
            "VD vd 0 5\nVG in 0 DC -0.8 AC 1 SIN(-0.8 0.01 1G)\nB1 d in s GA 2\nRD vd d 40\n\
             RS s 0 5\nCL d 0 0.3p\n.model GA GASFET({card} VTO=-1.6 BETA=30m CGS=0.4p\n\
             + CGD=0.06p CDS=0.1p RD=1 RS=1 RG=2)"
        );
        all_analyses(&deck, 0.01, 1e9);
    }
}

#[test]
fn every_analysis_of_an_igbt_amplifier() {
    let deck = "VC vd 0 100\nVG in 0 DC 6 AC 1 SIN(6 0.01 100k)\nRG in g 10\nZ1 d g 0 m\nRD vd d 20\n\
                .model m NIGBT(tau=0.5u)";
    all_analyses(deck, 0.01, 1e5);
}

/// The vendor form of a GaAs transistor: bond wires around the die.
#[test]
fn a_packaged_gaas_transistor() {
    let deck = ".subckt FET 1 2 3\nLD 1 4 0.7n\nLG 2 5 0.6n\nLS 3 6 0.1n\nCDS 1 3 0.1p\n\
                B1 4 5 6 DIE\n.model DIE GASFET(LEVEL=3 VTO=-1.2 BETA=0.05 ALPHA=3 GAMMA=0.05\n\
                + DELTA=0.1 Q=1.8 CGS=0.5p CGD=0.05p VBI=0.8 IS=1E-14 RD=1 RS=1 RG=1 TAU=3p\n\
                + T_MEASURED=25)\n.ends\nVD d 0 3\nVG g 0 -0.5 AC 1\nX1 d g 0 FET\n\
                .ac dec 5 1G 10G";
    let tables = run("pspice", deck);
    // Six complex frequencies.
    assert_eq!(tables[0].columns[0].len(), 12);
}
