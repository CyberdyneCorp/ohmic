//! `include/ohmic.h` is written by hand. These tests compare it with the exported functions, so that the
//! two cannot drift apart.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

use std::collections::BTreeMap;
use std::path::Path;

/// A function: the types of its arguments with their names, and its answer.
type Functions = BTreeMap<String, (Vec<(String, String)>, String)>;
/// The members of each struct, with their types.
type Structs = BTreeMap<String, Vec<(String, String)>>;

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

/// The header without comments and lines for the preprocessor, with single spaces.
fn header() -> String {
    let mut text = read("include/ohmic.h");
    while let Some(start) = text.find("/*") {
        let end = start + text[start..].find("*/").unwrap() + 2;
        text.replace_range(start..end, " ");
    }
    let lines = text.lines().filter(|line| !line.trim_start().starts_with('#'));
    let text = lines.collect::<Vec<_>>().join(" ").replace("extern \"C\" {", "");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `const char *name` as its type `const char *` and the name.
fn declaration(text: &str) -> (String, String) {
    let text = text.trim();
    if let Some(array) = text.strip_suffix("[2]") {
        let (name, element) = declaration(array);
        return (name, format!("{element} [2]"));
    }
    let start = text.rfind(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap() + 1;
    (text[start..].to_owned(), spaced(&text[..start]))
}

/// A type with one space between its parts, as in `const char * const *`.
fn spaced(text: &str) -> String {
    text.replace('*', " * ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn header_functions() -> Functions {
    let header = header();
    let mut found = Functions::new();
    for statement in header.split(';').filter(|text| !text.contains("typedef")) {
        let Some((before, rest)) = statement.split_once('(') else { continue };
        let arguments = rest.rsplit_once(')').unwrap().0;
        let (name, answer) = declaration(before);
        let arguments = arguments.split(',').filter(|text| text.trim() != "void");
        found.insert(name, (arguments.map(declaration).collect(), answer));
    }
    found
}

/// The type of C for one of Rust.
fn c_type(rust: &str) -> String {
    let rust = rust.trim();
    // `*const T` in Rust is `const T *` in C, and with a pointer inside `T * const *`.
    for (start, qualifier) in [("*const ", "const"), ("*mut ", "")] {
        if let Some(inner) = rust.strip_prefix(start) {
            let inner_c = c_type(inner);
            let is_pointer = inner.trim().starts_with('*');
            return spaced(&match (is_pointer, qualifier) {
                (_, "") => format!("{inner_c} *"),
                (true, _) => format!("{inner_c} const *"),
                (false, _) => format!("const {inner_c} *"),
            });
        }
    }
    if let Some(element) = rust.strip_prefix('[').and_then(|rust| rust.strip_suffix("; 2]")) {
        return format!("{} [2]", c_type(element));
    }
    match rust {
        "c_char" => "char",
        "c_void" => "void",
        "f64" => "double",
        "i32" => "int32_t",
        "u32" => "uint32_t",
        "u64" => "uint64_t",
        "usize" => "size_t",
        "Option<OhmicProgressFn>" => "ohmic_progress_fn",
        "Option<OhmicRowsFn>" => "ohmic_rows_fn",
        handle => return snake(handle),
    }
    .to_owned()
}

/// `OhmicRunOptions` as `ohmic_run_options`.
fn snake(name: &str) -> String {
    assert!(name.starts_with("Ohmic"), "the test does not know the type `{name}`");
    let mut made = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !made.is_empty() {
            made.push('_');
        }
        made.push(letter.to_ascii_lowercase());
    }
    made
}

fn members(text: &str, separator: char) -> Vec<(String, String)> {
    let parts = text.split(separator).map(str::trim).filter(|part| !part.is_empty());
    let member = |part: &str| {
        let (name, kind) = part.split_once(':').unwrap();
        // `yield` is a word of Rust.
        let name = name.trim_start_matches("pub ").trim().trim_end_matches('_');
        (name.to_owned(), c_type(kind))
    };
    parts.map(member).collect()
}

fn exported_functions() -> Functions {
    let mut found = Functions::new();
    let files = [
        "circuit",
        "general",
        "layouts",
        "live",
        "messages",
        "results",
        "specifications",
        "tables",
    ];
    for file in files {
        let source = read(&format!("src/exports/{file}.rs"));
        let exported = source.split("#[unsafe(no_mangle)]\n").skip(1);
        for text in exported {
            let text = text.trim_start_matches("pub ").trim_start_matches("unsafe ");
            let text = text.strip_prefix("extern \"C\" fn ").expect("an exported function of C");
            let (name, rest) = text.split_once('(').unwrap();
            let (arguments, rest) = rest.split_once(')').unwrap();
            let answer = rest.split_once('{').unwrap().0.trim();
            let answer = answer.strip_prefix("->").map_or("void".to_owned(), c_type);
            found.insert(name.to_owned(), (members(arguments, ','), answer));
        }
    }
    found
}

/// Every function that answers `int32_t` in Rust has a status, but for these.
fn is_status(name: &str) -> bool {
    !(name.starts_with("ohmic_table_is")
        || name.starts_with("ohmic_table_has")
        || ["ohmic_messages_severity", "ohmic_messages_about"].contains(&name))
}

#[test]
fn the_header_has_every_function_with_its_arguments() {
    let mut exported = exported_functions();
    for (name, (arguments, answer)) in &mut exported {
        if answer == "int32_t" && is_status(name) {
            *answer = "ohmic_status".to_owned();
        }
        if name == "ohmic_status_name" {
            arguments[0].1 = "ohmic_status".to_owned();
        }
    }
    let header = header_functions();
    assert!(exported.len() > 100, "{} functions", exported.len());
    let names = |functions: &Functions| functions.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&header), names(&exported));
    for (name, function) in &exported {
        assert_eq!(&header[name], function, "{name}");
        assert!(name.starts_with("ohmic_"), "{name}");
    }
}

