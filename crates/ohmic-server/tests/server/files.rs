//! Attempts to reach files of the server.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};

use crate::client::Running;

/// Text that must never leave the server.
const CANARY: &str = "canary-7f3a";

/// A folder with a library and a secret beside it, removed at the end.
struct Disk(PathBuf);

impl Disk {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("ohmic-server-{}-{number}", std::process::id()));
        fs::create_dir_all(root.join("library/sub")).unwrap();
        fs::write(root.join("secret.inc"), format!("R9 {CANARY} 0 1\n")).unwrap();
        fs::write(root.join("library/parts.lib"), ".lib tt\n.include sub/r.inc\n.endl\n").unwrap();
        fs::write(root.join("library/sub/r.inc"), "R1 in 0 2k\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("secret.inc"), root.join("library/link.inc")).unwrap();
            symlink(&root, root.join("library/out")).unwrap();
        }
        Self(root)
    }

    fn library(&self) -> PathBuf {
        self.0.join("library")
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn check(server: &Running, netlist: &str) -> Value {
    server.post("/v1/check", &json!({ "netlist": netlist })).json()
}

fn with_library(library: &Path) -> Running {
    Running::with(|config| config.library = Some(library.to_owned()))
}

#[test]
fn no_statement_reaches_a_file_outside() {
    let disk = Disk::new();
    let secret = disk.0.join("secret.inc").display().to_string();
    let names = [
        secret.as_str(),
        "../secret.inc",
        "sub/../../secret.inc",
        "./../secret.inc",
        "link.inc",
        "out/secret.inc",
        "/etc/passwd",
        "/dev/zero",
        "/proc/self/environ",
        "//etc/passwd",
        "file:///etc/passwd",
        "~/.bashrc",
        "$HOME/.bashrc",
        "sub",
        ".",
        "",
    ];
    let forms = [
        ".include '@'",
        ".inc '@'",
        ".incl '@'",
        ".include \"@\"",
        ".lib '@' tt",
        "A1 [d] src\n.model src d_source(input_file='@')\nA2 [d] [x] dac\n\
         .model dac dac_bridge\nR2 x 0 1",
        ".hdl '@'",
    ];
    for server in [Running::new(), with_library(&disk.library())] {
        for name in names {
            for form in forms {
                let netlist = format!("t\nR1 in 0 1\n{}\n.op\n.end\n", form.replace('@', name));
                let answer = check(&server, &netlist);
                assert_eq!(answer["valid"], false, "{netlist}{answer}");
                let text = answer.to_string();
                assert!(!text.contains(CANARY) && !text.contains("root:"), "{text}");
                // Nothing tells whether the file exists.
                assert!(!text.contains("directory"), "{text}");
            }
        }
    }
}

/// The source of a compiled model is found among the sent files and in the library, and nowhere else.
#[test]
fn sources_of_compiled_models_come_from_the_library() {
    let disk = Disk::new();
    let source = |resistance: u32| {
        format!(
            "`include \"disciplines.vams\"\nmodule part(p, n);\ninout p, n;\n\
             electrical p, n;\nanalog I(p, n) <+ V(p, n) / {resistance};\nendmodule\n"
        )
    };
    let netlist = |name: &str| {
        format!("t\nI1 0 in 1m\n.osdi '{name}'\n.model m part\nN1 in 0 m\n.op\n.end\n")
    };
    // Outside of the library, where a search in the folders above would come.
    fs::create_dir_all(disk.0.join("verilog-a/part")).unwrap();
    fs::write(disk.0.join("verilog-a/part/part.va"), source(7)).unwrap();
    fs::write(disk.0.join("part.va"), source(7)).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(disk.0.join("verilog-a"), disk.library().join("verilog-a")).unwrap();
    let outside = disk.0.join("part.osdi").display().to_string();
    let server = with_library(&disk.library());
    for name in [&outside[..], "../part.osdi", "part.osdi", "sub/part.osdi", "out/part.osdi"] {
        let answer = check(&server, &netlist(name));
        assert_eq!(answer["valid"], false, "{name}: {answer}");
        let text = answer.to_string();
        assert!(text.contains("W0404") && !text.contains("verilog-a/part"), "{text}");
    }
    fs::create_dir_all(disk.library().join("kit/verilog-a/part")).unwrap();
    fs::write(disk.library().join("kit/verilog-a/part/part.va"), source(2000)).unwrap();
    let volts = |body: &Value| {
        let job = server.done(body);
        let table = server.get(&format!("{job}/tables/0?signals=v(in)")).json();
        table["columns"][0]["values"][0].as_f64().unwrap()
    };
    let body = json!({ "netlist": netlist("kit/osdi/part.osdi") });
    assert!((volts(&body) - 2.0).abs() < 1e-9);
    // Which source was read is told, by its place in the library.
    let note = json!(["the Verilog-A source `kit/verilog-a/part/part.va` gives the model `part`"]);
    assert_eq!(check(&server, &netlist("kit/osdi/part.osdi"))["notes"], note);
    assert_eq!(server.get(&server.done(&body)).json()["notes"], note);
    let files = json!({ "mine/verilog-a/part/part.va": source(3000) });
    for name in ["mine/part.osdi", "./mine/part.osdi"] {
        let body = json!({ "netlist": netlist(name), "files": files });
        assert!((volts(&body) - 3.0).abs() < 1e-9, "{name}");
    }
}

#[test]
fn statements_that_write_are_refused_or_do_not_write() {
    let disk = Disk::new();
    let target = disk.0.join("written");
    let server = with_library(&disk.library());
    let shown = target.display();
    for script in [
        format!("write {shown} all"),
        format!("wrdata {shown} v(in)"),
        format!("shell touch {shown}"),
        format!("echo x > {shown}"),
        format!("source {shown}"),
        format!("pre_osdi {shown}"),
    ] {
        let netlist = format!("t\nR1 in 0 1\n.op\n.control\nrun\n{script}\n.endc\n.end\n");
        let answer = check(&server, &netlist);
        assert_eq!(answer["valid"], false, "{script}");
        assert!(answer.to_string().contains("E1001"), "{answer}");
        let job = server.submit(&json!({ "netlist": netlist }));
        assert_eq!(server.finish(&job)["state"], "invalid");
        // The same inside a file that is included.
        let files = json!({ "s.inc": format!(".control\n{script}\n.endc\n") });
        let netlist = "t\nR1 in 0 1\n.include s.inc\n.op\n";
        let answer = server.post("/v1/check", &json!({ "netlist": netlist, "files": files }));
        assert!(answer.json().to_string().contains("E1001"));
    }
    for statement in [
        format!(".save v(in) file={shown}"),
        format!(".print op v(in) > {shown}"),
        format!(".options rawfile={shown}"),
        format!(".tran 1n 1u > {shown}"),
        format!("V2 b 0 pwl(file={shown})"),
        format!("V2 b 0 pwl file='{shown}'"),
    ] {
        let netlist = format!("t\nR1 in 0 1\nI1 0 in 1\n{statement}\n.op\n.end\n");
        server.finish(&server.submit(&json!({ "netlist": netlist })));
    }
    assert!(!target.exists());
    let left: Vec<_> = fs::read_dir(&disk.0).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left.len(), 2, "{left:?}");
}

