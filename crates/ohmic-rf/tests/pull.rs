//! Load-pull and source-pull against formulas, and against single runs of
//! harmonic balance with loads of resistors, coils and capacitors.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::f64::consts::TAU;

use num_complex::Complex64;
use ohmic_base::{CancelToken, SimError, SimResult, SimWarning};
use ohmic_device::{AnalysisSpec, Circuit, PullRequest, UnknownKind};
use ohmic_results::{MemorySink, Observer, Progress, Run, Table};
use ohmic_rf::balance::pull::{Goal, Optimum, Pulled, solve};

#[derive(Debug, Default)]
struct Notes {
    warnings: Vec<SimWarning>,
    shares: Vec<f64>,
}

impl Observer for Notes {
    fn warning(&mut self, warning: &SimWarning) {
        self.warnings.push(warning.clone());
    }

    fn progress(&mut self, progress: &Progress) {
        if let Progress::Fraction(share) = progress {
            self.shares.push(*share);
        }
    }
}

fn load(netlist: &str) -> (Circuit, AnalysisSpec) {
    let loaded = ohmic_circuit::load("test.cir".into(), netlist.to_owned(), &[]);
    assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
    let mut deck = loaded.deck.unwrap();
    (deck.circuit, deck.analyses.remove(0))
}

fn request(netlist: &str) -> (Circuit, PullRequest) {
    match load(netlist) {
        (circuit, AnalysisSpec::LoadPull(request)) => (circuit, request),
        (_, other) => panic!("{other:?}"),
    }
}

fn pull(netlist: &str) -> SimResult<(Pulled, Notes)> {
    let (circuit, request) = request(netlist);
    let (mut sink, mut notes) = (MemorySink::default(), Notes::default());
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut notes, cancel: &cancel };
    let found = solve(&circuit, &request, &mut run)?;
    Ok((found, notes))
}

/// The tables of the only analysis.
fn tables(netlist: &str) -> Vec<Table> {
    let (circuit, spec) = load(netlist);
    let mut sink = MemorySink::default();
    let cancel = CancelToken::default();
    let mut run = Run { sink: &mut sink, observer: &mut Notes::default(), cancel: &cancel };
    ohmic_rf::run(&circuit, &spec, &mut run).unwrap();
    sink.into_tables()
}

fn column(table: &Table, name: &str) -> Vec<f64> {
    let at = table.info.variables.iter().position(|variable| variable.name == name);
    table.columns[at.unwrap_or_else(|| panic!("no column {name}"))].clone()
}

fn impedance(reflection: Complex64) -> Complex64 {
    50.0 * (1.0 + reflection) / (1.0 - reflection)
}

fn reflection(impedance: Complex64) -> Complex64 {
    (impedance - 50.0) / (impedance + 50.0)
}

fn optimum(found: &Pulled, goal: Goal) -> &Optimum {
    found.optima.iter().find(|optimum| optimum.goal == goal).unwrap()
}

fn close(value: f64, expected: f64, tolerance: f64) {
    let error = (value - expected).abs();
    assert!(error <= tolerance * expected.abs(), "{value} is not {expected}");
}

/// A source of 10 mW in 50 ohms, the gain 4, and the output impedance
/// `20 + j 31.4` at 1 GHz, with a supply that a resistor loads.
const LINEAR: &str = "linear
V1 in 0 portnum 1 z0 50 pwr 10m freq 1g
R0 in 0 50
E1 s 0 in 0 4
Rs s a 20
Ls a out 5n
Vdd d 0 5
Rd d 0 50
Vl out 0 portnum 2 z0 50
";

