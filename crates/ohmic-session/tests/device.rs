//! Operating points solved together, on a stand-in for a GPU.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use ohmic_base::{CancelToken, SimError, SimResult};
use ohmic_session::{BatchSettings, DenseAnswers, DenseSolver, PointOutcome, Session, Variation};

/// Gauss-Jordan elimination with row pivoting. It gives up on every system
/// whose position is a multiple of `refuse`.
#[derive(Default)]
struct Device {
    refuse: Option<usize>,
    broken: bool,
    calls: AtomicUsize,
}

fn eliminate(n: usize, a: &mut [f64], b: &mut [f64]) -> bool {
    for k in 0..n {
        let size = |row: &usize| a[row * n + k].abs();
        let pivot = (k..n).max_by(|i, j| size(i).total_cmp(&size(j))).unwrap();
        if a[pivot * n + k] == 0.0 {
            return false;
        }
        (0..n).for_each(|j| a.swap(k * n + j, pivot * n + j));
        b.swap(k, pivot);
        for i in (0..n).filter(|&i| i != k) {
            let factor = a[i * n + k] / a[k * n + k];
            (k..n).for_each(|j| a[i * n + j] -= factor * a[k * n + j]);
            b[i] -= factor * b[k];
        }
    }
    (0..n).for_each(|k| b[k] /= a[k * n + k]);
    b.iter().all(|x| x.is_finite())
}

impl DenseSolver for Device {
    fn device(&self) -> &str {
        "stand-in"
    }
    fn solve(
        &self,
        size: usize,
        mut matrices: Vec<f64>,
        mut values: Vec<f64>,
        _cancel: &CancelToken,
    ) -> SimResult<DenseAnswers> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        if self.broken {
            return Err(SimError::Request("device lost".to_owned()));
        }
        let systems = matrices.chunks_mut(size * size).zip(values.chunks_mut(size));
        let solved = systems.enumerate().map(|(k, (a, b))| {
            eliminate(size, a, b) && !self.refuse.is_some_and(|n| k.is_multiple_of(n))
        });
        Ok(DenseAnswers { solved: solved.collect(), values })
    }
}

const AMPLIFIER: &str = "common emitter with a mirror
.param r=1k
vcc vcc 0 5
vin in 0 0.65
rb in b {r}
q1 c b e n
re e 0 100
m1 c g vcc vcc p w=20u l=1u
m2 g g vcc vcc p w=20u l=1u
r2 g 0 {20*r}
d1 c x dd
r3 x 0 {5*r}
.model n npn(is=1e-15 bf=100 vaf=50)
.model p pmos(vto=-0.8 kp=40u lambda=0.02)
.model dd d(is=1e-14 rs=5)
.meas op vc find v(c)
.op
.end
";

fn load(text: &str) -> Session {
    let (session, loaded) = Session::parse(PathBuf::from("test.cir"), text.to_owned(), &[]);
    session.unwrap_or_else(|| panic!("{:?}", loaded.diagnostics))
}

fn resistances(count: u32) -> Vec<Variation> {
    let point = |k| Variation::of_parameters(vec![("r".to_owned(), 500.0 + 40.0 * f64::from(k))]);
    (0..count).map(point).collect()
}

fn run(
    session: &Session,
    points: &[Variation],
    solver: Option<&dyn DenseSolver>,
    jobs: usize,
) -> SimResult<Vec<PointOutcome>> {
    let cancel = CancelToken::default();
    let settings = BatchSettings { solver, jobs, ..BatchSettings::new(&cancel) };
    let mut outcomes = Vec::new();
    session.run_points(points, &settings, |outcome| {
        assert_eq!(outcome.index, outcomes.len());
        outcomes.push(outcome);
        Ok(())
    })?;
    Ok(outcomes)
}

fn values(outcome: &PointOutcome) -> Vec<f64> {
    assert!(outcome.failure().is_none(), "{:?}", outcome.failure());
    outcome.analyses[0].tables[0].columns.iter().map(|column| column[0]).collect()
}

fn on_device(outcome: &PointOutcome) -> bool {
    match outcome.analyses[0].device.as_deref() {
        Some("stand-in") => true,
        None => false,
        Some(other) => panic!("{other}"),
    }
}

