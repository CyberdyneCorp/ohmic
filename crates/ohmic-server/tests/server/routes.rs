//! The interface as a whole.

use serde_json::{Value, json};

use crate::client::{RC, Running};

#[test]
fn every_path_takes_the_methods_of_the_description() {
    let server = Running::new();
    let job = server.done(&json!({ "netlist": RC }));
    let id = job.rsplit('/').next().unwrap();
    let description = server.get("/v1/openapi.json").json();
    for (path, operations) in description["paths"].as_object().unwrap() {
        let path = path.replace("{id}", id).replace("{table}", "0");
        // A request that removes the job comes last, and every path needs the job.
        for method in ["PUT", "PATCH", "POST", "GET", "DELETE"] {
            let described = operations.get(method.to_lowercase()).is_some();
            if described && method == "DELETE" {
                continue;
            }
            let answer = server.request(method, &path, &[], b"");
            assert_eq!(answer.status != 405, described, "{method} {path}: {}", answer.status);
            assert_ne!(answer.status, 404, "{method} {path}");
            if described && answer.status != 204 {
                let status = answer.status.to_string();
                let operation = &operations[method.to_lowercase()];
                assert!(operation["responses"].get(&status).is_some(), "{method} {path} {status}");
            }
        }
    }
    assert_eq!(server.request("DELETE", &job, &[], b"").status, 204);
    assert_eq!(server.get(&job).status, 404);
}

