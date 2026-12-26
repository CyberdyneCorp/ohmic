//! The Python programs in the documentation print what the text says.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![cfg(all(unix, feature = "server"))]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Where programs in the documentation expect the server.
const ADDRESS: &str = "127.0.0.1:8088";

/// A program, and the text that follows its block.
struct Example {
    line: usize,
    program: String,
    after: String,
}

fn examples(page: &str) -> Vec<Example> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs").join(page);
    let text = std::fs::read_to_string(path).unwrap();
    text.match_indices("```python\n")
        .map(|(at, fence)| {
            let (program, after) = text[at + fence.len()..].split_once("\n```\n").unwrap();
            let line = text[..at].lines().count() + 1;
            Example { line, program: program.to_owned(), after: after.trim_start().to_owned() }
        })
        .collect()
}

impl Example {
    /// What the page promises: a block after `It prints:`, or a few words in the line itself.
    fn promised(&self) -> &str {
        let block = self.after.strip_prefix("It prints:\n\n```text\n");
        let block = block.and_then(|rest| rest.split("\n```").next());
        let words = self.after.strip_prefix("It prints `").and_then(|rest| rest.split('`').next());
        block.or(words).unwrap_or_else(|| panic!("line {}: say what it prints", self.line))
    }

    /// Runs the program where `ohmic` is the one under test.
    fn printed(&self, server: &Server) -> String {
        let folder = Path::new(env!("CARGO_BIN_EXE_ohmic")).parent().unwrap().to_owned();
        let others = std::env::var_os("PATH").unwrap_or_default();
        let folders = std::iter::once(folder).chain(std::env::split_paths(&others));
        let path = std::env::join_paths(folders.collect::<Vec<PathBuf>>()).unwrap();
        let mut python = Command::new("python3")
            .args(["-I", "-"])
            .env("PATH", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("this test needs python3: {error}"));
        let program = self.program.replace(ADDRESS, &server.address);
        python.stdin.take().unwrap().write_all(program.as_bytes()).unwrap();
        let ran = python.wait_with_output().unwrap();
        let errors = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "line {}: {errors}", self.line);
        String::from_utf8(ran.stdout).unwrap()
    }
}

/// `ohmic serve` on a free port.
struct Server {
    process: Child,
    address: String,
}

impl Server {
    fn start() -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_ohmic"))
            .args(["serve", "--port", "0"])
            .env_remove("OHMIC_TOKEN")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut printed = String::new();
        BufReader::new(process.stderr.take().unwrap()).read_line(&mut printed).unwrap();
        let address = printed.split("http://").nth(1).unwrap().split(',').next().unwrap();
        Self { address: address.to_owned(), process }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn python_programs_print_what_the_text_says() {
    let server = Server::start();
    for (page, least) in [("library/other-languages.md", 5), ("guide/server.md", 1)] {
        let examples = examples(page);
        assert!(examples.len() >= least, "{page} has only {} programs", examples.len());
        for example in examples {
            let printed = example.printed(&server);
            assert_eq!(printed.trim_end(), example.promised(), "{page}, line {}", example.line);
        }
    }
}