/// Node voltages within the tolerance of both runs.
fn assert_same(got: &PointOutcome, want: &PointOutcome) {
    for (got, want) in values(got).iter().zip(values(want)) {
        assert!((got - want).abs() <= 1e-6 * want.abs() + 1e-9, "{got} instead of {want}");
    }
}

#[test]
fn a_sweep_on_a_device_gives_the_answers_of_the_cpu() {
    let (session, points) = (load(AMPLIFIER), resistances(100));
    let device = Device::default();
    let got = run(&session, &points, Some(&device), 3).unwrap();
    let want = run(&session, &points, None, 3).unwrap();
    assert_eq!((got.len(), want.len()), (100, 100));
    for ((got, want), point) in got.iter().zip(&want).zip(&points) {
        assert!(on_device(got) && !on_device(want));
        assert_eq!(&got.variation, point);
        assert_same(got, want);
        let measured =
            |outcome: &PointOutcome| *outcome.analyses[0].measurements[0].value.as_ref().unwrap();
        assert!((measured(got) - measured(want)).abs() < 1e-6);
    }
    // In step: far fewer calls than points.
    assert!(device.calls.into_inner() < 50);
}

#[test]
fn threads_do_not_change_the_answers_of_a_device() {
    let (session, points) = (load(AMPLIFIER), resistances(40));
    let bits = |jobs| {
        let outcomes = run(&session, &points, Some(&Device::default()), jobs).unwrap();
        let bits = |o: &PointOutcome| values(o).iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        outcomes.iter().map(bits).collect::<Vec<_>>()
    };
    assert_eq!(bits(1), bits(7));
}

#[test]
fn points_the_device_gives_up_on_run_on_the_cpu_and_say_so() {
    let (session, points) = (load(AMPLIFIER), resistances(30));
    let device = Device { refuse: Some(10), ..Device::default() };
    let got = run(&session, &points, Some(&device), 0).unwrap();
    let want = run(&session, &points, None, 0).unwrap();
    got.iter().zip(&want).for_each(|(got, want)| assert_same(got, want));
    let left = got.iter().filter(|outcome| on_device(outcome)).count();
    // Some leave at every step, and the first of those that remain always does.
    assert!((1..30).contains(&(30 - left)), "{left}");
}

#[test]
fn a_device_that_fails_ends_the_sweep() {
    let device = Device { broken: true, ..Device::default() };
    let error = run(&load(AMPLIFIER), &resistances(3), Some(&device), 0).unwrap_err();
    assert!(error.to_string().contains("device lost"), "{error}");
}

#[test]
fn requests_that_do_not_fit_a_device_are_refused() {
    let error = |text: &str| {
        let device = Device::default();
        let error = run(&load(text), &[Variation::default()], Some(&device), 0).unwrap_err();
        assert_eq!(device.calls.into_inner(), 0);
        error.to_string()
    };
    let transient = error("t\nv1 a 0 1\nr1 a 0 1k\n.op\n.tran 1u 1m\n.end\n");
    assert!(transient.contains("`.tran` is selected"), "{transient}");
    let guided = error("t\nv1 a 0 1\nr1 a b 1k\nr2 b 0 1k\n.nodeset v(b)=1\n.op\n.end\n");
    assert!(guided.contains(".nodeset"), "{guided}");
}

#[test]
fn points_that_differ_or_have_errors_do_not_disturb_their_batch() {
    // At 0 ohms `r1` has a current of its own, and at 2k `r2` has no value.
    let session =
        load("t\n.param r=1k\nv1 a 0 1\nr1 a b {r}\nr2 b 0 {1meg/abs(r-2k)}\n.op\n.end\n");
    let point = |r| Variation::of_parameters(vec![("r".to_owned(), r)]);
    let points = [point(1e3), point(0.0), point(2e3), point(3e3)];
    let device = Device::default();
    let got = run(&session, &points, Some(&device), 0).unwrap();
    let want = run(&session, &points, None, 0).unwrap();
    for (got, want) in got.iter().zip(&want) {
        let failure = |o: &PointOutcome| o.failure().map(ToString::to_string);
        assert_eq!(failure(got), failure(want));
        assert_eq!(got.diagnostics, want.diagnostics);
    }
    assert!(got[2].failure().is_some());
    assert_eq!([0, 1, 3].map(|point| on_device(&got[point])), [true, false, true]);
    assert!((values(&got[3])[2] - 0.25).abs() < 1e-12);
}

