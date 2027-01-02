//! `.losses` and `.ratings`: what formulas, data sheets and ngspice 47 say about circuits.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::cell::Cell;
use std::path::PathBuf;

use ohmic_base::{CancelToken, SimWarning};
use ohmic_results::{LOSSES, MemorySink, RATINGS, Run, Silent, Table};
use ohmic_session::{AfterStep, AnalysisOutcome, BatchSettings, Pauses, Session};

mod chips;

/// The outcome of every analysis.
fn outcomes(body: &str) -> Vec<AnalysisOutcome> {
    chips::run(&format!("test\n{body}\n.end\n"), &[])
}

/// The table that `.losses` or `.ratings` makes in the first analysis.
struct Found(AnalysisOutcome, &'static str);

fn losses(body: &str) -> Found {
    Found(outcomes(&format!("{body}\n.losses")).remove(0), LOSSES)
}

fn ratings(body: &str) -> Found {
    Found(outcomes(body).remove(0), RATINGS)
}

impl Found {
    fn get(&self, name: &str) -> f64 {
        let table = self.0.tables.iter().find(|table| table.info.analysis == self.1);
        let table = table.unwrap_or_else(|| panic!("no table: {:?}", self.0));
        let place = table.info.variables.iter().position(|variable| variable.name == name);
        table.columns[place.unwrap_or_else(|| panic!("no `{name}`"))][0]
    }

    fn has(&self, name: &str) -> bool {
        let table = self.0.tables.iter().find(|table| table.info.analysis == self.1).unwrap();
        table.info.variables.iter().any(|variable| variable.name == name)
    }

    #[track_caller]
    fn near(&self, name: &str, expected: f64, tolerance: f64) {
        let found = self.get(name);
        let error = (found / expected - 1.0).abs();
        assert!(error < tolerance, "`{name}` is {found}, not {expected}: {error:.1e}");
    }

    /// Whether the sources give what is lost and stored, up to a share of it.
    #[track_caller]
    fn balances(&self, tolerance: f64) {
        let [given, lost, stored, missing] =
            ["given", "lost", "stored", "missing"].map(|part| self.get(&format!("energy_{part}")));
        assert!((given - lost - stored - missing).abs() <= 1e-9 * given.abs());
        assert!(missing.abs() < tolerance * given.abs(), "{missing} of {given} is missing");
    }

    fn warnings(&self) -> String {
        self.0.warnings.iter().map(SimWarning::to_string).collect::<Vec<_>>().join("\n")
    }
}

/// 10 V for 1 ms, with edges of 10 us, at 50 ohm: 2 W times the time and a third of both edges.
#[test]
fn a_pulse_heats_a_resistor_by_its_square() {
    let circuit = "v1 a 0 pulse(0 10 1m 10u 10u 1m)\nr1 a 0 50\n.tran 10u 4m";
    let found = losses(circuit);
    let energy = 2.0 * (1e-3 + 20e-6 / 3.0);
    found.near("energy(r1)", energy, 1e-12);
    found.near("loss(r1)", energy / 4e-3, 1e-12);
    found.near("peak(r1)", 2.0, 1e-12);
    found.near("peaktime(r1)", 1.01e-3, 1e-12);
    found.near("energy(v1)", energy, 1e-12);
    found.near("given(v1)", energy / 4e-3, 1e-12);
    found.balances(1e-12);

    // A window that begins and ends between two points. On the edge the power is a square.
    let found =
        Found(outcomes(&format!("{circuit}\n.losses from=1.004m to=1.5m")).remove(0), LOSSES);
    let energy = 2.0 * (10e-6 * (1.0 - 0.4_f64.powi(3)) / 3.0 + 0.49e-3);
    found.near("energy(r1)", energy, 1e-9);
    found.near("from", 1.004e-3, 1e-12);
    found.near("to", 1.5e-3, 1e-12);
    found.near("loss(r1)", energy / 0.496e-3, 1e-9);
}

/// A square wave charges the capacitor of a snubber and discharges it again: each time the
/// resistor takes half of `C V^2`, whatever its resistance.
#[test]
fn a_snubber_loses_what_its_capacitor_holds() {
    for ohms in [5, 10] {
        let found = losses(&format!(
            "v1 a 0 pulse(0 48 0.1u 1p 1p 4.999999u 10u)\nr1 a b {ohms}\nc1 b 0 10n\n.tran 5n 100u"
        ));
        found.near("loss(r1)", 10e-9 * 48.0 * 48.0 * 100e3, 2e-3);
        found.near("peak(r1)", 48.0 * 48.0 / f64::from(ohms), 1e-3);
        assert!(found.get("loss(c1)").abs() < 1e-12);
        assert!(found.get("energy_stored").abs() < 1e-3 * found.get("energy_lost"));
        found.balances(2e-3);
    }
}

/// 12 V with a ripple of 1 V become 5 V for 1 A. The transistor takes the difference.
#[test]
fn a_linear_regulator_loses_the_difference_of_its_voltages() {
    let circuit = "vin in 0 sin(12 1 1k)\nq1 in b out qp\ne1 b 0 ref out 100k\nvref ref 0 5
c1 out 0 1u\nrl out 0 5\n.model qp npn(is=1p bf=100)";
    let found = losses(&format!("{circuit}\n.tran 5u 2m"));
    // The collector has the current of the load but for the base, which heats by its own voltage.
    let base = 1.0 / 101.0;
    let expected = 7.0 * (1.0 - base);
    let (loss, from_base) = (found.get("loss(q1)"), base * 0.75);
    assert!((loss - expected - from_base).abs() < 0.01, "{loss}");
    found.near("loss(rl)", 5.0, 1e-3);
    found.near("peak(q1)", 8.0 * (1.0 - base) + from_base, 2e-3);
    found.near("peaktime(q1)", 0.25e-3, 0.03);
    found.balances(1e-6);
    // The same at rest, where the power of the sources is that of the devices.
    let found = losses(&format!("{circuit}\n.op"));
    assert!((found.get("loss(q1)") - expected - from_base).abs() < 0.01);
    let [given, missing] = ["power_given", "power_missing"].map(|name| found.get(name));
    assert!(missing.abs() < 1e-6 * given, "{missing} of {given}");
}

/// Two switches with diodes feed an inductor that carries 2 A. They lose by their resistance, by
/// their diodes in the dead time, and at each edge that is hard the charge of the switching node.
#[test]
fn a_half_bridge_loses_by_conduction_and_by_switching() {
    let circuit = |farads: &str| {
        format!(
            "vin in 0 48\nvh h 0 pulse(0 5 100n 1n 1n 4.798u 10u)\nvl l 0 pulse(0 5 5.1u 1n 1n 4.798u 10u)
sh in sw h 0 ideal\nsl sw 0 l 0 ideal\ndh sw in fast\ndl 0 sw fast\nl1 sw out 100u ic=2
vout out 0 24\ncs sw 0 {farads}\n.model ideal sw(vt=2.5 vh=0 ron=0.1 roff=100meg)
.model fast d(is=1e-9 rs=1m)\n.tran 5n 100u uic\n.losses from=50u to=100u"
        )
    };
    let run = |farads: &str| Found(outcomes(&circuit(farads)).remove(0), LOSSES);
    let small = run("1p");
    let [switches, all] = [["sh", "sl"].as_slice(), &["sh", "sl", "dh", "dl"]]
        .map(|names| names.iter().map(|name| small.get(&format!("loss({name})"))).sum::<f64>());
    // The mean of the squared current of the inductor, from the current that is measured here.
    let column = |name| chips::column(&small.0, name);
    let (time, current) = (column("time"), column("i(l1)"));
    let (mut square, mut both_off) = (0.0, 0.0);
    for at in 1..time.len() {
        let step = time[at] - time[at - 1];
        let middle = 0.5 * (time[at] + time[at - 1]);
        if middle > 50e-6 {
            let phase = (middle % 10e-6) * 1e6;
            let is_on = (0.1..4.9).contains(&phase) || (5.1..9.9).contains(&phase);
            let amperes = 0.5 * (current[at] + current[at - 1]);
            *(if is_on { &mut square } else { &mut both_off }) += step * amperes * amperes;
        }
    }
    assert!((switches / (0.1 * square / 50e-6) - 1.0).abs() < 0.02, "{switches}");
    assert!(both_off > 0.0 && all > switches);
    small.balances(1e-3);

    // Every period charges the node from the supply once while the current flows out of it.
    let large = run("2n");
    let more = large.get("energy_lost") - small.get("energy_lost");
    let charge = 5.0 * 0.5 * 2e-9 * 48.0 * 48.0;
    assert!((more / charge - 1.0).abs() < 0.1, "{more}, {charge}");
    large.balances(5e-3);
}

/// With charges in all devices, what is stored comes back after whole periods.
#[test]
fn stored_energy_is_no_loss() {
    for (card, device) in [
        (
            "m1 d g 0 mp\n.model mp vdmos(vto=3 kp=10 rd=20m rs=5m rb=10m rg=2 cgs=1n cgdmax=1n cgdmin=50p cjo=1n tt=20n is=1p)",
            "m1",
        ),
        (
            "q1 d g 0 mp\n.model mp npn(is=1e-14 bf=80 rb=2 rc=0.1 re=0.01 cje=100p cjc=50p tf=1n tr=20n)",
            "q1",
        ),
        (
            "m1 d g 0 0 mp w=1m l=1u\n.model mp nmos(level=8 version=3.3.0 vth0=1 tox=20n cgso=1n cgdo=1n cj=1m)",
            "m1",
        ),
    ] {
        let found = Found(
            outcomes(&format!(
                "vdd p 0 20\nr1 p d 10\nvg in 0 pulse(0 8 0.1u 20n 20n 0.96u 2u)\nrg in g 20\n{card}
.tran 1n 20u\n.losses from=16u to=20u\n.options reltol=1e-4"
            ))
            .remove(0),
            LOSSES,
        );
        let [lost, stored] = ["energy_lost", "energy_stored"].map(|name| found.get(name));
        assert!(stored.abs() < 2e-3 * lost, "{card}: {stored} of {lost}");
        assert!(found.get(&format!("loss({device})")) > 0.0, "{card}");
        found.balances(2e-3);
    }
}

/// In netlists for `LTspice` a source can have a resistance. It gives what leaves its terminals.
/// What measures a current for `.save` is no device.
#[test]
fn a_source_with_a_resistance_is_still_a_source() {
    let circuit =
        "v1 a 0 10 rser=1\nr1 a b 4\nq1 b b 0 qm\n.model qm npn(is=1e-14)\n.save i(r1) @q1[ic]
.options dialect=ltspice savecurrents\n.op\n.losses\n.ratings";
    let found = Found(outcomes(circuit).remove(0), LOSSES);
    assert!(!found.has("loss(v1)"));
    let (given, lost) = (found.get("given(v1)"), found.get("loss(r1)") + found.get("loss(q1)"));
    assert!((given / lost - 1.0).abs() < 1e-6 && given > 10.0, "{given}, {lost}");
    assert!(!ratings(circuit).has("use(v1)"));
}

#[test]
fn subcircuits_have_the_sum_of_their_devices() {
    let found = losses(
        "v1 a 0 10\nx1 a b stage\nx2 b 0 stage\n.subckt stage p n\nr1 p m 1\nxi m n part\n.ends
.subckt part p n\nr1 p n 2\nr2 p n 2\n.ends\n.op",
    );
    // 10 V at 4 ohm in all, of which a stage has 2.
    found.near("loss(x1)", 12.5, 1e-9);
    found.near("loss(x1.xi)", 6.25, 1e-9);
    found.near("loss(x1.xi.r2)", 3.125, 1e-9);
    found.near("loss(x2.r1)", 6.25, 1e-9);
    found.near("given(v1)", 25.0, 1e-9);
    found.near("power_lost", 25.0, 1e-9);
}

/// The thermal network of a transistor carries heat and has no power of its own.
#[test]
fn a_thermal_network_is_no_load() {
    let found = losses(
        "vdd p 0 10\nr1 p d 1\nvg g 0 10\nm1 d g 0 tj tc mp thermal\nrs tc amb 5\ncs tc amb 1m\nva amb 0 25
.model mp vdmos(vto=3 kp=10 rd=20m rs=5m rthjc=1 cthj=1m)\n.tran 10u 1m",
    );
    for name in ["loss(rs)", "loss(cs)", "given(va)"] {
        assert!(!found.has(name), "{name}");
    }
    found.balances(1e-6);
    assert!(found.get("loss(m1)") > 1.0);
}

/// A thermal network that ends at a supply takes the circuit out of the sums, which is said.
#[test]
fn a_thermal_network_at_a_supply_is_named() {
    let circuit = |ambient: &str| {
        losses(&format!(
            "vdd p 0 10\nr1 p d 1\nvg g 0 10\nm1 d g 0 tj tc mp thermal\nrs tc {ambient} 5\nva amb 0 25
s1 p 0 tj 0 sm\n.model sm sw(vt=100 ron=1)\n.model mp vdmos(vto=3 kp=10 rthjc=1 cthj=1m)\n.tran 10u 1m"
        ))
    };
    let found = circuit("p");
    assert!(
        found.warnings().contains("connect `d` with a thermal network"),
        "{}",
        found.warnings()
    );
    assert_eq!(circuit("amb").warnings(), "");
}

/// A resistor in Verilog-A with a capacitor beside it: only the resistor gets warm.
#[test]
fn models_in_verilog_count_with_their_currents() {
    let model = "`include \"disciplines.vams\"\nmodule rc(p, n); inout p, n; electrical p, n;
analog begin I(p, n) <+ V(p, n) / 100; I(p, n) <+ ddt(1n * V(p, n)); end endmodule
module lr(p, n); inout p, n; electrical p, n, m; branch (p, m) coil;
analog begin V(coil) <+ ddt(1u * I(coil)); V(m, n) <+ 50 * I(m, n); end endmodule\n";
    let deck = "test\n.hdl \"m.va\"\nv1 a 0 sin(0 10 1meg)\nn1 a 0 mrc\nn2 a 0 mlr\n.model mrc rc\n.model mlr lr\n.tran 1n 10u 0 1n
.losses from=5u to=10u\n.end\n";
    let found = Found(chips::run(deck, &[("m.va", model)]).remove(0), LOSSES);
    found.near("loss(n1)", 0.5, 1e-3);
    let reactance = std::f64::consts::TAU;
    found.near("loss(n2)", 50.0 * 50.0 / (2500.0 + reactance * reactance), 2e-3);
    assert!(found.get("energy_stored").abs() < 1e-3 * found.get("energy_lost"));
    found.balances(1e-3);
}

/// The converter of the examples: 12 V to 3.3 V with an efficiency that the sum explains.
#[test]
fn the_energy_of_a_buck_converter_balances() {
    let deck = include_str!("../../../examples/buck_fast.cir");
    let model = include_str!("../../../examples/buck_fast.vams");
    let deck = chips::faulty(deck, ".tran 1u 4m", ".tran 1u 2m\n.losses from=1.8m to=2m");
    let found = Found(chips::run(&deck, &[("buck_fast.vams", model)]).remove(0), LOSSES);
    found.near("loss(bload)", 3.3 * 0.5, 0.01);
    // The resistance of the winding with half an ampere and a ripple of 0.5 A from top to bottom.
    let ripple: f64 = 3.3 * 7.25e-6 / 47e-6;
    found.near("loss(rdcr)", 0.08 * (0.25 + ripple * ripple / 12.0), 0.03);
    found.balances(2e-3);
}

/// Lines and digital devices have no power of their own, and the balance says what it lacks.
#[test]
fn elements_without_a_known_power_are_named() {
    let found = losses("v1 a 0 1\nr1 a b 50\nt1 b 0 c 0 z0=50 td=1n\nr2 c 0 50\n.tran 0.1n 10n");
    assert!(found.warnings().contains("`t1`"), "{}", found.warnings());
}

#[test]
fn a_window_outside_the_analysis_has_no_losses() {
    let circuit = "v1 a 0 1\nr1 a 0 1\n.tran 1u 10u\n.losses from=20u";
    let found = Found(outcomes(circuit).remove(0), LOSSES);
    assert_eq!(found.0.tables.len(), 1);
    assert!(found.warnings().contains("no step is within"), "{}", found.warnings());
    let found = Found(outcomes(&circuit.replace("from=20u", "to=20u")).remove(0), LOSSES);
    found.near("energy(r1)", 10e-6, 1e-9);
    assert!(found.warnings().contains("after the end"), "{}", found.warnings());
}

/// With `uic` the charges begin at given voltages and the currents are those of the first step.
#[test]
fn an_analysis_from_given_voltages_balances() {
    let found = losses("r1 a 0 1k\nc1 a 0 1u ic=10\n.tran 1u 10m uic");
    found.near("energy(r1)", 50e-6, 2e-3);
    found.near("energy_stored", -50e-6, 2e-3);
    found.near("peak(r1)", 0.1, 5e-3);
}

/// The unasked results are the same to the last bit.
#[test]
fn the_tables_change_no_result() {
    let circuit = "v1 a 0 sin(0 5 1meg)\nl1 a b 1u\nd1 b c dm\nc1 c 0 1n\nr1 c 0 1k
.model dm d(is=1e-14 cjo=5p tt=5n)\n.tran 10n 3u";
    let bits = |outcome: &AnalysisOutcome| -> Vec<u64> {
        outcome.tables[0].columns.iter().flatten().map(|value| value.to_bits()).collect()
    };
    let plain = outcomes(circuit).remove(0);
    let circuit = circuit.replace("tt=5n", "tt=5n bv_max=1");
    let asked = outcomes(&format!("{circuit}\n.losses\n.ratings")).remove(0);
    assert_eq!((plain.tables.len(), asked.tables.len()), (1, 3));
    assert!(bits(&plain) == bits(&asked));
}

/// A pause in between does not count twice and does not lose anything.
#[test]
fn losses_go_on_after_a_pause() {
    let text = "test\nv1 a 0 sin(0 5 1meg)\nl1 a b 1u\nr1 b 0 10\n.tran 10n 3u\n.losses\n.end\n";
    let run = |points: usize| -> Table {
        let (session, _) = Session::parse(PathBuf::from("a.cir"), text.to_owned(), &[]);
        let mut session = session.unwrap();
        let analysis = session.analyses()[0].clone();
        let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
        let mut run = Run { sink: &mut sink, observer: &mut Silent, cancel: &cancel };
        let count = Cell::new(0);
        let mut after_step = || {
            count.set(count.get() + 1);
            if count.get() == points { AfterStep::Pause } else { AfterStep::GoOn }
        };
        let mut pauses = Pauses { after_step: Some(&mut after_step), ..Pauses::default() };
        let mut paused = session.begin_transient(&analysis, &mut pauses, &mut run).unwrap();
        if let Some(paused) = paused.take() {
            session.resume_transient(&analysis, (paused, false), &mut pauses, &mut run).unwrap();
        }
        sink.into_tables().into_iter().find(|table| table.info.analysis == LOSSES).unwrap()
    };
    let (whole, paused) = (run(usize::MAX), run(50));
    for (name, (a, b)) in whole.info.variables.iter().zip(whole.columns.iter().zip(&paused.columns))
    {
        assert!((a[0] - b[0]).abs() <= 1e-12 * a[0].abs(), "{name:?}: {} {}", a[0], b[0]);
    }
}

/// `.meas` reads both tables, and says which statement is missing.
#[test]
fn measurements_read_the_tables() {
    let circuit = "v1 a 0 10\nr1 a 0 50 bv_max=20\n.op\n.losses\n.ratings derate=0.4
.meas losses heat find loss(r1)\n.meas ratings use find use(r1)\n.meas ratings bad find failed";
    let found = outcomes(circuit).remove(0);
    let values: Vec<_> = found.measurements.iter().map(|it| it.value.clone()).collect();
    assert_eq!(values, [Ok(2.0), Ok(50.0), Ok(1.0)]);

    let complaint = |text: &str| {
        let text = format!("test\nv1 a 0 1\nr1 a 0 1\n{text}\n.end\n");
        let (session, loaded) = Session::parse("a.cir".into(), text, &[]);
        let checked = session.map(|session| session.check_measures()).unwrap_or_default();
        loaded
            .diagnostics
            .iter()
            .chain(&checked)
            .map(|it| it.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let found = complaint(".op\n.meas losses heat find loss(r1)");
    assert!(found.contains("needs `.losses`"), "{found}");
    let found = complaint(".ac dec 1 1 10\n.losses\n.ratings");
    assert!(found.contains("`.losses` has no effect"), "{found}");
    assert!(found.contains("`.ratings` has no effect"), "{found}");
    for (text, expected) in [
        (".op\n.losses 1m", ".losses"),
        (".op\n.losses from=2m to=1m", "later"),
        (".op\n.losses\n.losses", "twice"),
        (".op\n.ratings derate=80%", "0.8 for 80 %"),
        (".op\n.ratings derate=80", "0.8 for 80 %"),
        (".op\n.ratings all", ".ratings"),
        (".op\n.soa none dc 1,1 2,1", "no model"),
        (".op\n.model rm r(r=1)\n.soa rm dc 1,1 2,1", "`.soa` is for"),
        (".op\n.model dm d\n.ratings\n.soa dm dc 1,1 2", ".soa"),
        (".op\n.model dm d\n.ratings\n.soa dm dc 2,1 1,1", "rise"),
        (".op\n.model dm d\n.ratings\n.soa dm 1m 1,1 2,1", "`dc` is missing"),
        (".op\n.model dm d\n.soa dm dc 1,1 2,1", "counts only with"),
    ] {
        let found = complaint(text);
        assert!(found.contains(expected), "{text}: {found}");
    }
}

/// The transistor of table 1 in the report SLVA673A of Texas Instruments, at 60 V: 30 A for 1 ms,
/// 6 A for 10 ms and 1 A for ever, and 9.46 A for 5.2 ms by equation 18.
const HOT_SWAP: &str = ".model mp vdmos(vto=3 kp=100 ksubthres=1m)
.soa mp dc 1,60 100,0.6\n.soa mp 10m 1,360 100,3.6\n.soa mp 1m 1,1800 100,18";

#[test]
fn pulses_are_judged_by_their_length() {
    let pulse = |amperes: f64, length: &str| {
        ratings(&format!(
            "vd d 0 60\nig 0 g pulse(0 {amperes} 1m 1u 1u {length} 100m)\nrg g 0 1k\nb1 e 0 v=3+sqrt(max(2*v(g)/1k/100,1e-12))
m1 d e 0 mp\n{HOT_SWAP}\n.tran 10u 30m\n.ratings"
        ))
    };
    let found = pulse(9.46, "5.2m");
    found.near("use(m1,pulse)", 100.0, 0.01);
    found.near("value(m1,pulse)", 9.46, 0.01);
    pulse(3.0, "9.9m").near("use(m1,pulse)", 50.0, 0.02);
    pulse(15.0, "0.99m").near("use(m1,pulse)", 50.0, 0.01);
    pulse(3.0, "20m").near("use(m1,pulse)", 300.0, 0.02);
    // Within the curve for a steady state there is no pulse, but 60 V of 100 V.
    let found = pulse(0.5, "5m");
    found.near("use(m1,soa)", 60.0, 1e-3);
    assert!(!found.has("use(m1,pulse)"));
}

#[test]
fn a_sweep_and_an_operating_point_are_judged_as_lasting() {
    let circuit = "vd d 0 5\nr1 d a 1\nd1 a 0 dm\n.model dm d(is=1e-12 id_max=8)
.soa dm dc 0.5,8 1,4\n.soa dm 1m 0.5,80 1,40";
    let found = ratings(&format!("{circuit}\n.op\n.ratings"));
    assert!(!found.has("when(d1,soa)"));
    let amperes = found.get("value(d1,soa)");
    let volts = 5.0 - amperes;
    found.near("limit(d1,soa)", 8.0 * (0.5 / volts), 1e-6);
    found.near("use(d1,id_max)", 100.0 * amperes / 8.0, 1e-6);
    let swept = ratings(&format!("{circuit}\n.dc vd 0 10 1\n.ratings derate=0.5"));
    swept.near("when(d1,soa)", 10.0, 1e-12);
    assert!(!swept.has("use(d1,pulse)"));
    swept.near("allowed", 50.0, 1e-12);
    assert!(swept.get("failed") == 1.0);
}

/// 10 A from the source to the drain of two transistors, through their body diodes, or through
/// their channels if the gate is on.
#[test]
fn the_body_diode_of_a_power_mosfet_counts_as_drain_current() {
    let circuit = |gate: u32, ratings: &str| {
        format!(
            "i1 0 s 10\nvg g s {gate}\nm1 0 g s mm m=2\n.soa mm dc 1,4 40,4\n.op\n.ratings
.model mm vdmos(nchan vto=3 kp=10 rb=10m is=1e-12 bv=60 {ratings})"
        )
    };
    for gate in [0, 20] {
        let found = ratings(&circuit(gate, "id_max=20"));
        found.near("use(m1,id_max)", 25.0, 1e-6);
        found.near("use(m1,soa)", 125.0, 1e-6);
        // `idr_max` is for this direction, and `id_max` then for the other one.
        let found = ratings(&circuit(gate, "id_max=1 idr_max=50"));
        found.near("use(m1,idr_max)", 10.0, 1e-6);
        assert!(found.get("use(m1,id_max)") == 0.0);
    }
    let forward = circuit(20, "id_max=20 idr_max=1").replace("i1 0 s", "i1 s 0");
    let found = ratings(&forward);
    found.near("use(m1,id_max)", 25.0, 1e-6);
    assert!(found.get("use(m1,idr_max)") == 0.0);
}

/// Without ratings a device is not called safe.
#[test]
fn devices_without_ratings_are_not_checked() {
    let found =
        ratings("v1 a 0 1\nr1 a b 1 bv_max=2\nr2 b 0 1\nd1 0 b dm\n.model dm d\n.op\n.ratings");
    assert!(found.get("use(r2)").is_nan() && found.get("use(d1)").is_nan());
    found.near("use(r1)", 25.0, 1e-9);
    let counts = ["checked", "failed", "unchecked"].map(|name| found.get(name));
    assert_eq!(counts, [1.0, 0.0, 2.0]);
    assert!(!found.has("use(v1)"));
    let none = ratings("v1 a 0 1\nr1 a 0 1\n.op\n.ratings");
    assert!(none.get("worst").is_nan());
}

/// A batch of operating points has the tables too.
#[test]
fn every_point_of_a_batch_has_its_tables() {
    let text = "test\n.param r=1\nv1 a 0 1\nr1 a 0 {r} bv_max=4\n.op\n.losses\n.ratings\n.end\n";
    let (session, _) = Session::parse("a.cir".into(), text.to_owned(), &[]);
    let cancel = CancelToken::default();
    let points = session.unwrap().run_all(&BatchSettings::new(&cancel)).unwrap();
    let tables = &points[0].analyses[0].tables;
    let names: Vec<_> = tables.iter().map(|table| table.info.analysis).collect();
    assert_eq!(names, ["op", LOSSES, RATINGS]);
}

/// Most of the power of a transistor that conducts is in its leads, and `pd_max` counts it: 10 A
/// through 30 mohm and a channel of 1 / (20 * 7) ohm. ngspice 47 has the same for the diode.
#[test]
fn the_power_of_the_leads_counts() {
    let circuit =
        "i1 0 d 10\nvg g 0 10\nm1 d g 0 mp\n.model mp vdmos(vto=3 kp=20 rd=20m rs=10m pd_max=10)
i2 0 a 1\nd1 a 0 dm\n.model dm d(is=1e-9 n=1.5 rs=0.1 pd_max=1)\n
i3 0 s 5\nm2 0 s s mn m=2\n.model mn vdmos(vto=3 kp=10 rb=30m is=1p pd_max=10)
v4 e 0 10\nm3 f 0 e mq\nr3 f 0 1\n.model mq vdmos pchan(vto=-3 kp=10 rd=20m rs=5m pd_max=10)\n.op\n.losses\n.ratings";
    let rated = ratings(circuit);
    let lost = Found(outcomes(circuit).remove(0), LOSSES);
    // The current of `m2` flows through its body diode, which has a resistance, too.
    for (device, copies) in [("m1", 1.0), ("d1", 1.0), ("m2", 2.0), ("m3", 1.0)] {
        rated.near(
            &format!("value({device},pd_max)"),
            lost.get(&format!("loss({device})")) / copies,
            1e-4,
        );
    }
    assert!(lost.get("loss(m1)") > 3.5);
}