/// The load gets `|E|^2 R / (2 |Z + Zs|^2)`, and the most at the conjugate.
#[test]
fn a_linear_source_has_its_optimum_at_the_conjugate_impedance() {
    let statement = ".loadpull Vl V1 polar 7 0 0.9 12 0 330 fund=1g harmonics=2 search=1e-4";
    let (found, notes) = pull(&format!("{LINEAR}{statement}")).unwrap();
    assert!(notes.warnings.is_empty(), "{:?}", notes.warnings);
    assert_eq!((found.size, found.points.len()), (1 + 6 * 12, 1 + 6 * 12));
    let inner = Complex64::new(20.0, TAU * 1e9 * 5e-9);
    // `pwr` is the peak power, as in ngspice: the port gives 5 mW on average.
    let available = 5e-3;
    close(found.available.unwrap(), available, 1e-9);
    // 1 V at the input and 4 V behind the impedance.
    for (_, reading) in &found.points {
        let load = impedance(reading.reflection);
        let expected = 0.5 * 16.0 * load.re / (load + inner).norm_sqr() * 2.0 * 50.0 * available;
        close(reading.figures.output, expected, 1e-7);
        close(reading.figures.input.unwrap(), available, 1e-7);
        close(reading.figures.supply.unwrap(), 0.5, 1e-7);
        close(reading.figures.currents[0], 0.1, 1e-7);
    }
    let best = optimum(&found, Goal::Output);
    assert!(!best.is_at_edge);
    assert!((best.reading.reflection - reflection(inner.conj())).norm() < 2e-3);
    let most = 16.0 * 2.0 * 50.0 * available / (8.0 * inner.re);
    close(best.reading.figures.output, most, 1e-5);
}

/// The tuner at the input keeps the power that the source can give, so that the
/// gain is that of the usual formula, and the best place is the conjugate of what
/// the input reflects.
#[test]
fn source_pull_keeps_the_available_power() {
    let deck = "input of 10 ohms and 2 nH
V1 in 0 portnum 1 z0 50 pwr 10m freq 1g
L1 in a 2n
R1 a 0 10
E1 s 0 a 0 4
Rs s out 50
Vl out 0 portnum 2 z0 50
.loadpull Vl V1 rect 7 -0.9 0.9 7 -0.9 0.9 fund=1g harmonics=2 pull=source search=1e-4";
    let (found, _) = pull(deck).unwrap();
    let input = reflection(Complex64::new(10.0, TAU * 1e9 * 2e-9));
    for (_, reading) in &found.points {
        let source = reading.reflection;
        assert!(source.norm() < 1.0);
        let expected = 5e-3 * (1.0 - source.norm_sqr()) * (1.0 - input.norm_sqr())
            / (1.0 - source * input).norm_sqr();
        close(reading.figures.input.unwrap(), expected, 1e-7);
    }
    // The efficiencies need a supply, and there is none.
    assert_eq!(found.optima.len(), 2);
    let best = optimum(&found, Goal::Output);
    assert!((best.reading.reflection - input.conj()).norm() < 2e-3);
    close(best.reading.figures.input.unwrap(), 5e-3, 1e-5);
}

/// The other port and the harmonics have reflections of their own.
#[test]
fn the_other_port_and_the_harmonics_have_fixed_reflections() {
    let deck = "currents of two harmonics into the load
V1 in 0 portnum 1 z0 50 pwr 10m freq 1g
R1 in 0 25
B1 0 out i=0.01*v(in)+0.004*v(in)*v(in)
Rout out 0 100
Vl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 1 0.5 0.5 1 90 90 fund=1g harmonics=4 search=0
+ other=(0.4,60) gamma2=(0.8,-30) gammah=(1,180)";
    let (circuit, request) = request(deck);
    assert_eq!(request.at_harmonics.len(), 1);
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Notes::default(), cancel: &cancel };
    let found = solve(&circuit, &request, &mut run).unwrap();
    let figures = &found.points[0].1.figures;
    let (source, input) = (Complex64::from_polar(0.4, 60f64.to_radians()), -1.0 / 3.0);
    let taken = 5e-3 * (1.0 - 0.16) * (1.0 - input * input) / (1.0 - source * input).norm_sqr();
    close(figures.input.unwrap(), taken, 1e-7);
    // The voltage at the 25 ohms and the current that it makes.
    let current = 0.01 * (2.0 * 25.0 * taken).sqrt();
    let load = impedance(Complex64::new(0.0, 0.5));
    let into = current * (100.0 / (100.0 + load)).norm();
    close(figures.output, 0.5 * into * into * load.re, 1e-7);
}

