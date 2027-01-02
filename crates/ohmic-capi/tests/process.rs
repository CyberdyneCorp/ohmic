//! What a program that owns the process relies on: small stacks, and no more threads than it allows.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

#[cfg(target_os = "linux")]
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::thread;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use common::*;
use ohmic_capi::*;

/// What threads other than the first one have on macOS and iOS.
const SMALL_STACK: usize = 512 << 10;

fn on_a_small_stack(work: impl FnOnce() + Send + 'static) {
    thread::Builder::new().stack_size(SMALL_STACK).spawn(work).unwrap().join().unwrap();
}

/// Subcircuits, expressions and functions of a model that nest almost as deep as they may.
fn deep() -> String {
    let functions: String = (1..25)
        .map(|index| {
            let (open, close) = ("if (x > 9) f = 0; else ".repeat(26), "");
            let body = open.replace("f =", &format!("f{index} ="));
            format!(
                "analog function real f{index}; input x; real x; {body} f{index} = f{}(x);{close} \
                 endfunction\n",
                index - 1
            )
        })
        .collect();
    let model = format!(
        "`include \"disciplines.vams\"\nmodule deep(a, c); inout a, c; electrical a, c, b;\n\
         parameter real k = 1;\nanalog function real f0; input x; real x; f0 = x; endfunction\n{functions}\
         analog begin I(a, c) <+ f24(V(a, c)) / k; if (k > 1.5k) V(b) <+ 1; else I(b) <+ V(b); end\nendmodule\n"
    );
    let model = written("deep.va", &model);
    let chain: String = (0..99)
        .map(|at| format!(".subckt s{at} a r=1\nx1 a s{} r={{r + 1}}\n.ends\n", at + 1))
        .collect();
    let (open, close) = ("v(a) > 9 ? 9 : (".repeat(95), ")".repeat(95));
    format!(
        "Deep\n.param q=1k p={}q{}\n.hdl \"{model}\"\n.model m deep k={{q}}\n{chain}\
         .subckt s99 a r=1\nR1 a 0 {{r * 10}}\nB1 a 0 i={{{open}v(a) / 1k{close}}}\n.ends\n\
         V1 a 0 1\nX1 a s0\nN1 a 0 m\nR1 a 0 {{p}}\n.op\n.meas op i find i(v1)\n.meas op p param='{}1{}'\n",
        "(".repeat(190),
        ")".repeat(190),
        "(".repeat(190),
        ")".repeat(190),
    )
}

#[test]
fn deep_netlists_need_little_stack_of_the_caller() {
    let netlist = deep();
    on_a_small_stack(move || {
        let circuit = load(&netlist);
        let results = run(circuit, None);
        // 100 subcircuits make 1 kOhm, and there are three more paths of 1 kOhm.
        let found = real(table(results), "i(v1)").unwrap()[0];
        assert!((found + 4e-3).abs() < 1e-9, "{found}");
        assert!(real(table(results), "@r1[i]").is_ok(), "{}", error());
        ohmic_results_free(results);

        // Each point compiles the netlist again, in the threads of the sweep.
        let values = [1e3, 2e3, 3e3, 4e3];
        let axis = OhmicAxis { name: c"q".as_ptr(), values: values.as_ptr(), count: values.len() };
        let mut results = null_mut();
        let place = &raw mut results;
        let status = c!(ohmic_circuit_sweep(circuit, &raw const axis, 1, null(), null(), place));
        assert_eq!(status, OK, "{}", error());
        assert_eq!(ohmic_results_point_count(results), 4);
        ohmic_results_free(results);
        ohmic_circuit_free(circuit);
    });
}

#[test]
fn netlists_that_are_too_deep_are_errors() {
    on_a_small_stack(|| {
        let refused = |netlist: &str| {
            let (mut circuit, text) = (null_mut(), c_text(netlist));
            let place = &raw mut circuit;
            let status = c!(ohmic_circuit_from_text(text.as_ptr(), null(), place, null_mut()));
            assert!(circuit.is_null());
            (status, error())
        };
        let (open, close) = ("(".repeat(100_000), ")".repeat(100_000));
        let (status, message) = refused(&format!("Deep\n.param p={{{open}1{close}}}\n"));
        assert!(status == NETLIST && message.contains("200 levels"), "{message}");
        let (status, message) = refused("Deep\n.subckt s a\nx1 a s\n.ends\nx1 a s\n.op\n");
        assert!(status == NETLIST && message.contains("contain itself"), "{message}");
    });
}

#[test]
fn layouts_and_specifications_need_little_stack_of_the_caller() {
    on_a_small_stack(|| {
        let specification = find_specification();
        let mut report = null_mut();
        let status = c!(ohmic_specification_faults(specification, null(), &raw mut report));
        assert_eq!(status, OK, "{}", error());
        ohmic_fault_report_free(report);
        ohmic_specification_free(specification);
        ohmic_comparison_free(compare());
    });
}

fn find_specification() -> *mut OhmicSpecification {
    let path = c_text(&in_repository("examples/what_if/regulator.spec"));
    let mut made = null_mut();
    let place = &raw mut made;
    let status = c!(ohmic_specification_from_file(path.as_ptr(), null(), place, null_mut()));
    assert_eq!(status, OK, "{}", error());
    made
}

