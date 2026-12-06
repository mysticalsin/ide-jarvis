//! `jarvisctl` replays an append-only event log.
//!
//! `board` prints the 12-lane projection. `board --snapshot` prints the stable
//! snapshot JSON of that projection. `replay` prints one line per event and
//! then that same board. `help` and `version` exit 0. Usage mistakes exit 2.
//! A log that cannot be read or parsed exits 1.
//!
//! `evidence stage2` checks the Stage 2 evidence pack. A well-formed pack may
//! record FAIL. The command does not change a verdict.

mod cli;
mod render;
mod stage2_evidence;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("evidence") {
        return stage2_evidence::run(&args);
    }
    match cli::parse(args.into_iter().skip(1)) {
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
