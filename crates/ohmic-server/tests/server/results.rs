//! Results are those of the library, which `ohmic run` prints.

use std::io::Cursor;

use ohmic_results::{Table, read_raw};
use ohmic_session::{BatchSettings, Session, select};
use serde_json::{Value, json};

use crate::client::Running;

const EXAMPLES: [&str; 7] = [
    "rectifier.cir",
    "divider.cir",
    "rc_step.cir",
    "noise.cir",
    "amplifiers/common_emitter.cir",
    "amplifiers/differential_pair.cir",
    "periodic/slow_bias.cir",
];

fn example(name: &str) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/");
    std::fs::read_to_string(format!("{folder}{name}")).unwrap()
}

/// What `ohmic run` writes: every table, reduced to what the netlist saves.
fn expected(netlist: &str) -> (Vec<Table>, Vec<(String, Option<f64>)>) {
    let (session, _) = Session::parse("x.cir".into(), netlist.to_owned(), &[]);
    let session = session.unwrap();
    let cancel = ohmic_base::CancelToken::default();
    let (mut tables, mut measured) = (Vec::new(), Vec::new());
    for point in session.run_all(&BatchSettings::new(&cancel)).unwrap() {
        for analysis in point.analyses {
            for table in analysis.tables {
                let mut table = select(&table, &session.deck().saves).unwrap().table;
                if !point.variation.is_nominal() {
                    table.info.title += &format!(" [{}]", point.variation);
                }
                tables.push(table);
            }
            measured.extend(analysis.measurements.into_iter().map(|m| (m.name, m.value.ok())));
        }
    }
    (tables, measured)
}

fn numbers(list: &Value) -> Vec<f64> {
    list.as_array().unwrap().iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect()
}

/// Compares a table with the three formats the server gives.
fn compare(server: &Running, path: &str, table: &Table) {
    let raw = read_raw(Cursor::new(server.get(&format!("{path}?format=raw")).body)).unwrap();
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].table.columns, table.columns, "{path}");
    assert_eq!(raw[0].table.info.title, table.info.title);

    let mut csv = Vec::new();
    let mut writer = ohmic_results::CsvWriter::new(&mut csv);
    ohmic_session::replay(table, &mut writer).unwrap();
    drop(writer);
    assert!(server.get(&format!("{path}?format=csv")).body == csv, "{path}");

    let json = server.get(path).json();
    assert_eq!(json["rows"], table.rows());
    let columns = json["columns"].as_array().unwrap();
    assert_eq!(columns.len(), table.columns.len());
    for (index, (column, values)) in columns.iter().zip(&table.columns).enumerate() {
        assert_eq!(column["name"], table.info.variables[index].name);
        if !table.info.complex {
            assert_eq!(&numbers(&column["values"]), values);
            continue;
        }
        let half = |offset| values.iter().skip(offset).step_by(2).copied().collect::<Vec<f64>>();
        assert_eq!(numbers(&column["values"]), half(0));
        let is_scale = index == 0 && table.info.has_scale();
        assert_eq!(column.get("imaginary").is_none(), is_scale);
        if !is_scale {
            assert_eq!(numbers(&column["imaginary"]), half(1));
        }
    }
}

#[test]
fn examples_give_the_same_numbers_as_the_command_line() {
    let server = Running::new();
    let mut netlists: Vec<String> = EXAMPLES.map(example).to_vec();
    netlists.push(
        "Sweep\n.param r=1k\nV1 a 0 1 ac 1\nR1 a b {r}\nC1 b 0 1u\nR2 b 0 1k\n.op\n\
         .ac dec 3 10 10k\n.dc V1 0 1 0.5 r2 1k 2k 1k\n.step param r list 1k 3k\n.end\n"
            .to_owned(),
    );
    for netlist in netlists {
        let (tables, measured) = expected(&netlist);
        let job = server.done(&json!({ "netlist": netlist }));
        let list = server.get(&format!("{job}/tables")).json();
        assert_eq!(list["tables"].as_array().unwrap().len(), tables.len());
        for (index, table) in tables.iter().enumerate() {
            assert_eq!(list["tables"][index]["analysis"], table.info.analysis);
            compare(&server, &format!("{job}/tables/{index}"), table);
        }
        let found = server.get(&format!("{job}/measurements")).json();
        let found: Vec<(String, Option<f64>)> = found["points"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|point| point["measurements"].as_array().unwrap())
            .map(|m| (m["name"].as_str().unwrap().to_owned(), m["value"].as_f64()))
            .collect();
        assert_eq!(found, measured);
    }
}