/// A transistor without knee that carries up to 0.2 A and 10 V with 5 V of supply,
/// and with all harmonics shorted.
fn class_a(statement: &str) -> String {
    format!(
        "class A
V1 in 0 portnum 1 z0 50 pwr 20m freq 1g
Rin in 0 50
Bd d 0 i=0.1*(1+v(in))+200*(max(v(d)-10,0)+min(v(d),0))
Lc vdd d 1m
Cb d out 1m
Vdd vdd 0 5
Vl out 0 portnum 2 z0 50
{statement}"
    )
}

/// S. C. Cripps, "A theory for the prediction of GaAs FET load-pull power
/// contours", 1983 IEEE MTT-S International Microwave Symposium Digest: with the
/// load line `R = Vmax / Imax` the power is the largest, and towards smaller
/// loads the current limits it, `I^2 R / 2`, towards larger ones the voltage,
/// `V^2 G / 2`. The contours are arcs of constant resistance and conductance.
#[test]
fn a_limited_amplifier_has_the_contours_of_cripps() {
    let deck = class_a(
        ".loadpull Vl V1 polar 7 0 0.9 12 0 330 fund=1g harmonics=20 points=512 gammah=(1,180)",
    );
    let (found, _) = pull(&deck).unwrap();
    assert!(found.failed.is_empty(), "{:?}", found.failed);
    let mut limited = [0, 0];
    for (_, reading) in &found.points {
        let load = impedance(reading.reflection);
        let by_current = 0.5 * 0.1 * 0.1 * load.re;
        let by_voltage = 0.5 * 5.0 * 5.0 * load.inv().re;
        let by_supply = by_voltage < by_current;
        limited[usize::from(by_supply)] += 1;
        let tolerance = if by_supply { 0.01 } else { 1e-4 };
        let expected = by_current.min(by_voltage);
        close(reading.figures.output, expected, tolerance);
        close(reading.figures.supply.unwrap(), 0.5, 1e-3);
    }
    assert!(limited.iter().all(|&count| count > 20), "{limited:?}");
    // Half the power of the supply, at 50 ohms.
    let best = optimum(&found, Goal::Efficiency);
    close(best.reading.figures.value(Goal::Efficiency).unwrap(), 0.5, 1e-3);
    assert!(best.reading.reflection.norm() < 5e-3, "{:?}", best.reading.reflection);
}

const BIPOLAR: &str = "bipolar amplifier
C1 in b 100p
Lb b bb 100n
Vbb bb 0 0.78
Vcc vcc 0 5
Lc vcc c 100n
C2 c out 100p
Q1 c b 0 qn
.model qn npn(is=5e-16 bf=120 vaf=60 rb=3 rc=1 re=0.3 cje=1.5p cjc=0.6p tf=8p itf=0.3
+ xtf=2 ikf=0.3 tr=1n)
V1 in 0 portnum 1 z0 50 pwr 20m freq 1g
";

/// A coil and a resistor reflect like the tuner at every harmonic.
#[test]
fn a_point_agrees_with_a_load_of_elements() {
    let harmonics: usize = 12;
    let load_at = |k: usize| Complex64::new(60.0, TAU * 1e9 * 3e-9 * k as f64);
    let coefficients: Vec<Complex64> = (1..=harmonics).map(|k| reflection(load_at(k))).collect();
    let fixed: String = (2..=harmonics)
        .map(|k| {
            let value = coefficients[k - 1];
            format!(" gamma{k}=({},{})", value.norm(), value.arg().to_degrees())
        })
        .collect();
    let point = coefficients[0];
    let deck = format!(
        "{BIPOLAR}Vl out 0 portnum 2 z0 50
.loadpull Vl V1 rect 3 {} 0.2 3 {} 0.4 fund=1g harmonics={harmonics} search=0{fixed}",
        point.re, point.im
    );
    let (found, _) = pull(&deck).unwrap();
    let (number, reading) = &found.points[0];
    assert_eq!(*number, 1);
    assert!((reading.reflection - point).norm() < 1e-12);

    let deck = format!("{BIPOLAR}Rl out x 60\nLl x 0 3n\n.hb 1g {harmonics}");
    let (circuit, spec) = load(&deck);
    let AnalysisSpec::HarmonicBalance(request) = spec else { panic!() };
    let (mut sink, cancel) = (MemorySink::default(), CancelToken::default());
    let mut run = Run { sink: &mut sink, observer: &mut Notes::default(), cancel: &cancel };
    let single = ohmic_rf::balance::solve(&circuit, &request, &mut run).unwrap();
    let amplitude = |name: &str, k: usize| {
        let unknowns = &circuit.topology.unknowns;
        single.spectrum.amplitudes[k][unknowns
            .iter()
            .position(|u| u.name == name && u.kind == UnknownKind::Current)
            .unwrap()]
    };
    let current = amplitude("ll", 1).norm();
    close(reading.figures.output, 0.5 * 60.0 * current * current, 1e-6);
    close(reading.figures.currents[1], -amplitude("vcc", 0).re, 1e-6);
}

