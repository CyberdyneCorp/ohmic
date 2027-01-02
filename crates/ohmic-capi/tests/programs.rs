//! Compiles programs in C and C++ with the compiler of the system and runs them.
//!
//! Without a compiler, or another tool that a test needs, the test says so and passes. With
//! `OHMIC_REQUIRE_CC` it fails instead, so that CI cannot skip it unseen.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

const C_FLAGS: [&str; 8] = [
    "-std=c99",
    "-pedantic-errors",
    "-Wall",
    "-Wextra",
    "-Wconversion",
    "-Wshadow",
    "-Wstrict-prototypes",
    "-Werror",
];
const CPP_FLAGS: [&str; 7] =
    ["-std=c++20", "-Wall", "-Wextra", "-Wpedantic", "-Wconversion", "-Wshadow", "-Werror"];
#[cfg(target_os = "linux")]
const SANITIZERS: [&str; 3] = ["-g", "-fsanitize=address,undefined", "-fno-sanitize-recover=all"];
const EXAMPLES: [&str; 8] = [
    "rc_filter.c",
    "sweep.cpp",
    "control_loop.c",
    "errors.c",
    "rows.c",
    "limits.c",
    "layout.c",
    "threads.cpp",
];

const HERE: &str = env!("CARGO_MANIFEST_DIR");

/// Whether a tool is there. Otherwise the test says that it skips.
fn has(tool: &str) -> bool {
    let is_there =
        Command::new(tool).arg("--version").output().is_ok_and(|ran| ran.status.success());
    if !is_there {
        let is_needed = std::env::var_os("OHMIC_REQUIRE_CC").is_some_and(|value| !value.is_empty());
        assert!(!is_needed, "OHMIC_REQUIRE_CC is set, and there is no `{tool}`");
        eprintln!("skipped: there is no `{tool}`");
    }
    is_there
}

fn tool(variable: &str, usual: &str) -> String {
    std::env::var(variable).unwrap_or_else(|_| usual.to_owned())
}

/// A new folder for the files of one test.
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("capi-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The folder with the newest shared library that Cargo has made for this test.
fn libraries() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    // Up to Cargo 1.99 it lies beside the test, and later in a folder of its own for each build:
    // `build/ohmic-capi/HASH/out`.
    let mut folders = vec![test.parent().unwrap().to_owned()];
    let builds = test.ancestors().nth(3).unwrap();
    folders.extend(builds.read_dir().unwrap().map(|entry| entry.unwrap().path().join("out")));
    let name = format!("libohmic_capi{}", std::env::consts::DLL_SUFFIX);
    let made =
        |folder: &PathBuf| folder.join(&name).metadata().and_then(|file| file.modified()).ok();
    folders.retain(|folder| made(folder).is_some());
    folders.into_iter().max_by_key(made).expect("Cargo makes the shared library for these tests")
}

/// Runs a command that must work, and returns what it printed.
fn output(command: &mut Command) -> String {
    // Cargo names folders in it where an older library may lie, which would win over `-rpath`.
    let ran = command.env_remove("LD_LIBRARY_PATH").output().unwrap();
    let errors = String::from_utf8_lossy(&ran.stderr);
    let printed = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(ran.status.success(), "{command:?}: {}\n{printed}{errors}", ran.status);
    printed
}

/// Compiles files of one language into a program. `None` without a compiler.
fn compile(folder: &Path, sources: &[&str], more: &[&str]) -> Option<PathBuf> {
    let is_c = sources[0].ends_with(".c");
    let compiler = if is_c { tool("CC", "cc") } else { tool("CXX", "c++") };
    if !has(&compiler) {
        return None;
    }
    let program = folder.join(Path::new(sources[0]).file_stem().unwrap());
    let libraries = libraries();
    let mut command = Command::new(compiler);
    command
        .args(if is_c { &C_FLAGS[..] } else { &CPP_FLAGS[..] })
        .arg("-I")
        .arg(format!("{HERE}/include"));
    command.args(sources.iter().map(|source| Path::new(HERE).join(source)));
    command.arg("-o").arg(&program).args(more);
    if !more.iter().any(|argument| argument.ends_with(".a")) {
        command.arg("-L").arg(&libraries).arg("-lohmic_capi");
        command.arg(format!("-Wl,-rpath,{}", libraries.display()));
    }
    output(command.arg("-lm").arg("-pthread"));
    Some(program)
}

/// The program as the guide shows it, and what the guide says that it prints.
fn in_the_guide(example: &str) -> (String, String) {
    let guide = std::fs::read_to_string(format!("{HERE}/../../docs/library/c.md")).unwrap();
    let source = std::fs::read_to_string(format!("{HERE}/examples/{example}")).unwrap();
    let language = example.rsplit('.').next().unwrap();
    let block = format!("```{language}\n{source}```\n\nIt prints:\n\n```text\n");
    let (_, after) = guide.split_once(&block).unwrap_or_else(|| {
        panic!("the guide does not show examples/{example} as it is, with what it prints")
    });
    (source, after.split_once("```").unwrap().0.to_owned())
}