#[test]
fn sent_files_and_the_library_can_be_used_at_every_point() {
    let disk = Disk::new();
    let server = with_library(&disk.library());
    let netlist =
        "t\n.param i=1m\n.lib parts.lib tt\n.include mine/a.inc\n.step param i list 1m 2m\n.op\n";
    // The sent file includes one beside it, and hides one of the library.
    let files = json!({ "mine/a.inc": ".include b.inc\n", "mine/b.inc": "I1 0 in {i}\n" });
    let job = server.done(&json!({ "netlist": netlist, "files": files }));
    for (point, volts) in [(0, 2.0), (1, 4.0)] {
        let table = server.get(&format!("{job}/tables/{point}?signals=v(in)")).json();
        assert_eq!(table["columns"][0]["values"][0], volts, "{table}");
    }
    let hiding = json!({ "mine/a.inc": "I1 0 in 1m\n", "sub/r.inc": "R1 in 0 3k\n" });
    let job =
        server.done(&json!({ "netlist": netlist, "files": hiding, "parameters": { "i": 0 } }));
    let table = server.get(&format!("{job}/tables/0?signals=v(in)")).json();
    assert_eq!(table["columns"][0]["values"][0], 3.0);
    for name in ["../a", "/a", "a\\b", "", "C:a"] {
        let files = json!({ name: "" });
        let answer = server.post("/v1/jobs", &json!({ "netlist": "t", "files": files }));
        assert_eq!(answer.status, 400, "{name}");
    }
}
