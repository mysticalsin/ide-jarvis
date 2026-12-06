//! `jarvisctl` replays an append-only event log.
//!
//! `board` prints the 12-lane projection. `replay` prints one line per event
//! and then that same board. `prd-sync` reconciles `prd.json` with stored
//! verdicts and never marks a story passing unless the evidence already says
//! so. `help` and `version` exit 0. Usage mistakes exit 2. A log that cannot
//! be read or parsed exits 1.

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
        Ok(cli::Invocation::PrdSync(args)) => match jarvisctl::prd_sync::run_from_args(&args) {
            Ok(code) => ExitCode::from(code),
            Err(jarvisctl::prd_sync::RunError::Usage(msg)) => {
                eprintln!("{msg}");
                ExitCode::from(2)
            }
            Err(jarvisctl::prd_sync::RunError::Io(msg)) => {
                eprintln!("{msg}");
                ExitCode::from(1)
            }
        },
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}
