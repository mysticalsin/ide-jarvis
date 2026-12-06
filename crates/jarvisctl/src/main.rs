//! `jarvisctl` replays an append-only event log.
//!
//! `board` prints the 12-lane projection. `replay` prints one line per event
//! and then that same board. `help` and `version` exit 0. Usage mistakes
//! exit 2. A log that cannot be read or parsed exits 1.

mod cli;
mod render;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::parse(std::env::args().skip(1)) {
        Ok(cli::Invocation::Help(topic)) => {
            print!("{}", cli::help_text(topic));
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Version) => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Ok(cli::Invocation::Run(run)) => match render::run(&run) {
            Ok(output) => {
                print!("{output}");
                ExitCode::SUCCESS
            }
            Err(message) => {
                eprintln!("{message}");
                ExitCode::from(1)
            }
        },
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}