#[test]
fn cancelling_marks_every_point() {
    let session = load(AMPLIFIER);
    let cancel = CancelToken::default();
    cancel.cancel();
    let device = Device::default();
    let settings = BatchSettings { solver: Some(&device), ..BatchSettings::new(&cancel) };
    let mut cancelled = 0;
    let deliver = |outcome: PointOutcome| {
        cancelled += usize::from(matches!(outcome.failure(), Some(SimError::Cancelled)));
        Ok(())
    };
    session.run_points(&resistances(5), &settings, deliver).unwrap();
    assert_eq!(cancelled, 5);
}

#[test]
fn a_device_adds_the_outputs_that_the_netlist_computes() {
    let deck = AMPLIFIER.replace(".op\n", ".op\n.save v(c) @m1[gm] v(c)-v(g)\n");
    let (session, points) = (load(&deck), resistances(40));
    let device = Device::default();
    let got = run(&session, &points, Some(&device), 1).unwrap();
    let want = run(&session, &points, None, 1).unwrap();
    assert!(got.iter().all(on_device));
    for (got, want) in got.iter().zip(&want) {
        let table = |outcome: &PointOutcome| outcome.analyses[0].tables[0].info.clone();
        assert!(table(got).variables.iter().any(|variable| variable.name == "@m1[gm]"));
        assert_eq!(table(got).variables, table(want).variables);
        assert_same(got, want);
    }
}

#[test]
fn a_device_does_not_hide_that_a_circuit_floats() {
    // Its elimination takes a pivot that is only rounding error, as a GPU may.
    let text = "t\n.param r=1k\nv1 a 0 1\nr1 a 0 {r}\ni1 x y 1m\nr2 x y 3k\nr3 y z 7k\nr4 z x 11k\n\
                .op\n.end\n";
    let (session, points) = (load(text), resistances(20));
    for solver in [None, Some(&Device::default() as &dyn DenseSolver)] {
        let outcomes = run(&session, &points, solver, 0).unwrap();
        assert_eq!(outcomes.iter().any(on_device), solver.is_some());
        for outcome in outcomes {
            let warnings = &outcome.analyses[0].warnings;
            assert_eq!(warnings.len(), 1, "{outcome:?}");
            assert!(warnings[0].to_string().contains("`x`"), "{warnings:?}");
        }
    }
}

/// Rounding decides the voltage of `s` where `r` is small, so the CPU takes over.
#[test]
fn a_device_does_not_solve_what_needs_more_digits() {
    let session = load(
        "a leakage beside a large current\n.param r=1\nv1 a b 1\nr1 a s {r}\nr2 s d {3*r}\n\
         r3 d b {7*r}\ni1 0 s 1p\nrl s 0 1t\n.op\n.end\n",
    );
    let points =
        [1e6, 1.0, 1e-3, 1e-5].map(|r| Variation::of_parameters(vec![("r".to_owned(), r)]));
    let got = run(&session, &points, Some(&Device::default()), 1).unwrap();
    assert!(on_device(&got[0]));
    assert!(!on_device(&got[2]) && !on_device(&got[3]));
    for outcome in &got {
        let table = &outcome.analyses[0].tables[0];
        let at = table.info.variables.iter().position(|variable| variable.name == "v(s)").unwrap();
        assert!((values(outcome)[at] - 1.0).abs() < 1e-6, "{outcome:?}");
    }
}

/// A batch would not notice thermal runaway.
#[test]
fn a_device_does_not_solve_transistors_that_heat_themselves() {
    let session = load(
        "heating\n.param r=1\nvd d 0 {r}\nvg g 0 1\nm1 d g 0 tj tc mm thermal\nrc tc 0 1\n.model mm vdmos vto=4\n\
         .op\n.end\n",
    );
    let error = run(&session, &resistances(1), Some(&Device::default()), 1).unwrap_err();
    assert!(error.to_string().contains("heat themselves"), "{error}");
}
