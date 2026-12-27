//! Prints every event of a netlist as one line of JSON:
//! `cargo run -p ohmic-wasm --example events -- examples/rc_step.cir`.
//! Further arguments are files beside the netlist that it reads.
//! The tests of the WebAssembly file compare its events with these.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use ohmic_base::{SimError, SimResult};
use ohmic_wasm::{Event, Host, Request, simulate};

struct Printer(Instant, Mutex<std::io::Stdout>);

impl Host for Printer {
    fn now(&self) -> f64 {
        self.0.elapsed().as_secs_f64() * 1e3
    }

    fn emit(&self, event: Event) -> SimResult<()> {
        let broken = |error: &dyn ToString| SimError::Request(error.to_string());
        let mut output = self.1.lock().map_err(|error| broken(&error))?;
        serde_json::to_writer(&mut *output, &event).map_err(|error| broken(&error))?;
        Ok(std::io::Write::write_all(&mut *output, b"\n")?)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut paths = std::env::args().skip(1).map(PathBuf::from);
    let path = paths.next().ok_or("expected the path of a netlist")?;
    let mut request = Request { netlist: std::fs::read_to_string(path)?, ..Request::default() };
    for path in paths {
        let name = path.file_name().ok_or("expected the path of a file")?;
        request.files.insert(name.to_string_lossy().into_owned(), std::fs::read_to_string(&path)?);
    }
    simulate(&request, &Printer(Instant::now(), Mutex::new(std::io::stdout())))?;
    Ok(())
}
