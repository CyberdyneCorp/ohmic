//! A server on a free port, and just enough HTTP to use it.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ohmic_server::{Config, Limits, Server};
use serde_json::Value;
use tokio::sync::oneshot;

/// An RC step that is over at once.
pub(crate) const RC: &str = "RC step\nV1 in 0 pulse(0 1 0 1n 1n 1 2)\nR1 in out 1k\nC1 out 0 1u\n\
                             .tran 10u 5m\n.meas tran half when v(out)=0.5\n.end\n";
/// An oscillator that runs for hours.
pub(crate) const ENDLESS: &str =
    "Long\nV1 in 0 sin(0 1 1meg)\nR1 in out 1k\nC1 out 0 1n\n.save v(out)\n.tran 1n 1000\n.end\n";

/// An answer.
#[derive(Debug)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Answer {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        headers.find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&self.body)))
    }

    /// The code of an error.
    pub(crate) fn code(&self) -> String {
        self.json()["error"]["code"].as_str().unwrap().to_owned()
    }
}

/// Longer than a server lets a job run by default, so that a busy machine does not end a test and
/// a job that never rests shows the error of that limit.
const LONGEST_WAIT: Duration = Duration::from_secs(400);

/// A server that stops at the end of the test.
pub(crate) struct Running {
    pub(crate) address: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    pub(crate) fn with(change: impl FnOnce(&mut Config)) -> Self {
        let limits = Limits { workers: 2, ..Limits::default() };
        let mut config =
            Config { address: "127.0.0.1:0".parse().unwrap(), limits, ..Config::default() };
        change(&mut config);
        let server = Server::bind(config).unwrap();
        let address = server.address().unwrap();
        let (stop, stopped) = oneshot::channel();
        let thread = std::thread::spawn(move || {
            server.run(async { drop(stopped.await) }).unwrap();
        });
        Self { address, stop: Some(stop), thread: Some(thread) }
    }

    pub(crate) fn limited(change: impl FnOnce(&mut Limits)) -> Self {
        Self::with(|config| change(&mut config.limits))
    }

    pub(crate) fn new() -> Self {
        Self::with(|_| {})
    }

    /// Sends a request as written, with a `Host` unless there is one.
    pub(crate) fn open(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> BufReader<TcpStream> {
        let mut stream = TcpStream::connect(self.address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        let mut head = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
        if !headers.iter().any(|(name, _)| *name == "Host") {
            head += &format!("Host: {}\r\n", self.address);
        }
        if method == "POST" {
            head += &format!("Content-Length: {}\r\n", body.len());
        }
        for (name, value) in headers {
            head += &format!("{name}: {value}\r\n");
        }
        stream.write_all(format!("{head}\r\n").as_bytes()).unwrap();
        // The server may refuse a large body before it has all of it.
        let _ = stream.write_all(body);
        BufReader::new(stream)
    }

    pub(crate) fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Answer {
        read_answer(&mut self.open(method, path, headers, body))
    }

    pub(crate) fn get(&self, path: &str) -> Answer {
        self.request("GET", path, &[], &[])
    }

    pub(crate) fn post(&self, path: &str, body: &Value) -> Answer {
        let headers = [("Content-Type", "application/json")];
        self.request("POST", path, &headers, body.to_string().as_bytes())
    }

    /// Submits a job and returns its path.
    pub(crate) fn submit(&self, body: &Value) -> String {
        let answer = self.post("/v1/jobs", body);
        assert_eq!(answer.status, 202, "{}", String::from_utf8_lossy(&answer.body));
        answer.header("location").unwrap().to_owned()
    }

    /// Waits until the status of a job satisfies `ready`.
    pub(crate) fn wait(&self, job: &str, ready: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let status = self.get(job).json();
            if ready(&status) {
                return status;
            }
            assert!(start.elapsed() < LONGEST_WAIT, "{status}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits for the end of a job and returns its status.
    pub(crate) fn finish(&self, job: &str) -> Value {
        self.wait(job, |status| status["state"] != "queued" && status["state"] != "running")
    }

    /// Runs a netlist to its end and returns the path of the job.
    pub(crate) fn done(&self, body: &Value) -> String {
        let job = self.submit(body);
        let status = self.finish(&job);
        assert_eq!(status["state"], "done", "{status}");
        job
    }

    /// Stops the server and waits for it.
    pub(crate) fn stop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let result = thread.join();
            assert!(result.is_ok() || std::thread::panicking());
        }
    }
}

pub(crate) fn read_head(stream: &mut impl BufRead) -> (u16, Vec<(String, String)>) {
    let mut line = String::new();
    stream.read_line(&mut line).unwrap();
    let status = line.split(' ').nth(1).unwrap_or_else(|| panic!("{line:?}")).parse().unwrap();
    let mut headers = Vec::new();
    loop {
        line.clear();
        stream.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim_end().split_once(": ") else { break };
        headers.push((name.to_lowercase(), value.to_owned()));
    }
    (status, headers)
}

fn read_answer(stream: &mut impl BufRead) -> Answer {
    let (status, headers) = read_head(stream);
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let chunked = headers.iter().any(|(name, _)| name == "transfer-encoding");
    let body = if chunked { join_chunks(&raw) } else { raw };
    Answer { status, headers, body }
}

fn join_chunks(mut raw: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        raw.read_line(&mut size).unwrap();
        let size = usize::from_str_radix(size.trim(), 16).expect("the answer was cut off");
        if size == 0 {
            return body;
        }
        body.extend_from_slice(&raw[..size]);
        raw = &raw[size + 2..];
    }
}

/// One message of an event stream.
#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub(crate) name: String,
    pub(crate) id: Option<String>,
    pub(crate) data: Value,
}

/// The messages of a stream until it ends or `limit` have come.
pub(crate) fn read_events(stream: BufReader<TcpStream>, limit: usize) -> Vec<Event> {
    let mut events = Vec::new();
    let mut event = Event { name: String::new(), id: None, data: Value::Null };
    for line in stream.lines() {
        let Ok(line) = line else { break };
        // Lines with the sizes of the chunks have no colon and are skipped.
        match line.split_once(": ") {
            Some(("event", name)) => name.clone_into(&mut event.name),
            Some(("id", id)) => event.id = Some(id.to_owned()),
            Some(("data", data)) => {
                event.data = serde_json::from_str(data).unwrap();
                events.push(event.clone());
                event.id = None;
                if events.len() == limit {
                    break;
                }
            }
            _ => {}
        }
    }
    events
}