#[test]
fn signals_windows_and_reduction() {
    let server = Running::new();
    let netlist = "t\nV1 in 0 pulse(0 1 5m 1u 1u 10u 1) ac 1\nR1 in out 1k\nC1 out 0 1u\n\
                   .tran 1u 10m 0 1u\n.ac dec 100 1 100k\n";
    let job = server.done(&json!({ "netlist": netlist }));
    let get = |query: &str| server.get(&format!("{job}/tables/{query}")).json();
    let names = |table: &Value| -> Vec<String> {
        let columns = table["columns"].as_array().unwrap().iter();
        columns.map(|column| column["name"].as_str().unwrap().to_owned()).collect()
    };

    let table = get("0?signals=v(in),v(in,out)&points=40");
    assert_eq!(names(&table), ["time", "v(in)", "v(in,out)"]);
    assert!(table["rows"].as_u64().unwrap() <= 40);
    assert!(table["total_rows"].as_u64().unwrap() > 9_000);
    // The pulse takes a thousandth of the time, and is still there.
    let top = numbers(&table["columns"][1]["values"]).into_iter().fold(0.0, f64::max);
    assert_eq!(top, 1.0);

    assert_eq!(get("0?from=2m")["error"]["code"], "bad_request");
    let time = numbers(&get("0?from=0.002&to=0.003")["columns"][0]["values"]);
    assert!(time[0] <= 0.002 && time[1] >= 0.002 && time[time.len() - 1] >= 0.003);
    assert!(time.len() < 1_100);

    let table = get("1?signals=vdb(out),vp(out)&points=20");
    assert_eq!(table["columns"][1]["unit"], "dB");
    assert!(table["columns"][1].get("imaginary").is_none());
    let frequency = numbers(&table["columns"][0]["values"]);
    assert!(frequency[frequency.len() / 2] < 5_000.0, "frequencies are spread evenly in decades");
    let csv = server.get(&format!("{job}/tables/1?signals=vdb(out)&format=csv&points=5")).body;
    // `points` is a limit, so there may be fewer.
    let lines = String::from_utf8(csv).unwrap().lines().count();
    assert!((3..=6).contains(&lines), "{lines}");
}

