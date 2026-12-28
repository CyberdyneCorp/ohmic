//! Requests that ask for too much.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::client::{ENDLESS, RC, Running, read_head};

#[test]
fn a_large_request_is_refused() {
    let server = Running::limited(|limits| limits.body = 10_000);
    let answer = server.post("/v1/jobs", &json!({ "netlist": "x".repeat(20_000) }));
    assert_eq!((answer.status, answer.code().as_str()), (413, "too_large"));
    server.done(&json!({ "netlist": RC }));
}

#[test]
fn the_queue_is_bounded() {
    let server = Running::limited(|limits| (limits.workers, limits.queue) = (1, 2));
    let first = server.submit(&json!({ "netlist": ENDLESS }));
    server.wait(&first, |status| status["state"] == "running");
    for _ in 0..2 {
        server.submit(&json!({ "netlist": RC }));
    }
    let answer = server.post("/v1/jobs", &json!({ "netlist": RC }));
    assert_eq!((answer.status, answer.code().as_str()), (503, "busy"));
    assert_eq!(answer.header("retry-after"), Some("5"));
    let version = server.get("/v1/version").json();
    assert_eq!((&version["waiting"], &version["running"]), (&json!(2), &json!(1)));
}

#[test]
fn a_job_that_takes_too_long_is_stopped() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_millis(300));
    let job = server.submit(&json!({ "netlist": ENDLESS }));
    let status = server.finish(&job);
    assert_eq!(status["state"], "failed");
    assert!(status["error"].as_str().unwrap().contains("0.3 s"), "{status}");
    assert_eq!(server.get(&format!("{job}/tables/0?points=10")).status, 200);
}

/// Functions that call each other many times, in many parameters: a small text
/// that takes hours to evaluate.
fn slow_to_compile() -> String {
    let mut netlist = "t\nR1 a 0 1\n.func f0(x) {x+1}\n".to_owned();
    for k in 1..19 {
        netlist += &format!(".func f{k}(x) {{f{0}(x)+f{0}(x)}}\n", k - 1);
    }
    for k in 0..20_000 {
        netlist += &format!(".param p{k}={{f18({k})}}\n");
    }
    netlist + ".op\n.end\n"
}

/// Many versions of a netlist with few elements but many statements.
fn slow_to_alter() -> String {
    let mut netlist = "t\n.options dialect=hspice\nR1 a 0 1\n".to_owned();
    for k in 0..5_000 {
        netlist += &format!(".param p{k}=1\n");
    }
    netlist + ".op\n" + &".alter\n.param p0=2\n".repeat(900) + ".end\n"
}

#[test]
fn compiling_can_be_stopped_too() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_millis(500));
    for netlist in [slow_to_compile(), slow_to_alter()] {
        let start = Instant::now();
        let status = server.finish(&server.submit(&json!({ "netlist": netlist })));
        assert_eq!(status["state"], "failed", "{status}");
        assert!(status["error"].as_str().unwrap().contains("longer"), "{status}");
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    }
}

#[test]
fn large_results_are_refused() {
    let server = Running::limited(|limits| limits.job_values = 50_000);
    let job = server.submit(&json!({ "netlist": ENDLESS }));
    let status = server.finish(&job);
    assert_eq!(status["state"], "failed");
    assert!(status["error"].as_str().unwrap().contains("larger"), "{status}");
    let table = server.get(&format!("{job}/tables/0")).json();
    let rows = table["total_rows"].as_u64().unwrap();
    assert!((1_000..50_000).contains(&rows), "{rows}");
}

#[test]
fn old_results_make_room_for_new_ones() {
    let ten = "t\nV1 a 0 sin(0 1 1k)\nR1 a 0 1\n.tran 1u 10m 0 1u\n";
    let server = Running::limited(|limits| {
        (limits.job_values, limits.total_values) = (100_000, 100_000);
    });
    let jobs: Vec<String> = (0..4).map(|_| server.done(&json!({ "netlist": ten }))).collect();
    assert_eq!(server.get(&jobs[0]).status, 404);
    assert_eq!(server.get(&jobs[3]).status, 200);

    let server = Running::limited(|limits| limits.jobs = 2);
    let jobs: Vec<String> = (0..3).map(|_| server.done(&json!({ "netlist": RC }))).collect();
    assert_eq!(jobs.iter().map(|job| server.get(job).status).collect::<Vec<_>>(), [404, 200, 200]);

    let server = Running::limited(|limits| limits.keep = Duration::from_millis(100));
    let job = server.submit(&json!({ "netlist": RC }));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(server.get(&job).status, 404);
}