fn run_examples(name: &str, more: &[&str]) {
    let folder = folder(name);
    for example in EXAMPLES {
        let Some(program) = compile(&folder, &[&format!("examples/{example}")], more) else {
            return;
        };
        // Some of them read other examples of the repository.
        let printed = output(Command::new(program).current_dir(format!("{HERE}/../..")));
        assert_eq!(printed, in_the_guide(example).1, "{example}");
    }
}

#[test]
fn examples_print_what_the_guide_says() {
    run_examples("examples", &[]);
}

#[test]
fn the_guide_shows_every_example() {
    let mut files: Vec<_> = Path::new(HERE)
        .join("examples")
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != "cmake")
        .collect();
    let mut known = EXAMPLES.map(str::to_owned).to_vec();
    files.sort();
    known.sort();
    assert_eq!(files, known);
    for example in EXAMPLES {
        assert!(!in_the_guide(example).0.is_empty());
    }
}

/// Only CI on macOS compiles it, with `tools/test_apple.py`.
#[test]
fn the_guide_shows_the_program_in_swift() {
    let guide = std::fs::read_to_string(format!("{HERE}/../../docs/library/c.md")).unwrap();
    let source = std::fs::read_to_string(format!("{HERE}/apple/main.swift")).unwrap();
    assert!(guide.contains(&format!("```swift\n{source}```\n\nIt prints `ends at 4.966 V`.\n")));
}

#[test]
fn the_program_of_the_tutorial_prints_what_the_lesson_says() {
    let lesson = std::fs::read_to_string(format!("{HERE}/../../docs/tutorial/python.md")).unwrap();
    let (_, after) = lesson.split_once("```cpp\n").unwrap();
    let (program, after) = after.split_once("```\n\nIt prints:\n\n```text\n").unwrap();
    let folder = folder("tutorial");
    let source = folder.join("amplifier.cpp");
    std::fs::write(&source, program).unwrap();
    if let Some(program) = compile(&folder, &[source.to_str().unwrap()], &[]) {
        assert_eq!(output(&mut Command::new(program)), after.split_once("```").unwrap().0);
    }
}

/// Runs `tests/wrapper.cpp`, which needs a file with a specification.
fn run_wrapper(name: &str, more: &[&str]) {
    let folder = folder(name);
    let sources = ["tests/wrapper.cpp", "tests/wrapper_elsewhere.cpp"];
    let Some(program) = compile(&folder, &sources, more) else { return };
    let netlist = "A divider\n.param r2=1k\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {r2}\n.op\n\
                   .meas op level find v(out)\n";
    std::fs::write(folder.join("divider.cir"), netlist).unwrap();
    let specification = ".title Divider\n.netlist divider.cir\n.limit level min=4.9 max=5.1\n\
                         .variable r2 min=900 max=1.1k\n.tolerance r1 tol=1%\n.faults\n";
    let path = folder.join("divider.spec");
    std::fs::write(&path, specification).unwrap();
    assert_eq!(output(Command::new(program).arg(path)), "all good\n");
}

#[test]
fn the_classes_keep_their_promises() {
    run_wrapper("wrapper", &[]);
}

/// Memory that is read after it was freed, or lost without a way to free it, ends these programs.
#[cfg(target_os = "linux")]
#[test]
fn sanitizers_find_nothing() {
    run_examples("sanitizers", &SANITIZERS);
    run_wrapper("sanitized-wrapper", &SANITIZERS);
}

/// Without this, the test above could pass because the sanitizers do not see memory of the library.
#[cfg(target_os = "linux")]
#[test]
fn sanitizers_notice_a_mistake() {
    let folder = folder("use-after-free");
    let Some(program) = compile(&folder, &["tests/use_after_free.c"], &SANITIZERS) else { return };
    let ran = Command::new(program).output().unwrap();
    let errors = String::from_utf8_lossy(&ran.stderr);
    assert!(!ran.status.success() && errors.contains("heap-use-after-free"), "{errors}");
}

/// Runs `tests/rows_memory.c`, and returns what it printed. `None` without a compiler.
#[cfg(target_os = "linux")]
fn rows_memory(name: &str, arguments: &[&str]) -> Option<(String, PathBuf)> {
    let folder = folder(name);
    let program = compile(&folder, &["tests/rows_memory.c"], &[])?;
    let raw = folder.join("long.raw");
    let mut command = Command::new(program);
    command.arg(arguments[0]).arg(&raw).args(&arguments[1..]);
    Some((output(&mut command), raw))
}

