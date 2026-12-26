//! What a page gets to draw a netlist.
#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::collections::BTreeMap;

use ohmic_wasm::{Outline, Request, outline};

fn outline_of(netlist: &str, files: &[(&str, &str)]) -> Outline {
    let files: BTreeMap<_, _> =
        files.iter().map(|&(name, text)| (name.to_owned(), text.to_owned())).collect();
    outline(&Request { netlist: netlist.to_owned(), files, ..Request::default() })
}

#[test]
fn a_netlist_without_an_analysis_can_be_drawn() {
    let netlist = "Divider\nV1 in 0 {vin}\nR1 in out 1k\nR2 out 0 1k\n.param vin=5\n.end\n";
    let outline = outline_of(netlist, &[]);
    assert_eq!(outline.title, "Divider");
    assert_eq!(outline.rest, [".param vin=5"]);
    let names: Vec<_> = outline.elements.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["V1", "R1", "R2"]);
    let first = serde_json::to_value(&outline.elements[0]).unwrap();
    let node = |name: &str| serde_json::json!({ "name": name, "port": null });
    let expected = serde_json::json!({
        "name": "V1", "line": 2, "pieces": ["V1 ", " ", " {vin}"],
        "nodes": [node("in"), node("0")], "model": null, "kind": null, "comments": []
    });
    assert_eq!(first, expected);
}

#[test]
fn elements_of_other_files_are_named() {
    let netlist = "t\nV1 a 0 1\n.include load.inc\n.op\n";
    let outline = outline_of(netlist, &[("load.inc", "Rload a 0 1k\n")]);
    assert_eq!(outline.elements.len(), 1);
    assert_eq!(outline.rest, [".include load.inc", ".op"]);
    let hidden: Vec<_> =
        outline.hidden.iter().map(|one| (one.name.as_str(), one.file.as_deref())).collect();
    assert_eq!(hidden, [("rload", Some("load.inc"))]);
}

#[test]
fn a_netlist_with_errors_gives_only_its_messages() {
    let outline = outline_of("t\nV1 a 0 1\nR1 a 0 nothing\n.op\n", &[]);
    assert!(outline.elements.is_empty() && outline.rest.is_empty());
    assert!(outline.diagnostics.iter().any(|message| message.severity == "error"));
    let script = outline_of("t\nR1 a 0 1\n.control\nrun\n.endc\n", &[]);
    assert_eq!(script.diagnostics[0].code, "E1101");
}