#[test]
fn structs_have_the_same_members() {
    let header = header();
    let mut in_header = Structs::new();
    for text in header.split("typedef struct ").skip(1) {
        // Handles have no members.
        let Some((name, rest)) = text.split_once(" {") else { continue };
        if name.contains(';') {
            continue;
        }
        let body = rest.split_once('}').unwrap().0;
        let parts = body.split(';').map(str::trim).filter(|part| !part.is_empty());
        in_header.insert(name.to_owned(), parts.map(declaration).collect());
    }

    let source = read("src/border.rs") + &read("src/records.rs");
    let mut in_rust = Structs::new();
    for text in source.split("#[repr(C)]\npub struct ").skip(1) {
        let (name, rest) = text.split_once(" {").unwrap();
        let body = rest.split_once("\n}").unwrap().0;
        let lines = body.lines().filter(|line| !line.trim_start().starts_with("///"));
        in_rust.insert(snake(name), members(&lines.collect::<String>(), ','));
    }
    assert_eq!(in_rust.len(), 43);
    assert_eq!(in_header, in_rust);
}

/// The numbers in `enum { ... }`, without the prefix `OHMIC_`.
fn header_constants() -> BTreeMap<String, i32> {
    let header = header();
    let bodies = header.split("enum {").skip(1).map(|text| text.split_once('}').unwrap().0);
    let constant = |text: &str| {
        let (name, value) = text.split_once('=').unwrap();
        let name = name.trim().strip_prefix("OHMIC_").unwrap();
        (name.to_owned(), value.trim().parse().unwrap())
    };
    bodies.flat_map(|body| body.split(',')).map(constant).collect()
}

/// The numbers of `enum name` in a file, with names as in C.
fn rust_constants(file: &str, name: &str, prefix: &str) -> Vec<(String, i32)> {
    let source = read(file);
    let body =
        source.split_once(&format!("enum {name} {{\n")).unwrap().1.split_once("\n}").unwrap().0;
    let lines = body.lines().filter(|line| line.contains(" = "));
    let constant = |line: &str| {
        let (name, value) = line.trim().trim_end_matches(',').split_once(" = ").unwrap();
        let mut made = prefix.to_owned();
        for (place, letter) in name.char_indices() {
            if letter.is_uppercase() && place > 0 {
                made.push('_');
            }
            made.push(letter.to_ascii_uppercase());
        }
        (made, value.parse().unwrap())
    };
    lines.map(constant).collect()
}

