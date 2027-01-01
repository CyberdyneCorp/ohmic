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
const EXAMPLES: [&str; 5] =
    ["rc_filter.c", "sweep.cpp", "control_loop.c", "errors.c", "threads.cpp"];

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
    let ran = command.output().unwrap();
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
        assert_eq!(output(&mut Command::new(program)), in_the_guide(example).1, "{example}");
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

#[test]
fn the_classes_keep_their_promises() {
    let folder = folder("wrapper");
    let sources = ["tests/wrapper.cpp", "tests/wrapper_elsewhere.cpp"];
    if let Some(program) = compile(&folder, &sources, &[]) {
        assert_eq!(output(&mut Command::new(program)), "all good\n");
    }
}

/// Memory that is read after it was freed, or lost without a way to free it, ends these programs.
#[cfg(target_os = "linux")]
#[test]
fn sanitizers_find_nothing() {
    run_examples("sanitizers", &SANITIZERS);
    let sources = ["tests/wrapper.cpp", "tests/wrapper_elsewhere.cpp"];
    if let Some(program) = compile(&folder("sanitized-wrapper"), &sources, &SANITIZERS) {
        assert_eq!(output(&mut Command::new(program)), "all good\n");
    }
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

#[cfg(target_os = "linux")]
#[test]
fn the_static_library_works() {
    let library = libraries().join("libohmic_capi.a");
    // As in `cmake/ohmic-config.cmake` and `pkgconfig/ohmic.pc`.
    let more = [library.to_str().unwrap(), "-lgcc_s", "-lutil", "-lrt", "-lpthread", "-lm", "-ldl"];
    if let Some(program) = compile(&folder("static"), &["examples/rc_filter.c"], &more) {
        assert_eq!(output(&mut Command::new(program)), in_the_guide("rc_filter.c").1);
    }
}

#[test]
fn pkg_config_finds_the_library() {
    if !has("pkg-config") || !has("cc") {
        return;
    }
    let libraries = libraries();
    let flags = output(
        Command::new("pkg-config")
            .env("PKG_CONFIG_PATH", format!("{HERE}/pkgconfig"))
            .arg(format!("--define-variable=libdir={}", libraries.display()))
            .args(["--cflags", "--libs", "ohmic"]),
    );
    let program = folder("pkg-config").join("rc_filter");
    let mut command = Command::new("cc");
    command.arg(format!("{HERE}/examples/rc_filter.c")).arg("-o").arg(&program);
    command.args(flags.split_whitespace()).arg("-lm");
    output(command.arg(format!("-Wl,-rpath,{}", libraries.display())));
    assert_eq!(output(&mut Command::new(program)), in_the_guide("rc_filter.c").1);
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