#[test]
fn large_circuits_and_sweeps_are_refused() {
    let server = Running::limited(|limits| {
        (limits.elements, limits.unknowns, limits.points) = (1_000, 50, 10);
    });
    let problems = |netlist: &str| {
        let status = server.finish(&server.submit(&json!({ "netlist": netlist })));
        assert_eq!(status["state"], "invalid", "{status}");
        status["diagnostics"][0]["message"].as_str().unwrap().to_owned()
    };
    let ladder: String = (0..60).map(|k| format!("R{k} n{k} n{} 1\n", k + 1)).collect();
    assert!(problems(&format!("t\n{ladder}V1 n0 0 1\n.op\n")).contains("unknowns"));
    // Ten levels of ten make ten thousand million resistors.
    let mut bomb = ".subckt s0 a\nR1 a 0 1\n.ends\n".to_owned();
    for level in 1..=10 {
        let inside: String = (0..10).map(|k| format!("x{k} a s{}\n", level - 1)).collect();
        bomb += &format!(".subckt s{level} a\n{inside}.ends\n");
    }
    assert!(problems(&format!("t\n{bomb}x1 a s10\nV1 a 0 1\n.op\n")).contains("more than 1000"));
    let sweep = "t\nR1 a 0 1\nR2 a 0 1\nV1 a 0 1\n.step r1 1 5 1\n.step r2 1 5 1\n.op\n";
    assert!(problems(sweep).contains("25 points"));
    let sweep = "t\nR1 a 0 1\nV1 a 0 1\n.step r1 1 1000000 1\n.op\n";
    assert!(problems(sweep).contains("more than 40 values"));
    // Each version is small enough, but all of them stay in memory.
    let resistors: String = (0..300).map(|k| format!("R{k} a 0 1\n")).collect();
    let versions = format!(
        "t\n.options dialect=hspice\nV1 a 0 1\n{resistors}.op\n{}",
        ".alter\nV1 a 0 2\n".repeat(5)
    );
    assert!(problems(&versions).contains("more than 1000 elements together"));
    let files = json!({ "a": ".include b\n.include b\n", "b": ".include c\n.include c\n",
        "c": "R1 a 0 1\n".repeat(900) });
    let checked = server
        .post("/v1/check", &json!({ "netlist": "t\n.include a\n.include a\n", "files": files }));
    assert!(checked.json().to_string().contains("more than 4000 statements"));
}

#[test]
fn followers_are_counted_until_they_go() {
    let server = Running::limited(|limits| limits.followers = 1);
    let job = server.submit(&json!({ "netlist": ENDLESS }));
    let path = format!("{job}/events");
    let mut stream = server.open("GET", &path, &[], b"");
    assert_eq!(read_head(&mut stream).0, 200);
    assert_eq!(server.get(&path).code(), "busy");
    drop(stream);
    let start = Instant::now();
    while server.open_status(&path) != 200 {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Running {
    fn open_status(&self, path: &str) -> u16 {
        read_head(&mut self.open("GET", path, &[], b"")).0
    }
}

#[test]
fn odd_netlists_neither_crash_nor_hang() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_secs(1));
    let deep = |open: &str, close: &str| {
        format!("t\nR1 a 0 {{{}1{}}}\n.op\n", open.repeat(50_000), close.repeat(50_000))
    };
    let odd = [
        String::new(),
        "\0\0\0".to_owned(),
        "t".to_owned(),
        "t\n+\n+ +\n".to_owned(),
        "t\nR1 a 0 {".to_owned(),
        "t\n.subckt a\n.subckt b\n.lib\n.endl\n.if (\n".to_owned(),
        "t\n.include netlist.cir\nR1 a 0 1\n.op".to_owned(),
        "t\n\u{202e}R1 \u{1f600} 0 1\nV1 \u{1f600} 0 1\n.op".to_owned(),
        deep("(", ")"),
        deep("-", ""),
        deep("sin(", ")"),
        format!("t\n{}", ".if (1)\n".repeat(20_000)),
        format!("t\nR1 a 0 1\n{}", "+ x=1\n".repeat(50_000)),
        "t\nR1 a 0 1e-320\nC1 a 0 1e300\nI1 a 0 1e300\n.tran 1n 1\n".to_owned(),
    ];
    for netlist in odd {
        let body = json!({ "netlist": netlist });
        assert_eq!(server.post("/v1/check", &body).status, 200, "{:.60}", netlist);
        let status = server.finish(&server.submit(&body));
        assert_ne!(status["error"], "the simulator failed; this is a bug", "{:.60}", netlist);
    }
    server.post("/v1/jobs", &Value::Null);
    server.done(&json!({ "netlist": RC }));
}