#[test]
fn constants_have_the_same_numbers() {
    let mut expected = rust_constants("src/failure.rs", "Status", "");
    assert_eq!(expected.len(), 9);
    expected.extend(rust_constants("src/messages.rs", "About", "ABOUT_"));
    for (name, prefix) in [
        ("Judgement", ""),
        ("Early", ""),
        ("SearchEnd", "SEARCH_"),
        ("Basis", "FROM_"),
        ("Kind", "EFFECT_"),
        ("Does", "FAULT_"),
        ("Same", ""),
    ] {
        expected.extend(rust_constants("src/trees.rs", name, prefix));
    }
    expected.extend(rust_constants("src/rows.rs", "Event", "ROWS_"));
    expected.extend([("WARNING".to_owned(), 1), ("ERROR".to_owned(), 2)]);
    assert_eq!(header_constants(), expected.into_iter().collect());
}

#[test]
fn versions_agree() {
    let header = read("include/ohmic.h");
    let version = format!("#define OHMIC_VERSION \"{}\"\n", env!("CARGO_PKG_VERSION"));
    assert!(header.contains(&version), "set OHMIC_VERSION in ohmic.h");
    let abi = format!("#define OHMIC_ABI_VERSION {}\n", ohmic_capi::ohmic_abi_version());
    assert!(header.contains(&abi), "set OHMIC_ABI_VERSION in ohmic.h");
    for name in ["ohmic.pc", "ohmic-static.pc"] {
        let package = read(&format!("pkgconfig/{name}"));
        assert!(package.contains(&format!("\nVersion: {}\n", env!("CARGO_PKG_VERSION"))), "{name}");
    }
    let config = read("cmake/ohmic-config-version.cmake");
    let version = format!("set(PACKAGE_VERSION \"{}\")\n", env!("CARGO_PKG_VERSION"));
    assert!(config.contains(&version), "ohmic-config-version.cmake");
    // CMake refuses a library of another series than the one that a project asks for.
    let series = [env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR")].join(".");
    for file in ["cmake/ohmic-config.cmake", "examples/cmake/CMakeLists.txt"] {
        assert!(read(file).contains(&format!("find_package(ohmic {series} CONFIG")), "{file}");
    }
}

#[test]
fn every_function_has_a_test() {
    let tests = [
        "common/mod",
        "interface",
        "layouts",
        "misuse",
        "process",
        "rows",
        "specifications",
        "threads",
    ];
    let tests: String = tests.iter().map(|file| read(&format!("tests/{file}.rs"))).collect();
    let header = read("include/ohmic.hpp");
    for name in header_functions().keys().filter(|name| *name != "ohmic_abi_version") {
        assert!(tests.contains(&format!("{name}(")), "no test calls {name}");
        assert!(header.contains(name.as_str()), "ohmic.hpp does not use {name}");
    }
}

/// The names of all crates that the library contains.
fn linked_crates() -> Vec<String> {
    let mut command = std::process::Command::new(env!("CARGO"));
    command.args(["tree", "--offline", "--locked", "--package", "ohmic-capi", "--prefix", "none"]);
    command.args(["--edges", "normal,no-proc-macro", "--format", "{p}"]);
    let ran = command.current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    let linked = String::from_utf8(ran.stdout).unwrap();
    linked.lines().filter_map(|line| line.split_whitespace().next()).map(str::to_owned).collect()
}

/// `THIRD-PARTY.md` has to name every crate of others that the library contains.
#[test]
fn every_linked_crate_is_listed_with_its_licence() {
    let listed = read("THIRD-PARTY.md");
    for name in linked_crates() {
        let is_listed = name.starts_with("ohmic-") || listed.contains(&format!("`{name}`"));
        assert!(is_listed, "add `{name}` to THIRD-PARTY.md");
    }
    for link in listed.split("](licenses/").skip(1) {
        assert!(!read(&format!("licenses/{}", link.split_once(')').unwrap().0)).is_empty());
    }
}

/// The guide promises that nothing makes machine code or loads some, which iOS would refuse, and that no
/// script or other program is run.
#[test]
fn nothing_that_makes_or_loads_code_is_linked() {
    let linked = linked_crates();
    assert!(linked.iter().any(|name| name == "ohmic-veriloga"), "{linked:?}");
    for name in linked {
        let of_ours = ["ohmic-gpu", "ohmic-control", "ohmic-server", "ohmic"];
        let of_others = ["wgpu", "naga", "cranelift", "llvm", "inkwell", "libloading", "dynasm"];
        let is_wrong =
            of_ours.contains(&&*name) || of_others.iter().any(|one| name.starts_with(one));
        assert!(!is_wrong, "docs/library/c.md says that the library does not have `{name}`");
    }
}
