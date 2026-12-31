//! The life of jobs, and following them.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::client::{ENDLESS, RC, Running, read_events, read_head};

#[test]
fn many_jobs_run_and_keep_their_own_results() {
    let server = Running::new();
    let jobs: Vec<(f64, String)> = (1..=24)
        .map(|k| {
            let volts = f64::from(k);
            let netlist = "t\n.param u=0\nV1 a 0 {u}\nR1 a b 1k\nR2 b 0 1k\n.op\n";
            let body = json!({ "netlist": netlist, "parameters": { "u": volts } });
            (volts, server.submit(&body))
        })
        .collect();
    for (volts, job) in &jobs {
        assert_eq!(server.finish(job)["state"], "done");
        let table = server.get(&format!("{job}/tables/0?signals=v(b)")).json();
        assert_eq!(table["columns"][0]["values"][0], volts / 2.0);
    }
    let list = server.get("/v1/jobs").json();
    let ids: Vec<&str> =
        list["jobs"].as_array().unwrap().iter().map(|job| job["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 24);
    assert!(jobs[23].1.ends_with(ids[0]), "the newest comes first");
}

#[test]
fn cancelling_keeps_what_was_found() {
    let server = Running::new();
    let job = server.submit(&json!({ "netlist": ENDLESS }));
    server.wait(&job, |status| status["tables"] == 1);
    assert_eq!(server.get(&format!("{job}/tables/0")).code(), "running");
    // The server answers at once although a simulation is running.
    let start = Instant::now();
    assert_eq!(server.get("/v1/health").status, 200);
    let answer = server.post(&format!("{job}/cancel"), &Value::Null);
    assert_eq!(answer.status, 202);
    let status = server.finish(&job);
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
    assert_eq!((&status["state"], &status["error"]), (&json!("cancelled"), &Value::Null));
    let table = server.get(&format!("{job}/tables/0?points=50")).json();
    assert_eq!(table["complete"], false);
    assert!(table["rows"].as_u64().unwrap() <= 50);
}

#[test]
fn a_waiting_job_can_be_cancelled_and_a_running_one_removed() {
    let server = Running::limited(|limits| limits.workers = 1);
    let running = server.submit(&json!({ "netlist": ENDLESS }));
    server.wait(&running, |status| status["state"] == "running");
    let waiting = server.submit(&json!({ "netlist": RC }));
    assert_eq!(server.get(&waiting).json()["state"], "queued");
    server.post(&format!("{waiting}/cancel"), &Value::Null);
    assert_eq!(server.get(&waiting).json()["state"], "cancelled");
    assert_eq!(server.request("DELETE", &running, &[], b"").status, 204);
    assert_eq!(server.get(&running).status, 404);
    // The thread is free again.
    server.done(&json!({ "netlist": RC }));
}

#[test]
fn a_failed_analysis_does_not_stop_the_others() {
    let server = Running::new();
    let netlist = "t\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1k\n.op\n.end\n";
    let status = server.finish(&server.submit(&json!({ "netlist": netlist })));
    assert_eq!(status["state"], "failed");
    assert_eq!(status["failures"][0]["errors"][0]["analysis"], "op");
    let netlist = "t\n.param r=1k\nV1 a 0 1\nR1 a 0 {1/r}\n.step param r list 1k 0 2k\n.op\n";
    let job = server.submit(&json!({ "netlist": netlist }));
    let status = server.finish(&job);
    assert_eq!(status["state"], "failed");
    assert_eq!(status["failures"].as_array().unwrap().len(), 1, "{status}");
    assert_eq!((&status["failures"][0]["point"], &status["tables"]), (&json!(2), &json!(2)));
    let status = server.finish(&server.submit(&json!({ "netlist": RC, "analyses": ["ac"] })));
    assert!(status["error"].as_str().unwrap().contains("`.ac`"), "{status}");
}

#[test]
fn blocks_of_alter_are_points_of_their_own() {
    let server = Running::new();
    let netlist = "t\n.options dialect=hspice\n.param r=1k\nV1 a 0 1\nR1 a b r\nR2 b 0 1k\n.op\n\
                     .meas op vb find v(b)\n.alter weak\n.param r=3k\n.ac dec 1 1 10 sweep data=d\n\
                     .data d r\n1k\n2k\n.enddata\n.end\n";
    let request = json!({ "netlist": netlist });
    let checked = server.post("/v1/check", &request).json();
    assert_eq!(checked["points"], 4, "{checked}");
    assert_eq!(checked["analyses"], json!(["op", "ac"]));
    let job = server.done(&request);
    let tables = server.get(&format!("{job}/tables")).json();
    let found: Vec<_> = tables["tables"].as_array().unwrap().iter().collect();
    let parameters: Vec<_> = found.iter().map(|table| table["parameters"].clone()).collect();
    let expected = [
        json!({ "alter": 0.0 }),
        json!({ "alter": 1.0 }),
        json!({ "alter": 1.0, "r": 1e3 }),
        json!({ "alter": 1.0, "r": 2e3 }),
    ];
    assert_eq!(parameters, expected);
}

/// The rows of a stream put together again, by table.
fn collect(events: &[crate::client::Event]) -> Vec<Vec<Vec<f64>>> {
    let mut tables: Vec<Vec<Vec<f64>>> = Vec::new();
    for event in events {
        let index = event.data["table"].as_u64().unwrap_or(0) as usize;
        match event.name.as_str() {
            "table" if index == tables.len() => {
                tables.push(vec![Vec::new(); event.data["columns"].as_array().unwrap().len()]);
            }
            "rows" => {
                assert_eq!(event.data["from"], tables[index][0].len());
                for (all, new) in
                    tables[index].iter_mut().zip(event.data["columns"].as_array().unwrap())
                {
                    all.extend(new.as_array().unwrap().iter().map(|value| value.as_f64().unwrap()));
                }
            }
            _ => {}
        }
    }
    tables
}

#[test]
fn a_follower_gets_every_row_once_even_after_a_break() {
    let server = Running::new();
    let netlist = "t\nV1 in 0 sin(0 1 1k) ac 1\nR1 in out 1k\nC1 out 0 1u\n\
                   .tran 1u 100m 0 1u\n.dc V1 0 5 1\n.end\n";
    let job = server.submit(&json!({ "netlist": netlist }));
    let path = format!("{job}/events?signals=v(out)");
    let open = |headers: &[(&str, &str)]| {
        let mut stream = server.open("GET", &path, headers, b"");
        let (status, head) = read_head(&mut stream);
        assert_eq!(status, 200);
        assert!(head.contains(&("content-type".to_owned(), "text/event-stream".to_owned())));
        stream
    };
    let mut events = read_events(open(&[]), 5);
    let last = events.iter().rev().find_map(|event| event.id.clone()).unwrap();
    events.extend(read_events(open(&[("Last-Event-ID", &last)]), usize::MAX));
    let end = events.last().unwrap();
    assert_eq!((end.name.as_str(), end.id.as_deref()), ("end", Some("end")));
    assert_eq!(end.data["state"], "done");
    let followed = collect(&events);
    assert_eq!(followed.len(), 2);
    for (index, columns) in followed.iter().enumerate() {
        let table = server.get(&format!("{job}/tables/{index}?signals=v(out)")).json();
        for (column, values) in columns.iter().enumerate() {
            assert!(table["columns"][column]["values"] == json!(values), "table {index}");
        }
    }
    let end = server.request("GET", &path, &[("Last-Event-ID", "end")], b"");
    assert_eq!(end.status, 204);
}

#[test]
fn progress_can_be_followed_without_rows() {
    let server = Running::new();
    let job = server.submit(&json!({ "netlist": ENDLESS.replace("1000", "100u") }));
    let mut stream = server.open("GET", &format!("{job}/events?rows=false"), &[], b"");
    read_head(&mut stream);
    let events = read_events(stream, usize::MAX);
    assert!(events.iter().all(|event| ["progress", "end"].contains(&event.name.as_str())));
    let fractions: Vec<f64> =
        events.iter().filter_map(|event| event.data["fraction"].as_f64()).collect();
    assert!(fractions.len() > 1 && fractions.is_sorted(), "{fractions:?}");
}

#[test]
fn the_server_stops_soon_with_jobs_and_followers() {
    let mut server = Running::new();
    let job = server.submit(&json!({ "netlist": ENDLESS }));
    let mut stream = server.open("GET", &format!("{job}/events"), &[], b"");
    read_head(&mut stream);
    server.wait(&job, |status| status["state"] == "running");
    let start = Instant::now();
    server.stop();
    assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
}

#[test]
fn a_warning_about_results_is_listed_once() {
    let server = Running::new();
    let netlist = "t\n.param r=1k\nV1 a 0 1\nR1 a 0 {r}\nI1 x y 1m\nR2 x y 1k\n\
                   .step param r list 1k 2k 3k\n.op\n.dc V1 0 1 0.1\n";
    let status = server.get(&server.done(&json!({ "netlist": netlist }))).json();
    let warnings = status["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{status}");
    assert!(warnings[0]["message"].as_str().unwrap().contains("`x`"), "{status}");
    assert_eq!((&warnings[0]["point"], &warnings[0]["analysis"]), (&json!(1), &json!("op")));
    let status = server.get(&server.done(&json!({ "netlist": RC }))).json();
    assert_eq!(status["warnings"], json!([]));
}

#[test]
fn options_that_only_the_command_line_shows_give_a_warning() {
    let server = Running::new();
    let netlist = "t\nV1 a 0 1\nR1 a 0 1\n.options acct seedinfo\n.op\n";
    let status = server.get(&server.done(&json!({ "netlist": netlist }))).json();
    assert_eq!(status["diagnostics"].as_array().unwrap().len(), 2, "{status}");
}
