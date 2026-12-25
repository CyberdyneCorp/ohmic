//! What the operator decides.

use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use subtle::ConstantTimeEq;

/// Shortest secret that is accepted.
const SHORTEST_TOKEN: usize = 16;

/// Where the server listens, whom it answers and how much it gives away.
#[derive(Clone, Debug)]
pub struct Config {
    /// The address to listen on. Only this computer can reach the default.
    pub address: SocketAddr,
    /// The secret that every request must carry, if there is one.
    pub token: Option<Token>,
    /// Listen on an address that others can reach without asking for a token.
    pub open_to_everyone: bool,
    /// A folder whose files netlists may include.
    pub library: Option<PathBuf>,
    /// Origins of web pages that may use the server, such as
    /// `https://lab.example.com`.
    pub origins: Vec<String>,
    /// What one request, one job and all jobs together may use.
    pub limits: Limits,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, 8088)),
            token: None,
            open_to_everyone: false,
            library: None,
            origins: Vec::new(),
            limits: Limits::default(),
        }
    }
}

impl Config {
    /// Refuses settings that are unsafe or cannot work.
    pub(crate) fn check(&self) -> Result<(), String> {
        if !self.address.ip().is_loopback() && self.token.is_none() && !self.open_to_everyone {
            return Err(format!(
                "other computers can reach {}, so a token is needed; set one, or say explicitly \
                 that everyone may use the server",
                self.address
            ));
        }
        if let Some(origin) = self.origins.iter().find(|origin| !is_origin(origin)) {
            return Err(format!(
                "`{origin}` is not an origin; write it like `https://lab.example.com`"
            ));
        }
        let Limits { workers, queue, jobs, body, .. } = self.limits;
        if [workers, queue, jobs, body].contains(&0) {
            return Err("every limit must be at least 1".to_owned());
        }
        Ok(())
    }
}

/// A scheme and a host, without a path. `*` would undo the protection.
fn is_origin(text: &str) -> bool {
    let host = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://"));
    host.is_some_and(|host| {
        !host.is_empty() && host.bytes().all(|b| b.is_ascii_graphic() && !b"/*,\"".contains(&b))
    })
}

/// What a client may use up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Jobs that run at the same time, each on one thread.
    pub workers: usize,
    /// Jobs that may wait for a thread.
    pub queue: usize,
    /// Jobs that are remembered, finished ones included.
    pub jobs: usize,
    /// Bytes of one request.
    pub body: usize,
    /// Elements of one circuit after subcircuits are expanded.
    pub elements: usize,
    /// Node voltages and branch currents of one circuit.
    pub unknowns: usize,
    /// Points of one `.step` sweep.
    pub points: usize,
    /// Numbers that the results of one job may hold, at 8 bytes each.
    pub job_values: usize,
    /// Numbers that the results of all jobs may hold.
    pub total_values: usize,
    /// How long one job may run, compiling included.
    pub run_time: Duration,
    /// How long results are kept after a job ended.
    pub keep: Duration,
    /// Clients that may follow jobs live at the same time.
    pub followers: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            workers: std::thread::available_parallelism().map_or(1, usize::from),
            queue: 64,
            jobs: 256,
            body: 4 << 20,
            elements: 100_000,
            unknowns: 50_000,
            points: 1_000,
            job_values: 32 << 20,
            total_values: 128 << 20,
            run_time: Duration::from_secs(300),
            keep: Duration::from_secs(3600),
            followers: 64,
        }
    }
}

/// A shared secret. It is never printed, not even for debugging.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    /// Takes the secret from `text`, without the spaces and line end around it.
    /// The error does not repeat it.
    pub fn new(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.len() < SHORTEST_TOKEN || !text.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!(
                "a token needs at least {SHORTEST_TOKEN} letters, digits or signs and no spaces"
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// Compares in a time that says nothing about where the two differ.
    pub(crate) fn matches(&self, given: &str) -> bool {
        self.0.as_bytes().ct_eq(given.as_bytes()).into()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_compared_whole_and_never_shown() {
        let token = Token::new(" 0123456789abcdef\n").unwrap();
        assert!(token.matches("0123456789abcdef"));
        for wrong in ["", "0123456789abcde", "0123456789abcdeF", "0123456789abcdef0"] {
            assert!(!token.matches(wrong), "{wrong}");
        }
        let config = Config { token: Some(token), ..Config::default() };
        assert!(!format!("{config:?}").contains("0123"));
        for bad in ["", "short", "0123456789 abcdef", "0123456789abcdé"] {
            let error = Token::new(bad).unwrap_err();
            assert!(bad.is_empty() || !error.contains(bad));
        }
    }

    #[test]
    fn an_open_address_needs_a_token_or_a_clear_word() {
        let open = Config { address: "0.0.0.0:80".parse().unwrap(), ..Config::default() };
        assert!(Config::default().check().is_ok());
        assert!(open.check().is_err());
        assert!(Config { open_to_everyone: true, ..open.clone() }.check().is_ok());
        assert!(Config { token: Token::new(&"x".repeat(16)).ok(), ..open }.check().is_ok());
    }

    #[test]
    fn origins_are_exact() {
        for (origin, good) in [
            ("https://lab.example.com", true),
            ("http://localhost:5173", true),
            ("*", false),
            ("https://*", false),
            ("https://a.example/", false),
            ("lab.example.com", false),
            ("null", false),
        ] {
            let config = Config { origins: vec![origin.to_owned()], ..Config::default() };
            assert_eq!(config.check().is_ok(), good, "{origin}");
        }
    }
}
