//! The `ohmic` command line.
//!
//! Results go to standard output; messages and progress go to standard error.

mod args;
mod chip;
mod commands;
mod compare_lib;
mod console;
mod device;
mod diagnostics;
mod digest;
mod extract;
mod failure;
mod faults;
mod json;
mod liberty;
mod lvs;
mod optimize;
mod output;
mod points;
mod rank;
mod report;
mod schematic;
mod script;
#[cfg(feature = "server")]
mod serve;
mod startup;
mod stress_text;
mod summary;
mod text;
mod verify;
mod verify_files;
mod verify_text;
mod what_if;

use std::io::Write;
use std::process::ExitCode;

use clap::Parser;

use crate::args::{Cli, Command, Messages};
use crate::console::Console;
use crate::failure::{Failure, SUCCESS};

fn main() -> ExitCode {
    // `clap` prints its own usage errors and exits with code 2.
    let command = Cli::parse().command;
    let messages = match &command {
        Command::Run(args) => args.common.messages,
        Command::Sweep(args) => args.common.messages,
        Command::Check(args) => args.messages,
        Command::Netlist(args) => args.messages,
        Command::Verify(args) => args.messages,
        Command::Optimize(args) => args.messages,
        Command::Rank(args) => args.common.messages,
        Command::Faults(args) => args.common.messages,
        Command::Characterize(args) => args.messages,
        Command::Lvs(args) => args.messages,
        Command::Extract(args) => args.messages,
        Command::Tui { .. } | Command::Plot { .. } | Command::CompareLib(_) | Command::Version => {
            Messages { quiet: false, strict: false }
        }
        #[cfg(feature = "server")]
        Command::Serve(_) => Messages { quiet: false, strict: false },
    };
    let mut console = Console::new(messages);
    let code = dispatch(&command, &mut console).unwrap_or_else(|failure| {
        if let Some(message) = &failure.message {
            console.error(message);
        }
        failure.code
    });
    ExitCode::from(code)
}

fn dispatch(command: &Command, console: &mut Console) -> Result<u8, Failure> {
    match command {
        Command::Run(args) => commands::run(args, console),
        Command::Check(args) => commands::check(args, console),
        Command::Netlist(args) => schematic::netlist(args, console),
        Command::Sweep(args) => commands::sweep(args, console),
        Command::Verify(args) => verify::verify(args, console),
        Command::Optimize(args) => optimize::optimize(args, console),
        Command::Rank(args) => rank::rank(args, console),
        Command::Faults(args) => faults::faults(args, console),
        Command::Characterize(args) => liberty::characterize(args, console),
        Command::CompareLib(args) => compare_lib::compare_libraries(args, console),
        Command::Lvs(args) => lvs::lvs(args, console),
        Command::Extract(args) => extract::run(args, console),
        Command::Tui { deck } => commands::tui(deck.as_deref(), console),
        Command::Plot { raw } => commands::plot(raw),
        #[cfg(feature = "server")]
        Command::Serve(args) => serve::serve(args, console),
        Command::Version => {
            writeln!(std::io::stdout(), "ohmic {}", env!("CARGO_PKG_VERSION"))?;
            Ok(SUCCESS)
        }
    }
}