/// The same bits with one thread and with several.
#[test]
fn the_number_of_threads_changes_nothing() {
    let deck = format!(
        "{BIPOLAR}Vl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 4 0 0.8 6 0 300 fund=1g harmonics=7 search=0.02"
    );
    let with = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| pull(&deck).unwrap())
    };
    let ((one, _), (four, notes)) = (with(1), with(4));
    assert_eq!(one, four);
    assert_eq!(one.points.len(), 1 + 3 * 6);
    // The progress goes on to the end without a step back.
    assert!(notes.shares.is_sorted(), "{:?}", notes.shares);
    assert_eq!(notes.shares.last(), Some(&1.0));
}

/// Two iterations are enough only where the amplifier does not reach its limits.
/// The other points are named, and the numbers of the rest stay.
#[test]
fn points_without_a_steady_state_are_left_out_and_named() {
    let deck =
        class_a(".loadpull Vl V1 polar 4 0 0.9 6 0 300 fund=1g harmonics=5 iterations=2 search=0");
    let (found, notes) = pull(&deck).unwrap();
    assert!(!found.failed.is_empty() && !found.points.is_empty(), "{}", found.failed.len());
    assert_eq!(found.failed.len() + found.points.len(), found.size);
    let named = notes.warnings.iter().find_map(|warning| match warning {
        SimWarning::LeftOut { points, others } => Some((points.clone(), *others)),
        _ => None,
    });
    let (names, others) = named.unwrap();
    assert_eq!(names.len() + others, found.failed.len());
    let first = found.failed[0];
    assert_eq!(names[0], format!("{:.4} at {:.2} deg", first.norm(), first.arg().to_degrees()));
    // The numbers have gaps where points are missing.
    let numbers: Vec<usize> = found.points.iter().map(|(number, _)| *number).collect();
    assert!(numbers.is_sorted());
    assert!(numbers.last() > Some(&numbers.len()));
}

#[test]
fn the_tables_hold_every_point_and_the_optima() {
    let statement = ".loadpull Vl V1 polar 3 0 0.8 4 0 270 fund=1g harmonics=2";
    let [points, best] = tables(&format!("{LINEAR}{statement}")).try_into().unwrap();
    assert_eq!((points.info.analysis, best.info.analysis), ("loadpull", "loadpullinfo"));
    let names: Vec<&str> = points.info.variables.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "point",
            "mag",
            "deg",
            "re",
            "im",
            "r",
            "x",
            "pout",
            "pout_dbm",
            "pin",
            "gain",
            "power_gain",
            "pdc",
            "efficiency",
            "pae",
            "idc_vdd",
            "error"
        ]
    );
    assert_eq!(column(&points, "point"), (1..=9).map(f64::from).collect::<Vec<_>>());
    for row in 0..9 {
        let at = |name| column(&points, name)[row];
        close(at("gain"), 10.0 * (at("pout") / 5e-3).log10(), 1e-6);
        close(at("pae"), 100.0 * (at("pout") - at("pin")) / at("pdc"), 1e-9);
        close(at("efficiency"), 100.0 * at("pout") / 0.5, 1e-6);
    }
    let single = |name| column(&best, name)[0];
    assert_eq!((single("points"), single("failed"), single("z0")), (9.0, 0.0, 50.0));
    close(single("pout_r"), 20.0, 0.02);
    close(single("pout_x"), -31.416, 0.02);
    close(single("pout_max"), 50e-3, 1e-4);
    assert_eq!(single("pout_edge"), 0.0);
}