#[test]
fn a_waveform_with_countless_corners_can_be_stopped() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_secs(1));
    let netlist = "t\nV1 a 0 pulse(0 1 0 0 0 0 1e-30)\nR1 a 0 1\n.tran 1n 1 0 1e-30\n";
    let status = server.finish(&server.submit(&json!({ "netlist": netlist })));
    assert!(["done", "failed"].contains(&status["state"].as_str().unwrap()), "{status}");
}

/// A netlist with a device whose model has this body. The model stands in `m.va`.
fn with_model(body: &str) -> serde_json::Value {
    let model = format!(
        "`include \"disciplines.vams\"\nmodule own(p, n);\ninout p, n;\nelectrical p, n;\n\
         real x, y;\ninteger i, j, k;\n{body}\nendmodule\n"
    );
    let netlist = "t\n.hdl m.va\n.model m own\nN1 a 0 m\nI1 0 a 1m\n.op\n.end\n";
    json!({ "netlist": netlist, "files": { "m.va": model } })
}

#[test]
fn a_model_in_verilog_a_runs_and_its_texts_come_with_the_job() {
    let server = Running::new();
    let body = "analog begin I(p, n) <+ V(p, n) / 1k; $strobe(\"%g V\", V(p, n)); end";
    let status = server.finish(&server.submit(&with_model(body)));
    assert_eq!(status["state"], "done", "{status}");
    assert_eq!(status["texts"], json!(["1 V"]));
}

#[test]
fn a_model_with_endless_work_does_not_hold_the_server() {
    let nested = "for (i = 0; i < 1000000; i = i + 1) for (j = 0; j < 1000000; j = j + 1)";
    let functions: String = (1..40)
        .map(|at| {
            format!(
                "analog function real f{at}; input a; real a; f{at} = f{0}(a) * f{0}(a + 1);\n\
                 endfunction\n",
                at - 1
            )
        })
        .collect();
    let first = "analog function real f0; input a; real a; f0 = sin(a);\nendfunction\n";
    let bodies = [
        format!("analog begin {nested} x = x + 1; I(p, n) <+ x; end"),
        format!("analog begin {nested} x = x + sin(V(p, n) + j); I(p, n) <+ x; end"),
        "analog begin while (1) x = x + 1; I(p, n) <+ x; end".to_owned(),
        "analog begin repeat (2000000000) x = x + 1; I(p, n) <+ x; end".to_owned(),
        format!("{first}{functions}analog I(p, n) <+ f39(V(p, n));"),
        "real big[0:100000000]; analog I(p, n) <+ big[0];".to_owned(),
    ];
    let server = Running::new();
    for body in &bodies {
        let status = server.finish(&server.submit(&with_model(body)));
        assert_eq!(status["state"], "invalid", "{body}: {status}");
    }
}

#[test]
fn a_loop_that_ends_at_no_voltage_is_stopped() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_millis(500));
    let body = "analog begin x = 0; while (V(p, n) < 1e9) x = x + 1; I(p, n) <+ x; end";
    let start = Instant::now();
    let status = server.finish(&server.submit(&with_model(body)));
    assert_eq!(status["state"], "failed", "{status}");
    assert!(status["error"].as_str().unwrap().contains("longer"), "{status}");
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

#[test]
fn a_model_with_events_counts_and_stops_when_it_never_rests() {
    let server = Running::new();
    let run = |events: &str| {
        let body = format!("analog begin\n{events}\nI(p, n) <+ V(p, n) / 1k - k * 1m;\nend");
        let mut job = with_model(&body);
        job["netlist"] = json!("t\n.hdl m.va\n.model m own\nN1 a 0 m\n.tran 0.1u 5.5u\n.end\n");
        server.finish(&server.submit(&job))
    };
    let status = run("@(timer(1u, 1u)) begin k = k + 1; $strobe(\"%d at %g\", k, V(p, n)); end");
    assert_eq!(status["state"], "done", "{status}");
    assert_eq!(status["texts"], json!(["1 at 0", "2 at 1", "3 at 2", "4 at 3", "5 at 4"]));
    let status = run("@(timer(1u)) k = 1;\n@(cross(V(p, n) - 0.5)) k = !k;");
    assert_eq!(status["state"], "failed", "{status}");
    assert!(status.to_string().contains("almost no time in between"), "{status}");
}