fn compare() -> *mut OhmicComparison {
    let paths = ["inverter.gds", "inverter.spice"]
        .map(|name| c_text(&in_repository(&format!("examples/lvs/{name}"))));
    let [layout, schematic] =
        paths.each_ref().map(|path| OhmicInput { path: path.as_ptr(), ..zeroed!(OhmicInput) });
    let options = OhmicLayoutOptions { process: c"sky130".as_ptr(), ..zeroed!(OhmicLayoutOptions) };
    let mut made = null_mut();
    let (layout, schematic, options) =
        (&raw const layout, &raw const schematic, &raw const options);
    let status = c!(ohmic_compare(layout, schematic, options, &raw mut made, null_mut()));
    assert_eq!(status, OK, "{}", error());
    made
}

/// Each test would count the threads of the others, so this one runs alone in a process of its own.
#[cfg(target_os = "linux")]
#[test]
fn a_limit_holds_for_every_kind_of_work() {
    const ALONE: &str = "OHMIC_TEST_COUNTS_THREADS";
    if std::env::var_os(ALONE).is_some() {
        return count_threads();
    }
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_limit_holds_for_every_kind_of_work", "--nocapture"])
        .env(ALONE, "1")
        .output()
        .unwrap();
    let printed = [ran.stdout, ran.stderr].map(|text| String::from_utf8_lossy(&text).into_owned());
    assert!(ran.status.success(), "{}{}", printed[0], printed[1]);
}

#[cfg(target_os = "linux")]
fn count_threads() {
    // Before the first call, as its last thread may still be there when it returns.
    let before = thread_count();
    let wait_for_the_end_of_threads = |name: &str| {
        let begun = Instant::now();
        while thread_count() > before {
            assert!(begun.elapsed() < Duration::from_secs(20), "{name} leaves threads behind");
            thread::sleep(Duration::from_millis(1));
        }
    };
    let inverters: String = (0..210)
        .map(|at| format!("M{at} d{at} a 0 0 n w=1u l=0.1u\nR{at} d{at} b 10k\n"))
        .collect();
    let large = load(&format!(
        "Large\n.model n nmos level=14\nV1 a 0 external\nV2 b 0 1\n{inverters}.tran 1n 3n\n"
    ));
    let specification = find_specification();
    let small = load("Small\n.param r=1k\nV1 a 0 sin(0 1 1meg)\nR1 a 0 {r}\n.tran 1n 20u\n");
    let values: Vec<f64> = (1..=16).map(f64::from).collect();
    let sweep = || {
        let axis = OhmicAxis { name: c"r".as_ptr(), values: values.as_ptr(), count: values.len() };
        let mut results = null_mut();
        let place = &raw mut results;
        let status = c!(ohmic_circuit_sweep(small, &raw const axis, 1, null(), null(), place));
        assert_eq!(status, OK, "{}", error());
        ohmic_results_free(results);
    };
    let verify = || {
        let mut found = null_mut();
        let status = c!(ohmic_specification_faults(specification, null(), &raw mut found));
        assert_eq!(status, OK, "{}", error());
        ohmic_fault_report_free(found);
    };
    // Two calls, each on its own: the last thread of one may still end when the next begins.
    let analysis = Cell::new(null_mut());
    let open = || {
        let place = analysis.as_ptr();
        assert_eq!(c!(ohmic_circuit_live(large, null(), null(), place, null_mut())), OK);
    };
    let live = || {
        let live = analysis.get();
        assert_eq!(c!(ohmic_live_go_on(live, 1.0, null(), null_mut())), OK, "{}", error());
        ohmic_live_free(live);
    };
    let lvs = || ohmic_comparison_free(compare());
    let work: [(&str, &dyn Fn()); 5] = [
        ("sweep", &sweep),
        ("faults", &verify),
        ("open", &open),
        ("live", &live),
        ("layout", &lvs),
    ];
    wait_for_the_end_of_threads("loading");
    for most in [1, 3] {
        ohmic_limit_threads(most);
        for (name, work) in work {
            // The one that waits comes on top.
            let used = most_threads(work);
            assert!(used <= most + 1, "{name}: {used} threads with a limit of {most}");
            wait_for_the_end_of_threads(name);
        }
    }
    ohmic_limit_threads(0);
    if thread::available_parallelism().unwrap().get() >= 4 {
        // On a busy machine the one that counts can miss threads that end soon.
        let spreads = |work: &dyn Fn()| (0..20).any(|_| most_threads(work) > 4);
        assert!(spreads(&sweep) && spreads(&verify), "few threads without a limit");
        open();
        live();
        assert!(thread_count() >= before + 4, "the threads of the process do not stay");
    }
    ohmic_specification_free(specification);
    ohmic_circuit_free(small);
    ohmic_circuit_free(large);
}

#[cfg(target_os = "linux")]
fn thread_count() -> usize {
    std::fs::read_dir("/proc/self/task").unwrap().count()
}

/// The most threads that work adds to those that there are.
#[cfg(target_os = "linux")]
fn most_threads(work: impl Fn()) -> usize {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (before, is_done) = (thread_count(), AtomicBool::new(false));
    thread::scope(|scope| {
        let watch = scope.spawn(|| {
            let mut most = 0;
            while !is_done.load(Ordering::Relaxed) {
                most = most.max(thread_count());
            }
            most
        });
        work();
        is_done.store(true, Ordering::Relaxed);
        // Without the one that counts.
        watch.join().unwrap().saturating_sub(before + 1)
    })
}