/// Checks `value` against a schema of the description, as far as it goes:
/// types, members, and that nothing is left undescribed.
fn conforms(value: &Value, schema: &Value, root: &Value, place: &str) {
    if let Some(name) = schema["$ref"].as_str() {
        let name = name.rsplit('/').next().unwrap();
        return conforms(value, &root["components"]["schemas"][name], root, place);
    }
    if let Some(options) = schema["anyOf"].as_array() {
        let fitting = options.iter().find(|option| (option["type"] == "null") == value.is_null());
        return conforms(value, fitting.unwrap(), root, place);
    }
    let fits = match schema["type"].as_str().unwrap() {
        "null" => value.is_null(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_u64(),
        "number" => value.is_number(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        other => panic!("{other}"),
    };
    assert!(fits, "{place}: {value} is not {schema}");
    if let Some(options) = schema["enum"].as_array() {
        assert!(options.contains(value), "{place}: {value}");
    }
    for (index, item) in value.as_array().into_iter().flatten().enumerate() {
        conforms(item, &schema["items"], root, &format!("{place}[{index}]"));
    }
    let Some(members) = value.as_object() else { return };
    for required in schema["required"].as_array().into_iter().flatten() {
        assert!(members.contains_key(required.as_str().unwrap()), "{place} lacks {required}");
    }
    for (name, member) in members {
        let described = schema["properties"].get(name).or(schema.get("additionalProperties"));
        let described = described.unwrap_or_else(|| panic!("{place}.{name} is not described"));
        conforms(member, described, root, &format!("{place}.{name}"));
    }
}

#[test]
fn answers_have_the_described_form() {
    let server = Running::new();
    let root = server.get("/v1/openapi.json").json();
    let netlist = "Sweep\nV1 in 0 dc 1 ac 1 sin(0 1 1k)\nR1 in out {r}\nC1 out 0 1u\nR2 x 0 1\n\
                   I1 0 x 1\n.param r=1k\n.step param r list 1k 0\n.op\n.ac dec 5 1 1k\n\
                   .tran 10u 2m\n.four 1k v(out)\n.meas tran top max v(out)\n\
                   .meas tran never when v(out)=99\n.end\n";
    let job = server.submit(&json!({ "netlist": netlist, "name": "all", "analyses": [] }));
    server.finish(&job);
    let check = |path: &str, answer: Value| {
        let schema = &root["paths"][path]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"];
        conforms(&answer, schema, &root, path);
    };
    check("/v1/health", server.get("/v1/health").json());
    check("/v1/version", server.get("/v1/version").json());
    check("/v1/jobs", server.get("/v1/jobs").json());
    check("/v1/jobs/{id}", server.get(&job).json());
    check("/v1/jobs/{id}/measurements", server.get(&format!("{job}/measurements")).json());
    let tables = server.get(&format!("{job}/tables")).json();
    check("/v1/jobs/{id}/tables", tables.clone());
    for table in tables["tables"].as_array().unwrap() {
        let table = server.get(&format!("{job}/tables/{}", table["table"])).json();
        check("/v1/jobs/{id}/tables/{table}", table);
    }
    let schemas = &root["components"]["schemas"];
    for netlist in [netlist, "bad\nR1 a 0 oops\n.end", RC] {
        let checked = server.post("/v1/check", &json!({ "netlist": netlist })).json();
        conforms(&checked, &schemas["Checked"], &root, "check");
    }
    conforms(&server.get("/v1/nothing").json(), &schemas["Error"], &root, "error");
}

#[test]
fn a_check_gives_the_place_of_every_mistake() {
    let server = Running::new();
    let netlist = "Title\nV1 in 0 1\n.include parts.inc\n.op\n.end\n";
    let files = json!({ "parts.inc": "R1 in 0 1k\nR2 in 0 1kk5\n" });
    let checked = server.post("/v1/check", &json!({ "netlist": netlist, "files": files })).json();
    assert_eq!(checked["valid"], false);
    let found = &checked["diagnostics"][0];
    assert_eq!((&found["file"], &found["line"]), (&json!("parts.inc"), &json!(2)));
    assert_eq!((&found["column"], &found["length"]), (&json!(9), &json!(4)));
    assert!(checked.get("title").is_none());

    let checked = server.post("/v1/check", &json!({ "netlist": RC })).json();
    assert_eq!(checked["valid"], true, "{checked}");
    assert_eq!(checked["analyses"], json!(["tran"]));
    assert_eq!((&checked["title"], &checked["points"]), (&json!("RC step"), &json!(1)));
}

#[test]
fn mistakes_in_a_request_are_explained() {
    let server = Running::new();
    let json = ("Content-Type", "application/json");
    for (body, status) in [
        ("{", 400),
        ("{}", 422),
        ("[]", 422),
        ("{\"netlist\": 1}", 422),
        ("{\"netlist\": \"t\", \"paramters\": {}}", 422),
        ("{\"netlist\": \"t\", \"parameters\": {\"r\": \"x\"}}", 400),
        ("{\"netlist\": \"t\", \"parameters\": {\"r\": true}}", 422),
        ("{\"netlist\": \"t\", \"dialect\": \"basic\"}", 400),
    ] {
        for path in ["/v1/jobs", "/v1/check"] {
            let answer = server.request("POST", path, &[json], body.as_bytes());
            assert_eq!(answer.status, status, "{path} {body}");
            assert!(!answer.json()["error"]["message"].as_str().unwrap().is_empty());
        }
    }
    // Forms can be sent by any web page, so only JSON is taken.
    let answer = server.request("POST", "/v1/jobs", &[("Content-Type", "text/plain")], b"{}");
    assert_eq!((answer.status, answer.code().as_str()), (415, "not_json"));
    let job = server.done(&json!({ "netlist": RC }));
    for bad in ["format=xml", "points=x", "signals=v(nope)", "colour=1", "signals=vdb(out)"] {
        assert_eq!(server.get(&format!("{job}/tables/0?{bad}")).status, 400, "{bad}");
    }
    assert_eq!(server.get(&format!("{job}/tables/9")).status, 404);
    assert_eq!(server.get("/v1/jobs/00").status, 404);
}

#[test]
fn a_request_can_name_the_dialect() {
    let server = Running::new();
    let netlist = "t\nR1 a 0 {1 | 0}\n.op\n";
    for (dialect, valid) in [("ngspice", false), ("pspice", true)] {
        let body = json!({ "netlist": netlist, "dialect": dialect });
        assert_eq!(server.post("/v1/check", &body).json()["valid"], valid, "{dialect}");
    }
}