#[test]
fn a_value_change_dump_has_the_buses_of_modules() {
    let server = Running::new();
    let module = "`timescale 1ns/1ps\nmodule count(input clk, output reg [1:0] q);\n\
                  initial begin $dumpvars; q = 0; end\nalways @(posedge clk) q <= #1 q + 1;\nendmodule";
    let netlist = "Counter\n.hdl count.v\nVc clk 0 pulse(0 5 5n 1p 1p 5n 10n)\nR1 q0 0 1k\n\
                   N1 clk [q1 q0] count\n.tran 1n 40n\n.op\n.end\n";
    let job = server.done(&json!({ "netlist": netlist, "files": { "count.v": module } }));
    let warnings = server.get(&job).json()["warnings"].to_string();
    assert!(
        warnings.contains("`dump.vcd` is not written: no files are written here"),
        "{warnings}"
    );
    let list = server.get(&format!("{job}/tables")).json();
    let index = usize::from(list["tables"][0]["analysis"] != "tran");
    assert_eq!(
        list["tables"][index]["buses"][0],
        json!({
            "name": "n1.q",
            "bits": ["v(q1)", "v(q0$dtoa)"],
        })
    );
    let get = |query: &str| {
        let reply = server.get(&format!("{job}/tables/{index}?{query}"));
        (reply.status, String::from_utf8(reply.body).unwrap())
    };
    let (status, text) = get("format=vcd&signals=v(clk)&bus=both=clk,q1;c=q1,q0");
    assert_eq!(status, 200, "{text}");
    for line in ["$var wire 2 ! q [1:0] $end", " both [1:0] $end", " c [1:0] $end", " clk $end"] {
        assert!(text.contains(line), "{line}: {text}");
    }
    let counts: Vec<&str> = text.lines().filter_map(|line| line.strip_suffix(" !")).collect();
    assert_eq!(counts, ["b0", "b1", "b10", "b11", "b0"]);
    assert!(!text.contains("i(vc)"));
    assert!(get("format=vcd&signals=all").1.contains("i(vc)"));
    for (query, part) in [
        ("format=vcd&from=0", "do not work"),
        ("format=vcd&bus=x[1:0]", "no nodes `x1`"),
        ("format=vcd&signals=v(clk,q1)", "not one signal"),
        ("format=csv&bus=q1,q0", "only with `format=vcd`"),
    ] {
        let (status, text) = get(query);
        assert_eq!(status, 400, "{text}");
        assert!(text.contains(part), "{text}");
    }
    let other = server.get(&format!("{job}/tables/{}?format=vcd", 1 - index));
    assert_eq!(other.status, 400);
}

#[test]
fn real_numbers_on_nets_reach_every_format() {
    let server = Running::new();
    let module = "`timescale 1ns/1ps\nmodule steps(output wreal y);\nreal s;\nassign y = s;\n\
                  initial begin s = 0.25; #10 s = 1.75; $display(\"%g\", y); #10 s = -0.5; end\nendmodule";
    let netlist =
        "Numbers\n.hdl steps.v\nN1 y steps\n.tran 1n 30n\n.meas tran most max v(y)\n.end\n";
    let job = server.done(&json!({ "netlist": netlist, "files": { "steps.v": module } }));
    let status = server.get(&job).json();
    assert_eq!(status["texts"], json!(["0.25"]), "{status}");
    let path = format!("{job}/tables/0");
    let table = server.get(&path).json();
    let columns = table["columns"].as_array().unwrap();
    let column = columns.iter().find(|column| column["name"] == "v(y)").unwrap();
    let mut values = numbers(&column["values"]);
    values.dedup();
    assert_eq!(values, [0.25, 1.75, -0.5]);
    let raw = read_raw(Cursor::new(server.get(&format!("{path}?format=raw")).body)).unwrap();
    assert!(raw[0].table.columns.iter().any(|column| column.contains(&1.75)));
    let text = String::from_utf8(server.get(&format!("{path}?format=vcd")).body).unwrap();
    assert!(text.contains("$var real 64 ") && text.contains(" y $end"), "{text}");
    let sent: Vec<&str> =
        text.lines().filter_map(|line| line.strip_prefix('r')?.split(' ').next()).collect();
    assert_eq!(sent, ["0.25", "1.75", "-0.5"]);
}

#[test]
fn a_failed_test_of_a_module_is_an_error_of_a_job_that_is_done() {
    let server = Running::new();
    let module = "module bench(input logic a);\ninitial begin #1 assert (a); $warning(\"w\"); end\nendmodule";
    let netlist = "t\n.hdl bench.sv\nV1 a 0 0\nR1 a 0 1k\nN1 a bench\n.tran 1n 5n\n.end\n";
    let job = server.done(&json!({ "netlist": netlist, "files": { "bench.sv": module } }));
    let warnings = server.get(&job).json()["warnings"].clone();
    assert_eq!(warnings[0]["severity"], "error", "{warnings}");
    assert!(warnings[0]["message"].as_str().unwrap().contains("the assertion"), "{warnings}");
    assert_eq!(warnings[1]["severity"], "warning", "{warnings}");
}