/// The best impedance lies beyond the grid.
#[test]
fn an_optimum_at_the_end_of_the_grid_is_marked() {
    let statement = ".loadpull Vl polar 3 0 0.3 4 0 270 fund=1g harmonics=2";
    let (found, _) = pull(&format!("{LINEAR}{statement}")).unwrap();
    let best = optimum(&found, Goal::Output);
    assert!(best.is_at_edge);
    assert!((0.29..0.3 + 1e-9).contains(&best.reading.reflection.norm()));
    // Without a source there is no gain.
    assert_eq!((found.available, best.reading.figures.input), (None, None));
}

/// Along a circle of one magnitude and along a line of one phase, where the
/// directions of the search all lead away from the grid.
#[test]
fn the_search_follows_a_grid_without_width() {
    let inner = reflection(Complex64::new(20.0, TAU * 1e9 * 5e-9));
    let power = |place: Complex64| (1.0 - place.norm_sqr()) / (1.0 - inner * place).norm_sqr();
    let most = |places: &dyn Fn(f64) -> Complex64| {
        (0..=36_000).map(|at| power(places(f64::from(at) / 36_000.0))).fold(0.0, f64::max)
    };
    let circle = |share: f64| Complex64::from_polar(0.3, TAU * share);
    let line = |share: f64| Complex64::from_polar(0.9 * share, -(110f64.to_radians()));
    for (grid, expected) in
        [("1 0.3 0.3 7 0 300", most(&circle)), ("4 0 0.9 1 250 250", most(&line))]
    {
        let statement = format!(".loadpull Vl polar {grid} fund=1g harmonics=2");
        let (found, _) = pull(&format!("{LINEAR}{statement}")).unwrap();
        let best = optimum(&found, Goal::Output);
        assert!(best.is_at_edge);
        close(power(best.reading.reflection), expected, 1e-5);
    }
}

/// At a harmonic too, a source behind total reflection has no power to give.
#[test]
fn a_source_with_harmonics_loses_them_to_its_reflections() {
    let deck = "a square wave into the square of a voltage
V1 in 0 portnum 1 z0 50 pulse(-1 1 0 1p 1p 499p 1n)
R1 in 0 50
Vdd d 0 5
Bd d 0 i=1e-3*v(in)*v(in)
Vl out 0 portnum 2 z0 50
.loadpull Vl V1 polar 1 0 0 1 0 0 fund=1g harmonics=30 pull=source search=0";
    let supply = |more: &str| {
        let (found, _) = pull(&format!("{deck}{more}")).unwrap();
        found.points[0].1.figures.supply.unwrap()
    };
    // Half a volt, whose fundamental has the share `8 / pi^2` of the power.
    close(supply(""), 5.0 * 1e-3 * 0.25, 0.02);
    let share = 8.0 / (TAU / 2.0).powi(2);
    close(supply(" gammah=(1,0)"), 5.0 * 1e-3 * 0.25 * share, 1e-3);
}

/// The first harmonic of the source is the second of the request.
#[test]
fn rounding_is_no_signal() {
    let deck = format!("{LINEAR}.loadpull Vl V1 polar 1 0 0 1 0 0 fund=500meg harmonics=4");
    let error = pull(&deck).unwrap_err().to_string();
    assert!(error.contains("the source port has no signal"), "{error}");
}

/// Without losses all power reaches the load. At total reflection there is none,
/// and what rounding leaves on both sides has no gain.
#[test]
fn a_circuit_without_losses_has_no_gain() {
    let deck = "a capacitor
V1 in 0 portnum 1 z0 50 pwr 20m freq 1g
C1 in out 1p
Vl out 0 portnum 2 z0 75
.loadpull Vl V1 polar 3 0 1 4 0 270 fund=1g harmonics=2 gammah=(1,180)";
    let (found, _) = pull(deck).unwrap();
    let gain = optimum(&found, Goal::PowerGain).reading.figures.value(Goal::PowerGain);
    close(gain.unwrap(), 1.0, 1e-6);
    for (_, reading) in found.points.iter().filter(|(_, r)| r.reflection.norm() > 0.99) {
        assert_eq!((reading.figures.output, reading.figures.input), (0.0, Some(0.0)));
    }
}