/// Ten times the rows need no more memory if they go to a file, but do if the results keep them.
#[cfg(target_os = "linux")]
#[test]
fn memory_does_not_grow_with_rows_that_go_to_a_file() {
    let measure = |seconds: &str, mode: &str| {
        let (printed, raw) = rows_memory(&format!("memory-{mode}-{seconds}"), &[seconds, mode])?;
        let (rows, memory) = printed.trim().split_once(' ').unwrap();
        let (rows, memory): (usize, usize) = (rows.parse().unwrap(), memory.parse().unwrap());
        // Four numbers in each row, and a heading.
        let size = raw.metadata().unwrap().len() as usize;
        assert!((32 * rows..32 * rows + 2000).contains(&size), "{rows} rows in {size} bytes");
        std::fs::remove_file(raw).unwrap();
        Some((rows, memory))
    };
    let Some((few, little)) = measure("0.05", "discard") else { return };
    let (many, much) = measure("0.5", "discard").unwrap();
    assert!(few >= 50_000 && many >= 500_000, "{few} and {many}");
    // The rows alone take 16 MB, and blocks wait for the function in no more than 2 MB.
    assert!(much < little + 6_000, "{little} KiB, then {much} KiB");
    let (_, kept) = measure("0.5", "keep").unwrap();
    assert!(kept > much + 10_000, "{much} KiB without the rows, and {kept} KiB with them");
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_is_an_error_with_results() {
    let Some((printed, raw)) = rows_memory("full", &["0.05", "keep", "100000"]) else { return };
    assert!(printed.starts_with("file: tran: cannot write results: "), "{printed}");
    assert!(printed.ends_with("results are there\n"), "{printed}");
    assert!(raw.metadata().unwrap().len() <= 100_000);
}

/// What a program with the static library needs, as in `cmake/ohmic-config.cmake`. On macOS that is in the
/// library of the system, with which every program is linked.
const SYSTEM_LIBRARIES: &[&str] = if cfg!(target_os = "linux") {
    &["-lgcc_s", "-lutil", "-lrt", "-lpthread", "-lm", "-ldl"]
} else {
    &[]
};

fn with_static_library(run: impl FnOnce(&[&str])) {
    let library = libraries().join("libohmic_capi.a");
    run(&[&[library.to_str().unwrap()], SYSTEM_LIBRARIES].concat());
}

#[test]
fn examples_work_with_the_static_library() {
    with_static_library(|more| run_examples("static", more));
}

/// The program that CI runs in the simulator of iOS.
#[test]
fn the_program_for_ios_works_here_too() {
    with_static_library(|more| {
        let Some(program) = compile(&folder("apple"), &["tests/apple/program.c"], more) else {
            return;
        };
        let printed = output(Command::new(program).arg(format!("{HERE}/tests/apple")));
        assert!(printed.ends_with("\nall good\n"), "{printed}");
    });
}

/// Compiles the first example with the flags of pkg-config, and runs it.
fn with_pkg_config(package: &str, more: &[String]) {
    if !has("pkg-config") || !has("cc") {
        return;
    }
    let flags = output(
        Command::new("pkg-config")
            .env("PKG_CONFIG_PATH", format!("{HERE}/pkgconfig"))
            .arg(format!("--define-variable=libdir={}", libraries().display()))
            .args(["--cflags", "--libs", package]),
    );
    let program = folder(&format!("pkg-config-{package}")).join("rc_filter");
    let mut command = Command::new("cc");
    command.arg(format!("{HERE}/examples/rc_filter.c")).arg("-o").arg(&program);
    output(command.args(flags.split_whitespace()).args(more));
    assert_eq!(output(&mut Command::new(program)), in_the_guide("rc_filter.c").1);
}

#[test]
fn pkg_config_finds_the_library() {
    with_pkg_config("ohmic", &["-lm".into(), format!("-Wl,-rpath,{}", libraries().display())]);
}

#[test]
fn pkg_config_finds_the_static_library() {
    with_pkg_config("ohmic-static", &[]);
}

#[test]
fn cmake_builds_its_example() {
    if !has("cmake") || !has("cc") || !has("c++") {
        return;
    }
    let folder = folder("cmake");
    let mut configure = Command::new("cmake");
    configure.arg("-S").arg(format!("{HERE}/examples/cmake")).arg("-B").arg(&folder);
    configure.arg(format!("-DOHMIC_LIBRARY_DIR={}", libraries().display()));
    output(configure.env("HOME", &folder));
    output(Command::new("cmake").env("HOME", &folder).arg("--build").arg(&folder));
    for (program, example) in
        [("rc_filter", "rc_filter.c"), ("sweep", "sweep.cpp"), ("threads_static", "threads.cpp")]
    {
        assert_eq!(output(&mut Command::new(folder.join(program))), in_the_guide(example).1);
    }
}