#[test]
fn a_digital_module_without_an_end_or_of_any_size_does_not_hold_the_server() {
    let server = Running::new();
    let run = |body: &str| {
        let module = format!("module own(input a, output y);\n{body}\nendmodule\n");
        let netlist = "t\n.hdl m.v\nV1 a 0 5\nN1 a y own\nR1 y 0 1k\n.op\n.end\n";
        server.finish(&server.submit(&json!({ "netlist": netlist, "files": { "m.v": module } })))
    };
    let status = run("assign y = ~a; initial #0 $display(\"%b\", y);");
    assert_eq!(status["texts"], json!(["0"]), "{status}");
    for (body, state) in [
        ("always @(a) while (1) ;", "failed"),
        ("reg r; initial begin r = 0; while (1) r = ~r; end", "failed"),
        ("always ;", "failed"),
        ("reg [7:0] big [0:100000000];", "invalid"),
    ] {
        let status = run(body);
        assert_eq!(status["state"], state, "{body}: {status}");
    }
}

#[test]
fn a_mixed_module_without_an_end_or_of_any_size_does_not_hold_the_server() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_secs(5));
    let run = |body: &str| {
        let module = format!(
            "`include \"disciplines.vams\"\n`timescale 1ns/1ps\nmodule leaf(inout a); electrical a; \
             analog I(a) <+ V(a); endmodule\nmodule own(inout a, output y);\nelectrical a; reg y; \
             integer n; real x; genvar g;\ninitial y = 0;\n{body}\nendmodule\n"
        );
        let netlist = "t\n.hdl m.vams\nV1 a 0 5\nN1 a y own\n.tran 1n 10n\n.end\n";
        let job = json!({ "netlist": netlist, "files": { "m.vams": module } });
        server.finish(&server.submit(&job))
    };
    let status = run("analog I(a) <+ V(a) + y; initial #2 $display(\"%g V\", V(a));");
    assert_eq!(status["texts"], json!(["5 V"]), "{status}");
    for (body, state) in [
        ("analog n = n + 1; always @(n) y = ~y; analog I(a) <+ y;", "failed"),
        ("analog I(a) <+ y; always @(posedge y) while (1) ;", "done"),
        ("analog I(a) <+ y; initial #1 while (1) ;", "failed"),
        (
            "reg z; initial #1 z = 1; always @(n) z = ~z; analog @(posedge z or negedge z) n = n + 1;",
            "failed",
        ),
        ("analog begin x = 0; while (V(a) < 1e9 + y) x = x + 1; I(a) <+ x; end", "failed"),
        ("electrical [100000000:0] v; analog V(v[1]) <+ y;", "invalid"),
        (
            "generate for (g = 0; g < 100000000; g = g + 1) begin : b leaf l(a); end endgenerate",
            "invalid",
        ),
        ("analog for (g = 0; g < 100000000; g = g + 1) I(a) <+ g * y;", "invalid"),
    ] {
        let start = Instant::now();
        let status = run(body);
        assert_eq!(status["state"], state, "{body}: {status}");
        assert!(start.elapsed() < Duration::from_secs(60), "{body}: {:?}", start.elapsed());
    }
}

#[test]
fn nets_with_real_numbers_do_not_hold_the_server() {
    let server = Running::limited(|limits| limits.run_time = Duration::from_secs(5));
    let run = |ports: &str, body: &str, element: &str| {
        let module = format!("`timescale 1ns/1ps\nmodule own({ports});\n{body}\nendmodule\n");
        let netlist =
            format!("t\n.hdl m.v\nV1 a 0 5\nN1 {element} own\nR1 y 0 1k\n.tran 1n 10n\n.end\n");
        server.finish(&server.submit(&json!({ "netlist": netlist, "files": { "m.v": module } })))
    };
    let both = "input wreal a, output wreal y";
    for (ports, body, element, state) in [
        (both, "assign y = a / 2;", "a y", "done"),
        (both, "wreal b; assign y = b + a; assign b = y + 1;", "a y", "failed"),
        (both, "assign y = a; wreal n [0:100000000];", "a y", "invalid"),
        (both, "assign y = a; wreal [100000000:0] n;", "a y", "invalid"),
        ("input wreal [100000000:0] a, output wreal y", "assign y = 1;", "a y", "invalid"),
        // The number and the voltage drive each other up without an end.
        (both, "assign y = 2 * a + 1;", "y y", "failed"),
    ] {
        let start = Instant::now();
        let status = run(ports, body, element);
        assert_eq!(status["state"], state, "{body}: {status}");
        assert!(start.elapsed() < Duration::from_secs(60), "{body}: {:?}", start.elapsed());
    }
}
