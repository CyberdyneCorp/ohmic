//! `ohmic serve` as a program.
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]
#![cfg(feature = "server")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const SECRET: &str = "a-token-for-this-test-only";

struct Server {
    process: Child,
    address: String,
    /// What it has printed so far.
    printed: String,
}

impl Server {
    fn start(token: Option<&str>) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
        command.args(["serve", "--port", "0"]).env_remove("OHMIC_TOKEN").stderr(Stdio::piped());
        if let Some(token) = token {
            command.env("OHMIC_TOKEN", token);
        }
        let mut process = command.spawn().unwrap();
        let mut printed = String::new();
        BufReader::new(process.stderr.take().unwrap()).read_line(&mut printed).unwrap();
        let address = printed.split("http://").nth(1).unwrap().split(',').next().unwrap();
        Self { address: address.to_owned(), process, printed }
    }

    /// The status and the body of an answer.
    fn send(&self, method: &str, path: &str, body: &str) -> (u16, Vec<u8>) {
        let mut stream = TcpStream::connect(&self.address).unwrap();
        // With HTTP/1.0 the body arrives without the sizes of its chunks.
        let request = format!(
            "{method} {path} HTTP/1.0\r\nHost: {}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            self.address,
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let end = answer.windows(4).position(|bytes| bytes == b"\r\n\r\n").unwrap();
        let status = String::from_utf8_lossy(&answer[9..12]).parse().unwrap();
        (status, answer.split_off(end + 4))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn results_are_byte_for_byte_those_of_run() {
    let server = Server::start(None);
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in ["rectifier.cir", "common_emitter.cir", "rc_step.cir"] {
        let path = examples.join(name);
        let netlist = std::fs::read_to_string(&path).unwrap();
        let netlist: String = netlist
            .chars()
            .map(|c| match c {
                '\n' => "\\n".to_owned(),
                '\r' => "\\r".to_owned(),
                '\t' => "\\t".to_owned(),
                '"' | '\\' => format!("\\{c}"),
                _ => c.to_string(),
            })
            .collect();
        let body = format!("{{\"netlist\":\"{netlist}\"}}");
        let (status, answer) = server.send("POST", "/v1/jobs", &body);
        assert_eq!(status, 202);
        let answer = String::from_utf8(answer).unwrap();
        let id = answer.split("\"id\":\"").nth(1).unwrap().split('"').next().unwrap();
        let job = format!("/v1/jobs/{id}");
        let start = Instant::now();
        while !String::from_utf8_lossy(&server.send("GET", &job, "").1).contains("\"done\"") {
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(20));
        }
        // `run` writes the tables one after another into one file.
        for format in ["raw", "csv"] {
            let file = std::env::temp_dir()
                .join(format!("ohmic-serve-{}-{name}.{format}", std::process::id()));
            let run = Command::new(env!("CARGO_BIN_EXE_ohmic"))
                .args(["run", "-q", "-o"])
                .args([&file, &path])
                .output()
                .unwrap();
            assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
            let written = std::fs::read(&file).unwrap();
            std::fs::remove_file(&file).unwrap();
            let mut parts = Vec::new();
            for table in 0.. {
                let path = format!("{job}/tables/{table}?format={format}");
                let (status, part) = server.send("GET", &path, "");
                if status == 404 {
                    break;
                }
                parts.push(part);
            }
            assert!(!parts.is_empty());
            let gap: &[u8] = if format == "csv" { b"\n" } else { b"" };
            assert!(parts.join(gap) == written, "{name} {format}");
        }
    }
}

#[test]
fn the_token_comes_from_the_environment_and_is_not_printed() {
    let server = Server::start(Some(SECRET));
    assert!(server.printed.contains("with a token") && !server.printed.contains(SECRET));
    assert_eq!(server.send("GET", "/v1/version", "").0, 401);
    assert_eq!(server.send("GET", "/v1/health", "").0, 200);
}

#[test]
fn careless_settings_are_refused() {
    for (arguments, token, reason) in [
        (&["--host", "0.0.0.0"][..], None, "token"),
        (&[], Some(""), "OHMIC_TOKEN"),
        (&[], Some("short"), "OHMIC_TOKEN"),
        (&["--token-file", "/no/such/file"], None, "/no/such/file"),
        (&["--library", "/no/such/folder"], None, "cannot start"),
        (&["--jobs", "0"], None, "cannot start"),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ohmic"));
        command.args(["serve", "--port", "0"]).args(arguments).env_remove("OHMIC_TOKEN");
        if let Some(token) = token {
            command.env("OHMIC_TOKEN", token);
        }
        let output = command.output().unwrap();
        let printed = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && printed.contains(reason), "{arguments:?}: {printed}");
    }
}