#[test]
fn a_single_point_is_the_end_of_its_grid() {
    let deck = format!("{LINEAR}.loadpull Vl V1 polar 1 0 0 1 0 0 fund=1g harmonics=2");
    let (found, _) = pull(&deck).unwrap();
    assert!(found.optima.iter().all(|best| best.is_at_edge));
    assert_eq!(optimum(&found, Goal::Output).reading.reflection, Complex64::ZERO);
}

#[test]
fn an_open_end_has_an_infinite_impedance() {
    let statement = ".loadpull Vl V1 polar 2 0 1 4 0 270 fund=1g harmonics=2";
    let [points, _] = tables(&format!("{LINEAR}{statement}")).try_into().unwrap();
    let (r, x) = (column(&points, "r"), column(&points, "x"));
    assert_eq!((r[1], x[1]), (f64::INFINITY, 0.0));
    assert!(r[2..].iter().all(|&r| (0.0..1e-9).contains(&r)), "{r:?}");
}

#[test]
fn a_load_with_a_signal_and_a_source_without_one_are_refused() {
    let statement = "fund=1g harmonics=2";
    let swapped = format!("{LINEAR}.loadpull V1 Vl polar 1 0 0 1 0 0 {statement}");
    let error = pull(&swapped).unwrap_err().to_string();
    assert!(error.contains("`v1` has a signal of its own"), "{error}");
    let quiet = LINEAR.replace(" pwr 10m freq 1g", "").replace("Vdd d 0 5", "Vdd d 0 sin(5 1 1g)");
    let error = pull(&format!("{quiet}.loadpull Vl V1 polar 1 0 0 1 0 0 {statement}"));
    let error = error.unwrap_err().to_string();
    assert!(error.contains("the source port has no signal"), "{error}");
}

#[test]
fn a_load_pull_can_be_stopped() {
    let deck = format!("{LINEAR}.loadpull Vl V1 polar 3 0 0.8 4 0 270 fund=1g harmonics=2");
    let (circuit, request) = request(&deck);
    let cancel = CancelToken::default();
    cancel.cancel();
    let mut sink = MemorySink::default();
    let mut run = Run { sink: &mut sink, observer: &mut Notes::default(), cancel: &cancel };
    let error = solve(&circuit, &request, &mut run).unwrap_err();
    assert!(matches!(error, SimError::Cancelled), "{error}");
}

/// The power of a source in series with the port, or anywhere else, is not part of the available
/// one: with one of the same size the gain seemed to be 3 dB higher.
#[test]
fn a_second_source_of_the_tones_gives_a_warning() {
    let deck = |second: &str, tone: &str| {
        format!(
            "series
V1 x 0 portnum 1 z0 50 pwr 1m freq 1g
V3 in x 0 {second}
Vdd d 0 5
Rd d 0 1k
Rin in 0 50
G1 0 out in 0 40m
V2 out 0 portnum 2 z0 50
.loadpull V2 V1 polar 1 0 0 1 0 0 fund=1g {tone} harmonics=3 search=0"
        )
    };
    let tone = "f2=1.01g";
    for (second, tone) in
        [("sin(0 0.6 1.01g)", tone), ("sin(0 0.6 1g)", tone), ("sin(0 0.6 1g)", "")]
    {
        let (_, notes) = pull(&deck(second, tone)).unwrap();
        let [SimWarning::BesidePort { port, unknowns, others: 0 }] = &notes.warnings[..] else {
            panic!("{second} {tone}: {:?}", notes.warnings)
        };
        assert_eq!((&port[..], &unknowns[..]), ("v1", &["v3".to_owned()][..]));
    }
    for tone in [tone, ""] {
        assert!(pull(&deck("", tone)).unwrap().1.warnings.is_empty(), "{tone}");
    }
}
